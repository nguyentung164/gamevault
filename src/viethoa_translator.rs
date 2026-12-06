//! Built-in Game File Extractor, AI/Sub Batch Translator, Unreal `.locres` Binary Codec & Font Patcher.
//!
//! Directly reads, translates (preserving placeholders), backs up via `viethoa_patch::PatchTransaction`,
//! and writes back:
//! - RPG Maker MV / MZ JSON (`Actors`, `Items`, `Skills`, `System`, `CommonEvents`, `Map*.json`, ...)
//! - Ren'Py `.rpy` (`old "..."` / `new "..."` translation blocks)
//! - Unreal Engine `.locres` binary (v1 Compact, v2 Optimized, v3 CityHash64 — pure Rust, UTF-16LE safe!)
//! - Open Localization files: `.json`, `.csv`, `.po`, `.srt`, `.xml`, `.ini` / `.properties`
//! - Plus 1-Click Vietnamese Font Patcher for RPG Maker MV/MZ and Ren'Py
//! - Plus Web Chat Prompt Pack Export/Import for browser-only subscriptions (ChatGPT/Claude/Gemini Web).

#![allow(dead_code)]

use crate::models::{AiTranslatorConfig, GameEntry};
use crate::viethoa_ai::{
    ProtectedText, build_web_prompt_pack, parse_batch_json_response, translate_batch,
};
use crate::viethoa_patch::{InstalledPatchRecord, PatchKind, PatchTransaction};
use crate::viethoa_tech::{GameEngineKind, TranslatableFormat};
use anyhow::{Context, Result, anyhow, bail};
use reqwest::Client;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ExtractedEntry {
    pub index: usize,
    pub context_label: String,
    pub original: String,
    pub translated: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FileTranslationSummary {
    pub files_processed: usize,
    pub entries_translated: usize,
    pub entries_skipped: usize,
    pub patch_record: Option<InstalledPatchRecord>,
    pub sample_pairs: Vec<(String, String)>,
    pub output_path_note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WebPromptSession {
    pub target_file: PathBuf,
    pub format: TranslatableFormat,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub game_root: Option<PathBuf>,
    pub game_version: Option<String>,
    pub start_idx: usize,
    pub batch_len: usize,
    pub total_entries: usize,
    pub prompt_text: String,
    pub protected_items: Vec<ProtectedText>,
    pub original_texts: Vec<String>,
}

/// Infer format from file path when user picks a standalone external file (e.g. unpacked `Game.locres`).
pub fn infer_format_from_path(path: &Path) -> Result<TranslatableFormat> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let lower_path = path.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "locres" => Ok(TranslatableFormat::UnrealLocres),
        "rpy" => Ok(TranslatableFormat::RenPyScript),
        "po" => Ok(TranslatableFormat::Po),
        "srt" => Ok(TranslatableFormat::Srt),
        "csv" => Ok(TranslatableFormat::Csv),
        "xml" => Ok(TranslatableFormat::Xml),
        "ini" | "properties" => Ok(TranslatableFormat::Ini),
        "json" => {
            if lower_path.contains("\\data\\") || lower_path.contains("/data/") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    stem.as_str(),
                    "actors"
                        | "classes"
                        | "skills"
                        | "items"
                        | "weapons"
                        | "armors"
                        | "enemies"
                        | "troops"
                        | "states"
                        | "system"
                        | "commonevents"
                        | "mapinfos"
                ) || (stem.starts_with("map")
                    && stem.len() > 3
                    && stem[3..].chars().all(|c| c.is_ascii_digit()))
                {
                    return Ok(TranslatableFormat::RpgMakerJson);
                }
            }
            Ok(TranslatableFormat::Json)
        }
        _ => bail!(
            "Định dạng `.{ext}` chưa được hỗ trợ dịch trực tiếp. Hỗ trợ: .locres, .json, .csv, .po, .srt, .rpy, .xml, .ini"
        ),
    }
}

/// Extract translatable strings from a single file for inspection, Web Prompt Pack, or batch AI translation.
pub fn extract_strings_from_file(path: &Path, format: TranslatableFormat) -> Result<Vec<String>> {
    match format {
        TranslatableFormat::UnrealLocres => {
            let bytes = fs::read(path)?;
            let doc = LocresDocument::parse(&bytes)?;
            Ok(doc
                .strings
                .iter()
                .filter(|s| should_translate_text(&s.text))
                .map(|s| s.text.clone())
                .collect())
        }
        TranslatableFormat::RpgMakerJson => {
            let raw = fs::read_to_string(path)?;
            let val: Value = serde_json::from_str(&raw)?;
            let mut out = Vec::new();
            collect_rpg_maker_strings(&val, &mut out);
            Ok(out)
        }
        TranslatableFormat::Json => {
            let raw = fs::read_to_string(path)?;
            let val: Value = serde_json::from_str(&raw)?;
            let mut out = Vec::new();
            collect_generic_json_strings(&val, None, &mut out);
            Ok(out)
        }
        TranslatableFormat::RenPyScript => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_renpy_strings(&raw))
        }
        TranslatableFormat::Po => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_po_strings(&raw))
        }
        TranslatableFormat::Srt => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_srt_strings(&raw))
        }
        TranslatableFormat::Csv => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_csv_strings(&raw))
        }
        TranslatableFormat::Xml => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_xml_strings(&raw))
        }
        TranslatableFormat::Ini => {
            let raw = fs::read_to_string(path)?;
            Ok(extract_ini_strings(&raw))
        }
    }
}

/// Translate one or more game files inside a game folder using the configured AI/Sub provider,
/// automatically snapshotting originals via `PatchTransaction` for 1-click rollback.
pub async fn translate_game_files<F>(
    client: &Client,
    cfg: &AiTranslatorConfig,
    game: &GameEntry,
    files: &[(PathBuf, TranslatableFormat)],
    max_entries_limit: Option<usize>,
    mut on_progress: F,
) -> Result<FileTranslationSummary>
where
    F: FnMut(usize, usize, String),
{
    if files.is_empty() {
        bail!("Chưa chọn file nào để dịch.");
    }

    // 1. Pre-scan total strings across selected files
    let mut per_file_strings: Vec<(PathBuf, TranslatableFormat, Vec<String>)> = Vec::new();
    let mut total_strings = 0usize;
    let remaining_cap = max_entries_limit.unwrap_or(usize::MAX);

    for (path, fmt) in files {
        if total_strings >= remaining_cap {
            break;
        }
        let mut strings = extract_strings_from_file(path, *fmt).unwrap_or_default();
        if strings.is_empty() {
            continue;
        }
        let allowed = remaining_cap.saturating_sub(total_strings);
        if strings.len() > allowed {
            strings.truncate(allowed);
        }
        total_strings += strings.len();
        per_file_strings.push((path.clone(), *fmt, strings));
    }

    if total_strings == 0 {
        bail!("Không tìm thấy chuỗi văn bản nào cần dịch trong các file đã chọn.");
    }

    let ver = game.effective_version().map(|s| s.to_string());
    let label = if per_file_strings.len() == 1 {
        let fname = per_file_strings[0]
            .0
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        format!("Tự dịch {} ({})", fname, cfg.provider.short_label())
    } else {
        format!(
            "Tự dịch {} file ({})",
            per_file_strings.len(),
            cfg.provider.short_label()
        )
    };

    let mut tx = PatchTransaction::begin(
        &game.id,
        game.display_name(),
        &game.path,
        ver,
        label,
        PatchKind::BuiltInTranslation,
    )?;

    let batch_size = cfg.batch_size.clamp(5, 60);
    let mut done_strings = 0usize;
    let mut files_processed = 0usize;
    let mut sample_pairs: Vec<(String, String)> = Vec::new();

    for (path, fmt, originals) in &per_file_strings {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();

        let mut translated_all = Vec::with_capacity(originals.len());
        for chunk in originals.chunks(batch_size) {
            on_progress(
                done_strings,
                total_strings,
                format!("Đang dịch {fname} ({done_strings}/{total_strings})..."),
            );
            let translated_chunk = translate_batch(client, cfg, chunk).await?;
            for (orig, tr) in chunk.iter().zip(translated_chunk.iter()) {
                if sample_pairs.len() < 12 && orig != tr {
                    sample_pairs.push((orig.clone(), tr.clone()));
                }
            }
            translated_all.extend(translated_chunk);
            done_strings += chunk.len();
            on_progress(
                done_strings,
                total_strings,
                format!("Đã dịch {fname} ({done_strings}/{total_strings})"),
            );
        }

        let new_bytes = apply_translations_to_file_bytes(path, *fmt, &translated_all)?;
        let rel = path
            .strip_prefix(&game.path)
            .with_context(|| format!("File {} không nằm trong thư mục game", path.display()))?;
        tx.write_bytes(rel, &new_bytes)?;
        files_processed += 1;
    }

    let record = tx.commit()?;
    Ok(FileTranslationSummary {
        files_processed,
        entries_translated: done_strings,
        entries_skipped: 0,
        patch_record: Some(record),
        sample_pairs,
        output_path_note: None,
    })
}

/// Translate any standalone external file (e.g. `Game.locres` unpacked from FModel, `.csv`, `.po`, `.json`, `.srt`).
/// Saves translated result next to original as `<stem>_vi.<ext>` without modifying the original file!
pub async fn translate_standalone_file<F>(
    client: &Client,
    cfg: &AiTranslatorConfig,
    source_path: &Path,
    max_entries_limit: Option<usize>,
    mut on_progress: F,
) -> Result<FileTranslationSummary>
where
    F: FnMut(usize, usize, String),
{
    let fmt = infer_format_from_path(source_path)?;
    let mut originals = extract_strings_from_file(source_path, fmt)?;
    if originals.is_empty() {
        bail!("Không tìm thấy chuỗi nào có thể dịch trong {}", source_path.display());
    }
    if let Some(lim) = max_entries_limit {
        if originals.len() > lim {
            originals.truncate(lim);
        }
    }

    let total = originals.len();
    let batch_size = cfg.batch_size.clamp(5, 60);
    let mut translated_all = Vec::with_capacity(total);
    let mut sample_pairs = Vec::new();
    let fname = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    for (chunk_idx, chunk) in originals.chunks(batch_size).enumerate() {
        let done = chunk_idx * batch_size;
        on_progress(
            done,
            total,
            format!("Đang dịch {fname} ({done}/{total})..."),
        );
        let tr = translate_batch(client, cfg, chunk).await?;
        for (o, t) in chunk.iter().zip(tr.iter()) {
            if sample_pairs.len() < 12 && o != t {
                sample_pairs.push((o.clone(), t.clone()));
            }
        }
        translated_all.extend(tr);
    }
    on_progress(total, total, format!("Hoàn tất dịch {fname}"));

    let new_bytes = apply_translations_to_file_bytes(source_path, fmt, &translated_all)?;
    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("txt");
    let out_path = source_path.with_file_name(format!("{stem}_vi.{ext}"));
    fs::write(&out_path, new_bytes)
        .with_context(|| format!("Không thể ghi file kết quả {}", out_path.display()))?;

    Ok(FileTranslationSummary {
        files_processed: 1,
        entries_translated: total,
        entries_skipped: 0,
        patch_record: None,
        sample_pairs,
        output_path_note: Some(out_path.to_string_lossy().to_string()),
    })
}

/// Create a Web Chat Prompt Pack for users who want to copy-paste into browser ChatGPT Plus / Claude Pro / Gemini Web.
pub fn create_web_prompt_session(
    file_path: &Path,
    format: TranslatableFormat,
    game: Option<&GameEntry>,
    cfg: &AiTranslatorConfig,
    start_idx: usize,
    max_items: usize,
) -> Result<WebPromptSession> {
    let all = extract_strings_from_file(file_path, format)?;
    if all.is_empty() {
        bail!("File này không có chuỗi văn bản nào để dịch.");
    }
    let start = start_idx.min(all.len());
    let end = (start + max_items.clamp(1, 100)).min(all.len());
    if start >= end {
        bail!("Đã hết chuỗi trong file này (tổng {} chuỗi).", all.len());
    }
    let slice = all[start..end].to_vec();
    let (prompt_text, protected_items) = build_web_prompt_pack(&slice, cfg);

    Ok(WebPromptSession {
        target_file: file_path.to_path_buf(),
        format,
        game_id: game.map(|g| g.id.clone()),
        game_name: game.map(|g| g.display_name().to_string()),
        game_root: game.map(|g| g.path.clone()),
        game_version: game.and_then(|g| g.effective_version().map(|s| s.to_string())),
        start_idx: start,
        batch_len: slice.len(),
        total_entries: all.len(),
        prompt_text,
        protected_items,
        original_texts: slice,
    })
}

/// Apply pasted JSON translation from Web Chat back into the target file (with backup if inside a game).
pub fn apply_web_prompt_response(
    session: &WebPromptSession,
    raw_pasted_json: &str,
) -> Result<FileTranslationSummary> {
    let parsed = parse_batch_json_response(raw_pasted_json, &session.protected_items)?;
    let mut all = extract_strings_from_file(&session.target_file, session.format)?;

    let mut applied_count = 0usize;
    let mut sample_pairs = Vec::new();
    for (offset, opt_vi) in parsed.into_iter().enumerate() {
        let target_i = session.start_idx + offset;
        if let (Some(vi), Some(slot)) = (opt_vi, all.get_mut(target_i)) {
            if !vi.trim().is_empty() {
                if sample_pairs.len() < 10 && *slot != vi {
                    sample_pairs.push((slot.clone(), vi.clone()));
                }
                *slot = vi;
                applied_count += 1;
            }
        }
    }

    if applied_count == 0 {
        bail!("Không áp dụng được câu dịch nào từ JSON bạn dán.");
    }

    let new_bytes = apply_translations_to_file_bytes(&session.target_file, session.format, &all)?;

    if let (Some(gid), Some(gname), Some(groot)) = (
        session.game_id.as_deref(),
        session.game_name.as_deref(),
        session.game_root.as_deref(),
    ) {
        if let Ok(rel) = session.target_file.strip_prefix(groot) {
            let fname = session
                .target_file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");
            let mut tx = PatchTransaction::begin(
                gid,
                gname,
                groot,
                session.game_version.clone(),
                format!("Web Chat Sub: {fname} ({applied_count} câu)"),
                PatchKind::BuiltInTranslation,
            )?;
            tx.write_bytes(rel, &new_bytes)?;
            let rec = tx.commit()?;
            return Ok(FileTranslationSummary {
                files_processed: 1,
                entries_translated: applied_count,
                entries_skipped: session.batch_len.saturating_sub(applied_count),
                patch_record: Some(rec),
                sample_pairs,
                output_path_note: None,
            });
        }
    }

    let stem = session
        .target_file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = session
        .target_file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("txt");
    let out_path = session.target_file.with_file_name(format!("{stem}_vi.{ext}"));
    fs::write(&out_path, new_bytes)?;

    Ok(FileTranslationSummary {
        files_processed: 1,
        entries_translated: applied_count,
        entries_skipped: session.batch_len.saturating_sub(applied_count),
        patch_record: None,
        sample_pairs,
        output_path_note: Some(out_path.to_string_lossy().to_string()),
    })
}

// ── 1-Click Vietnamese Font Patcher (RPG Maker MV/MZ & Ren'Py) ──────────────

fn find_system_vietnamese_ttf() -> Option<PathBuf> {
    let win_fonts = std::env::var_os("WINDIR")
        .map(|w| PathBuf::from(w).join("Fonts"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
    let candidates = [
        "segoeui.ttf",
        "tahoma.ttf",
        "arial.ttf",
        "calibri.ttf",
        "verdana.ttf",
    ];
    for c in candidates {
        let p = win_fonts.join(c);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Apply 1-click Vietnamese Unicode font fix for RPG Maker MV/MZ or Ren'Py (backed up via PatchTransaction).
pub fn apply_vietnamese_font_fix(
    game: &GameEntry,
    engine: GameEngineKind,
) -> Result<InstalledPatchRecord> {
    let sys_font = find_system_vietnamese_ttf()
        .ok_or_else(|| anyhow!("Không tìm thấy font hệ thống tiếng Việt (segoeui.ttf/tahoma.ttf/arial.ttf) trong C:\\Windows\\Fonts"))?;
    let ver = game.effective_version().map(|s| s.to_string());

    match engine {
        GameEngineKind::RpgMakerMv | GameEngineKind::RpgMakerMz => {
            let is_mv = engine == GameEngineKind::RpgMakerMv
                || game.path.join("www").join("data").is_dir();
            let prefix = if is_mv { Path::new("www") } else { Path::new("") };

            let mut tx = PatchTransaction::begin(
                &game.id,
                game.display_name(),
                &game.path,
                ver,
                "Vá Font Tiếng Việt (RPG Maker)",
                PatchKind::FontFix,
            )?;

            let font_rel = prefix.join("fonts").join("GameVaultVN.ttf");
            tx.copy_file_into(&sys_font, &font_rel)?;

            // Update `fonts/gamefont.css` (used by MV and custom MZ themes)
            let css_rel = prefix.join("fonts").join("gamefont.css");
            let css_content = "@font-face {\n    font-family: GameFont;\n    src: url(\"GameVaultVN.ttf\");\n}\n";
            tx.write_bytes(&css_rel, css_content.as_bytes())?;

            // For RPG Maker MZ, also patch `data/System.json` `advanced.mainFontFilename` if present
            let sys_json_rel = prefix.join("data").join("System.json");
            let sys_json_abs = game.path.join(&sys_json_rel);
            if sys_json_abs.is_file() {
                if let Ok(raw) = fs::read_to_string(&sys_json_abs) {
                    if let Ok(mut v) = serde_json::from_str::<Value>(&raw) {
                        if let Some(adv) = v.get_mut("advanced").and_then(|a| a.as_object_mut()) {
                            adv.insert(
                                "mainFontFilename".to_string(),
                                Value::String("GameVaultVN.ttf".to_string()),
                            );
                            if let Ok(updated) = serde_json::to_string(&v) {
                                tx.write_bytes(&sys_json_rel, updated.as_bytes())?;
                            }
                        }
                    }
                }
            }

            tx.commit()
        }
        GameEngineKind::RenPy => {
            let mut tx = PatchTransaction::begin(
                &game.id,
                game.display_name(),
                &game.path,
                ver,
                "Vá Font Tiếng Việt (Ren'Py)",
                PatchKind::FontFix,
            )?;
            tx.copy_file_into(&sys_font, Path::new("game/fonts/GameVaultVN.ttf"))?;
            let rpy = concat!(
                "# Auto-generated by GameVault — Vietnamese Unicode Font Override\n",
                "init 999 python:\n",
                "    gui.text_font = \"fonts/GameVaultVN.ttf\"\n",
                "    gui.name_text_font = \"fonts/GameVaultVN.ttf\"\n",
                "    gui.interface_text_font = \"fonts/GameVaultVN.ttf\"\n",
                "    style.default.font = \"fonts/GameVaultVN.ttf\"\n",
            );
            tx.write_bytes(
                Path::new("game/tl/vietnamese/00_gv_font_vi.rpy"),
                rpy.as_bytes(),
            )?;
            tx.commit()
        }
        _ => bail!(
            "Vá Font 1-click hiện hỗ trợ RPG Maker MV/MZ và Ren'Py (với Unity dùng OverrideFont trong Auto-Translator)."
        ),
    }
}

// ── File Format Application Router ──────────────────────────────────────────

fn apply_translations_to_file_bytes(
    path: &Path,
    format: TranslatableFormat,
    translations: &[String],
) -> Result<Vec<u8>> {
    match format {
        TranslatableFormat::UnrealLocres => {
            let bytes = fs::read(path)?;
            let mut doc = LocresDocument::parse(&bytes)?;
            let mut cursor = 0usize;
            for entry in &mut doc.strings {
                if should_translate_text(&entry.text) {
                    if let Some(tr) = translations.get(cursor) {
                        entry.text = tr.clone();
                    }
                    cursor += 1;
                }
            }
            doc.serialize()
        }
        TranslatableFormat::RpgMakerJson => {
            let raw = fs::read_to_string(path)?;
            let mut val: Value = serde_json::from_str(&raw)?;
            let mut cursor = 0usize;
            apply_rpg_maker_strings(&mut val, translations, &mut cursor);
            Ok(serde_json::to_string(&val)?.into_bytes())
        }
        TranslatableFormat::Json => {
            let raw = fs::read_to_string(path)?;
            let mut val: Value = serde_json::from_str(&raw)?;
            let mut cursor = 0usize;
            apply_generic_json_strings(&mut val, None, translations, &mut cursor);
            Ok(serde_json::to_string_pretty(&val)?.into_bytes())
        }
        TranslatableFormat::RenPyScript => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_renpy_strings(&raw, translations).into_bytes())
        }
        TranslatableFormat::Po => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_po_strings(&raw, translations).into_bytes())
        }
        TranslatableFormat::Srt => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_srt_strings(&raw, translations).into_bytes())
        }
        TranslatableFormat::Csv => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_csv_strings(&raw, translations).into_bytes())
        }
        TranslatableFormat::Xml => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_xml_strings(&raw, translations).into_bytes())
        }
        TranslatableFormat::Ini => {
            let raw = fs::read_to_string(path)?;
            Ok(apply_ini_strings(&raw, translations).into_bytes())
        }
    }
}

// ── Text Filter Heuristic ───────────────────────────────────────────────────

pub fn should_translate_text(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 2 {
        return false;
    }
    // Must contain at least one alphabetic character
    if !t.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    let lc = t.to_ascii_lowercase();
    // Skip URLs, paths, asset IDs, hex colors, file names
    if lc.starts_with("http://")
        || lc.starts_with("https://")
        || lc.starts_with("res://")
        || lc.starts_with("/game/")
        || lc.starts_with('#')
    {
        return false;
    }
    if !t.contains(' ')
        && (lc.ends_with(".png")
            || lc.ends_with(".jpg")
            || lc.ends_with(".ogg")
            || lc.ends_with(".wav")
            || lc.ends_with(".mp3")
            || lc.ends_with(".json")
            || lc.ends_with(".ttf")
            || lc.ends_with(".uasset")
            || t.contains('\\')
            || (t.contains('_') && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')))
    {
        return false;
    }
    true
}

// ── RPG Maker MV / MZ JSON Codec ────────────────────────────────────────────

const RM_TEXT_FIELDS: &[&str] = &[
    "name",
    "nickname",
    "profile",
    "description",
    "message1",
    "message2",
    "message3",
    "message4",
    "displayName",
    "gameTitle",
    "currencyUnit",
];

fn collect_rpg_maker_strings(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                collect_rpg_maker_strings(item, out);
            }
        }
        Value::Object(map) => {
            // Event command object `{ "code": 401, "indent": 0, "parameters": [...] }`
            if let (Some(code), Some(Value::Array(params))) =
                (map.get("code").and_then(|c| c.as_i64()), map.get("parameters"))
            {
                match code {
                    401 | 405 => {
                        if let Some(Value::String(s)) = params.first() {
                            if should_translate_text(s) {
                                out.push(s.clone());
                            }
                        }
                    }
                    101 => {
                        // RPG Maker MZ stores speaker name in parameters[4]
                        if let Some(Value::String(s)) = params.get(4) {
                            if should_translate_text(s) {
                                out.push(s.clone());
                            }
                        }
                    }
                    102 => {
                        // Show Choices: parameters[0] is Vec<String>
                        if let Some(Value::Array(choices)) = params.first() {
                            for ch in choices {
                                if let Some(s) = ch.as_str() {
                                    if should_translate_text(s) {
                                        out.push(s.to_string());
                                    }
                                }
                            }
                        }
                    }
                    402 => {
                        // When Choice branch label: parameters[1]
                        if let Some(Value::String(s)) = params.get(1) {
                            if should_translate_text(s) {
                                out.push(s.clone());
                            }
                        }
                    }
                    _ => {}
                }
                return;
            }

            // System.json `terms` block
            if let Some(terms) = map.get("terms") {
                collect_system_terms_strings(terms, out);
            }
            for arr_key in ["elements", "skillTypes", "weaponTypes", "armorTypes", "equipTypes"] {
                if let Some(Value::Array(arr)) = map.get(arr_key) {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            if should_translate_text(s) {
                                out.push(s.to_string());
                            }
                        }
                    }
                }
            }

            for (k, v) in map {
                if k == "terms"
                    || k == "note"
                    || k == "meta"
                    || k == "elements"
                    || k == "skillTypes"
                    || k == "weaponTypes"
                    || k == "armorTypes"
                    || k == "equipTypes"
                {
                    continue;
                }
                if RM_TEXT_FIELDS.contains(&k.as_str()) {
                    if let Value::String(s) = v {
                        if should_translate_text(s) {
                            out.push(s.clone());
                        }
                    }
                } else {
                    collect_rpg_maker_strings(v, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_system_terms_strings(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) if should_translate_text(s) => out.push(s.clone()),
        Value::Array(a) => {
            for item in a {
                collect_system_terms_strings(item, out);
            }
        }
        Value::Object(m) => {
            for v in m.values() {
                collect_system_terms_strings(v, out);
            }
        }
        _ => {}
    }
}

fn apply_rpg_maker_strings(val: &mut Value, tr: &[String], cursor: &mut usize) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                apply_rpg_maker_strings(item, tr, cursor);
            }
        }
        Value::Object(map) => {
            if let Some(code) = map.get("code").and_then(|c| c.as_i64()) {
                if let Some(Value::Array(params)) = map.get_mut("parameters") {
                    match code {
                        401 | 405 => {
                            if let Some(Value::String(s)) = params.first_mut() {
                                if should_translate_text(s) {
                                    if let Some(v) = tr.get(*cursor) {
                                        *s = v.clone();
                                    }
                                    *cursor += 1;
                                }
                            }
                        }
                        101 => {
                            if let Some(Value::String(s)) = params.get_mut(4) {
                                if should_translate_text(s) {
                                    if let Some(v) = tr.get(*cursor) {
                                        *s = v.clone();
                                    }
                                    *cursor += 1;
                                }
                            }
                        }
                        102 => {
                            if let Some(Value::Array(choices)) = params.first_mut() {
                                for ch in choices {
                                    if let Value::String(s) = ch {
                                        if should_translate_text(s) {
                                            if let Some(v) = tr.get(*cursor) {
                                                *s = v.clone();
                                            }
                                            *cursor += 1;
                                        }
                                    }
                                }
                            }
                        }
                        402 => {
                            if let Some(Value::String(s)) = params.get_mut(1) {
                                if should_translate_text(s) {
                                    if let Some(v) = tr.get(*cursor) {
                                        *s = v.clone();
                                    }
                                    *cursor += 1;
                                }
                            }
                        }
                        _ => {}
                    }
                    return;
                }
            }

            if let Some(terms) = map.get_mut("terms") {
                apply_system_terms_strings(terms, tr, cursor);
            }
            for arr_key in ["elements", "skillTypes", "weaponTypes", "armorTypes", "equipTypes"] {
                if let Some(Value::Array(arr)) = map.get_mut(arr_key) {
                    for item in arr {
                        if let Value::String(s) = item {
                            if should_translate_text(s) {
                                if let Some(v) = tr.get(*cursor) {
                                    *s = v.clone();
                                }
                                *cursor += 1;
                            }
                        }
                    }
                }
            }

            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                if k == "terms"
                    || k == "note"
                    || k == "meta"
                    || k == "elements"
                    || k == "skillTypes"
                    || k == "weaponTypes"
                    || k == "armorTypes"
                    || k == "equipTypes"
                {
                    continue;
                }
                if let Some(v) = map.get_mut(&k) {
                    if RM_TEXT_FIELDS.contains(&k.as_str()) {
                        if let Value::String(s) = v {
                            if should_translate_text(s) {
                                if let Some(nv) = tr.get(*cursor) {
                                    *s = nv.clone();
                                }
                                *cursor += 1;
                            }
                        }
                    } else {
                        apply_rpg_maker_strings(v, tr, cursor);
                    }
                }
            }
        }
        _ => {}
    }
}

fn apply_system_terms_strings(val: &mut Value, tr: &[String], cursor: &mut usize) {
    match val {
        Value::String(s) if should_translate_text(s) => {
            if let Some(nv) = tr.get(*cursor) {
                *s = nv.clone();
            }
            *cursor += 1;
        }
        Value::Array(a) => {
            for item in a {
                apply_system_terms_strings(item, tr, cursor);
            }
        }
        Value::Object(m) => {
            for v in m.values_mut() {
                apply_system_terms_strings(v, tr, cursor);
            }
        }
        _ => {}
    }
}

// ── Generic JSON Codec ──────────────────────────────────────────────────────

fn is_technical_json_key(key: &str) -> bool {
    let lc = key.to_ascii_lowercase();
    matches!(
        lc.as_str(),
        "id" | "uuid"
            | "guid"
            | "key"
            | "code"
            | "type"
            | "icon"
            | "image"
            | "sprite"
            | "texture"
            | "sound"
            | "audio"
            | "bgm"
            | "font"
            | "color"
            | "colour"
            | "path"
            | "file"
            | "filename"
            | "url"
            | "uri"
            | "version"
            | "locale"
            | "lang"
            | "language"
    )
}

fn collect_generic_json_strings(val: &Value, parent_key: Option<&str>, out: &mut Vec<String>) {
    if let Some(pk) = parent_key {
        if is_technical_json_key(pk) {
            return;
        }
    }
    match val {
        Value::String(s) if should_translate_text(s) => out.push(s.clone()),
        Value::Array(arr) => {
            for v in arr {
                collect_generic_json_strings(v, None, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                collect_generic_json_strings(v, Some(k), out);
            }
        }
        _ => {}
    }
}

fn apply_generic_json_strings(
    val: &mut Value,
    parent_key: Option<&str>,
    tr: &[String],
    cursor: &mut usize,
) {
    if let Some(pk) = parent_key {
        if is_technical_json_key(pk) {
            return;
        }
    }
    match val {
        Value::String(s) if should_translate_text(s) => {
            if let Some(nv) = tr.get(*cursor) {
                *s = nv.clone();
            }
            *cursor += 1;
        }
        Value::Array(arr) => {
            for v in arr {
                apply_generic_json_strings(v, None, tr, cursor);
            }
        }
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                if let Some(v) = map.get_mut(&k) {
                    apply_generic_json_strings(v, Some(&k), tr, cursor);
                }
            }
        }
        _ => {}
    }
}

// ── Ren'Py `.rpy` Translation Block Codec ───────────────────────────────────

fn extract_quoted_literal(line: &str) -> Option<(usize, usize, String)> {
    let bytes = line.as_bytes();
    let start = bytes.iter().position(|&b| b == b'"')?;
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'n' => out.push('\n'),
                other => {
                    out.push('\\');
                    out.push(other as char);
                }
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some((start, i + 1, out));
        }
        let ch = line[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

fn escape_quoted_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

fn extract_renpy_strings(raw: &str) -> Vec<String> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if trimmed.starts_with("old ") {
            if let Some((_, _, old_text)) = extract_quoted_literal(trimmed) {
                if i + 1 < lines.len() && lines[i + 1].trim_start().starts_with("new ") {
                    if let Some((_, _, new_text)) = extract_quoted_literal(lines[i + 1].trim_start())
                    {
                        if new_text.is_empty() && should_translate_text(&old_text) {
                            out.push(old_text);
                        }
                    }
                    i += 2;
                    continue;
                }
            }
        }
        // Standard Ren'Py dialogue block in `tl/vietnamese/`: `# e "Hello"` followed by `e ""`
        if trimmed.starts_with("# ") && i + 1 < lines.len() {
            let next_t = lines[i + 1].trim_start();
            if !next_t.starts_with('#') && next_t.contains("\"\"") {
                if let Some((_, _, src)) = extract_quoted_literal(trimmed) {
                    if should_translate_text(&src) {
                        out.push(src);
                    }
                }
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn apply_renpy_strings(raw: &str, tr: &[String]) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut cursor = 0usize;
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if trimmed.starts_with("old ") && i + 1 < lines.len() {
            if let Some((_, _, old_text)) = extract_quoted_literal(trimmed) {
                let next_line = lines[i + 1];
                if next_line.trim_start().starts_with("new ") {
                    if let Some((q_start, q_end, new_text)) = extract_quoted_literal(next_line) {
                        out_lines.push(lines[i].to_string());
                        if new_text.is_empty() && should_translate_text(&old_text) {
                            let vi = tr.get(cursor).cloned().unwrap_or(old_text);
                            cursor += 1;
                            let replaced = format!(
                                "{}\"{}\"{}",
                                &next_line[..q_start],
                                escape_quoted_literal(&vi),
                                &next_line[q_end..]
                            );
                            out_lines.push(replaced);
                        } else {
                            out_lines.push(next_line.to_string());
                        }
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if trimmed.starts_with("# ") && i + 1 < lines.len() {
            let next_line = lines[i + 1];
            if !next_line.trim_start().starts_with('#') && next_line.contains("\"\"") {
                if let Some((_, _, src)) = extract_quoted_literal(trimmed) {
                    out_lines.push(lines[i].to_string());
                    if should_translate_text(&src) {
                        let vi = tr.get(cursor).cloned().unwrap_or(src);
                        cursor += 1;
                        let replaced = next_line.replacen(
                            "\"\"",
                            &format!("\"{}\"", escape_quoted_literal(&vi)),
                            1,
                        );
                        out_lines.push(replaced);
                    } else {
                        out_lines.push(next_line.to_string());
                    }
                    i += 2;
                    continue;
                }
            }
        }
        out_lines.push(lines[i].to_string());
        i += 1;
    }
    out_lines.join("\n")
}

// ── GNU Gettext `.po` Codec ─────────────────────────────────────────────────

fn extract_po_strings(raw: &str) -> Vec<String> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        if t.starts_with("msgid ") {
            if let Some((_, _, id_str)) = extract_quoted_literal(t) {
                if i + 1 < lines.len() && lines[i + 1].trim_start().starts_with("msgstr ") {
                    if let Some((_, _, cur_str)) = extract_quoted_literal(lines[i + 1].trim_start())
                    {
                        if !id_str.is_empty() && cur_str.is_empty() && should_translate_text(&id_str)
                        {
                            out.push(id_str);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn apply_po_strings(raw: &str, tr: &[String]) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut cursor = 0usize;
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        if t.starts_with("msgid ") && i + 1 < lines.len() {
            if let Some((_, _, id_str)) = extract_quoted_literal(t) {
                let next_line = lines[i + 1];
                if next_line.trim_start().starts_with("msgstr ") {
                    if let Some((qs, qe, cur_str)) = extract_quoted_literal(next_line) {
                        out.push(lines[i].to_string());
                        if !id_str.is_empty()
                            && cur_str.is_empty()
                            && should_translate_text(&id_str)
                        {
                            let vi = tr.get(cursor).cloned().unwrap_or(id_str);
                            cursor += 1;
                            out.push(format!(
                                "{}\"{}\"{}",
                                &next_line[..qs],
                                escape_quoted_literal(&vi),
                                &next_line[qe..]
                            ));
                        } else {
                            out.push(next_line.to_string());
                        }
                        i += 2;
                        continue;
                    }
                }
            }
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    out.join("\n")
}

// ── SubRip `.srt` Subtitle Codec ────────────────────────────────────────────

fn extract_srt_strings(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for block in raw.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.len() >= 3 && lines[1].contains("-->") {
            let txt = lines[2..].join("\n");
            if should_translate_text(&txt) {
                out.push(txt);
            }
        }
    }
    out
}

fn apply_srt_strings(raw: &str, tr: &[String]) -> String {
    let mut out_blocks = Vec::new();
    let mut cursor = 0usize;
    for block in raw.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.len() >= 3 && lines[1].contains("-->") {
            let txt = lines[2..].join("\n");
            if should_translate_text(&txt) {
                let vi = tr.get(cursor).cloned().unwrap_or(txt);
                cursor += 1;
                out_blocks.push(format!("{}\n{}\n{}", lines[0], lines[1], vi));
                continue;
            }
        }
        out_blocks.push(block.to_string());
    }
    out_blocks.join("\n\n")
}

// ── Simple RFC-4180 CSV Codec ───────────────────────────────────────────────

fn parse_csv_rows(raw: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_field = String::new();
    let mut in_quotes = false;
    let mut chars = raw.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur_field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    cur_row.push(std::mem::take(&mut cur_field));
                }
                '\n' => {
                    cur_row.push(std::mem::take(&mut cur_field));
                    rows.push(std::mem::take(&mut cur_row));
                }
                '\r' => {}
                _ => cur_field.push(c),
            }
        }
    }
    if !cur_field.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_field);
        rows.push(cur_row);
    }
    rows
}

fn choose_csv_text_column(rows: &[Vec<String>]) -> usize {
    if let Some(header) = rows.first() {
        for (idx, col) in header.iter().enumerate() {
            let lc = col.trim().to_ascii_lowercase();
            if matches!(
                lc.as_str(),
                "en" | "en_us" | "en-us" | "english" | "text" | "value" | "source" | "dialogue"
            ) {
                return idx;
            }
        }
        if header.len() >= 2 {
            return 1;
        }
    }
    0
}

fn extract_csv_strings(raw: &str) -> Vec<String> {
    let rows = parse_csv_rows(raw);
    if rows.len() < 2 {
        return Vec::new();
    }
    let col = choose_csv_text_column(&rows);
    rows.iter()
        .skip(1)
        .filter_map(|r| r.get(col))
        .filter(|s| should_translate_text(s))
        .cloned()
        .collect()
}

fn apply_csv_strings(raw: &str, tr: &[String]) -> String {
    let mut rows = parse_csv_rows(raw);
    if rows.len() < 2 {
        return raw.to_string();
    }
    let col = choose_csv_text_column(&rows);
    let mut cursor = 0usize;
    for r in rows.iter_mut().skip(1) {
        if let Some(cell) = r.get_mut(col) {
            if should_translate_text(cell) {
                if let Some(vi) = tr.get(cursor) {
                    *cell = vi.clone();
                }
                cursor += 1;
            }
        }
    }
    rows.into_iter()
        .map(|r| {
            r.into_iter()
                .map(|c| {
                    if c.contains(',') || c.contains('"') || c.contains('\n') {
                        format!("\"{}\"", c.replace('"', "\"\""))
                    } else {
                        c
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ── Simple XML Text Node Codec ──────────────────────────────────────────────

fn extract_xml_strings(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(doc) = roxmltree::Document::parse(raw) else {
        return out;
    };
    for node in doc.descendants() {
        if node.is_text() {
            if let Some(txt) = node.text() {
                if should_translate_text(txt) {
                    out.push(txt.to_string());
                }
            }
        }
    }
    out
}

fn apply_xml_strings(raw: &str, tr: &[String]) -> String {
    let Ok(doc) = roxmltree::Document::parse(raw) else {
        return raw.to_string();
    };
    let mut spans: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut cursor = 0usize;
    for node in doc.descendants() {
        if node.is_text() {
            if let Some(txt) = node.text() {
                if should_translate_text(txt) {
                    if let Some(vi) = tr.get(cursor) {
                        let escaped = vi
                            .replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;");
                        spans.push((node.range(), escaped));
                    }
                    cursor += 1;
                }
            }
        }
    }
    let mut out = raw.to_string();
    for (range, replacement) in spans.into_iter().rev() {
        if range.end <= out.len() {
            out.replace_range(range, &replacement);
        }
    }
    out
}

// ── INI / Properties Codec ──────────────────────────────────────────────────

fn extract_ini_strings(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') || t.starts_with('[') {
            continue;
        }
        if let Some((_k, v)) = line.split_once('=') {
            if should_translate_text(v) {
                out.push(v.trim().to_string());
            }
        }
    }
    out
}

fn apply_ini_strings(raw: &str, tr: &[String]) -> String {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for line in raw.lines() {
        let t = line.trim();
        if !t.is_empty() && !t.starts_with('#') && !t.starts_with(';') && !t.starts_with('[') {
            if let Some((k, v)) = line.split_once('=') {
                if should_translate_text(v) {
                    let vi = tr.get(cursor).cloned().unwrap_or_else(|| v.trim().to_string());
                    cursor += 1;
                    out.push(format!("{k}={vi}"));
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    out.join("\n")
}

// ── Unreal Engine `.locres` Binary Codec (Pure Rust: v1, v2, v3) ────────────

const LOCRES_MAGIC: [u8; 16] = [
    0x0E, 0x14, 0x74, 0x75, 0x67, 0x4A, 0x03, 0xFC, 0x4A, 0x15, 0x90, 0x9D, 0xC3, 0x37, 0x7F, 0x1B,
];

#[derive(Debug, Clone)]
pub struct LocresStringEntry {
    pub text: String,
    pub ref_count: i32,
}

#[derive(Debug, Clone)]
pub struct LocresDocument {
    pub version: u8,
    /// Raw header + namespace/key table bytes between offset 25 (after string array offset) and `string_array_offset`.
    /// Keeping this verbatim guarantees 100% identical namespace hashes, key hashes, source hashes, and indices!
    pub body_before_strings: Vec<u8>,
    pub strings: Vec<LocresStringEntry>,
}

impl LocresDocument {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 25 || data[0..16] != LOCRES_MAGIC {
            bail!("File không phải định dạng Unreal `.locres` v1–v3 hợp lệ (sai magic header).");
        }
        let version = data[16];
        if version < 1 || version > 3 {
            bail!("Phiên bản `.locres` v{version} chưa được hỗ trợ.");
        }
        let str_offset = i64::from_le_bytes(data[17..25].try_into().unwrap()) as usize;
        if str_offset < 25 || str_offset + 4 > data.len() {
            bail!("Offset bảng chuỗi `.locres` không hợp lệ ({str_offset}).");
        }

        let body_before_strings = data[25..str_offset].to_vec();
        let mut pos = str_offset;
        let count = read_u32_le(data, &mut pos)? as usize;
        let mut strings = Vec::with_capacity(count.min(200_000));

        for _ in 0..count {
            let text = read_ue_fstring(data, &mut pos)?;
            let ref_count = if version >= 2 {
                read_i32_le(data, &mut pos)?
            } else {
                1
            };
            strings.push(LocresStringEntry { text, ref_count });
        }

        Ok(Self {
            version,
            body_before_strings,
            strings,
        })
    }

    pub fn serialize(&self) -> Result<Vec<u8>> {
        let str_offset = 25 + self.body_before_strings.len();
        let mut out = Vec::with_capacity(str_offset + self.strings.len() * 32);
        out.extend_from_slice(&LOCRES_MAGIC);
        out.push(self.version);
        out.extend_from_slice(&(str_offset as i64).to_le_bytes());
        out.extend_from_slice(&self.body_before_strings);

        out.extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
        for entry in &self.strings {
            write_ue_fstring(&mut out, &entry.text);
            if self.version >= 2 {
                out.extend_from_slice(&entry.ref_count.to_le_bytes());
            }
        }
        Ok(out)
    }
}

fn read_u32_le(data: &[u8], pos: &mut usize) -> Result<u32> {
    if *pos + 4 > data.len() {
        bail!("EOF bất ngờ khi đọc u32 trong .locres");
    }
    let v = u32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    Ok(v)
}

fn read_i32_le(data: &[u8], pos: &mut usize) -> Result<i32> {
    if *pos + 4 > data.len() {
        bail!("EOF bất ngờ khi đọc i32 trong .locres");
    }
    let v = i32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    Ok(v)
}

fn read_ue_fstring(data: &[u8], pos: &mut usize) -> Result<String> {
    let len = read_i32_le(data, pos)?;
    if len == 0 {
        return Ok(String::new());
    }
    if len > 0 {
        let byte_len = len as usize;
        if *pos + byte_len > data.len() {
            bail!("EOF khi đọc ASCII FString trong .locres");
        }
        let slice = &data[*pos..*pos + byte_len];
        *pos += byte_len;
        let trimmed = slice.strip_suffix(&[0]).unwrap_or(slice);
        Ok(String::from_utf8_lossy(trimmed).into_owned())
    } else {
        let u16_count = (-len) as usize;
        let byte_len = u16_count * 2;
        if *pos + byte_len > data.len() {
            bail!("EOF khi đọc UTF-16LE FString trong .locres");
        }
        let mut units = Vec::with_capacity(u16_count);
        for chunk in data[*pos..*pos + byte_len].chunks_exact(2) {
            units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        *pos += byte_len;
        if units.last() == Some(&0) {
            units.pop();
        }
        Ok(String::from_utf16_lossy(&units))
    }
}

fn write_ue_fstring(out: &mut Vec<u8>, text: &str) {
    if text.is_empty() {
        out.extend_from_slice(&0i32.to_le_bytes());
        return;
    }
    if text.is_ascii() {
        let len = (text.len() + 1) as i32;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        out.push(0);
    } else {
        // Vietnamese diacritics require UTF-16LE negative-length FString in Unreal Engine
        let units: Vec<u16> = text.encode_utf16().collect();
        let neg_len = -((units.len() + 1) as i32);
        out.extend_from_slice(&neg_len.to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreal_locres_v3_roundtrip_with_vietnamese_utf16() {
        // Build a synthetic UE5 v3 .locres buffer
        let dummy_body = vec![0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        let mut orig = Vec::new();
        orig.extend_from_slice(&LOCRES_MAGIC);
        orig.push(3u8);
        let offset = (25 + dummy_body.len()) as i64;
        orig.extend_from_slice(&offset.to_le_bytes());
        orig.extend_from_slice(&dummy_body);
        orig.extend_from_slice(&2u32.to_le_bytes());
        write_ue_fstring(&mut orig, "New Game");
        orig.extend_from_slice(&1i32.to_le_bytes());
        write_ue_fstring(&mut orig, "Continue");
        orig.extend_from_slice(&2i32.to_le_bytes());

        let mut doc = LocresDocument::parse(&orig).unwrap();
        assert_eq!(doc.version, 3);
        assert_eq!(doc.strings.len(), 2);
        assert_eq!(doc.strings[0].text, "New Game");
        assert_eq!(doc.strings[1].ref_count, 2);

        // Translate to Vietnamese (triggers UTF-16LE encoding)
        doc.strings[0].text = "Trò chơi mới".to_string();
        doc.strings[1].text = "Tiếp tục".to_string();

        let serialized = doc.serialize().unwrap();
        let reparsed = LocresDocument::parse(&serialized).unwrap();
        assert_eq!(reparsed.strings[0].text, "Trò chơi mới");
        assert_eq!(reparsed.strings[1].text, "Tiếp tục");
        assert_eq!(reparsed.strings[1].ref_count, 2);
    }

    #[test]
    fn rpg_maker_json_extracts_and_applies_safely() {
        let json_src = r#"{
            "displayName": "Starting Village",
            "events": [null, {
                "pages": [{
                    "list": [
                        {"code": 101, "parameters": ["", 0, 0, 2, "Elder"]},
                        {"code": 401, "parameters": ["Welcome \\N[1]!"]},
                        {"code": 102, "parameters": [["Accept", "Decline"], 1]}
                    ]
                }]
            }]
        }"#;
        let mut val: Value = serde_json::from_str(json_src).unwrap();
        let mut extracted = Vec::new();
        collect_rpg_maker_strings(&val, &mut extracted);
        assert_eq!(
            extracted,
            vec!["Starting Village", "Elder", r"Welcome \N[1]!", "Accept", "Decline"]
        );

        let tr = vec![
            "Làng Khởi Đầu".into(),
            "Trưởng Làng".into(),
            r"Chào mừng \N[1]!".into(),
            "Đồng ý".into(),
            "Từ chối".into(),
        ];
        let mut cursor = 0;
        apply_rpg_maker_strings(&mut val, &tr, &mut cursor);
        assert_eq!(val["displayName"], "Làng Khởi Đầu");
        assert_eq!(val["events"][1]["pages"][0]["list"][0]["parameters"][4], "Trưởng Làng");
        assert_eq!(val["events"][1]["pages"][0]["list"][1]["parameters"][0], r"Chào mừng \N[1]!");
        assert_eq!(val["events"][1]["pages"][0]["list"][2]["parameters"][0][0], "Đồng ý");
    }

    #[test]
    fn renpy_and_srt_roundtrip() {
        let rpy = "translate vietnamese strings:\n\n    old \"Start Game\"\n    new \"\"\n";
        let ex = extract_renpy_strings(rpy);
        assert_eq!(ex, vec!["Start Game"]);
        let out = apply_renpy_strings(rpy, &["Bắt đầu".into()]);
        assert!(out.contains("new \"Bắt đầu\""));

        let srt = "1\n00:00:01,000 --> 00:00:03,000\nHello world!\n";
        let ex_srt = extract_srt_strings(srt);
        assert_eq!(ex_srt, vec!["Hello world!"]);
        let out_srt = apply_srt_strings(srt, &["Xin chào thế giới!".into()]);
        assert!(out_srt.contains("00:00:01,000 --> 00:00:03,000\nXin chào thế giới!"));
    }
}
