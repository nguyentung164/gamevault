//! Vietnamese Patch Manager, Atomic Snapshot Backup & 1-Click Rollback.
//!
//! Stores per-game patch records & original overwritten file snapshots under:
//! `%LOCALAPPDATA%\GameVault\viethoa_patches\<sanitized_game_id>\<patch_id>\`
//!
//! Unified transaction layer used by:
//! - Community Patch Installer (`.zip`, `.pak` auto-routed to Unreal `~mods`, or loose folders)
//! - 1-Click Unity Auto-Translator Installer (BepInEx + XUnity)
//! - Built-in AI/Sub File Translator & Vietnamese Font Patcher

#![allow(dead_code)]

use crate::models::{GameEntry, UpdateStatus};
use crate::viethoa_tech::GameTechProfile;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PatchKind {
    CommunityZipOrFolder,
    UnrealPakMod,
    UnityAutoTranslator,
    BuiltInTranslation,
    FontFix,
}

impl PatchKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::CommunityZipOrFolder => "Patch cộng đồng",
            Self::UnrealPakMod => "Unreal ~mods (.pak)",
            Self::UnityAutoTranslator => "Unity Auto-Translator",
            Self::BuiltInTranslation => "Tự dịch AI/Sub",
            Self::FontFix => "Vá Font Tiếng Việt",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPatchRecord {
    pub patch_id: String,
    pub game_id: String,
    pub game_name: String,
    pub game_root: PathBuf,
    pub label: String,
    pub kind: PatchKind,
    pub installed_at: DateTime<Utc>,
    #[serde(default)]
    pub game_version_at_install: Option<String>,
    /// Files newly created inside `game_root` (relative paths) — deleted on rollback.
    #[serde(default)]
    pub added_files: Vec<String>,
    /// Existing files backed up into `<patch_dir>/backup/<rel>` before overwrite — restored on rollback.
    #[serde(default)]
    pub overwritten_files: Vec<String>,
}

impl InstalledPatchRecord {
    pub fn total_touched(&self) -> usize {
        self.added_files.len() + self.overwritten_files.len()
    }
}

/// Root folder: `%LOCALAPPDATA%\GameVault\viethoa_patches`.
pub fn patches_root_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("viethoa_patches")
}

fn sanitize_id(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "game".to_string()
    } else {
        cleaned.chars().take(64).collect()
    }
}

pub fn game_patches_dir(game_id: &str) -> PathBuf {
    patches_root_dir().join(sanitize_id(game_id))
}

/// Active transaction that snapshots overwritten files before writing new content into a game folder.
pub struct PatchTransaction {
    record: InstalledPatchRecord,
    patch_dir: PathBuf,
    backup_dir: PathBuf,
    seen_rel: HashSet<String>,
}

impl PatchTransaction {
    pub fn begin(
        game_id: &str,
        game_name: &str,
        game_root: &Path,
        game_version: Option<String>,
        label: impl Into<String>,
        kind: PatchKind,
    ) -> Result<Self> {
        let patch_id = format!(
            "{}_{}",
            Utc::now().format("%Y%m%d_%H%M%S"),
            Utc::now().timestamp_subsec_millis()
        );
        let patch_dir = game_patches_dir(game_id).join(&patch_id);
        let backup_dir = patch_dir.join("backup");
        fs::create_dir_all(&backup_dir)
            .with_context(|| format!("Không thể tạo thư mục backup {}", backup_dir.display()))?;

        Ok(Self {
            record: InstalledPatchRecord {
                patch_id,
                game_id: game_id.to_string(),
                game_name: game_name.to_string(),
                game_root: game_root.to_path_buf(),
                label: label.into(),
                kind,
                installed_at: Utc::now(),
                game_version_at_install: game_version,
                added_files: Vec::new(),
                overwritten_files: Vec::new(),
            },
            patch_dir,
            backup_dir,
            seen_rel: HashSet::new(),
        })
    }

    /// Record & snapshot `target_rel` inside `game_root` right before creating/overwriting it.
    pub fn prepare_target(&mut self, target_rel: &Path) -> Result<PathBuf> {
        let clean_rel = sanitize_relative_path(target_rel)?;
        let rel_str = clean_rel.to_string_lossy().replace('/', "\\");
        let dest = self.record.game_root.join(&clean_rel);

        if self.seen_rel.insert(rel_str.to_ascii_lowercase()) {
            if dest.is_file() {
                let bk = self.backup_dir.join(&clean_rel);
                if let Some(parent) = bk.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&dest, &bk).with_context(|| {
                    format!("Không thể sao lưu file gốc {}", dest.display())
                })?;
                self.record.overwritten_files.push(rel_str);
            } else {
                self.record.added_files.push(rel_str);
            }
        }

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(dest)
    }

    /// Snapshot + write bytes to `target_rel` inside `game_root`.
    pub fn write_bytes(&mut self, target_rel: &Path, bytes: &[u8]) -> Result<PathBuf> {
        let dest = self.prepare_target(target_rel)?;
        fs::write(&dest, bytes)
            .with_context(|| format!("Không thể ghi file {}", dest.display()))?;
        Ok(dest)
    }

    /// Snapshot + copy an external source file to `target_rel` inside `game_root`.
    pub fn copy_file_into(&mut self, src: &Path, target_rel: &Path) -> Result<PathBuf> {
        let dest = self.prepare_target(target_rel)?;
        fs::copy(src, &dest).with_context(|| {
            format!("Không thể chép {} sang {}", src.display(), dest.display())
        })?;
        Ok(dest)
    }

    /// Persist manifest JSON and return the completed `InstalledPatchRecord`.
    pub fn commit(self) -> Result<InstalledPatchRecord> {
        if self.record.total_touched() == 0 {
            let _ = fs::remove_dir_all(&self.patch_dir);
            bail!("Không có file nào được cài đặt hoặc thay đổi.");
        }
        let manifest_path = self.patch_dir.join("manifest.json");
        let json = serde_json::to_string_pretty(&self.record)?;
        fs::write(&manifest_path, json)?;
        Ok(self.record)
    }
}

/// List all managed patches installed for a specific game (newest first).
pub fn list_game_patches(game_id: &str) -> Vec<InstalledPatchRecord> {
    let dir = game_patches_dir(game_id);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let manifest = entry.path().join("manifest.json");
        if let Ok(raw) = fs::read_to_string(&manifest) {
            if let Ok(rec) = serde_json::from_str::<InstalledPatchRecord>(&raw) {
                out.push(rec);
            }
        }
    }
    out.sort_by(|a, b| b.installed_at.cmp(&a.installed_at));
    out
}

/// List all managed patches across all games (keyed by game_id).
pub fn list_all_managed_patch_game_ids() -> HashSet<String> {
    let root = patches_root_dir();
    let mut out = HashSet::new();
    let Ok(rd) = fs::read_dir(&root) else {
        return out;
    };
    for game_dir in rd.flatten() {
        if let Ok(inner) = fs::read_dir(game_dir.path()) {
            for patch_dir in inner.flatten() {
                let manifest = patch_dir.path().join("manifest.json");
                if let Ok(raw) = fs::read_to_string(&manifest) {
                    if let Ok(rec) = serde_json::from_str::<InstalledPatchRecord>(&raw) {
                        out.insert(rec.game_id);
                    }
                }
            }
        }
    }
    out
}

/// Check if a game has an installed Vietnamese patch (managed by GameVault or tagged) AND an update warning.
pub fn patch_update_conflict_warning(
    game: &GameEntry,
    patches: &[InstalledPatchRecord],
) -> Option<String> {
    if patches.is_empty() {
        return None;
    }
    if matches!(game.status, UpdateStatus::UpdateAvailable) {
        return Some(format!(
            "Game đang có {} patch Việt hóa được quản lý — cập nhật lên bản mới có thể làm hỏng patch (nên gỡ/rollback patch trước hoặc sao lưu).",
            patches.len()
        ));
    }
    let current_ver = game.effective_version();
    if let (Some(cur), Some(first)) = (current_ver, patches.first()) {
        if let Some(ref installed_ver) = first.game_version_at_install {
            if !installed_ver.eq_ignore_ascii_case(cur) {
                return Some(format!(
                    "Patch '{}' được cài trên bản {installed_ver}, nhưng game hiện đang ở bản {cur} — kiểm tra xem patch còn tương thích không.",
                    first.label
                ));
            }
        }
    }
    None
}

/// Install a community patch from a `.zip`, `.pak`/`.utoc`/`.ucas`, or directory into a game folder with full rollback support.
pub fn install_patch_source(
    game: &GameEntry,
    profile: Option<&GameTechProfile>,
    source_path: &Path,
) -> Result<InstalledPatchRecord> {
    if !source_path.exists() {
        bail!("Không tìm thấy nguồn patch: {}", source_path.display());
    }
    let source_name = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("VietHoa Patch")
        .to_string();
    let ver = game.effective_version().map(|s| s.to_string());

    // Case 1: Single `.pak` / `.utoc` / `.ucas` -> auto-route into Unreal `Content/Paks/~mods`
    if source_path.is_file() {
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if matches!(ext.as_str(), "pak" | "utoc" | "ucas") {
            let mods_rel = resolve_unreal_mods_rel_dir(&game.path, profile);
            let mut tx = PatchTransaction::begin(
                &game.id,
                game.display_name(),
                &game.path,
                ver,
                format!("Patch {source_name}"),
                PatchKind::UnrealPakMod,
            )?;
            tx.copy_file_into(source_path, &mods_rel.join(&source_name))?;
            return tx.commit();
        }

        if ext == "zip" {
            return install_zip_patch(game, profile, source_path, &source_name, ver);
        }

        // Single loose file -> copy into game root
        let mut tx = PatchTransaction::begin(
            &game.id,
            game.display_name(),
            &game.path,
            ver,
            format!("File {source_name}"),
            PatchKind::CommunityZipOrFolder,
        )?;
        tx.copy_file_into(source_path, Path::new(&source_name))?;
        return tx.commit();
    }

    // Case 2: Directory -> recursively copy into game root (or Unreal `~mods` if it only contains pak/utoc/ucas)
    let all_files = collect_dir_files(source_path);
    if all_files.is_empty() {
        bail!("Thư mục patch rỗng, không có file nào.");
    }
    let only_unreal_paks = profile.map(|p| p.engine.is_unreal()).unwrap_or(false)
        && all_files.iter().all(|p| {
            matches!(
                p.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "pak" | "utoc" | "ucas" | "sig"
            )
        });

    let kind = if only_unreal_paks {
        PatchKind::UnrealPakMod
    } else {
        PatchKind::CommunityZipOrFolder
    };
    let mut tx = PatchTransaction::begin(
        &game.id,
        game.display_name(),
        &game.path,
        ver,
        format!("Thư mục {source_name}"),
        kind,
    )?;

    let mods_rel = if only_unreal_paks {
        Some(resolve_unreal_mods_rel_dir(&game.path, profile))
    } else {
        None
    };

    for file in all_files {
        let rel = file.strip_prefix(source_path).unwrap_or(&file);
        let target_rel = if let Some(ref mrel) = mods_rel {
            let fname = file
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| rel.to_path_buf());
            mrel.join(fname)
        } else {
            rel.to_path_buf()
        };
        tx.copy_file_into(&file, &target_rel)?;
    }
    tx.commit()
}

fn install_zip_patch(
    game: &GameEntry,
    profile: Option<&GameTechProfile>,
    zip_path: &Path,
    source_name: &str,
    ver: Option<String>,
) -> Result<InstalledPatchRecord> {
    let f = File::open(zip_path)
        .with_context(|| format!("Không mở được file zip {}", zip_path.display()))?;
    let mut archive = ZipArchive::new(f).context("File .zip không hợp lệ hoặc bị hỏng")?;

    // Inspect entries to strip redundant single wrapper folder and detect Unreal pak-only zips
    let mut file_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if !entry.is_dir() {
                file_names.push(entry.name().replace('\\', "/"));
            }
        }
    }
    if file_names.is_empty() {
        bail!("File .zip rỗng, không chứa dữ liệu.");
    }

    let common_prefix = detect_single_wrapper_dir(&file_names, &game.path);
    let only_unreal_paks = profile.map(|p| p.engine.is_unreal()).unwrap_or(false)
        && file_names.iter().all(|n| {
            let lc = n.to_ascii_lowercase();
            lc.ends_with(".pak")
                || lc.ends_with(".utoc")
                || lc.ends_with(".ucas")
                || lc.ends_with(".sig")
                || lc.ends_with(".txt")
                || lc.ends_with(".md")
        })
        && file_names.iter().any(|n| n.to_ascii_lowercase().ends_with(".pak"));

    let kind = if only_unreal_paks {
        PatchKind::UnrealPakMod
    } else {
        PatchKind::CommunityZipOrFolder
    };

    let mut tx = PatchTransaction::begin(
        &game.id,
        game.display_name(),
        &game.path,
        ver,
        format!("Zip {source_name}"),
        kind,
    )?;

    let mods_rel = if only_unreal_paks {
        Some(resolve_unreal_mods_rel_dir(&game.path, profile))
    } else {
        None
    };

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().replace('\\', "/");
        let stripped = if let Some(ref pref) = common_prefix {
            raw_name.strip_prefix(pref).unwrap_or(&raw_name)
        } else {
            &raw_name
        };
        if stripped.is_empty() {
            continue;
        }

        let target_rel = if let Some(ref mrel) = mods_rel {
            let lc = stripped.to_ascii_lowercase();
            if !(lc.ends_with(".pak")
                || lc.ends_with(".utoc")
                || lc.ends_with(".ucas")
                || lc.ends_with(".sig"))
            {
                continue;
            }
            let fname = Path::new(stripped)
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(stripped));
            mrel.join(fname)
        } else {
            PathBuf::from(stripped)
        };

        let dest = tx.prepare_target(&target_rel)?;
        let mut out_file = File::create(&dest)
            .with_context(|| format!("Không thể giải nén ra {}", dest.display()))?;
        io::copy(&mut entry, &mut out_file)?;
    }

    tx.commit()
}

/// 1-Click Rollback: remove every file added by this patch and restore every backed-up original file.
pub fn rollback_patch(game_id: &str, patch_id: &str) -> Result<String> {
    let patch_dir = game_patches_dir(game_id).join(patch_id);
    let manifest_path = patch_dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("Không tìm thấy manifest patch {patch_id}"))?;
    let record: InstalledPatchRecord = serde_json::from_str(&raw)?;
    let backup_dir = patch_dir.join("backup");

    let mut removed = 0usize;
    let mut restored = 0usize;

    // 1. Delete newly added files
    let mut parent_dirs: Vec<PathBuf> = Vec::new();
    for rel in &record.added_files {
        let target = record.game_root.join(rel);
        if target.is_file() {
            if fs::remove_file(&target).is_ok() {
                removed += 1;
            }
        }
        if let Some(p) = target.parent() {
            parent_dirs.push(p.to_path_buf());
        }
    }

    // 2. Restore backed-up original files
    for rel in &record.overwritten_files {
        let bk = backup_dir.join(rel);
        let target = record.game_root.join(rel);
        if bk.is_file() {
            if let Some(p) = target.parent() {
                let _ = fs::create_dir_all(p);
            }
            fs::copy(&bk, &target).with_context(|| {
                format!("Không thể khôi phục file gốc {}", target.display())
            })?;
            restored += 1;
        }
    }

    // 3. Clean up empty subdirectories created by the patch (deepest first)
    parent_dirs.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
    parent_dirs.dedup();
    for mut d in parent_dirs {
        while d.starts_with(&record.game_root) && d != record.game_root {
            if fs::remove_dir(&d).is_ok() {
                if let Some(p) = d.parent() {
                    d = p.to_path_buf();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
    }

    let _ = fs::remove_dir_all(&patch_dir);
    Ok(format!(
        "Đã gỡ '{}' — xóa {removed} file cài thêm, khôi phục {restored} file gốc.",
        record.label
    ))
}

fn resolve_unreal_mods_rel_dir(game_root: &Path, profile: Option<&GameTechProfile>) -> PathBuf {
    if let Some(paks) = profile.and_then(|p| p.mod_loaders.unreal_paks_dir.as_deref()) {
        if let Ok(rel) = paks.strip_prefix(game_root) {
            return rel.join("~mods");
        }
    }
    // Search immediate subdirs for `<Project>/Content/Paks`
    if let Ok(rd) = fs::read_dir(game_root) {
        for entry in rd.flatten() {
            let p = entry.path().join("Content").join("Paks");
            if p.is_dir() {
                if let Ok(rel) = p.strip_prefix(game_root) {
                    return rel.join("~mods");
                }
            }
        }
    }
    PathBuf::from("Content").join("Paks").join("~mods")
}

/// If every file in a zip lives under a single top-level folder that does NOT already exist in `game_root`
/// (e.g. `VietHoa_v1.2/Content/...`), strip that wrapper prefix so files land cleanly inside `game_root`.
fn detect_single_wrapper_dir(file_names: &[String], game_root: &Path) -> Option<String> {
    let first_seg = file_names.first()?.split('/').next()?;
    if first_seg.is_empty() || !file_names.first()?.contains('/') {
        return None;
    }
    let prefix = format!("{first_seg}/");
    if !file_names.iter().all(|n| n.starts_with(&prefix)) {
        return None;
    }
    // Keep the top-level directory if it matches a real folder inside the game (e.g. `BepInEx`, `Content`, `www`, `game`, `data`)
    let lc = first_seg.to_ascii_lowercase();
    if matches!(
        lc.as_str(),
        "bepinex" | "content" | "engine" | "www" | "data" | "game" | "mods" | "plugins" | "natives"
    ) || game_root.join(first_seg).is_dir()
    {
        return None;
    }
    Some(prefix)
}

fn sanitize_relative_path(rel: &Path) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Đường dẫn patch không hợp lệ: {}", rel.display());
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("Đường dẫn file đích rỗng");
    }
    Ok(clean)
}

fn collect_dir_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file() {
                    out.push(p);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_snapshots_and_rolls_back_cleanly() {
        let tmp = std::env::temp_dir().join(format!("gv_patch_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("data")).unwrap();
        let orig_file = tmp.join("data").join("System.json");
        fs::write(&orig_file, b"ORIGINAL_DATA").unwrap();

        let test_game_id = format!("unit_test_game_{}", std::process::id());
        let mut tx = PatchTransaction::begin(
            &test_game_id,
            "Unit Test Game",
            &tmp,
            Some("v1.0".into()),
            "Test Patch",
            PatchKind::BuiltInTranslation,
        )
        .unwrap();

        tx.write_bytes(Path::new("data/System.json"), b"TRANSLATED_VI")
            .unwrap();
        tx.write_bytes(Path::new("extra/new_font.ttf"), b"FONT_BYTES")
            .unwrap();
        let rec = tx.commit().unwrap();

        assert_eq!(fs::read(&orig_file).unwrap(), b"TRANSLATED_VI");
        assert!(tmp.join("extra").join("new_font.ttf").is_file());

        let msg = rollback_patch(&test_game_id, &rec.patch_id).unwrap();
        assert!(msg.contains("xóa 1 file"));
        assert!(msg.contains("khôi phục 1 file"));
        assert_eq!(fs::read(&orig_file).unwrap(), b"ORIGINAL_DATA");
        assert!(!tmp.join("extra").join("new_font.ttf").exists());
        assert!(!tmp.join("extra").exists());

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir_all(game_patches_dir(&test_game_id));
    }
}
