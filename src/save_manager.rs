#![allow(dead_code)]

use crate::models::GameEntry;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Returns the root directory for GameVault save backups:
/// `%LOCALAPPDATA%\GameVault\save_backups`.
pub fn backups_root_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("save_backups")
}

#[derive(Debug, Clone)]
pub struct SaveBackupInfo {
    pub filename: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub created_at: DateTime<Utc>,
    pub version_tag: String,
}

#[derive(Debug, Clone)]
struct SaveSearchRoots {
    public_documents: Vec<PathBuf>,
    roaming_appdata: Option<PathBuf>,
    local_appdata: Option<PathBuf>,
    user_profile: Option<PathBuf>,
    documents_dirs: Vec<PathBuf>,
}

impl SaveSearchRoots {
    fn from_system() -> Self {
        let mut public_documents = vec![PathBuf::from(r"C:\Users\Public\Documents")];
        if let Some(pub_dir) = std::env::var_os("PUBLIC") {
            let p = PathBuf::from(pub_dir).join("Documents");
            if !public_documents
                .iter()
                .any(|existing| normalize_path_key(existing) == normalize_path_key(&p))
            {
                public_documents.push(p);
            }
        }

        let roaming_appdata = dirs::config_dir()
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from));
        let local_appdata = dirs::data_local_dir()
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from));
        let user_profile = dirs::home_dir()
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));

        let mut documents_dirs = Vec::new();
        if let Some(ref home) = user_profile {
            documents_dirs.push(home.join("Documents"));
        }
        if let Some(doc_dir) = dirs::document_dir() {
            if !documents_dirs
                .iter()
                .any(|existing| normalize_path_key(existing) == normalize_path_key(&doc_dir))
            {
                documents_dirs.push(doc_dir);
            }
        }

        Self {
            public_documents,
            roaming_appdata,
            local_appdata,
            user_profile,
            documents_dirs,
        }
    }
}

/// Inspects real existing Windows save directories for a given game.
/// Returns deduplicated `(label, existing_path)` pairs (case-insensitive deduplication)
/// for every candidate directory that actually exists on disk.
pub fn suggest_save_paths(game: &GameEntry) -> Vec<(String, PathBuf)> {
    let roots = SaveSearchRoots::from_system();
    suggest_save_paths_in(game, &roots)
}

fn suggest_save_paths_in(game: &GameEntry, roots: &SaveSearchRoots) -> Vec<(String, PathBuf)> {
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();

    // 1. Steam AppID-based emulator save directories
    if let Some(appid) = game.steam_appid {
        let id = appid.to_string();

        for pub_docs in &roots.public_documents {
            let steam = pub_docs.join("Steam");
            candidates.push(("Steam RUNE (Public)".to_string(), steam.join("RUNE").join(&id)));
            candidates.push(("Steam CODEX (Public)".to_string(), steam.join("CODEX").join(&id)));
            candidates.push((
                "Steam EMPRESS (Public)".to_string(),
                steam.join("EMPRESS").join(&id),
            ));
        }

        if let Some(ref appdata) = roots.roaming_appdata {
            candidates.push((
                "Goldberg SteamEmu".to_string(),
                appdata.join("Goldberg SteamEmu Saves").join(&id),
            ));
            candidates.push(("GSE Saves".to_string(), appdata.join("GSE Saves").join(&id)));
            candidates.push((
                "Steam CODEX (AppData)".to_string(),
                appdata.join("Steam").join("CODEX").join(&id),
            ));
        }

        for docs in &roots.documents_dirs {
            candidates.push((
                "Steam RUNE (Documents)".to_string(),
                docs.join("Steam").join("RUNE").join(&id),
            ));
        }
    }

    // 2. Game-name-based save directories (cleaned display name + compact no-space variant)
    let name_variants = build_game_name_variants(game.display_name());
    for name in &name_variants {
        for docs in &roots.documents_dirs {
            candidates.push((
                format!("Documents\\My Games\\{name}"),
                docs.join("My Games").join(name),
            ));
            candidates.push((format!("Documents\\{name}"), docs.join(name)));
        }
        if let Some(ref local) = roots.local_appdata {
            candidates.push((format!("AppData\\Local\\{name}"), local.join(name)));
        }
        if let Some(ref roaming) = roots.roaming_appdata {
            candidates.push((format!("AppData\\Roaming\\{name}"), roaming.join(name)));
        }
        if let Some(ref home) = roots.user_profile {
            candidates.push((
                format!("Saved Games\\{name}"),
                home.join("Saved Games").join(name),
            ));
        }
    }

    // Filter to existing directories and deduplicate case-insensitively
    let mut seen: HashSet<String> = HashSet::new();
    let mut results: Vec<(String, PathBuf)> = Vec::new();

    for (label, path) in candidates {
        if !path.is_dir() {
            continue;
        }
        let key = normalize_path_key(&path);
        if seen.insert(key) {
            results.push((label, path));
        }
    }

    results
}

fn build_game_name_variants(display_name: &str) -> Vec<String> {
    let cleaned: String = display_name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let mut variants = Vec::new();
    let mut seen_lc = HashSet::new();

    let push_if_valid = |s: String, out: &mut Vec<String>, seen: &mut HashSet<String>| {
        let trimmed = s.trim().trim_matches('.').to_string();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            return;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            out.push(trimmed);
        }
    };

    push_if_valid(cleaned.clone(), &mut variants, &mut seen_lc);

    // Compact no-space variant (e.g. "Elden Ring" -> "EldenRing")
    let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
    push_if_valid(compact, &mut variants, &mut seen_lc);

    // Alphanumeric-only compact variant (e.g. "Assassin's Creed" -> "AssassinsCreed")
    let alnum_compact: String = cleaned.chars().filter(|c| c.is_alphanumeric()).collect();
    push_if_valid(alnum_compact, &mut variants, &mut seen_lc);

    variants
}

/// Zips all files (and empty subdirectories) inside `save_dir` into
/// `%LOCALAPPDATA%\GameVault\save_backups\{game_id}\{YYYYMMDD_HHMMSS}_{sanitized_ver}.zip`.
pub fn backup_save_folder(
    game_id: &str,
    save_dir: &Path,
    version_label: Option<&str>,
) -> Result<SaveBackupInfo> {
    let root = backups_root_dir();
    backup_save_folder_into(&root, game_id, save_dir, version_label)
}

fn backup_save_folder_into(
    backups_root: &Path,
    game_id: &str,
    save_dir: &Path,
    version_label: Option<&str>,
) -> Result<SaveBackupInfo> {
    if !save_dir.is_dir() {
        bail!(
            "Save directory does not exist or is not a folder: {}",
            save_dir.display()
        );
    }

    let safe_game_id = sanitize_path_segment(game_id);
    if safe_game_id.is_empty() {
        bail!("Invalid game_id for save backup");
    }

    let game_backup_dir = backups_root.join(&safe_game_id);
    fs::create_dir_all(&game_backup_dir).with_context(|| {
        format!(
            "Failed to create backup directory {}",
            game_backup_dir.display()
        )
    })?;

    let created_at = Utc::now();
    let ts_prefix = created_at.format("%Y%m%d_%H%M%S").to_string();
    let sanitized_ver = sanitize_version_tag(version_label);

    let (filename, zip_path) =
        allocate_unique_backup_path(&game_backup_dir, &ts_prefix, &sanitized_ver);
    let tmp_path = game_backup_dir.join(format!(".{filename}.tmp"));

    let write_result = (|| -> Result<()> {
        let file = File::create(&tmp_path)
            .with_context(|| format!("Failed to create temporary archive {}", tmp_path.display()))?;
        let mut zip = ZipWriter::new(file);
        zip_directory_recursive(save_dir, save_dir, &mut zip)?;
        let mut inner = zip.finish().context("Failed to finalize zip archive")?;
        io::Write::flush(&mut inner).context("Failed to flush zip archive")?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, &zip_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err).with_context(|| {
            format!(
                "Failed to finalize backup archive at {}",
                zip_path.display()
            )
        });
    }

    let size_bytes = fs::metadata(&zip_path)
        .with_context(|| format!("Failed to read metadata for {}", zip_path.display()))?
        .len();

    Ok(SaveBackupInfo {
        filename,
        path: zip_path,
        size_bytes,
        created_at,
        version_tag: sanitized_ver,
    })
}

fn allocate_unique_backup_path(dir: &Path, ts_prefix: &str, ver: &str) -> (String, PathBuf) {
    let base_name = format!("{ts_prefix}_{ver}.zip");
    let base_path = dir.join(&base_name);
    if !base_path.exists() {
        return (base_name, base_path);
    }

    for counter in 1u32..=9999 {
        let candidate_name = format!("{ts_prefix}_{ver}_{counter}.zip");
        let candidate_path = dir.join(&candidate_name);
        if !candidate_path.exists() {
            return (candidate_name, candidate_path);
        }
    }

    (base_name, base_path)
}

fn zip_directory_recursive(
    root_dir: &Path,
    current_dir: &Path,
    zip: &mut ZipWriter<File>,
) -> Result<()> {
    let file_options =
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let dir_options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    let mut entries: Vec<fs::DirEntry> = fs::read_dir(current_dir)
        .with_context(|| format!("Failed to read directory {}", current_dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .with_context(|| format!("Failed to iterate directory {}", current_dir.display()))?;

    // Sort deterministically by filename
    entries.sort_by_key(|e| e.file_name());

    let mut has_any_child = false;
    for entry in entries {
        let ft = entry
            .file_type()
            .with_context(|| format!("Failed to inspect entry {}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        has_any_child = true;
        let path = entry.path();

        if ft.is_dir() {
            zip_directory_recursive(root_dir, &path, zip)?;
        } else if ft.is_file() {
            let rel = path.strip_prefix(root_dir).with_context(|| {
                format!(
                    "Failed to compute relative path for {} under {}",
                    path.display(),
                    root_dir.display()
                )
            })?;
            let zip_name = path_to_zip_slashes(rel);
            zip.start_file(&zip_name, file_options)
                .with_context(|| format!("Failed to start zip entry {zip_name}"))?;
            let mut src = File::open(&path)
                .with_context(|| format!("Failed to open save file {}", path.display()))?;
            io::copy(&mut src, zip)
                .with_context(|| format!("Failed to write save file {} to zip", path.display()))?;
        }
    }

    // Preserve empty subdirectories inside the archive
    if !has_any_child && current_dir != root_dir {
        let rel = current_dir.strip_prefix(root_dir).with_context(|| {
            format!(
                "Failed to compute relative dir path for {}",
                current_dir.display()
            )
        })?;
        let mut dir_name = path_to_zip_slashes(rel);
        if !dir_name.ends_with('/') {
            dir_name.push('/');
        }
        zip.add_directory(&dir_name, dir_options)
            .with_context(|| format!("Failed to add empty directory {dir_name} to zip"))?;
    }

    Ok(())
}

/// Lists `.zip` backups for `game_id` sorted newest-first, with file size and parsed version tag.
pub fn list_backups(game_id: &str) -> Vec<SaveBackupInfo> {
    let root = backups_root_dir();
    list_backups_in(&root, game_id)
}

fn list_backups_in(backups_root: &Path, game_id: &str) -> Vec<SaveBackupInfo> {
    let safe_game_id = sanitize_path_segment(game_id);
    if safe_game_id.is_empty() {
        return Vec::new();
    }

    let game_dir = backups_root.join(&safe_game_id);
    let Ok(rd) = fs::read_dir(&game_dir) else {
        return Vec::new();
    };

    let mut entries: Vec<(SaveBackupInfo, Option<DateTime<Utc>>)> = Vec::new();

    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("zip") {
            continue;
        }
        let Some(filename) = path.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };

        let fs_time = meta
            .modified()
            .or_else(|_| meta.created())
            .ok()
            .map(DateTime::<Utc>::from);

        let (parsed_time, version_tag) = parse_backup_filename(&filename);
        let created_at = parsed_time.or(fs_time).unwrap_or_else(Utc::now);

        entries.push((
            SaveBackupInfo {
                filename,
                path,
                size_bytes: meta.len(),
                created_at,
                version_tag,
            },
            fs_time,
        ));
    }

    entries.sort_by(|(a, a_fs), (b, b_fs)| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b_fs.cmp(a_fs))
            .then_with(|| b.filename.cmp(&a.filename))
    });

    entries.into_iter().map(|(info, _)| info).collect()
}

fn parse_backup_filename(filename: &str) -> (Option<DateTime<Utc>>, String) {
    let stem = filename
        .strip_suffix(".zip")
        .or_else(|| filename.strip_suffix(".ZIP"))
        .unwrap_or(filename);

    // Expected pattern: YYYYMMDD_HHMMSS_<version_tag>
    if stem.len() >= 15 && stem.is_char_boundary(15) {
        let prefix = &stem[..15];
        if let Ok(naive) = NaiveDateTime::parse_from_str(prefix, "%Y%m%d_%H%M%S") {
            let dt = Utc.from_utc_datetime(&naive);
            let rest = stem[15..].trim_start_matches('_');
            let tag = if rest.is_empty() {
                "backup".to_string()
            } else {
                rest.to_string()
            };
            return (Some(dt), tag);
        }
    }

    let fallback_tag = if stem.is_empty() {
        "backup".to_string()
    } else {
        stem.to_string()
    };
    (None, fallback_tag)
}

/// Restores all files from `backup_zip` into `target_save_dir`, creating parent directories
/// as needed and guarding strictly against Zip Slip path traversal via `enclosed_name()`.
/// Returns the number of restored files.
pub fn restore_save_backup(backup_zip: &Path, target_save_dir: &Path) -> Result<usize> {
    if !backup_zip.is_file() {
        bail!("Backup archive not found: {}", backup_zip.display());
    }

    let file = File::open(backup_zip)
        .with_context(|| format!("Failed to open backup archive {}", backup_zip.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Failed to read zip archive {}", backup_zip.display()))?;

    // Pre-validate every entry for Zip Slip before touching the filesystem
    let mut validated_entries: Vec<(usize, PathBuf, bool)> = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .with_context(|| format!("Failed to inspect zip entry #{i}"))?;
        let raw_name = entry.name().to_string();
        let Some(enclosed) = entry.enclosed_name() else {
            bail!("Unsafe zip entry path blocked (Zip Slip): {raw_name}");
        };
        if !is_strictly_relative_safe(&enclosed) {
            bail!("Unsafe zip entry path blocked (Zip Slip): {raw_name}");
        }
        let is_dir = entry.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\');
        validated_entries.push((i, enclosed, is_dir));
    }

    fs::create_dir_all(target_save_dir).with_context(|| {
        format!(
            "Failed to create target save directory {}",
            target_save_dir.display()
        )
    })?;

    let mut restored_files = 0usize;
    for (idx, rel_path, is_dir) in validated_entries {
        let mut entry = archive
            .by_index(idx)
            .with_context(|| format!("Failed to open zip entry #{idx}"))?;
        let out_path = target_save_dir.join(&rel_path);

        if is_dir {
            fs::create_dir_all(&out_path).with_context(|| {
                format!("Failed to create restored directory {}", out_path.display())
            })?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("Failed to create parent directory {}", parent.display())
                })?;
            }
            let mut out_file = File::create(&out_path).with_context(|| {
                format!("Failed to create restored file {}", out_path.display())
            })?;
            io::copy(&mut entry, &mut out_file).with_context(|| {
                format!("Failed to extract restored file {}", out_path.display())
            })?;
            restored_files += 1;
        }
    }

    Ok(restored_files)
}

/// Deletes a single save backup archive file from disk.
pub fn delete_backup(backup_zip: &Path) -> Result<()> {
    if !backup_zip.is_file() {
        bail!("Backup archive does not exist: {}", backup_zip.display());
    }
    fs::remove_file(backup_zip)
        .with_context(|| format!("Failed to delete backup archive {}", backup_zip.display()))?;
    Ok(())
}

fn is_strictly_relative_safe(rel: &Path) -> bool {
    let mut has_normal = false;
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

fn path_to_zip_slashes(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn sanitize_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
            prev_underscore = ch == '_';
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        String::new()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn sanitize_version_tag(version_label: Option<&str>) -> String {
    let Some(raw) = version_label.map(str::trim).filter(|s| !s.is_empty()) else {
        return "backup".to_string();
    };
    let mut out = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            out.push(ch);
            prev_underscore = ch == '_';
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '.');
    if trimmed.is_empty() {
        "backup".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, UpdateStatus, VersionSource};
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "gamevault_save_test_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_sample_game(name: &str, appid: Option<u32>) -> GameEntry {
        GameEntry {
            id: "game_test_1".to_string(),
            name: name.to_string(),
            folder_name: name.to_string(),
            path: PathBuf::from(format!("D:\\Games\\{name}")),
            scan_root: PathBuf::from("D:\\Games"),
            drive: "D:".to_string(),
            executable: None,
            detected_version: Some("v1.2.3".to_string()),
            version_source: VersionSource::FolderName,
            manual_version: None,
            manual_name: None,
            pinned_url: None,
            pinned_site_id: None,
            remote: None,
            status: UpdateStatus::Unchecked,
            scanned_at: Utc::now(),
            size_bytes: None,
            installed_at: None,
            icon_path: None,
            steam_appid: appid,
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
    fn backup_list_restore_and_delete_round_trip() {
        let tmp = make_temp_dir("roundtrip");
        let backups_root = tmp.join("backups");
        let save_dir = tmp.join("source_save");
        let nested_dir = save_dir.join("slot1").join("sub");
        let empty_dir = save_dir.join("empty_folder");
        fs::create_dir_all(&nested_dir).unwrap();
        fs::create_dir_all(&empty_dir).unwrap();

        fs::write(save_dir.join("profile.sav"), b"HERO_PROFILE_V1").unwrap();
        fs::write(nested_dir.join("world.dat"), vec![42u8; 4096]).unwrap();

        // Create two backups with distinct version labels
        let b1 = backup_save_folder_into(&backups_root, "game_abc", &save_dir, Some("v1.0.0"))
            .expect("first backup must succeed");
        assert!(b1.path.is_file());
        assert!(b1.size_bytes > 0);
        assert_eq!(b1.version_tag, "v1.0.0");
        assert!(b1.filename.ends_with("_v1.0.0.zip"));

        let b2 = backup_save_folder_into(
            &backups_root,
            "game_abc",
            &save_dir,
            Some("v1.2.5 [Hotfix 1]"),
        )
        .expect("second backup must succeed");
        assert!(b2.path.is_file());
        assert_eq!(b2.version_tag, "v1.2.5_Hotfix_1");

        // List backups and confirm both appear
        let listed = list_backups_in(&backups_root, "game_abc");
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|b| b.filename == b1.filename));
        assert!(listed.iter().any(|b| b.filename == b2.filename));

        // Restore into a fresh directory and verify exact contents + empty dir
        let restore_dir = tmp.join("restored_save");
        let count = restore_save_backup(&b1.path, &restore_dir).expect("restore must succeed");
        assert_eq!(count, 2);
        assert_eq!(
            fs::read(restore_dir.join("profile.sav")).unwrap(),
            b"HERO_PROFILE_V1"
        );
        assert_eq!(
            fs::read(restore_dir.join("slot1").join("sub").join("world.dat")).unwrap(),
            vec![42u8; 4096]
        );
        assert!(restore_dir.join("empty_folder").is_dir());

        // Delete one backup and confirm list shrinks
        delete_backup(&b1.path).expect("delete_backup must succeed");
        assert!(!b1.path.exists());
        let after_delete = list_backups_in(&backups_root, "game_abc");
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].filename, b2.filename);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_backups_sorts_newest_first() {
        let tmp = make_temp_dir("sort");
        let backups_root = tmp.join("backups");
        let game_dir = backups_root.join("game_sort");
        fs::create_dir_all(&game_dir).unwrap();

        let files = [
            "20250101_120000_v1.0.zip",
            "20260510_183045_v2.1.zip",
            "20251231_235959_v1.5.zip",
        ];
        for name in files {
            fs::write(game_dir.join(name), b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0")
                .unwrap();
        }

        let listed = list_backups_in(&backups_root, "game_sort");
        let tags: Vec<&str> = listed.iter().map(|b| b.version_tag.as_str()).collect();
        assert_eq!(tags, vec!["v2.1", "v1.5", "v1.0"]);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn restore_blocks_zip_slip_path_traversal() {
        let tmp = make_temp_dir("zipslip");
        let malicious_zip = tmp.join("evil.zip");
        let target_dir = tmp.join("safe_target");
        let escaped_file = tmp.join("escaped.txt");

        // Build a zip containing a path traversal entry `../escaped.txt`
        {
            let file = File::create(&malicious_zip).unwrap();
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file("legit.txt", opts).unwrap();
            zip.write_all(b"ok").unwrap();
            zip.start_file("../escaped.txt", opts).unwrap();
            zip.write_all(b"pwned").unwrap();
            zip.finish().unwrap();
        }

        let err = restore_save_backup(&malicious_zip, &target_dir)
            .expect_err("Zip Slip archive must be rejected");
        assert!(
            err.to_string().contains("Zip Slip"),
            "unexpected error: {err}"
        );
        assert!(
            !escaped_file.exists(),
            "Zip Slip must not write outside target_save_dir"
        );
        assert!(
            !target_dir.join("legit.txt").exists(),
            "Pre-validation should prevent partial extraction of malicious archive"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn suggest_save_paths_finds_existing_steam_and_name_candidates_deduplicated() {
        let tmp = make_temp_dir("suggest");
        let pub_docs = tmp.join("PublicDocs");
        let roaming = tmp.join("Roaming");
        let local = tmp.join("Local");
        let home = tmp.join("Home");
        let docs = home.join("Documents");

        let rune_dir = pub_docs.join("Steam").join("RUNE").join("1145350");
        let goldberg_dir = roaming.join("Goldberg SteamEmu Saves").join("1145350");
        let my_games_dir = docs.join("My Games").join("Hades II");
        let local_compact_dir = local.join("HadesII");
        let saved_games_dir = home.join("Saved Games").join("Hades II");

        for d in [
            &rune_dir,
            &goldberg_dir,
            &my_games_dir,
            &local_compact_dir,
            &saved_games_dir,
        ] {
            fs::create_dir_all(d).unwrap();
        }

        let roots = SaveSearchRoots {
            public_documents: vec![pub_docs.clone(), pub_docs], // intentional duplicate to test dedup
            roaming_appdata: Some(roaming),
            local_appdata: Some(local),
            user_profile: Some(home),
            documents_dirs: vec![docs.clone(), docs],
        };

        let game = make_sample_game("Hades II", Some(1145350));
        let found = suggest_save_paths_in(&game, &roots);

        let found_paths: Vec<PathBuf> = found.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(found_paths.len(), 5);
        assert!(found_paths.contains(&rune_dir));
        assert!(found_paths.contains(&goldberg_dir));
        assert!(found_paths.contains(&my_games_dir));
        assert!(found_paths.contains(&local_compact_dir));
        assert!(found_paths.contains(&saved_games_dir));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_rejects_missing_save_dir() {
        let tmp = make_temp_dir("missing_dir");
        let missing = tmp.join("does_not_exist");
        let err = backup_save_folder_into(&tmp.join("backups"), "g1", &missing, None)
            .expect_err("non-existent save dir must error");
        assert!(err.to_string().contains("Save directory"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backups_root_dir_ends_with_gamevault_save_backups() {
        let root = backups_root_dir();
        assert!(root.ends_with(Path::new("GameVault").join("save_backups")));
    }
}
