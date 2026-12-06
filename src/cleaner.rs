#![allow(dead_code)]

use crate::models::{GameEntry, format_bytes};
use crate::scanner;
use crate::version::clean_game_name;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

const MAX_SCAN_DEPTH: usize = 3;
const MIN_ARCHIVE_BYTES: u64 = 50 * 1024 * 1024;
const MIN_LANG_PACK_BYTES: u64 = 20 * 1024 * 1024;

const REDIST_DIR_NAMES: &[&str] = &[
    "_commonredist",
    "redist",
    "_redist",
    "directx",
    "vcredist",
    "dotnet",
    "prerequisites",
    "__installer",
];

const ORIGINAL_BACKUP_DIR_NAMES: &[&str] = &[
    "_original files",
    "_original",
    "original_files",
    "backup_crack",
];

const ARCHIVE_SUFFIXES: &[&str] = &[".part1.rar", ".rar", ".zip", ".7z", ".iso"];

const LANG_PACK_EXTENSIONS: &[&str] = &[
    "forge", "pak", "pck", "bnk", "fsb", "wem", "bik", "bk2", "usm", "dat", "bin", "vpk", "ba2",
    "bsa", "wav", "ogg",
];

/// Short 3-4 letter non-English / non-Vietnamese language codes matched as standalone tokens.
const FOREIGN_LANG_CODES: &[(&str, &str)] = &[
    ("ger", "Tiếng Đức"),
    ("deu", "Tiếng Đức"),
    ("fre", "Tiếng Pháp"),
    ("fra", "Tiếng Pháp"),
    ("ita", "Tiếng Ý"),
    ("spa", "Tiếng Tây Ban Nha"),
    ("esp", "Tiếng Tây Ban Nha"),
    ("jap", "Tiếng Nhật"),
    ("jpn", "Tiếng Nhật"),
    ("chi", "Tiếng Trung"),
    ("chs", "Tiếng Trung"),
    ("cht", "Tiếng Trung"),
    ("zho", "Tiếng Trung"),
    ("rus", "Tiếng Nga"),
    ("bra", "Tiếng Bồ Đào Nha (Brazil)"),
    ("por", "Tiếng Bồ Đào Nha"),
    ("ptb", "Tiếng Bồ Đào Nha (Brazil)"),
    ("ptbr", "Tiếng Bồ Đào Nha (Brazil)"),
    ("pol", "Tiếng Ba Lan"),
    ("kor", "Tiếng Hàn"),
];

/// Full foreign language names matched in filenames (excluding English and Vietnamese).
const FOREIGN_LANG_WORDS: &[(&str, &str)] = &[
    ("german", "Tiếng Đức"),
    ("french", "Tiếng Pháp"),
    ("italian", "Tiếng Ý"),
    ("spanish", "Tiếng Tây Ban Nha"),
    ("japanese", "Tiếng Nhật"),
    ("chinese", "Tiếng Trung"),
    ("schinese", "Tiếng Trung"),
    ("tchinese", "Tiếng Trung"),
    ("russian", "Tiếng Nga"),
    ("brazilian", "Tiếng Bồ Đào Nha (Brazil)"),
    ("portuguese", "Tiếng Bồ Đào Nha"),
    ("korean", "Tiếng Hàn"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JunkKind {
    RedistFolder,
    OriginalBackup,
    LeftoverArchive,
    ForeignLanguagePack,
}

impl JunkKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::RedistFolder => "Thư mục cài đặt thừa (Redist)",
            Self::OriginalBackup => "File gốc dự phòng (_original)",
            Self::LeftoverArchive => "File nén/ISO quên xóa",
            Self::ForeignLanguagePack => "Gói ngôn ngữ phụ",
        }
    }
}

#[derive(Debug, Clone)]
pub struct JunkItem {
    pub id: String,
    pub game_id: String,
    pub game_name: String,
    pub path: PathBuf,
    pub kind: JunkKind,
    pub size_bytes: u64,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub key: String,
    pub display_name: String,
    pub game_ids: Vec<String>,
    pub paths: Vec<(String, PathBuf, Option<u64>)>,
    /// On-disk install/modified date per duplicate copy (aligned 1-to-1 with `game_ids` / `paths`).
    pub installed_dates: Vec<Option<DateTime<Utc>>>,
    pub reclaimable_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CleanerReport {
    pub junk_items: Vec<JunkItem>,
    pub duplicates: Vec<DuplicateGroup>,
    pub total_junk_bytes: u64,
    pub total_duplicate_reclaimable_bytes: u64,
    pub scanned_ms: u64,
}

/// Scan all games in parallel for reclaimable storage junk and detect duplicate installations.
pub fn scan_storage_junk(games: &[GameEntry]) -> CleanerReport {
    let started = Instant::now();

    let mut junk_items: Vec<JunkItem> = games
        .par_iter()
        .flat_map_iter(scan_game_for_junk)
        .collect();

    // Guard against duplicate paths if overlapping game entries exist.
    let mut seen_paths: HashSet<String> = HashSet::with_capacity(junk_items.len());
    junk_items.retain(|item| seen_paths.insert(normalize_path_key(&item.path)));

    // Sort descending by size_bytes with deterministic tie-break on path.
    junk_items.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });

    let total_junk_bytes = junk_items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.size_bytes));

    let duplicates = detect_duplicate_games(games);
    let total_duplicate_reclaimable_bytes = duplicates
        .iter()
        .fold(0u64, |acc, dup| acc.saturating_add(dup.reclaimable_bytes));

    CleanerReport {
        junk_items,
        duplicates,
        total_junk_bytes,
        total_duplicate_reclaimable_bytes,
        scanned_ms: started.elapsed().as_millis() as u64,
    }
}

fn scan_game_for_junk(game: &GameEntry) -> Vec<JunkItem> {
    if !game.path.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    scan_dir_recursive(game, &game.path, 0, &mut found);
    found
}

fn scan_dir_recursive(
    game: &GameEntry,
    dir: &Path,
    depth: usize,
    out: &mut Vec<JunkItem>,
) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };

    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }

        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let lower_name = file_name.to_ascii_lowercase();

        if ft.is_dir() {
            if REDIST_DIR_NAMES.contains(&lower_name.as_str()) {
                let size_bytes = scanner::compute_dir_size(&path);
                if size_bytes > 0 {
                    out.push(make_junk_item(
                        game,
                        path,
                        JunkKind::RedistFolder,
                        size_bytes,
                        format!(
                            "Thư mục cài đặt phụ trợ '{}' ({}) thường không còn cần sau khi đã cài game",
                            file_name,
                            format_bytes(size_bytes)
                        ),
                    ));
                }
                // Never recurse into a matched redist folder (avoid double-counting).
                continue;
            }

            if ORIGINAL_BACKUP_DIR_NAMES.contains(&lower_name.as_str()) {
                let size_bytes = scanner::compute_dir_size(&path);
                if size_bytes > 0 {
                    out.push(make_junk_item(
                        game,
                        path,
                        JunkKind::OriginalBackup,
                        size_bytes,
                        format!(
                            "Thư mục dự phòng file gốc '{}' ({}) có thể xóa nếu game đang chạy ổn định",
                            file_name,
                            format_bytes(size_bytes)
                        ),
                    ));
                }
                // Never recurse into a matched backup folder.
                continue;
            }

            if depth < MAX_SCAN_DEPTH {
                scan_dir_recursive(game, &path, depth + 1, out);
            }
        } else if ft.is_file() {
            if is_leftover_archive_name(&lower_name) {
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if size_bytes >= MIN_ARCHIVE_BYTES {
                    out.push(make_junk_item(
                        game,
                        path,
                        JunkKind::LeftoverArchive,
                        size_bytes,
                        format!(
                            "File nén/ISO '{}' ({}) có thể bị quên xóa sau khi giải nén",
                            file_name,
                            format_bytes(size_bytes)
                        ),
                    ));
                }
            } else if let Some(lang_label) = detect_foreign_language_pack_name(&path) {
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if size_bytes >= MIN_LANG_PACK_BYTES {
                    out.push(make_junk_item(
                        game,
                        path,
                        JunkKind::ForeignLanguagePack,
                        size_bytes,
                        format!(
                            "Gói ngôn ngữ/lồng tiếng {} '{}' ({})",
                            lang_label,
                            file_name,
                            format_bytes(size_bytes)
                        ),
                    ));
                }
            }
        }
    }
}

fn make_junk_item(
    game: &GameEntry,
    path: PathBuf,
    kind: JunkKind,
    size_bytes: u64,
    reason: String,
) -> JunkItem {
    let id = format!("junk_{:016x}", fnv1a_hash(&normalize_path_key(&path)));
    JunkItem {
        id,
        game_id: game.id.clone(),
        game_name: game.display_name().to_string(),
        path,
        kind,
        size_bytes,
        reason,
    }
}

fn is_leftover_archive_name(lower_name: &str) -> bool {
    ARCHIVE_SUFFIXES
        .iter()
        .any(|suffix| lower_name.ends_with(suffix))
}

fn detect_foreign_language_pack_name(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    if !LANG_PACK_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }

    let stem_lower = path
        .file_stem()
        .and_then(|s| s.to_str())?
        .to_ascii_lowercase();
    let tokens: Vec<&str> = stem_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();

    // Never flag English or Vietnamese files (even in multi-language bundles).
    if is_protected_language(&stem_lower, &tokens) {
        return None;
    }

    // 1. Check unambiguous full language words.
    for &(word, label) in FOREIGN_LANG_WORDS {
        if stem_lower.contains(word) {
            return Some(label);
        }
    }

    // Special handling for "polish" to avoid matching "polished" / "polishing".
    if stem_lower.contains("polish")
        && !stem_lower.contains("polished")
        && !stem_lower.contains("polishing")
    {
        return Some("Tiếng Ba Lan");
    }

    // 2. Check short 3-4 letter language codes as delimited tokens (e.g. `_ger`, `-fre`, `.rus`, `ger0`).
    for &tok in &tokens {
        for &(code, label) in FOREIGN_LANG_CODES {
            if matches_code_token(tok, code) {
                return Some(label);
            }
        }
    }

    None
}

fn is_protected_language(stem_lower: &str, tokens: &[&str]) -> bool {
    if stem_lower.contains("english")
        || stem_lower.contains("vietnamese")
        || stem_lower.contains("viethoa")
        || stem_lower.contains("en_us")
        || stem_lower.contains("en-us")
        || stem_lower.contains("en_gb")
        || stem_lower.contains("en-gb")
        || stem_lower.contains("vi_vn")
        || stem_lower.contains("vi-vn")
    {
        return true;
    }

    tokens.iter().any(|&tok| {
        matches_code_token(tok, "eng")
            || matches_code_token(tok, "vie")
            || matches_code_token(tok, "viet")
            || tok == "enus"
            || tok == "engb"
            || tok == "vivn"
    })
}

fn matches_code_token(tok: &str, code: &str) -> bool {
    tok == code
        || (tok.starts_with(code)
            && tok.len() > code.len()
            && tok[code.len()..].chars().all(|c| c.is_ascii_digit()))
}

/// Union-Find duplicate detector grouping games sharing identical `steam_appid` OR
/// identical normalized lowercase `clean_game_name(g.display_name())`.
fn detect_duplicate_games(games: &[GameEntry]) -> Vec<DuplicateGroup> {
    let n = games.len();
    if n < 2 {
        return Vec::new();
    }

    let mut dsu = DisjointSet::new(n);
    let mut by_appid: HashMap<u32, usize> = HashMap::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut cleaned_names: Vec<String> = Vec::with_capacity(n);

    for (idx, game) in games.iter().enumerate() {
        if let Some(appid) = game.steam_appid {
            if appid > 0 {
                if let Some(&first) = by_appid.get(&appid) {
                    dsu.union(first, idx);
                } else {
                    by_appid.insert(appid, idx);
                }
            }
        }

        let cleaned = clean_game_name(game.display_name());
        let norm_name = cleaned.trim().to_lowercase();
        if !norm_name.is_empty() {
            if let Some(&first) = by_name.get(&norm_name) {
                dsu.union(first, idx);
            } else {
                by_name.insert(norm_name.clone(), idx);
            }
        }
        cleaned_names.push(cleaned);
    }

    let mut buckets: HashMap<usize, Vec<usize>> = HashMap::new();
    for idx in 0..n {
        let root = dsu.find(idx);
        buckets.entry(root).or_default().push(idx);
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for mut members in buckets.into_values() {
        if members.len() < 2 {
            continue;
        }

        // Order copies largest-first (deterministic tie-break on path) so the primary copy is first.
        members.sort_by(|&a, &b| {
            games[b]
                .size_bytes
                .unwrap_or(0)
                .cmp(&games[a].size_bytes.unwrap_or(0))
                .then_with(|| games[a].path.cmp(&games[b].path))
        });

        let common_appid = members
            .iter()
            .filter_map(|&i| games[i].steam_appid.filter(|&id| id > 0))
            .next();
        let rep_idx = members[0];
        let rep_clean = cleaned_names[rep_idx].trim();
        let display_name = if rep_clean.is_empty() {
            games[rep_idx].display_name().to_string()
        } else {
            rep_clean.to_string()
        };

        let key = if let Some(appid) = common_appid {
            format!("appid:{appid}")
        } else {
            format!("name:{}", display_name.to_lowercase())
        };

        let mut total_bytes: u64 = 0;
        let mut max_bytes: u64 = 0;
        let mut game_ids = Vec::with_capacity(members.len());
        let mut paths = Vec::with_capacity(members.len());
        let mut installed_dates = Vec::with_capacity(members.len());

        for &i in &members {
            let g = &games[i];
            let sz = g.size_bytes.unwrap_or(0);
            total_bytes = total_bytes.saturating_add(sz);
            if sz > max_bytes {
                max_bytes = sz;
            }
            let disk_date = g.installed_at.or_else(|| {
                fs::metadata(&g.path)
                    .ok()
                    .and_then(|m| m.modified().or_else(|_| m.created()).ok())
                    .map(DateTime::<Utc>::from)
            });
            game_ids.push(g.id.clone());
            paths.push((g.drive.clone(), g.path.clone(), g.size_bytes));
            installed_dates.push(disk_date);
        }

        let reclaimable_bytes = total_bytes.saturating_sub(max_bytes);
        groups.push(DuplicateGroup {
            key,
            display_name,
            game_ids,
            paths,
            installed_dates,
            reclaimable_bytes,
        });
    }

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
            .then_with(|| a.key.cmp(&b.key))
    });

    groups
}

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
        }
    }

    fn find(&mut self, x: usize) -> usize {
        if self.parent[x] != x {
            let root = self.find(self.parent[x]);
            self.parent[x] = root;
        }
        self.parent[x]
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Safely move a file or folder to the Windows Recycle Bin (`SHFileOperationW` with `FOF_ALLOWUNDO`).
/// Refuses root / OS system paths as a safety guard.
/// On non-Windows platforms, falls back to direct file/directory removal.
pub fn move_to_recycle_bin(path: &Path) -> Result<()> {
    if is_unsafe_delete_path(path) {
        bail!(
            "Từ chối xóa đường dẫn gốc hoặc thư mục hệ thống: {}",
            path.display()
        );
    }

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("Không thể xác định thư mục làm việc hiện tại")?
            .join(path)
    };
    let normalized = normalize_lexical(&abs);

    if is_unsafe_delete_path(&normalized) {
        bail!(
            "Từ chối xóa đường dẫn gốc hoặc thư mục hệ thống: {}",
            normalized.display()
        );
    }

    let meta = fs::symlink_metadata(&normalized)
        .with_context(|| format!("Đường dẫn không tồn tại: {}", normalized.display()))?;

    #[cfg(windows)]
    {
        let _ = meta;
        win_recycle::send_to_recycle_bin(&normalized)
    }

    #[cfg(not(windows))]
    {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            fs::remove_dir_all(&normalized)
                .with_context(|| format!("Không thể xóa thư mục: {}", normalized.display()))?;
        } else {
            fs::remove_file(&normalized)
                .with_context(|| format!("Không thể xóa file: {}", normalized.display()))?;
        }
        Ok(())
    }
}

/// Move each selected `JunkItem` to the Recycle Bin sequentially, returning
/// `(deleted_count, freed_bytes, errors)`.
pub fn clean_junk_items(items: &[JunkItem]) -> (usize, u64, Vec<String>) {
    let mut deleted_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut errors = Vec::new();

    for item in items {
        match move_to_recycle_bin(&item.path) {
            Ok(()) => {
                deleted_count += 1;
                freed_bytes = freed_bytes.saturating_add(item.size_bytes);
            }
            Err(err) => {
                errors.push(format!("{}: {err}", item.path.display()));
            }
        }
    }

    (deleted_count, freed_bytes, errors)
}

fn is_unsafe_delete_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }

    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"\\.\"))
        .unwrap_or(trimmed);
    let stripped_no_slashes = stripped.trim_end_matches(['\\', '/']);
    if stripped_no_slashes.is_empty() {
        return true;
    }
    if stripped_no_slashes.len() == 2 {
        let bytes = stripped_no_slashes.as_bytes();
        if bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return true;
        }
    }

    let mut normal_segments: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                if normal_segments.pop().is_none() {
                    return true;
                }
            }
            Component::Normal(seg) => {
                normal_segments.push(seg.to_string_lossy().to_ascii_lowercase());
            }
        }
    }

    if normal_segments.is_empty() {
        return true;
    }

    if normal_segments.len() == 1 {
        if matches!(
            normal_segments[0].as_str(),
            "windows"
                | "users"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "$recycle.bin"
                | "system volume information"
        ) {
            return true;
        }
    }

    false
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(windows)]
mod win_recycle {
    use anyhow::{Result, bail};
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    #[cfg_attr(target_pointer_width = "32", repr(C, packed(1)))]
    #[cfg_attr(target_pointer_width = "64", repr(C))]
    pub(super) struct ShFileOpStructW {
        hwnd: *mut c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    pub(super) fn build_double_null_wide_path(path: &Path) -> Result<Vec<u16>> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            bail!("Đường dẫn chứa ký tự NUL không hợp lệ: {}", path.display());
        }

        // SHFileOperationW rejects the `\\?\` extended-length prefix.
        const VERBATIM_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
        if wide.starts_with(&VERBATIM_PREFIX) {
            let rest = &wide[4..];
            if rest.len() >= 4
                && (rest[0] == b'U' as u16 || rest[0] == b'u' as u16)
                && (rest[1] == b'N' as u16 || rest[1] == b'n' as u16)
                && (rest[2] == b'C' as u16 || rest[2] == b'c' as u16)
                && rest[3] == b'\\' as u16
            {
                let mut unc = Vec::with_capacity(rest.len() - 2);
                unc.push(b'\\' as u16);
                unc.push(b'\\' as u16);
                unc.extend_from_slice(&rest[4..]);
                wide = unc;
            } else {
                wide = rest.to_vec();
            }
        }

        // Normalize forward slashes to backslashes and drop trailing separators.
        for unit in &mut wide {
            if *unit == b'/' as u16 {
                *unit = b'\\' as u16;
            }
        }
        while wide.last() == Some(&(b'\\' as u16)) {
            wide.pop();
        }

        if wide.is_empty() || wide.last() == Some(&(b':' as u16)) {
            bail!("Đường dẫn không hợp lệ hoặc là ổ đĩa gốc: {}", path.display());
        }

        // Double-null terminator required by PCZZWSTR (`pFrom`).
        wide.push(0);
        wide.push(0);
        Ok(wide)
    }

    pub(super) fn send_to_recycle_bin(path: &Path) -> Result<()> {
        let wide_from = build_double_null_wide_path(path)?;

        let mut op = ShFileOpStructW {
            hwnd: std::ptr::null_mut(),
            w_func: FO_DELETE,
            p_from: wide_from.as_ptr(),
            p_to: std::ptr::null(),
            f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
            f_any_operations_aborted: 0,
            h_name_mappings: std::ptr::null_mut(),
            lpsz_progress_title: std::ptr::null(),
        };

        // SAFETY: `op` is properly laid out for Windows ABI (`SHFILEOPSTRUCTW`),
        // `wide_from` is double-null-terminated UTF-16 and outlives the FFI call.
        let status = unsafe { SHFileOperationW(&mut op) };
        if status != 0 {
            bail!(
                "SHFileOperationW thất bại (mã lỗi 0x{status:X} / {status}) khi xóa '{}'",
                path.display()
            );
        }
        if op.f_any_operations_aborted != 0 {
            bail!(
                "Thao tác chuyển vào Recycle Bin bị hủy cho '{}'",
                path.display()
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, UpdateStatus, VersionSource};
    use chrono::Utc;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let path = std::env::temp_dir().join(format!("gamevault_cleaner_{prefix}_{pid}_{seq}"));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_sized_file(path: &Path, size: u64) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        let f = fs::File::create(path).expect("create test file");
        f.set_len(size).expect("set test file size");
    }

    fn make_game(
        id: &str,
        name: &str,
        drive: &str,
        path: PathBuf,
        size_bytes: Option<u64>,
        steam_appid: Option<u32>,
    ) -> GameEntry {
        GameEntry {
            id: id.to_string(),
            name: name.to_string(),
            folder_name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| name.to_string()),
            scan_root: path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(drive)),
            path,
            drive: drive.to_string(),
            executable: None,
            detected_version: Some("v1.0".to_string()),
            version_source: VersionSource::FolderName,
            manual_version: None,
            manual_name: None,
            pinned_url: None,
            pinned_site_id: None,
            remote: None,
            status: UpdateStatus::Unchecked,
            scanned_at: Utc::now(),
            size_bytes,
            installed_at: None,
            icon_path: None,
            steam_appid,
            cover_path: None,
            banner_path: None,
            favorite: false,
            play_status: PlayStatus::None,
            notes: String::new(),
            playtime_seconds: 0,
            last_played_at: None,
            ignored_version: None,
            track_updates: true,
            watched_sources: Vec::new(),
            update_history: Vec::new(),
            save_path: None,
            tags: Vec::new(),
            platform: crate::models::GamePlatform::Unknown,
            gog_product_id: None,
            official_update: None,
        }
    }

    #[test]
    fn junk_kind_labels_match_vietnamese_spec() {
        assert_eq!(
            JunkKind::RedistFolder.label(),
            "Thư mục cài đặt thừa (Redist)"
        );
        assert_eq!(
            JunkKind::OriginalBackup.label(),
            "File gốc dự phòng (_original)"
        );
        assert_eq!(JunkKind::LeftoverArchive.label(), "File nén/ISO quên xóa");
        assert_eq!(JunkKind::ForeignLanguagePack.label(), "Gói ngôn ngữ phụ");
    }

    #[test]
    fn detects_redist_original_archive_and_foreign_lang_packs() {
        let tmp = TempDirGuard::new("scan_all");
        let game_dir = tmp.path.join("Cyberpunk 2077");
        fs::create_dir_all(&game_dir).unwrap();

        // 1. RedistFolder (non-empty -> flagged; nested redist inside it should NOT double-count)
        write_sized_file(&game_dir.join("_CommonRedist").join("vcredist.exe"), 4_000_000);
        write_sized_file(
            &game_dir
                .join("_CommonRedist")
                .join("DirectX")
                .join("dxsetup.cab"),
            2_000_000,
        );
        // Empty RedistFolder should NOT be flagged
        fs::create_dir_all(game_dir.join("Prerequisites")).unwrap();

        // 2. OriginalBackup
        write_sized_file(
            &game_dir.join("_Original Files").join("game_orig.exe"),
            12_000_000,
        );

        // 3. LeftoverArchive (>= 50 MB flagged; < 50 MB ignored)
        let big_rar = game_dir.join("game_setup.part1.rar");
        write_sized_file(&big_rar, 60 * 1024 * 1024);
        let big_iso = game_dir.join("Sub").join("installer.iso");
        write_sized_file(&big_iso, 50 * 1024 * 1024);
        let small_zip = game_dir.join("small_patch.zip");
        write_sized_file(&small_zip, 10 * 1024 * 1024);

        // 4. ForeignLanguagePack (>= 20 MB flagged at depth <= 3; < 20 MB ignored)
        let ger_pak = game_dir
            .join("Content")
            .join("Paks")
            .join("vo_ger.pak");
        write_sized_file(&ger_pak, 25 * 1024 * 1024);

        let fre_bnk = game_dir.join("audio").join("voice_french.bnk");
        write_sized_file(&fre_bnk, 30 * 1024 * 1024);

        let small_rus = game_dir.join("audio").join("voice_rus.pck");
        write_sized_file(&small_rus, 5 * 1024 * 1024);

        let txt_german = game_dir.join("readme_german.txt");
        write_sized_file(&txt_german, 25 * 1024 * 1024);

        // Beyond depth 3 should be skipped
        let too_deep = game_dir
            .join("a")
            .join("b")
            .join("c")
            .join("d")
            .join("voice_jap.pck");
        write_sized_file(&too_deep, 30 * 1024 * 1024);

        let game = make_game(
            "g1",
            "Cyberpunk 2077",
            "D:",
            game_dir.clone(),
            Some(80_000_000_000),
            Some(1091500),
        );

        let report = scan_storage_junk(&[game]);

        // Expected 5 items: part1.rar (60MB), installer.iso (50MB), voice_french.bnk (30MB),
        // vo_ger.pak (25MB), _Original Files (12MB), _CommonRedist (6MB) -> 6 items total!
        assert_eq!(report.junk_items.len(), 6);

        // Verify descending sort order by size_bytes
        for pair in report.junk_items.windows(2) {
            assert!(pair[0].size_bytes >= pair[1].size_bytes);
        }

        assert_eq!(report.junk_items[0].kind, JunkKind::LeftoverArchive);
        assert_eq!(report.junk_items[0].size_bytes, 60 * 1024 * 1024);

        assert_eq!(report.junk_items[1].kind, JunkKind::LeftoverArchive);
        assert_eq!(report.junk_items[1].size_bytes, 50 * 1024 * 1024);

        assert_eq!(report.junk_items[2].kind, JunkKind::ForeignLanguagePack);
        assert_eq!(report.junk_items[2].size_bytes, 30 * 1024 * 1024);

        assert_eq!(report.junk_items[3].kind, JunkKind::ForeignLanguagePack);
        assert_eq!(report.junk_items[3].size_bytes, 25 * 1024 * 1024);

        assert_eq!(report.junk_items[4].kind, JunkKind::OriginalBackup);
        assert_eq!(report.junk_items[4].size_bytes, 12_000_000);

        assert_eq!(report.junk_items[5].kind, JunkKind::RedistFolder);
        assert_eq!(report.junk_items[5].size_bytes, 6_000_000);

        let expected_total =
            60 * 1024 * 1024 + 50 * 1024 * 1024 + 30 * 1024 * 1024 + 25 * 1024 * 1024 + 18_000_000;
        assert_eq!(report.total_junk_bytes, expected_total);
        assert!(report.duplicates.is_empty());
    }

    #[test]
    fn never_flags_english_vietnamese_or_false_positive_words() {
        let tmp = TempDirGuard::new("lang_safety");
        let game_dir = tmp.path.join("Witcher 3");
        fs::create_dir_all(&game_dir).unwrap();

        let safe_files = [
            "vo_eng.pak",
            "voice_english.bnk",
            "fg-selective-english.bin",
            "DataPC_eng.forge",
            "audio_vie.pck",
            "voice_viet.pak",
            "viethoa_audio.pak",
            "multi_eng_ger_fre.pak",
            // Innocent words containing 3-letter language code substrings
            "model_geralt.pak",
            "audio_free.bnk",
            "map_space.pak",
            "level_portal.vpk",
            "sfx_frame.pck",
            "sfx_police.bnk",
            "sfx_rush.wem",
            "env_branch.pak",
            "npc_child.pak",
            "polished_assets.pak",
        ];
        for name in safe_files {
            write_sized_file(&game_dir.join(name), 25 * 1024 * 1024);
        }

        // Files containing "movie"/"engine" alongside an actual foreign language SHOULD still be flagged
        write_sized_file(&game_dir.join("movies_german.bik"), 25 * 1024 * 1024);
        write_sized_file(&game_dir.join("engine_spa.pak"), 25 * 1024 * 1024);

        let game = make_game("g_lang", "Witcher 3", "D:", game_dir, None, None);
        let report = scan_storage_junk(&[game]);

        assert_eq!(report.junk_items.len(), 2);
        let flagged_names: HashSet<String> = report
            .junk_items
            .iter()
            .map(|i| i.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert!(flagged_names.contains("movies_german.bik"));
        assert!(flagged_names.contains("engine_spa.pak"));
    }

    #[test]
    fn detects_duplicates_by_name_and_steam_appid() {
        let games = vec![
            // Duplicate pair by cleaned name (no appid)
            make_game(
                "g1",
                "Elden Ring [FitGirl Repack] (v1.16)",
                "D:",
                PathBuf::from(r"D:\Games\Elden Ring [FitGirl Repack]"),
                Some(65_000_000_000),
                None,
            ),
            make_game(
                "g2",
                "Elden Ring",
                "E:",
                PathBuf::from(r"E:\Games\Elden Ring"),
                Some(60_000_000_000),
                None,
            ),
            // Duplicate trio linked transitively by Steam AppID + cleaned name
            make_game(
                "g3",
                "Cyberpunk 2077",
                "D:",
                PathBuf::from(r"D:\Games\Cyberpunk 2077"),
                Some(75_000_000_000),
                Some(1091500),
            ),
            make_game(
                "g4",
                "CP2077 Old Backup",
                "F:",
                PathBuf::from(r"F:\Backup\CP2077 Old Backup"),
                Some(70_000_000_000),
                Some(1091500),
            ),
            make_game(
                "g5",
                "Cyberpunk.2077.v2.1-GOG",
                "E:",
                PathBuf::from(r"E:\GOG\Cyberpunk.2077.v2.1-GOG"),
                Some(68_000_000_000),
                None,
            ),
            // Unique game (not duplicated)
            make_game(
                "g6",
                "Balatro",
                "C:",
                PathBuf::from(r"C:\Games\Balatro"),
                Some(200_000_000),
                Some(2379780),
            ),
        ];

        let report = scan_storage_junk(&games);
        assert_eq!(report.duplicates.len(), 2);

        // Sorted descending by reclaimable_bytes: Cyberpunk trio (70GB + 68GB = 138GB) first, Elden Ring (60GB) second
        let cp = &report.duplicates[0];
        assert_eq!(cp.key, "appid:1091500");
        assert_eq!(cp.game_ids.len(), 3);
        assert_eq!(cp.game_ids[0], "g3"); // largest first
        assert_eq!(cp.reclaimable_bytes, 70_000_000_000 + 68_000_000_000);

        let er = &report.duplicates[1];
        assert_eq!(er.key, "name:elden ring");
        assert_eq!(er.display_name, "Elden Ring");
        assert_eq!(er.game_ids, vec!["g1", "g2"]);
        assert_eq!(er.paths.len(), 2);
        assert_eq!(er.paths[0].0, "D:");
        assert_eq!(er.paths[1].0, "E:");
        assert_eq!(er.reclaimable_bytes, 60_000_000_000);

        assert_eq!(
            report.total_duplicate_reclaimable_bytes,
            138_000_000_000 + 60_000_000_000
        );
    }

    #[test]
    fn refuses_root_and_system_paths_in_move_to_recycle_bin() {
        let dangerous = [
            "",
            "C:",
            r"C:\",
            r"B:\",
            "D:/",
            "/",
            r"\",
            r"\\?\C:\",
            r"\\?\C:",
            r"\\server\share\",
            ".",
            "..",
            r"C:\Games\..",
            r"C:\Windows",
            r"C:\Users",
        ];

        for p in dangerous {
            let res = move_to_recycle_bin(Path::new(p));
            assert!(res.is_err(), "path '{p}' must be refused by safety guard");
        }
    }

    #[test]
    fn clean_junk_items_collects_errors_for_invalid_or_missing_paths() {
        let items = vec![
            JunkItem {
                id: "junk_root".into(),
                game_id: "g1".into(),
                game_name: "Test".into(),
                path: PathBuf::from(r"B:\"),
                kind: JunkKind::RedistFolder,
                size_bytes: 1024,
                reason: "test".into(),
            },
            JunkItem {
                id: "junk_missing".into(),
                game_id: "g1".into(),
                game_name: "Test".into(),
                path: std::env::temp_dir().join("gamevault_nonexistent_cleaner_target_99999.bin"),
                kind: JunkKind::LeftoverArchive,
                size_bytes: 2048,
                reason: "test".into(),
            },
        ];

        let (deleted, freed, errors) = clean_junk_items(&items);
        assert_eq!(deleted, 0);
        assert_eq!(freed, 0);
        assert_eq!(errors.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn windows_shfileop_struct_layout_and_double_null_encoding() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<win_recycle::ShFileOpStructW>(), 56);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<win_recycle::ShFileOpStructW>(), 30);

        let wide = win_recycle::build_double_null_wide_path(Path::new(
            r"\\?\D:\Games\MyGame\_CommonRedist\",
        ))
        .expect("verbatim path should normalize");
        assert!(wide.len() >= 2);
        assert_eq!(wide[wide.len() - 1], 0);
        assert_eq!(wide[wide.len() - 2], 0);
        let decoded = String::from_utf16(&wide[..wide.len() - 2]).unwrap();
        assert_eq!(decoded, r"D:\Games\MyGame\_CommonRedist");

        let unc = win_recycle::build_double_null_wide_path(Path::new(
            r"\\?\UNC\nas\games\test.iso",
        ))
        .expect("verbatim UNC path should normalize");
        let decoded_unc = String::from_utf16(&unc[..unc.len() - 2]).unwrap();
        assert_eq!(decoded_unc, r"\\nas\games\test.iso");
    }

    #[test]
    fn recognizes_all_specified_language_codes_words_and_extensions() {
        let codes = [
            "_ger", "_fre", "_ita", "_spa", "_jap", "_chi", "_rus", "_bra", "_pol", "_kor",
            "_deu", "_fra", "_por",
        ];
        for code in codes {
            let p = PathBuf::from(format!("voice{code}.pak"));
            assert!(
                detect_foreign_language_pack_name(&p).is_some(),
                "expected code {code} to be detected"
            );
        }

        let words = [
            "german",
            "french",
            "italian",
            "spanish",
            "japanese",
            "russian",
            "polish",
            "korean",
            "portuguese",
        ];
        for word in words {
            let p = PathBuf::from(format!("audio_{word}.bnk"));
            assert!(
                detect_foreign_language_pack_name(&p).is_some(),
                "expected word {word} to be detected"
            );
        }

        let exts = [
            "forge", "pak", "pck", "bnk", "fsb", "wem", "bik", "bk2", "usm", "dat", "bin", "vpk",
            "ba2", "bsa", "wav", "ogg",
        ];
        for ext in exts {
            let p = PathBuf::from(format!("vo_ger.{ext}"));
            assert!(
                detect_foreign_language_pack_name(&p).is_some(),
                "expected extension .{ext} to be detected"
            );
        }
    }

    #[test]
    fn moves_temp_file_and_dir_via_clean_junk_items() {
        let tmp = TempDirGuard::new("recycle_live");
        let file_path = tmp.path.join("leftover_test.zip");
        fs::write(&file_path, b"cleaner test payload").unwrap();

        let dir_path = tmp.path.join("_CommonRedist");
        fs::create_dir_all(&dir_path).unwrap();
        fs::write(dir_path.join("dummy.cab"), b"redist bytes").unwrap();

        let items = vec![
            JunkItem {
                id: "j1".into(),
                game_id: "g1".into(),
                game_name: "Test".into(),
                path: file_path.clone(),
                kind: JunkKind::LeftoverArchive,
                size_bytes: 20,
                reason: "test file".into(),
            },
            JunkItem {
                id: "j2".into(),
                game_id: "g1".into(),
                game_name: "Test".into(),
                path: dir_path.clone(),
                kind: JunkKind::RedistFolder,
                size_bytes: 12,
                reason: "test dir".into(),
            },
        ];

        let (deleted, freed, errors) = clean_junk_items(&items);
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
        assert_eq!(deleted, 2);
        assert_eq!(freed, 32);
        assert!(!file_path.exists());
        assert!(!dir_path.exists());
    }
}
