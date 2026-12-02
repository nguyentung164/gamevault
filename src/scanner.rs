use crate::models::{GameEntry, GamePlatform, PlayStatus, ScanFolder, UpdateStatus, VersionSource};
use crate::version::{clean_game_name, extract_version};
use chrono::Utc;
use pelite::pe32::Pe as Pe32;
use pelite::pe64::Pe as Pe64;
use pelite::resources::version_info::VersionInfo;
use pelite::{FileMap, PeFile, Wrap};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const IGNORED_DIRS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windows",
    "programdata",
    "_commonredist",
    "redist",
    "_redist",
    "directx",
    "vcredist",
    "dotnet",
    "node_modules",
    ".git",
    "__pycache__",
    "temp",
    "tmp",
    "downloads",
];

const IGNORED_EXE_KEYWORDS: &[&str] = &[
    "unins",
    "uninstall",
    "crashhandler",
    "crashreport",
    "unitycrashhandler",
    "ueprereq",
    "dxsetup",
    "vcredist",
    "ndp",
    "vc_redist",
    "dotnet",
    "physx",
    "openal",
    "redist",
    "setup",
    "install",
    "updater",
    "helper",
    "cef",
    "subprocess",
    "easyanticheat",
    "battleye",
    "quicksfv",
    "verify",
    "7z",
    "winrar",
    "packagemanager",
    "modmanager",
    "crashsender",
    "bugreport",
    "benchmark",
    "configtool",
];

const VERSION_TEXT_FILES: &[&str] = &[
    "game version.txt",
    "version.txt",
    "ver.txt",
    "build.txt",
    "build_id.txt",
    "buildid.txt",
    "version",
    "release.txt",
    "changelog.txt",
    "steam_emu.ini",
    "tenoke.ini",
    "rune.ini",
    "flt.ini",
    "codex.ini",
    "goldberg_emu.ini",
    "microsoftgame.config",
    "launcher-settings.json",
    "package.json",
];

const STEAM_EMU_INI_FILES: &[&str] = &[
    "steam_emu.ini",
    "tenoke.ini",
    "rune.ini",
    "flt.ini",
    "codex.ini",
    "goldberg_emu.ini",
];

pub struct ScanOutput {
    pub games: Vec<GameEntry>,
    pub elapsed_ms: u64,
}

/// Parallel multi-drive scanner: scans all enabled root folders simultaneously across CPU cores
/// and merges with existing game metadata (preserving manual overrides, pinned URLs, and remote data).
pub fn scan_all_folders(
    folders: &[ScanFolder],
    existing: &[GameEntry],
    use_exe_version_fallback: bool,
) -> ScanOutput {
    let started = Instant::now();

    let existing_by_path: HashMap<String, &GameEntry> = existing
        .iter()
        .map(|g| (normalize_path_key(&g.path), g))
        .collect();

    // Collect immediate candidate game directories across all enabled scan folders in parallel.
    let candidate_dirs: Vec<(PathBuf, PathBuf)> = folders
        .par_iter()
        .filter(|f| f.enabled && f.path.exists())
        .flat_map(|folder| {
            let mut items = Vec::new();
            if let Ok(entries) = fs::read_dir(&folder.path) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    let lower = name.to_ascii_lowercase();
                    if lower.starts_with('.') || IGNORED_DIRS.contains(&lower.as_str()) {
                        continue;
                    }
                    items.push((folder.path.clone(), path));
                }
            }
            items
        })
        .collect();

    // Inspect each candidate game directory in parallel using Rayon.
    let mut games: Vec<GameEntry> = candidate_dirs
        .into_par_iter()
        .filter_map(|(scan_root, game_dir)| {
            inspect_game_dir(&scan_root, &game_dir, use_exe_version_fallback)
        })
        .collect();

    // Deduplicate by canonical/normalized path in case user added overlapping folders.
    let mut seen = HashMap::new();
    games.retain(|g| seen.insert(normalize_path_key(&g.path), ()).is_none());

    // Merge preserved user metadata, cached sizes/icons & remote check info from previous entries.
    for game in &mut games {
        let key = normalize_path_key(&game.path);
        if let Some(prev) = existing_by_path.get(&key) {
            game.id = prev.id.clone();
            game.manual_name = prev.manual_name.clone();
            game.manual_version = prev.manual_version.clone();
            game.pinned_url = prev.pinned_url.clone();
            game.pinned_site_id = prev.pinned_site_id.clone();
            game.remote = prev.remote.clone();
            game.size_bytes = prev.size_bytes;
            if let Some(prev_icon) = &prev.icon_path {
                if prev_icon.is_file() {
                    game.icon_path = Some(prev_icon.clone());
                }
            }
            if game.steam_appid.is_none() {
                game.steam_appid = prev.steam_appid;
            }
            if let Some(prev_cover) = &prev.cover_path {
                if prev_cover.is_file() {
                    game.cover_path = Some(prev_cover.clone());
                }
            }
            if let Some(prev_banner) = &prev.banner_path {
                if prev_banner.is_file() {
                    game.banner_path = Some(prev_banner.clone());
                }
            }
            game.favorite = prev.favorite;
            game.play_status = prev.play_status;
            game.notes = prev.notes.clone();
            game.playtime_seconds = prev.playtime_seconds;
            game.last_played_at = prev.last_played_at;
            game.ignored_version = prev.ignored_version.clone();
            game.track_updates = prev.track_updates;
            game.watched_sources = prev.watched_sources.clone();
            game.update_history = prev.update_history.clone();
            game.save_path = prev.save_path.clone();
            if game.platform == GamePlatform::Unknown {
                game.platform = prev.platform;
            }
            if game.gog_product_id.is_none() {
                game.gog_product_id = prev.gog_product_id.clone();
            }
            game.official_update = prev.official_update.clone();
            let auto_tags = game.tags.clone();
            game.tags = prev.tags.clone();
            merge_auto_tags(&mut game.tags, &auto_tags);
            game.status = recalculate_status_after_scan(game, prev);
        }
    }

    games.sort_by(|a, b| {
        a.display_name()
            .to_ascii_lowercase()
            .cmp(&b.display_name().to_ascii_lowercase())
    });

    ScanOutput {
        games,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

fn recalculate_status_after_scan(game: &GameEntry, prev: &GameEntry) -> UpdateStatus {
    if let (Some(local), Some(remote)) = (
        game.effective_version(),
        game.remote.as_ref().and_then(|r| r.latest_version.as_deref()),
    ) {
        match crate::version::compare_versions(local, remote) {
            crate::version::VersionCompare::RemoteNewer => UpdateStatus::UpdateAvailable,
            crate::version::VersionCompare::SameOrLocalNewer => UpdateStatus::UpToDate,
            crate::version::VersionCompare::Incomparable => UpdateStatus::NeedsReview,
        }
    } else {
        match &prev.status {
            UpdateStatus::Checking => UpdateStatus::Unchecked,
            other => other.clone(),
        }
    }
}

fn inspect_game_dir(
    scan_root: &Path,
    dir: &Path,
    use_exe_version_fallback: bool,
) -> Option<GameEntry> {
    let folder_name = dir.file_name()?.to_string_lossy().to_string();
    let clean_name = clean_game_name(&folder_name);

    // Find best executable candidate (depth <= 3 for blazing speed)
    let executable = find_main_executable(dir, &clean_name);

    // Tier 1: Folder name version
    let mut detected_version = extract_version(&folder_name);
    let mut version_source = if detected_version.is_some() {
        VersionSource::FolderName
    } else {
        VersionSource::Unknown
    };

    // Tier 2: Reliable config / version text / Steam emu / GOG / MicrosoftGame.Config files
    if detected_version.is_none() {
        if let Some(v) = detect_version_from_files(dir) {
            detected_version = Some(v);
            version_source = VersionSource::VersionFile;
        }
    }

    // Tier 3: Unity `*_Data/globalgamemanagers` PlayerSettings.bundleVersion (real game version!)
    if detected_version.is_none() {
        if let Some(v) = detect_unity_bundle_version(dir) {
            detected_version = Some(v);
            version_source = VersionSource::UnityMeta;
        }
    }

    // Tier 4 (optional, OFF by default): Main .exe PE metadata (often engine/internal version)
    if detected_version.is_none() && use_exe_version_fallback {
        if let Some(exe) = &executable {
            if let Some(v) = read_exe_version(exe) {
                detected_version = Some(v);
                version_source = VersionSource::ExecutableMeta;
            }
        }
    }

    // Skip empty non-game folders that have neither an .exe nor a version nor nested files
    if executable.is_none() && detected_version.is_none() && !has_any_game_like_content(dir) {
        return None;
    }

    let drive = extract_drive_label(dir);
    let id = format!("game_{:x}", fnv1a_hash(&normalize_path_key(dir)));
    let installed_at = read_dir_install_time(dir);
    let steam_appid = detect_steam_appid(dir, executable.as_deref());
    let (platform, gog_product_id) = detect_game_platform(dir, executable.as_deref(), steam_appid);
    let tags = detect_game_auto_tags(dir, &folder_name);

    Some(GameEntry {
        id,
        name: clean_name,
        folder_name,
        path: dir.to_path_buf(),
        scan_root: scan_root.to_path_buf(),
        drive,
        executable,
        detected_version,
        version_source,
        manual_version: None,
        manual_name: None,
        pinned_url: None,
        pinned_site_id: None,
        remote: None,
        status: UpdateStatus::Unchecked,
        scanned_at: Utc::now(),
        size_bytes: None,
        installed_at,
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
        tags,
        platform,
        gog_product_id,
        official_update: None,
    })
}

/// Detect the game's original storefront/platform (Steam, GOG, Epic, Ubisoft, EA, Xbox)
/// and optional GOG product ID from marker files in the game directory & executable folder.
pub fn detect_game_platform(
    dir: &Path,
    executable: Option<&Path>,
    steam_appid: Option<u32>,
) -> (GamePlatform, Option<String>) {
    let mut dirs_to_check: Vec<PathBuf> = vec![dir.to_path_buf()];
    if let Some(exe_parent) = executable.and_then(|p| p.parent()) {
        if exe_parent != dir {
            dirs_to_check.push(exe_parent.to_path_buf());
        }
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(20) {
            let sub = entry.path();
            if !sub.is_dir() {
                continue;
            }
            let sub_lc = sub
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if IGNORED_DIRS.contains(&sub_lc.as_str())
                || sub_lc.ends_with("_data")
                || sub_lc == "content"
            {
                continue;
            }
            if !dirs_to_check.contains(&sub) {
                dirs_to_check.push(sub);
            }
        }
    }

    let mut has_steam = steam_appid.is_some();
    let mut has_gog = false;
    let mut gog_root_id: Option<String> = None;
    let mut gog_fallback_id: Option<String> = None;
    let mut has_epic_strong = false;
    let mut has_eos_sdk = false;
    let mut has_ubisoft = false;
    let mut has_ea = false;
    let mut has_xbox = false;

    for check_dir in &dirs_to_check {
        let Ok(rd) = fs::read_dir(check_dir) else {
            continue;
        };
        for entry in rd.flatten().take(120) {
            let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fname.starts_with("goggame-") && fname.ends_with(".info") {
                has_gog = true;
                let stem = fname
                    .trim_start_matches("goggame-")
                    .trim_end_matches(".info");
                if gog_fallback_id.is_none()
                    && !stem.is_empty()
                    && stem.chars().all(|c| c.is_ascii_digit())
                {
                    gog_fallback_id = Some(stem.to_string());
                }
                if gog_root_id.is_none() {
                    if let Some(root_id) = read_gog_root_game_id(&entry.path()) {
                        gog_root_id = Some(root_id);
                    }
                }
            } else if fname == "galaxy64.dll"
                || fname == "galaxy.dll"
                || fname == "gog.ico"
                || (fname.starts_with("goggame-") && fname.ends_with(".dll"))
            {
                has_gog = true;
            } else if fname == "steam_api64.dll"
                || fname == "steam_api.dll"
                || fname == "steam_appid.txt"
                || fname == "steam_settings"
                || STEAM_EMU_INI_FILES.contains(&fname.as_str())
            {
                has_steam = true;
            } else if fname == ".egstore" {
                has_epic_strong = true;
            } else if fname.starts_with("eossdk-") && fname.ends_with(".dll") {
                has_eos_sdk = true;
            } else if fname.starts_with("uplay_r1")
                || fname.starts_with("uplay_r2")
                || fname.starts_with("upc_r2")
                || fname == "uplay_install.state"
            {
                has_ubisoft = true;
            } else if fname == "activation64.dll"
                || fname == "dbdata.dll"
                || fname.contains("anadius")
                || fname == "eadesktop"
                || fname == "origin"
            {
                has_ea = true;
            } else if fname == "microsoftgame.config"
                || fname == "appxmanifest.xml"
                || fname == "xgameruntime.dll"
            {
                has_xbox = true;
            }
        }
    }

    // Precedence: GOG & Ubisoft/EA/Xbox markers are store-specific; Steam beats generic EOSSDK (many Steam games bundle EOS for crossplay).
    let platform = if has_gog {
        GamePlatform::Gog
    } else if has_ubisoft {
        GamePlatform::Ubisoft
    } else if has_ea {
        GamePlatform::Ea
    } else if has_xbox {
        GamePlatform::Xbox
    } else if has_epic_strong && !has_steam {
        GamePlatform::Epic
    } else if has_steam {
        GamePlatform::Steam
    } else if has_eos_sdk {
        GamePlatform::Epic
    } else {
        GamePlatform::Unknown
    };

    let gog_product_id = gog_root_id.or(gog_fallback_id);
    (platform, gog_product_id)
}

/// Read `"rootGameId"` (or fallback `"gameId"`) from a `goggame-*.info` JSON file so DLC `.info`
/// files resolve to the base game's GOG product ID instead of a DLC product ID.
fn read_gog_root_game_id(info_path: &Path) -> Option<String> {
    let raw = fs::read_to_string(info_path).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let id = val
        .get("rootGameId")
        .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())))
        .or_else(|| {
            val.get("gameId")
                .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())))
        })?;
    let clean = id.trim();
    if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_digit()) {
        Some(clean.to_string())
    } else {
        None
    }
}

/// Scan a GOG game directory for its base `"rootGameId"` from any `goggame-*.info` file.
pub fn detect_gog_root_product_id(dir: &Path) -> Option<String> {
    let rd = fs::read_dir(dir).ok()?;
    for entry in rd.flatten().take(120) {
        let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if fname.starts_with("goggame-") && fname.ends_with(".info") {
            if let Some(root_id) = read_gog_root_game_id(&entry.path()) {
                return Some(root_id);
            }
        }
    }
    None
}

/// Detect Steam AppID from `steam_appid.txt` or Steam emulator `.ini` files
/// (`steam_emu.ini`, `tenoke.ini`, `rune.ini`, `flt.ini`, `codex.ini`, `goldberg_emu.ini`)
/// in the game root, executable parent directory, and depth-1 subfolders.
pub fn detect_steam_appid(dir: &Path, executable: Option<&Path>) -> Option<u32> {
    if let Some(id) = detect_steam_appid_in_dir(dir) {
        return Some(id);
    }

    if let Some(exe_parent) = executable.and_then(|p| p.parent()) {
        if exe_parent != dir {
            if let Some(id) = detect_steam_appid_in_dir(exe_parent) {
                return Some(id);
            }
        }
    }

    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(16) {
            let sub = entry.path();
            if !sub.is_dir() {
                continue;
            }
            let sub_name = sub
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if IGNORED_DIRS.contains(&sub_name.as_str())
                || sub_name.ends_with("_data")
                || sub_name == "engine"
                || sub_name == "content"
            {
                continue;
            }
            if let Some(id) = detect_steam_appid_in_dir(&sub) {
                return Some(id);
            }
        }
    }

    None
}

fn detect_steam_appid_in_dir(dir: &Path) -> Option<u32> {
    let rd = fs::read_dir(dir).ok()?;
    let mut files_lc: HashMap<String, PathBuf> = HashMap::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                files_lc.insert(name.to_ascii_lowercase(), p);
            }
        }
    }

    // 1. Plain `steam_appid.txt`
    if let Some(p) = files_lc.get("steam_appid.txt") {
        if let Ok(content) = read_small_file(p, 4 * 1024) {
            if let Some(id) = parse_steam_appid_txt(&content) {
                return Some(id);
            }
        }
    }

    // 2. Steam emulator `.ini` configs (`AppId=...`)
    for ini_name in STEAM_EMU_INI_FILES {
        let Some(p) = files_lc.get(*ini_name) else {
            continue;
        };
        let Ok(content) = read_small_file(p, 32 * 1024) else {
            continue;
        };
        if let Some(id) = parse_steam_appid_from_ini(&content) {
            return Some(id);
        }
    }

    None
}

fn parse_steam_appid_txt(content: &str) -> Option<u32> {
    let cleaned = content.trim_start_matches('\u{feff}');
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let token = trimmed
            .split(|c: char| !c.is_ascii_digit())
            .find(|s| !s.is_empty())?;
        if let Ok(id) = token.parse::<u32>() {
            if id > 0 {
                return Some(id);
            }
        }
    }
    None
}

fn parse_steam_appid_from_ini(content: &str) -> Option<u32> {
    let cleaned = content.trim_start_matches('\u{feff}');
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((k, raw_v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        if key != "appid" && key != "app_id" && key != "realappid" {
            continue;
        }
        let val_no_comment = raw_v
            .split([';', '#'])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        if let Ok(id) = val_no_comment.parse::<u32>() {
            if id > 0 {
                return Some(id);
            }
        }
    }
    None
}

/// Read directory creation timestamp (falling back to modified time).
pub fn read_dir_install_time(dir: &Path) -> Option<chrono::DateTime<Utc>> {
    let meta = fs::metadata(dir).ok()?;
    let sys_time = meta.created().or_else(|_| meta.modified()).ok()?;
    Some(chrono::DateTime::<Utc>::from(sys_time))
}

/// Fast parallel recursive folder size calculation using Rayon (skips symlinks to prevent loops).
pub fn compute_dir_size(dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let entries: Vec<_> = rd.flatten().collect();
    entries
        .into_par_iter()
        .map(|entry| {
            let Ok(ft) = entry.file_type() else {
                return 0;
            };
            if ft.is_symlink() {
                return 0;
            }
            if ft.is_file() {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            } else if ft.is_dir() {
                compute_dir_size(&entry.path())
            } else {
                0
            }
        })
        .sum()
}

fn has_any_game_like_content(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    let mut count = 0usize;
    for entry in rd.flatten().take(12) {
        count += 1;
        let p = entry.path();
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_ascii_lowercase();
            if matches!(
                ext.as_str(),
                "exe" | "bat" | "cmd" | "lnk" | "iso" | "nsp" | "xci" | "rom" | "pck" | "pak"
            ) {
                return true;
            }
        }
    }
    count > 0
}

fn find_main_executable(dir: &Path, clean_name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<(PathBuf, i64)> = Vec::new();
    collect_exes(dir, 0, 3, &mut candidates, clean_name);
    candidates.sort_by(|a, b| b.1.cmp(&a.1));
    candidates.into_iter().next().map(|(p, _)| p)
}

fn collect_exes(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<(PathBuf, i64)>,
    clean_name: &str,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let name_tokens: Vec<String> = clean_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2)
        .map(String::from)
        .collect();

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            let is_exe = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            if !is_exe {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if IGNORED_EXE_KEYWORDS.iter().any(|bad| stem.contains(bad)) {
                continue;
            }

            let mut score: i64 = 100 - (depth as i64 * 25);
            if stem.contains("launcher") {
                score -= 20;
            }
            if stem.contains("shipping") {
                score += 25;
            }
            // Prefer executables whose filename matches the game name
            for tok in &name_tokens {
                if stem.contains(tok) {
                    score += 40;
                }
            }
            // Slightly prefer larger executables (real game binaries vs tiny stubs)
            if let Ok(meta) = entry.metadata() {
                let mb = (meta.len() / (1024 * 1024)) as i64;
                score += mb.min(40);
            }
            out.push((path, score));
        } else if ft.is_dir() && depth < max_depth {
            let sub_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if IGNORED_DIRS.contains(&sub_name.as_str())
                || sub_name.ends_with("_data")
                || sub_name == "engine"
                || sub_name == "content"
                || sub_name == "assets"
                || sub_name == "data"
            {
                continue;
            }
            collect_exes(&path, depth + 1, max_depth, out, clean_name);
        }
    }
}

fn detect_version_from_files(dir: &Path) -> Option<String> {
    if let Some(v) = detect_version_in_single_dir(dir) {
        return Some(v);
    }
    // Check immediate subfolders (depth 1) for wrapped repack folders like `Game (2025)\GameFolder\`
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(6) {
            let sub = entry.path();
            if !sub.is_dir() {
                continue;
            }
            let sub_name = sub
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if IGNORED_DIRS.contains(&sub_name.as_str())
                || sub_name.ends_with("_data")
                || sub_name == "engine"
                || sub_name == "content"
            {
                continue;
            }
            if let Some(v) = detect_version_in_single_dir(&sub) {
                return Some(v);
            }
        }
    }
    None
}

fn detect_version_in_single_dir(dir: &Path) -> Option<String> {
    // 1. Check GOG `goggame-*.info` JSON files
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                let lower = fname.to_ascii_lowercase();
                if lower.starts_with("goggame-") && lower.ends_with(".info") {
                    if let Ok(content) = read_small_file(&p, 64 * 1024) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                            if let Some(ver) = val.get("version").and_then(|v| v.as_str()) {
                                let v = ver.trim();
                                if !v.is_empty() {
                                    return Some(normalize_prefixed_version(v));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Collect case-insensitive filename map for this directory (handles "Game version.txt", "MicrosoftGame.Config", etc.)
    let mut files_lc: HashMap<String, PathBuf> = HashMap::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    files_lc.insert(name.to_ascii_lowercase(), p);
                }
            }
        }
    }

    let mut found_semver: Option<String> = None;
    let mut found_build: Option<String> = None;

    for filename in VERSION_TEXT_FILES {
        let Some(p) = files_lc.get(*filename) else {
            continue;
        };
        let Ok(content) = read_small_file(p, 16 * 1024) else {
            continue;
        };

        if *filename == "package.json" || *filename == "launcher-settings.json" {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                let key = if *filename == "launcher-settings.json" {
                    val.get("rawVersion").or_else(|| val.get("version"))
                } else {
                    val.get("version")
                };
                if let Some(v) = key.and_then(|v| v.as_str()) {
                    let v = v.trim();
                    if !v.is_empty() && v != "0.0.0" && v != "1.0.0" && found_semver.is_none() {
                        found_semver = Some(normalize_prefixed_version(v));
                    }
                }
            }
            continue;
        }

        if *filename == "microsoftgame.config" {
            static RE_MS_VER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(r#"(?i)<Identity[^>]*\bVersion\s*=\s*"([^"]+)""#).unwrap()
            });
            if let Some(cap) = RE_MS_VER.captures(&content) {
                if let Some(m) = cap.get(1) {
                    let v = m.as_str().trim();
                    if !v.is_empty() && v != "1.0.0.0" && found_semver.is_none() {
                        found_semver = Some(normalize_prefixed_version(v));
                    }
                }
            }
            continue;
        }

        if filename.ends_with(".ini") {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('#') || trimmed.starts_with(';') {
                    continue;
                }
                if let Some((k, v)) = trimmed.split_once('=') {
                    let k = k.trim().to_ascii_lowercase();
                    let v = v.trim().trim_matches('"');
                    if (k == "buildid" || k == "build_id") && !v.is_empty() && v != "0" {
                        if v.chars().all(|c| c.is_ascii_digit()) && v.len() >= 5 {
                            found_build.get_or_insert_with(|| format!("Build {v}"));
                        }
                    } else if k == "version" && !v.is_empty() && v != "0" && v != "1.0.0.0" {
                        found_semver.get_or_insert_with(|| normalize_prefixed_version(v));
                    }
                }
            }
            continue;
        }

        // Plain version text file (e.g. `Game version.txt`, `version.txt`, `build.txt`):
        // Inspect the entire small file (up to 2 KB) so both semver AND SteamDB build lines are captured together!
        let snippet: String = content.chars().take(2048).collect();
        if let Some(v) = extract_version(&snippet) {
            return Some(v);
        }
        for line in snippet.lines().map(str::trim).filter(|l| !l.is_empty()).take(5) {
            if line.len() <= 24 && line.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(normalize_prefixed_version(line));
            }
        }
    }

    match (found_semver, found_build) {
        (Some(sv), Some(b)) => Some(format!("{sv} ({b})")),
        (Some(sv), None) => Some(sv),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Extract Unity `PlayerSettings.bundleVersion` directly from `*_Data\globalgamemanagers`.
/// Much more accurate than reading the Unity stub `.exe` (which only has the Unity engine version).
fn detect_unity_bundle_version(dir: &Path) -> Option<String> {
    let data_dir = find_unity_data_dir(dir)?;
    let ggm_path = data_dir.join("globalgamemanagers");
    if !ggm_path.is_file() {
        return None;
    }

    // Read only first 256 KB — PlayerSettings always sits near the front of globalgamemanagers (<0.2 ms)
    let mut file = fs::File::open(&ggm_path).ok()?;
    use std::io::Read as _;
    let mut buf = vec![0u8; 256 * 1024];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);

    // Optional anchor: product name from `app.info` (line 2) or `public.app-category.`
    let product_name = fs::read_to_string(data_dir.join("app.info"))
        .ok()
        .and_then(|s| s.lines().nth(1).map(|l| l.trim().to_string()))
        .filter(|s| s.len() >= 2);

    let start_offset = product_name
        .as_deref()
        .and_then(|name| find_bytes(&buf, name.as_bytes()))
        .or_else(|| find_bytes(&buf, b"public.app-category."))?;

    let window_end = (start_offset + 1200).min(buf.len());
    let slice = &buf[start_offset..window_end];

    // Unity stops PlayerSettings before QualitySettings ("Fastest")
    let search_slice = find_bytes(slice, b"Fastest")
        .map(|pos| &slice[..pos])
        .unwrap_or(slice);

    extract_unity_version_from_slice(search_slice)
}

fn find_unity_data_dir(dir: &Path) -> Option<PathBuf> {
    let check = |d: &Path| -> Option<PathBuf> {
        let rd = fs::read_dir(d).ok()?;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.to_ascii_lowercase().ends_with("_data")
                        && p.join("globalgamemanagers").is_file()
                    {
                        return Some(p);
                    }
                }
            }
        }
        None
    };

    if let Some(found) = check(dir) {
        return Some(found);
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(6) {
            let sub = entry.path();
            if sub.is_dir() {
                if let Some(found) = check(&sub) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn extract_unity_version_from_slice(slice: &[u8]) -> Option<String> {
    // Unity serializes strings as 4-byte little-endian length followed by ASCII/UTF-8 bytes, padded to 4 bytes.
    static RE_VER_TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^v?\d+\.\d+(?:\.\d+){0,3}[a-z]?$").unwrap()
    });

    let mut candidates: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 8 <= slice.len() {
        let len = u32::from_le_bytes([slice[i], slice[i + 1], slice[i + 2], slice[i + 3]]) as usize;
        if (3..=24).contains(&len) && i + 4 + len <= slice.len() {
            let raw = &slice[i + 4..i + 4 + len];
            if let Ok(s) = std::str::from_utf8(raw) {
                if RE_VER_TOKEN.is_match(s) && !is_unity_engine_version(s) {
                    candidates.push(s.to_string());
                }
            }
        }
        i += 1;
    }

    // Prefer the last non-"1.0" / non-"1.0.0" version string (Unity puts default iOS/macOS "1.0" right before bundleVersion)
    candidates
        .iter()
        .rev()
        .find(|v| !matches!(v.as_str(), "1.0" | "1.0.0" | "0.1" | "0.0"))
        .or_else(|| candidates.last())
        .map(|v| normalize_prefixed_version(v))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn read_small_file(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let meta = fs::metadata(path)?;
    if meta.len() > max_bytes {
        let bytes = fs::read(path)?;
        let slice = &bytes[..bytes.len().min(max_bytes as usize)];
        return Ok(String::from_utf8_lossy(slice).into_owned());
    }
    fs::read_to_string(path)
}

/// Read Windows PE FileVersion / ProductVersion directly via `pelite` (no subprocesses).
pub fn read_exe_version(exe_path: &Path) -> Option<String> {
    let map = FileMap::open(exe_path).ok()?;
    let pe = PeFile::from_bytes(&map).ok()?;
    let resources = match pe {
        Wrap::T64(p) => Pe64::resources(p).ok()?,
        Wrap::T32(p) => Pe32::resources(p).ok()?,
    };
    let vi = resources.version_info().ok()?;
    extract_version_from_pe_info(&vi)
}

fn extract_version_from_pe_info(vi: &VersionInfo<'_>) -> Option<String> {
    // Check string table first (often cleaner than VS_FIXEDFILEINFO)
    let mut product_version: Option<String> = None;
    let mut file_version: Option<String> = None;
    let mut product_name = String::new();

    for lang in vi.translation() {
        vi.strings(*lang, |k, v| {
            let val = v.trim();
            if val.is_empty() {
                return;
            }
            match k {
                "ProductName" => product_name = val.to_ascii_lowercase(),
                "ProductVersion" if product_version.is_none() => {
                    product_version = Some(val.to_string());
                }
                "FileVersion" if file_version.is_none() => {
                    file_version = Some(val.to_string());
                }
                _ => {}
            }
        });
    }

    // Avoid reporting generic engine stub version if ProductName is literally "UnrealEngine" or "Unity"
    let is_generic_engine =
        product_name.contains("unrealengine") || product_name == "unity" || product_name == "godot";

    for raw in [product_version, file_version].into_iter().flatten() {
        let cleaned = clean_exe_version_string(&raw, is_generic_engine);
        if let Some(ver) = cleaned {
            return Some(ver);
        }
    }

    if let Some(fixed) = vi.fixed() {
        let v = fixed.dwProductVersion;
        let candidate = if v.Major != 0 || v.Minor != 0 || v.Patch != 0 || v.Build != 0 {
            format_fixed_version(v.Major, v.Minor, v.Patch, v.Build)
        } else {
            let f = fixed.dwFileVersion;
            format_fixed_version(f.Major, f.Minor, f.Patch, f.Build)
        };
        if let Some(ver) = clean_exe_version_string(&candidate, is_generic_engine) {
            return Some(ver);
        }
    }

    None
}

fn clean_exe_version_string(raw: &str, is_generic_engine: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Reject Unity engine runtime versions like "2022.3.62f3 (96770f904ca7)" or "6000.0.23f1"
    if is_unity_engine_version(trimmed) {
        return None;
    }

    // If the string is verbose like "Frostpunk2-Hotfix-CL-636634-1.6.0_hotfix_RC0",
    // try extracting a clean semantic version from inside it first.
    if trimmed.len() > 22 || trimmed.contains("-CL-") || trimmed.contains("_hotfix") {
        if let Some(extracted) = extract_version(trimmed) {
            if !is_unity_engine_version(&extracted)
                && is_meaningful_exe_version(&extracted, is_generic_engine)
            {
                return Some(extracted);
            }
        }
    }

    let normalized = trimmed.replace(',', ".").replace(' ', "");
    if is_unity_engine_version(&normalized) {
        return None;
    }
    if is_meaningful_exe_version(&normalized, is_generic_engine) {
        Some(normalize_prefixed_version(&normalized))
    } else {
        None
    }
}

fn is_unity_engine_version(s: &str) -> bool {
    static RE_UNITY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^v?(?:201\d|202\d|6000)\.\d+\.\d+[fpab]\d+").unwrap()
    });
    // Also detect Unity numeric fixed file version like 2022.3.62.xxxxx or 2021.3.x.x
    static RE_UNITY_FIXED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^v?(?:201[7-9]|202[0-5]|6000)\.[0-3]\.\d+\.\d{4,}$").unwrap()
    });
    RE_UNITY.is_match(s.trim()) || RE_UNITY_FIXED.is_match(s.trim())
}

fn format_fixed_version(major: u16, minor: u16, patch: u16, build: u16) -> String {
    if build != 0 {
        format!("{major}.{minor}.{patch}.{build}")
    } else if patch != 0 {
        format!("{major}.{minor}.{patch}")
    } else {
        format!("{major}.{minor}")
    }
}

fn is_meaningful_exe_version(v: &str, is_generic_engine: bool) -> bool {
    let trimmed = v.trim();
    if trimmed.is_empty()
        || trimmed == "0.0"
        || trimmed == "0.0.0"
        || trimmed == "0.0.0.0"
        || trimmed == "1.0.0.0"
        || trimmed == "1.0"
    {
        return false;
    }
    if is_generic_engine && (trimmed.starts_with("4.2") || trimmed.starts_with("5.")) {
        return false;
    }
    trimmed.chars().any(|c| c.is_ascii_digit())
}

fn normalize_prefixed_version(v: &str) -> String {
    let t = v.trim();
    if t.to_ascii_lowercase().starts_with("v")
        || t.to_ascii_lowercase().starts_with("build")
    {
        t.to_string()
    } else if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("v{t}")
    } else {
        t.to_string()
    }
}

/// Automatically detect well-known local patch/mod signatures inside a game directory:
/// - `Online-Fix` (`OnlineFix.ini`, `OnlineFix64.dll`, `Online-Fix.url`, folder tag)
/// - `Việt Hóa` (Vietnamese translation patches / `.pak` / folders like `VietHoa`, `GameTiengViet`, `TheGameNet`)
/// - `Modded` (`BepInEx`, `MelonLoader`, `UE4SS`, `REFramework`, `RED4ext`, `~mods`, non-empty `Mods/`, ScriptHook, SKSE, SMAPI, ReShade)
pub fn detect_game_auto_tags(dir: &Path, folder_name: &str) -> Vec<String> {
    let mut has_online_fix = false;
    let mut has_viet_hoa = false;
    let mut has_modded = false;

    let folder_lc = folder_name.to_ascii_lowercase();
    if folder_lc.contains("online-fix") || folder_lc.contains("onlinefix") {
        has_online_fix = true;
    }
    if contains_viet_hoa_marker(&folder_lc) {
        has_viet_hoa = true;
    }

    scan_auto_tag_dir(dir, 0, 2, &mut has_online_fix, &mut has_viet_hoa, &mut has_modded);

    let mut out = Vec::new();
    if has_viet_hoa {
        out.push("Việt Hóa".to_string());
    }
    if has_online_fix {
        out.push("Online-Fix".to_string());
    }
    if has_modded {
        out.push("Modded".to_string());
    }
    out
}

pub fn merge_auto_tags(existing: &mut Vec<String>, detected: &[String]) {
    for tag in detected {
        let already = existing
            .iter()
            .any(|t| normalize_tag_key(t) == normalize_tag_key(tag));
        if !already {
            existing.push(tag.clone());
        }
    }
}

fn normalize_tag_key(tag: &str) -> String {
    tag.trim()
        .to_lowercase()
        .replace("việt hóa", "viet hoa")
        .replace("việt hoá", "viet hoa")
}

fn contains_viet_hoa_marker(name_lc: &str) -> bool {
    const VH_MARKERS: &[&str] = &[
        "viethoa",
        "viet hoa",
        "viet_hoa",
        "viet-hoa",
        "việt hóa",
        "việt hoá",
        "gametiengviet",
        "viethoagame",
        "thegamenet",
        "tiengviet",
        "tieng_viet",
        "tieng-viet",
        "vietnamese_p.pak",
        "_vi_p.pak",
        "_vh_p.pak",
        "patch_vh",
        "vh_patch",
        "vietnamese_patch",
    ];
    VH_MARKERS.iter().any(|m| name_lc.contains(m))
}

fn dir_is_non_empty(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .and_then(|mut rd| rd.next())
        .is_some()
}

fn scan_auto_tag_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    has_online_fix: &mut bool,
    has_viet_hoa: &mut bool,
    has_modded: &mut bool,
) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };

    for entry in rd.flatten().take(96) {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        let Ok(ft) = entry.file_type() else {
            continue;
        };

        if ft.is_file() {
            if !*has_online_fix
                && matches!(
                    lower.as_str(),
                    "onlinefix.ini"
                        | "online-fix.ini"
                        | "onlinefix64.dll"
                        | "onlinefix.dll"
                        | "online-fix.url"
                        | "onlinefix.url"
                        | "fixrepair.exe"
                )
            {
                *has_online_fix = true;
            }
            if !*has_viet_hoa && contains_viet_hoa_marker(&lower) {
                *has_viet_hoa = true;
            }
            if !*has_modded
                && matches!(
                    lower.as_str(),
                    "scripthookv.dll"
                        | "scripthookrdr2.dll"
                        | "skse64_loader.exe"
                        | "f4se_loader.exe"
                        | "nvse_loader.exe"
                        | "stardewmoddingapi.exe"
                        | "specialk.ini"
                        | "reframework_log.txt"
                        | "reshade.ini"
                        | "doorstop_config.ini"
                        | "bepinex.cfg"
                )
            {
                *has_modded = true;
            }
        } else if ft.is_dir() {
            if !*has_viet_hoa && contains_viet_hoa_marker(&lower) {
                *has_viet_hoa = true;
            }
            if !*has_modded {
                if matches!(
                    lower.as_str(),
                    "bepinex"
                        | "melonloader"
                        | "ue4ss"
                        | "red4ext"
                        | "reframework"
                        | "~mods"
                        | "reshade-shaders"
                ) {
                    *has_modded = true;
                } else if lower == "mods" && dir_is_non_empty(&path) {
                    *has_modded = true;
                }
            }
            if depth < max_depth
                && !IGNORED_DIRS.contains(&lower.as_str())
                && !(*has_online_fix && *has_viet_hoa && *has_modded)
            {
                // Always descend into Paks / Content / Binaries / bin to find ~mods or OnlineFix.ini
                let should_descend = depth == 0
                    || matches!(
                        lower.as_str(),
                        "bin" | "binaries" | "win64" | "content" | "paks" | "r6"
                    );
                if should_descend {
                    scan_auto_tag_dir(
                        &path,
                        depth + 1,
                        max_depth,
                        has_online_fix,
                        has_viet_hoa,
                        has_modded,
                    );
                }
            }
        }
    }
}

pub fn extract_drive_label(path: &Path) -> String {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return format!("{}:", (bytes[0] as char).to_ascii_uppercase());
    }
    if s.starts_with("\\\\") {
        return "LAN".to_string();
    }
    "Local".to_string()
}

fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_temp_game_directories_and_detects_versions() {
        let tmp = std::env::temp_dir().join(format!("gamevault_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("Hades II v0.91234 [Early Access]")).unwrap();
        fs::write(
            tmp.join("Hades II v0.91234 [Early Access]").join("Hades2.exe"),
            b"stub",
        )
        .unwrap();

        fs::create_dir_all(tmp.join("Balatro")).unwrap();
        fs::write(tmp.join("Balatro").join("version.txt"), "1.0.1o\n").unwrap();
        fs::write(tmp.join("Balatro").join("Balatro.exe"), b"stub").unwrap();

        let folders = vec![ScanFolder {
            id: "f1".into(),
            path: tmp.clone(),
            label: "Test".into(),
            enabled: true,
        }];

        let out = scan_all_folders(&folders, &[], false);
        assert_eq!(out.games.len(), 2);

        let balatro = out.games.iter().find(|g| g.name == "Balatro").unwrap();
        assert_eq!(balatro.detected_version.as_deref(), Some("v1.0.1o"));
        assert_eq!(balatro.version_source, VersionSource::VersionFile);

        let hades = out.games.iter().find(|g| g.name == "Hades II").unwrap();
        assert_eq!(hades.detected_version.as_deref(), Some("v0.91234"));
        assert_eq!(hades.version_source, VersionSource::FolderName);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_unity_bundle_version_from_length_prefixed_slice() {
        let mut slice = Vec::new();
        slice.extend_from_slice(b"Farthest Frontier\0\0\0");
        slice.extend_from_slice(&3u32.to_le_bytes());
        slice.extend_from_slice(b"1.0\0");
        slice.extend_from_slice(&7u32.to_le_bytes());
        slice.extend_from_slice(b"v1.1.2a\0");
        assert_eq!(
            extract_unity_version_from_slice(&slice),
            Some("v1.1.2a".to_string())
        );
    }

    #[test]
    fn filters_unity_engine_version_and_cleans_verbose_exe_version() {
        assert_eq!(
            clean_exe_version_string("2022.3.62f3(96770f904ca7)", false),
            None
        );
        assert_eq!(
            clean_exe_version_string("Frostpunk2-Hotfix-CL-636634-1.6.0_hotfix_RC0", false),
            Some("v1.6.0".to_string())
        );
        assert_eq!(
            clean_exe_version_string("1.11.0.18", false),
            Some("v1.11.0.18".to_string())
        );
    }

    #[test]
    fn extracts_steam_appid_from_txt_and_emu_inis() {
        let tmp = std::env::temp_dir().join(format!("gamevault_steam_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        // 1. Root steam_appid.txt
        let g1 = tmp.join("Hades II");
        fs::create_dir_all(&g1).unwrap();
        fs::write(g1.join("steam_appid.txt"), "\u{feff}1145350\r\n").unwrap();
        assert_eq!(detect_steam_appid(&g1, None), Some(1145350));

        // 2. Root steam_emu.ini with inline comment
        let g2 = tmp.join("Elden Ring");
        fs::create_dir_all(&g2).unwrap();
        fs::write(
            g2.join("steam_emu.ini"),
            "[Settings]\n# comment\nAppId = 1245620 ; Elden Ring\n",
        )
        .unwrap();
        assert_eq!(detect_steam_appid(&g2, None), Some(1245620));

        // 3. Depth-1 subfolder rune.ini
        let g3 = tmp.join("Cyberpunk 2077");
        let sub = g3.join("bin");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("rune.ini"), "[Game]\nAppId=\"1091500\"\n").unwrap();
        assert_eq!(detect_steam_appid(&g3, None), Some(1091500));

        // 4. Depth-1 steam_settings/steam_appid.txt (Goldberg style)
        let g4 = tmp.join("Balatro");
        let gs = g4.join("steam_settings");
        fs::create_dir_all(&gs).unwrap();
        fs::write(gs.join("steam_appid.txt"), "2379780").unwrap();
        assert_eq!(detect_steam_appid(&g4, None), Some(2379780));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_viet_hoa_online_fix_and_modded_tags_without_false_positives() {
        let tmp = std::env::temp_dir().join(format!("gamevault_tags_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        // 1. Online-Fix + Modded (BepInEx) + Việt Hóa pak
        let g1 = tmp.join("Lethal Company");
        fs::create_dir_all(g1.join("BepInEx")).unwrap();
        fs::create_dir_all(g1.join("Content").join("Paks")).unwrap();
        fs::write(g1.join("OnlineFix.ini"), "[Main]\nRealAppId=1966720\n").unwrap();
        fs::write(
            g1.join("Content").join("Paks").join("Game_VietHoa_P.pak"),
            b"pak",
        )
        .unwrap();
        let tags1 = detect_game_auto_tags(&g1, "Lethal Company");
        assert!(tags1.contains(&"Việt Hóa".to_string()));
        assert!(tags1.contains(&"Online-Fix".to_string()));
        assert!(tags1.contains(&"Modded".to_string()));

        // 2. Clean vanilla game with an empty default Mods/ folder -> zero auto tags
        let g2 = tmp.join("Vanilla Indie");
        fs::create_dir_all(g2.join("Mods")).unwrap();
        fs::write(g2.join("Vanilla.exe"), b"exe").unwrap();
        let tags2 = detect_game_auto_tags(&g2, "Vanilla Indie");
        assert!(tags2.is_empty());

        // 3. Merge preserves user tags and avoids case/diacritic duplicate "Việt hóa"
        let mut user_tags = vec!["Việt hóa".to_string(), "Co-op".to_string()];
        merge_auto_tags(&mut user_tags, &tags1);
        assert_eq!(user_tags.len(), 4); // Việt hóa (kept), Co-op, Online-Fix, Modded

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_game_platforms_and_gog_product_id() {
        let tmp =
            std::env::temp_dir().join(format!("gamevault_platform_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        // 1. GOG with DLC info file appearing first alphabetically -> must read rootGameId (base game)
        let gog = tmp.join("Stellaris");
        fs::create_dir_all(&gog).unwrap();
        fs::write(
            gog.join("goggame-1122806862.info"),
            r#"{"gameId":"1122806862","rootGameId":"1508702879","name":"Stellaris: Leviathans Story Pack"}"#,
        )
        .unwrap();
        let (p_gog, id_gog) = detect_game_platform(&gog, None, None);
        assert_eq!(p_gog, GamePlatform::Gog);
        assert_eq!(id_gog.as_deref(), Some("1508702879"));
        assert_eq!(detect_gog_root_product_id(&gog).as_deref(), Some("1508702879"));

        // 2. Steam with bundled EOSSDK (Steam must win)
        let steam_eos = tmp.join("Hades II");
        fs::create_dir_all(&steam_eos).unwrap();
        fs::write(steam_eos.join("steam_api64.dll"), b"dll").unwrap();
        fs::write(steam_eos.join("EOSSDK-Win64-Shipping.dll"), b"dll").unwrap();
        let (p_steam, _) = detect_game_platform(&steam_eos, None, Some(1145350));
        assert_eq!(p_steam, GamePlatform::Steam);

        // 3. Epic exclusive
        let epic = tmp.join("Alan Wake 2");
        fs::create_dir_all(epic.join(".egstore")).unwrap();
        let (p_epic, _) = detect_game_platform(&epic, None, None);
        assert_eq!(p_epic, GamePlatform::Epic);

        // 4. Ubisoft
        let ubi = tmp.join("Anno 1800");
        fs::create_dir_all(&ubi).unwrap();
        fs::write(ubi.join("uplay_r2_loader64.dll"), b"dll").unwrap();
        let (p_ubi, _) = detect_game_platform(&ubi, None, None);
        assert_eq!(p_ubi, GamePlatform::Ubisoft);

        let _ = fs::remove_dir_all(&tmp);
    }
}
