#![allow(dead_code)]

use crate::cleaner;
use crate::icons;
use crate::models::{GameEntry, format_bytes};
use crate::save_manager;
use crate::scanner;
use crate::steam_art;
use crate::version::clean_game_name;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use pelite::pe32::Pe as Pe32;
use pelite::pe64::Pe as Pe64;
use pelite::{FileMap, PeFile, Wrap};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

/// Categories of artifacts discovered during a Deep Uninstall scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UninstallCategory {
    GameDirectory,
    SaveData,
    AppDataAndConfig,
    Shortcuts,
    SystemHooks,
    Registry,
    GameVaultData,
}

impl UninstallCategory {
    pub const ALL: [Self; 7] = [
        Self::GameDirectory,
        Self::SaveData,
        Self::AppDataAndConfig,
        Self::Shortcuts,
        Self::SystemHooks,
        Self::Registry,
        Self::GameVaultData,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GameDirectory => "Thư mục cài đặt game",
            Self::SaveData => "Save game & Tiến trình",
            Self::AppDataAndConfig => "Cấu hình, AppData & Cache",
            Self::Shortcuts => "Shortcut rác (Desktop & Start Menu)",
            Self::SystemHooks => "Firewall, Task, GameBar & Audio",
            Self::Registry => "Windows Registry",
            Self::GameVaultData => "Dữ liệu cache trong GameVault",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::GameDirectory => "Thư mục game",
            Self::SaveData => "Save game",
            Self::AppDataAndConfig => "AppData / Config",
            Self::Shortcuts => "Shortcuts",
            Self::SystemHooks => "Hệ thống / Firewall",
            Self::Registry => "Registry",
            Self::GameVaultData => "Cache GameVault",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallConfidence {
    /// Exact path match, PE metadata match, Steam AppID match, `.lnk` target inside game folder,
    /// Firewall/GameBar/Audio exact exe path match, or GameVault own cache.
    High,
    /// Name/heuristic match — shown clearly so the user can review before removing.
    Medium,
}

impl UninstallConfidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "Chắc chắn",
            Self::Medium => "Cần kiểm tra",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegHive {
    Hkcu,
    Hklm,
}

impl RegHive {
    pub fn short_name(self) -> &'static str {
        match self {
            Self::Hkcu => "HKCU",
            Self::Hklm => "HKLM",
        }
    }

    pub fn full_name(self) -> &'static str {
        match self {
            Self::Hkcu => "HKEY_CURRENT_USER",
            Self::Hklm => "HKEY_LOCAL_MACHINE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UninstallTarget {
    Path(PathBuf),
    RegistryKey {
        hive: RegHive,
        subkey: String,
    },
    RegistryValue {
        hive: RegHive,
        subkey: String,
        value_name: String,
    },
    /// Windows Task Scheduler task path (e.g. `\MyGameUpdater`) matched by exact `<Command>` inside `game.path`.
    ScheduledTask(String),
}

#[derive(Debug, Clone)]
pub struct UninstallItem {
    pub id: String,
    pub category: UninstallCategory,
    pub confidence: UninstallConfidence,
    pub label: String,
    pub detail: String,
    pub reason: String,
    pub target: UninstallTarget,
    pub size_bytes: u64,
    pub requires_admin: bool,
    pub default_selected: bool,
    /// When true, if deleting this target leaves its immediate parent folder/key completely empty
    /// (and not protected), GameVault will also prune that empty shell (Mole / BCU style).
    pub prune_empty_parent: bool,
}

#[derive(Debug, Clone)]
pub struct NativeUninstaller {
    pub display_name: String,
    pub command: String,
    pub source: String,
    pub registry_key: Option<(RegHive, String)>,
    pub requires_admin: bool,
}

#[derive(Debug, Clone)]
pub struct SteamInstallInfo {
    pub appid: u32,
    pub manifest_path: PathBuf,
    pub steam_uninstall_uri: String,
}

#[derive(Debug, Clone)]
pub struct RunningProcessInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct PeIdentity {
    pub company_name: Option<String>,
    pub product_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DeepUninstallPlan {
    pub game_id: String,
    pub game_name: String,
    pub game_path: PathBuf,
    pub steam_appid: Option<u32>,
    pub pe_identity: PeIdentity,
    pub steam_install: Option<SteamInstallInfo>,
    pub running_processes: Vec<RunningProcessInfo>,
    pub native_uninstaller: Option<NativeUninstaller>,
    pub items: Vec<UninstallItem>,
    pub total_bytes: u64,
    pub scanned_ms: u64,
}

impl DeepUninstallPlan {
    pub fn default_selected_ids(&self) -> HashSet<String> {
        self.items
            .iter()
            .filter(|item| item.default_selected)
            .map(|item| item.id.clone())
            .collect()
    }

    pub fn has_save_items(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.category == UninstallCategory::SaveData)
    }

    pub fn has_registry_items(&self) -> bool {
        self.items.iter().any(|item| {
            matches!(
                item.target,
                UninstallTarget::RegistryKey { .. } | UninstallTarget::RegistryValue { .. }
            )
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeleteMode {
    #[default]
    Permanent,
    RecycleBin,
}

impl DeleteMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Permanent => "Xóa vĩnh viễn (Sạch 100%)",
            Self::RecycleBin => "Đưa vào Thùng rác (Khôi phục được)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UninstallOptions {
    pub selected_item_ids: HashSet<String>,
    pub delete_mode: DeleteMode,
    pub run_native_uninstaller: bool,
    pub backup_saves_before_delete: bool,
    pub backup_registry_before_delete: bool,
    pub kill_running_processes: bool,
    pub remove_from_library: bool,
    /// Mole-style simulation mode: walks every step and validates safety without deleting anything.
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub enum UninstallStage {
    KillingProcesses,
    BackingUpSaves,
    BackingUpRegistry,
    RunningNativeUninstaller,
    CleaningItem {
        index: usize,
        total: usize,
        label: String,
        category: UninstallCategory,
    },
    ElevatingAdminCleanup {
        count: usize,
    },
    PruningEmptyShells,
    Finalizing,
}

#[derive(Debug, Clone)]
pub struct UninstallProgress {
    pub stage: UninstallStage,
    pub completed_items: usize,
    pub total_items: usize,
    pub freed_bytes: u64,
    pub percent: f32,
    pub log_line: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ItemExecutionResult {
    pub item_id: String,
    pub label: String,
    pub category: UninstallCategory,
    pub success: bool,
    pub skipped_already_gone: bool,
    pub freed_bytes: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UninstallReport {
    pub game_id: String,
    pub game_name: String,
    pub dry_run: bool,
    pub deleted_count: usize,
    pub skipped_count: usize,
    pub failed_count: usize,
    pub pruned_empty_parents: usize,
    pub freed_bytes: u64,
    pub saved_backup_paths: Vec<PathBuf>,
    pub registry_backup_path: Option<PathBuf>,
    pub native_uninstaller_ran: bool,
    pub admin_elevation_used: bool,
    pub results: Vec<ItemExecutionResult>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
struct SystemScanRoots {
    roaming_appdata: Option<PathBuf>,
    local_appdata: Option<PathBuf>,
    locallow_appdata: Option<PathBuf>,
    program_data: Option<PathBuf>,
    user_profile: Option<PathBuf>,
    documents_dirs: Vec<PathBuf>,
    public_documents: Vec<PathBuf>,
    desktop_dirs: Vec<(PathBuf, bool)>,
    start_menu_dirs: Vec<(PathBuf, bool)>,
    temp_dir: Option<PathBuf>,
    steam_userdata_dir: Option<PathBuf>,
    windows_tasks_dir: Option<PathBuf>,
}

impl SystemScanRoots {
    fn from_system() -> Self {
        let roaming_appdata =
            dirs::config_dir().or_else(|| std::env::var_os("APPDATA").map(PathBuf::from));
        let local_appdata =
            dirs::data_local_dir().or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from));
        let user_profile =
            dirs::home_dir().or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
        let locallow_appdata = user_profile
            .as_ref()
            .map(|h| h.join("AppData").join("LocalLow"));
        let program_data = std::env::var_os("PROGRAMDATA")
            .map(PathBuf::from)
            .or_else(|| {
                let p = PathBuf::from(r"C:\ProgramData");
                p.is_dir().then_some(p)
            });

        let mut documents_dirs = Vec::new();
        if let Some(ref home) = user_profile {
            push_unique_dir(&mut documents_dirs, home.join("Documents"));
        }
        if let Some(doc_dir) = dirs::document_dir() {
            push_unique_dir(&mut documents_dirs, doc_dir);
        }

        let mut public_documents = Vec::new();
        push_unique_dir(&mut public_documents, PathBuf::from(r"C:\Users\Public\Documents"));
        if let Some(pub_dir) = std::env::var_os("PUBLIC") {
            push_unique_dir(&mut public_documents, PathBuf::from(pub_dir).join("Documents"));
        }

        let mut desktop_dirs = Vec::new();
        if let Some(d) = dirs::desktop_dir() {
            desktop_dirs.push((d, false));
        } else if let Some(ref home) = user_profile {
            desktop_dirs.push((home.join("Desktop"), false));
        }
        if let Some(pub_dir) = std::env::var_os("PUBLIC") {
            let p = PathBuf::from(pub_dir).join("Desktop");
            if p.is_dir() {
                desktop_dirs.push((p, true));
            }
        } else {
            let p = PathBuf::from(r"C:\Users\Public\Desktop");
            if p.is_dir() {
                desktop_dirs.push((p, true));
            }
        }

        let mut start_menu_dirs = Vec::new();
        if let Some(ref roaming) = roaming_appdata {
            let p = roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if p.is_dir() {
                start_menu_dirs.push((p, false));
            }
        }
        if let Some(ref prog_data) = program_data {
            let p = prog_data
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if p.is_dir() {
                start_menu_dirs.push((p, true));
            }
        }

        let temp_dir = Some(std::env::temp_dir());

        let steam_userdata_dir = [
            PathBuf::from(r"C:\Program Files (x86)\Steam\userdata"),
            PathBuf::from(r"C:\Program Files\Steam\userdata"),
        ]
        .into_iter()
        .find(|p| p.is_dir());

        let windows_tasks_dir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32")
            .join("Tasks");
        let windows_tasks_dir = windows_tasks_dir.is_dir().then_some(windows_tasks_dir);

        Self {
            roaming_appdata,
            local_appdata,
            locallow_appdata,
            program_data,
            user_profile,
            documents_dirs,
            public_documents,
            desktop_dirs,
            start_menu_dirs,
            temp_dir,
            steam_userdata_dir,
            windows_tasks_dir,
        }
    }
}

/// Skip-list of OS/vendor folders that must never be recursively searched as publisher folders
/// or treated as game leftover directories.
const PROTECTED_TOP_DIR_NAMES: &[&str] = &[
    "microsoft",
    "windows",
    "windowsapps",
    "packages",
    "temp",
    "tmp",
    "cache",
    "caches",
    "google",
    "mozilla",
    "discord",
    "steam",
    "valve",
    "epicgameslauncher",
    "nvidia",
    "nvidia corporation",
    "amd",
    "intel",
    "gamevault",
    "programs",
    "common files",
    "internet explorer",
    "windows defender",
    "windows nt",
    "windows powershell",
    "powershell",
    "dotnet",
    "nuget",
    "npm",
    "npm-cache",
    "yarn",
    "pnpm",
    "pip",
    "cargo",
    "rustup",
    "jetbrains",
    "code",
    "vscode",
    "cursor",
    "antigravity",
    "t3",
    "github",
    "git",
    "docker",
    "adobe",
    "apple",
    "apple computer",
    "obs-studio",
    "spotify",
    "telegram desktop",
    "zalo",
    "zalopc",
    "unikey",
    "crashdumps",
    "d3dscache",
    "fontcache",
    "iconcache",
    "elevateddiagnostics",
    "squirreltemp",
    "diagnostics",
    "connecteddevicesplatform",
    "comms",
    "publishers",
    "classes",
    "policies",
    "clients",
    "registeredapplications",
    "wow6432node",
];

/// Mole-inspired collision word guard: generic tokens must NEVER trigger name-based leftover matching
/// to guarantee zero false positives on unrelated system/app folders or registry keys.
const GENERIC_COLLISION_TOKENS: &[&str] = &[
    "game",
    "games",
    "data",
    "bin",
    "binary",
    "engine",
    "unrealengine",
    "unity",
    "godot",
    "launcher",
    "setup",
    "install",
    "installer",
    "update",
    "updater",
    "client",
    "server",
    "system",
    "common",
    "shared",
    "public",
    "default",
    "windows",
    "microsoft",
    "steam",
    "valve",
    "epicgames",
    "demo",
    "test",
    "play",
    "start",
    "main",
    "files",
    "tools",
    "mods",
    "patch",
    "crack",
    "repack",
    "portable",
    "backup",
    "saves",
    "saved",
    "config",
    "settings",
    "logs",
    "cache",
    "temp",
    "redist",
    "directx",
    "audio",
    "video",
    "media",
    "assets",
    "content",
    "build",
    "release",
    "debug",
    "final",
    "edition",
    "complete",
    "deluxe",
    "ultimate",
];

const NATIVE_UNINSTALLER_NAMES: &[&str] = &[
    "unins000.exe",
    "unins001.exe",
    "unins002.exe",
    "uninstall.exe",
    "uninst.exe",
    "unsetup.exe",
    "uninstall_game.exe",
    "remove.exe",
];

/// Returns `%LOCALAPPDATA%\GameVault\uninstall_backups`.
pub fn uninstall_backups_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("uninstall_backups")
}

/// Extract PE `CompanyName` & `ProductName` from a Windows executable via `pelite`
/// (Mole-style exact binary identity evidence, filtering generic engine stubs).
pub fn read_pe_identity(exe_path: &Path) -> PeIdentity {
    let Ok(map) = FileMap::open(exe_path) else {
        return PeIdentity::default();
    };
    let Ok(pe) = PeFile::from_bytes(&map) else {
        return PeIdentity::default();
    };
    let resources = match pe {
        Wrap::T64(p) => Pe64::resources(p).ok(),
        Wrap::T32(p) => Pe32::resources(p).ok(),
    };
    let Some(res) = resources else {
        return PeIdentity::default();
    };
    let Ok(vi) = res.version_info() else {
        return PeIdentity::default();
    };

    let mut company: Option<String> = None;
    let mut product: Option<String> = None;

    for lang in vi.translation() {
        vi.strings(*lang, |k, v| {
            let val = v.trim();
            if val.is_empty() {
                return;
            }
            match k {
                "CompanyName" if company.is_none() => {
                    let tok = normalize_name_token(val);
                    if is_safe_match_token(&tok)
                        && !is_protected_top_dir(&val.to_ascii_lowercase())
                        && !tok.contains("epicgames")
                        && !tok.contains("unitytechnologies")
                        && !tok.contains("microsoftcorporation")
                    {
                        company = Some(val.to_string());
                    }
                }
                "ProductName" if product.is_none() => {
                    let tok = normalize_name_token(val);
                    if is_safe_match_token(&tok)
                        && !tok.contains("unrealengine")
                        && tok != "unity"
                        && tok != "godot"
                    {
                        product = Some(val.to_string());
                    }
                }
                _ => {}
            }
        });
    }

    PeIdentity {
        company_name: company,
        product_name: product,
    }
}

/// Build a full Deep Uninstall plan by inspecting the game directory, PE binary identity,
/// Steam library manifest, running processes, native uninstaller, save folders, AppData/Config/Cache,
/// Desktop/Start Menu shortcuts, Windows Firewall/Tasks/GameBar/Audio hooks, Registry traces,
/// and GameVault internal cache.
pub fn scan_deep_uninstall(game: &GameEntry) -> DeepUninstallPlan {
    let roots = SystemScanRoots::from_system();
    scan_deep_uninstall_with_roots(game, &roots, true)
}

fn scan_deep_uninstall_with_roots(
    game: &GameEntry,
    roots: &SystemScanRoots,
    scan_os_registry_and_procs: bool,
) -> DeepUninstallPlan {
    let started = Instant::now();
    let mut items: Vec<UninstallItem> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut seen_reg: HashSet<String> = HashSet::new();

    // Extract PE metadata identity (`CompanyName` / `ProductName`) from main .exe if present
    let pe_identity = game
        .executable
        .as_deref()
        .filter(|p| p.is_file())
        .map(read_pe_identity)
        .unwrap_or_default();

    let name_variants = build_name_variants(game, &pe_identity);
    let normalized_variants: HashSet<String> = name_variants
        .iter()
        .map(|s| normalize_name_token(s))
        .filter(|s| is_safe_match_token(s))
        .collect();

    // 1. Running processes inside game folder
    let running_processes = if scan_os_registry_and_procs {
        find_running_processes_in_dir(&game.path)
    } else {
        Vec::new()
    };

    // 2. Steam library installation awareness (Mole's package-manager hand-off principle)
    let steam_install = detect_steam_installation(game, &mut seen_paths, &mut items);

    // 3. Main game directory
    if game.path.exists() && !is_unsafe_uninstall_path(&game.path) {
        let size_bytes = game
            .size_bytes
            .filter(|&b| b > 0)
            .unwrap_or_else(|| scanner::compute_dir_size(&game.path));
        let requires_admin = path_likely_requires_admin(&game.path);
        let key = normalize_path_key(&game.path);
        seen_paths.insert(key);
        items.push(UninstallItem {
            id: make_item_id("dir", &game.path.to_string_lossy()),
            category: UninstallCategory::GameDirectory,
            confidence: UninstallConfidence::High,
            label: format!("Thư mục game: {}", game.folder_name),
            detail: game.path.to_string_lossy().into_owned(),
            reason: "Thư mục cài đặt chính của game".to_string(),
            target: UninstallTarget::Path(game.path.clone()),
            size_bytes,
            requires_admin,
            default_selected: true,
            prune_empty_parent: false,
        });
    }

    // 4. Detect local native uninstaller inside game folder
    let mut native_uninstaller = detect_local_native_uninstaller(&game.path, game.display_name());

    // 5. Save Data (user-configured save_path + save_manager + extended emulator/Steam userdata)
    let mut save_candidates: Vec<(String, PathBuf, UninstallConfidence, String)> = Vec::new();

    if let Some(ref custom_save) = game.save_path {
        if custom_save.exists() {
            save_candidates.push((
                "Thư mục Save đã cấu hình".to_string(),
                custom_save.clone(),
                UninstallConfidence::High,
                "Đường dẫn Save game đã lưu trong GameVault".to_string(),
            ));
        }
    }

    if scan_os_registry_and_procs {
        for (label, path) in save_manager::suggest_save_paths(game) {
            save_candidates.push((
                label,
                path,
                UninstallConfidence::High,
                "Phát hiện bởi Save Manager của GameVault".to_string(),
            ));
        }
    }
    collect_extended_save_paths(game, &name_variants, roots, &mut save_candidates);

    for (label, path, confidence, reason) in save_candidates {
        if !path.exists() || is_unsafe_uninstall_path(&path) || is_inside_path(&path, &game.path) {
            continue;
        }
        let key = normalize_path_key(&path);
        if !seen_paths.insert(key) {
            continue;
        }
        let size_bytes = compute_path_size(&path);
        let requires_admin = path_likely_requires_admin(&path);
        items.push(UninstallItem {
            id: make_item_id("save", &path.to_string_lossy()),
            category: UninstallCategory::SaveData,
            confidence,
            label,
            detail: path.to_string_lossy().into_owned(),
            reason,
            target: UninstallTarget::Path(path),
            size_bytes,
            requires_admin,
            default_selected: confidence == UninstallConfidence::High,
            prune_empty_parent: false,
        });
    }

    // 6. AppData / LocalLow / ProgramData / CrashDumps / Temp (using both folder names & PE identity)
    collect_appdata_and_cache_leftovers(
        game,
        &normalized_variants,
        &pe_identity,
        roots,
        &mut seen_paths,
        &mut items,
    );

    // 7. Desktop & Start Menu shortcuts pointing into game.path (or matching Steam AppID)
    collect_shortcut_leftovers(game, roots, &mut seen_paths, &mut items);

    // 8. Scheduled Tasks XML pointing into game.path (exact-evidence!)
    collect_scheduled_task_leftovers(game, roots, &mut items);

    // 9. Windows Registry traces + Firewall Rules + GameBar + Audio Mixer + Startup + App Paths
    if scan_os_registry_and_procs {
        #[cfg(windows)]
        {
            let reg_uninstaller = win_registry::scan_registry_leftovers(
                game,
                &normalized_variants,
                &pe_identity,
                &mut seen_reg,
                &mut items,
            );
            if native_uninstaller.is_none() {
                native_uninstaller = reg_uninstaller;
            }
        }
        #[cfg(not(windows))]
        {
            let _ = &mut seen_reg;
        }
    }

    // 10. GameVault internal caches (cover, banner, icon, save backups)
    collect_gamevault_internal_data(game, &mut seen_paths, &mut items);

    // Sort items cleanly by category order, then confidence (High first), then size descending
    items.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| confidence_rank(a.confidence).cmp(&confidence_rank(b.confidence)))
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.label.cmp(&b.label))
    });

    let total_bytes = items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.size_bytes));

    DeepUninstallPlan {
        game_id: game.id.clone(),
        game_name: game.display_name().to_string(),
        game_path: game.path.clone(),
        steam_appid: game.steam_appid.or(steam_install.as_ref().map(|s| s.appid)),
        pe_identity,
        steam_install,
        running_processes,
        native_uninstaller,
        items,
        total_bytes,
        scanned_ms: started.elapsed().as_millis() as u64,
    }
}

/// Detects whether `game.path` is inside a Steam `steamapps\common` library and surfaces
/// its `appmanifest_<appid>.acf`, `shadercache\<appid>`, and `compatdata\<appid>` cleanly.
fn detect_steam_installation(
    game: &GameEntry,
    seen_paths: &mut HashSet<String>,
    items: &mut Vec<UninstallItem>,
) -> Option<SteamInstallInfo> {
    let common_dir = game.path.parent()?;
    if !common_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("common"))
    {
        return None;
    }
    let steamapps_dir = common_dir.parent()?;
    if !steamapps_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
    {
        return None;
    }

    // Find matching appmanifest_*.acf either by known steam_appid or by matching `installdir`
    let mut found_manifest: Option<(u32, PathBuf)> = None;

    if let Some(appid) = game.steam_appid {
        let candidate = steamapps_dir.join(format!("appmanifest_{appid}.acf"));
        if candidate.is_file() {
            found_manifest = Some((appid, candidate));
        }
    }

    if found_manifest.is_none() {
        if let Ok(rd) = fs::read_dir(steamapps_dir) {
            for entry in rd.flatten() {
                if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                    continue;
                }
                let fname = entry.file_name().to_string_lossy().into_owned();
                let lower = fname.to_ascii_lowercase();
                if let Some(rest) = lower
                    .strip_prefix("appmanifest_")
                    .and_then(|s| s.strip_suffix(".acf"))
                {
                    if let Ok(appid) = rest.parse::<u32>() {
                        if let Ok(text) = fs::read_to_string(entry.path()) {
                            if acf_matches_installdir(&text, &game.folder_name) {
                                found_manifest = Some((appid, entry.path()));
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    let (appid, manifest_path) = found_manifest?;
    let req_admin = path_likely_requires_admin(&manifest_path);

    if seen_paths.insert(normalize_path_key(&manifest_path)) {
        let size_bytes = fs::metadata(&manifest_path).map(|m| m.len()).unwrap_or(0);
        items.push(UninstallItem {
            id: make_item_id("steam_acf", &manifest_path.to_string_lossy()),
            category: UninstallCategory::AppDataAndConfig,
            confidence: UninstallConfidence::High,
            label: format!("Steam Manifest (appmanifest_{appid}.acf)"),
            detail: manifest_path.to_string_lossy().into_owned(),
            reason: "Xóa manifest để Steam không báo game vẫn đang cài đặt (tránh ghost entry)".to_string(),
            target: UninstallTarget::Path(manifest_path.clone()),
            size_bytes,
            requires_admin: req_admin,
            default_selected: true,
            prune_empty_parent: false,
        });
    }

    let shader_dir = steamapps_dir.join("shadercache").join(appid.to_string());
    if shader_dir.is_dir() && seen_paths.insert(normalize_path_key(&shader_dir)) {
        let size_bytes = compute_path_size(&shader_dir);
        items.push(UninstallItem {
            id: make_item_id("steam_shader", &shader_dir.to_string_lossy()),
            category: UninstallCategory::AppDataAndConfig,
            confidence: UninstallConfidence::High,
            label: format!("Steam Shader Cache ({appid})"),
            detail: shader_dir.to_string_lossy().into_owned(),
            reason: format!("Bộ nhớ đệm shader Steam của AppID {appid}"),
            target: UninstallTarget::Path(shader_dir),
            size_bytes,
            requires_admin: req_admin,
            default_selected: true,
            prune_empty_parent: false,
        });
    }

    let workshop_dir = steamapps_dir
        .join("workshop")
        .join("content")
        .join(appid.to_string());
    if workshop_dir.is_dir() && seen_paths.insert(normalize_path_key(&workshop_dir)) {
        let size_bytes = compute_path_size(&workshop_dir);
        items.push(UninstallItem {
            id: make_item_id("steam_workshop", &workshop_dir.to_string_lossy()),
            category: UninstallCategory::AppDataAndConfig,
            confidence: UninstallConfidence::High,
            label: format!("Steam Workshop Mods ({appid})"),
            detail: workshop_dir.to_string_lossy().into_owned(),
            reason: format!("Mod Workshop tải từ Steam của AppID {appid}"),
            target: UninstallTarget::Path(workshop_dir),
            size_bytes,
            requires_admin: req_admin,
            default_selected: true,
            prune_empty_parent: false,
        });
    }

    Some(SteamInstallInfo {
        appid,
        manifest_path,
        steam_uninstall_uri: format!("steam://uninstall/{appid}"),
    })
}

fn acf_matches_installdir(acf_text: &str, folder_name: &str) -> bool {
    for line in acf_text.lines() {
        let trimmed = line.trim();
        if trimmed.to_ascii_lowercase().starts_with("\"installdir\"") {
            let parts: Vec<&str> = trimmed.split('"').collect();
            if parts.len() >= 4 && parts[3].eq_ignore_ascii_case(folder_name) {
                return true;
            }
        }
    }
    false
}

/// Execute a confirmed Deep Uninstall plan with live progress reporting.
pub fn execute_deep_uninstall<F>(
    plan: &DeepUninstallPlan,
    options: &UninstallOptions,
    mut on_progress: F,
) -> UninstallReport
where
    F: FnMut(UninstallProgress),
{
    let started = Instant::now();
    let selected_items: Vec<&UninstallItem> = plan
        .items
        .iter()
        .filter(|item| options.selected_item_ids.contains(&item.id))
        .collect();
    let total_items = selected_items.len();

    let mut freed_bytes = 0u64;
    let mut deleted_count = 0usize;
    let mut skipped_count = 0usize;
    let mut failed_count = 0usize;
    let mut pruned_empty_parents = 0usize;
    let mut saved_backup_paths = Vec::new();
    let mut registry_backup_path = None;
    let mut native_uninstaller_ran = false;
    let mut admin_elevation_used = false;
    let mut results: Vec<ItemExecutionResult> = Vec::with_capacity(total_items);
    let mut prune_dir_candidates: Vec<PathBuf> = Vec::new();
    let mut prune_reg_candidates: Vec<(RegHive, String)> = Vec::new();

    if options.dry_run {
        on_progress(UninstallProgress {
            stage: UninstallStage::Finalizing,
            completed_items: 0,
            total_items,
            freed_bytes: 0,
            percent: 15.0,
            log_line: Some("[DRY-RUN] Chế độ chạy thử — KHÔNG xóa bất kỳ file hay Registry nào!".to_string()),
        });
    }

    // Step 1: Terminate running processes if requested
    if options.kill_running_processes && !plan.running_processes.is_empty() {
        on_progress(UninstallProgress {
            stage: UninstallStage::KillingProcesses,
            completed_items: 0,
            total_items,
            freed_bytes: 0,
            percent: 4.0,
            log_line: Some(format!(
                "{}Đang đóng {} tiến trình game đang chạy...",
                if options.dry_run { "[DRY-RUN] " } else { "" },
                plan.running_processes.len()
            )),
        });
        if !options.dry_run {
            let killed = terminate_running_processes(&plan.running_processes);
            on_progress(UninstallProgress {
                stage: UninstallStage::KillingProcesses,
                completed_items: 0,
                total_items,
                freed_bytes: 0,
                percent: 6.0,
                log_line: Some(format!("Đã đóng {killed} tiến trình đang chạy")),
            });
        }
    }

    // Step 2: Backup save folders before deletion (if requested)
    if options.backup_saves_before_delete && !options.dry_run {
        let save_dirs: Vec<&Path> = selected_items
            .iter()
            .filter(|it| it.category == UninstallCategory::SaveData)
            .filter_map(|it| match &it.target {
                UninstallTarget::Path(p) if p.is_dir() => Some(p.as_path()),
                _ => None,
            })
            .collect();

        if !save_dirs.is_empty() {
            on_progress(UninstallProgress {
                stage: UninstallStage::BackingUpSaves,
                completed_items: 0,
                total_items,
                freed_bytes: 0,
                percent: 10.0,
                log_line: Some(format!(
                    "Đang sao lưu {} thư mục save trước khi xóa...",
                    save_dirs.len()
                )),
            });
            for dir in save_dirs {
                if let Ok(info) = save_manager::backup_save_folder(
                    &plan.game_id,
                    dir,
                    Some("pre-uninstall"),
                ) {
                    saved_backup_paths.push(info.path);
                }
            }
        }
    }

    // Step 3: Export Registry backup `.reg` before modifying Registry
    if options.backup_registry_before_delete && !options.dry_run {
        let reg_items: Vec<&UninstallItem> = selected_items
            .iter()
            .copied()
            .filter(|it| {
                matches!(
                    it.target,
                    UninstallTarget::RegistryKey { .. } | UninstallTarget::RegistryValue { .. }
                )
            })
            .collect();

        if !reg_items.is_empty() {
            on_progress(UninstallProgress {
                stage: UninstallStage::BackingUpRegistry,
                completed_items: 0,
                total_items,
                freed_bytes: 0,
                percent: 14.0,
                log_line: Some(format!(
                    "Đang sao lưu {} mục Registry ra file .reg...",
                    reg_items.len()
                )),
            });
            if let Ok(path) = export_registry_backup(&plan.game_id, &reg_items) {
                registry_backup_path = Some(path);
            }
        }
    }

    // Step 4: Run native uninstaller if requested (via ShellExecuteExW so UAC-manifested uninstallers work!)
    if options.run_native_uninstaller && !options.dry_run {
        if let Some(ref native) = plan.native_uninstaller {
            on_progress(UninstallProgress {
                stage: UninstallStage::RunningNativeUninstaller,
                completed_items: 0,
                total_items,
                freed_bytes: 0,
                percent: 18.0,
                log_line: Some(format!(
                    "Đang chạy trình gỡ cài đặt gốc: {}...",
                    native.display_name
                )),
            });
            match run_native_uninstaller_blocking(&native.command) {
                Ok(()) => {
                    native_uninstaller_ran = true;
                    on_progress(UninstallProgress {
                        stage: UninstallStage::RunningNativeUninstaller,
                        completed_items: 0,
                        total_items,
                        freed_bytes: 0,
                        percent: 20.0,
                        log_line: Some(
                            "Trình gỡ cài đặt gốc đã hoàn tất — tiếp tục dọn sạch toàn bộ tàn dư..."
                                .to_string(),
                        ),
                    });
                }
                Err(e) => {
                    on_progress(UninstallProgress {
                        stage: UninstallStage::RunningNativeUninstaller,
                        completed_items: 0,
                        total_items,
                        freed_bytes: 0,
                        percent: 20.0,
                        log_line: Some(format!(
                            "Bỏ qua trình gỡ gốc ({e}) — GameVault sẽ tự dọn sạch trực tiếp."
                        )),
                    });
                }
            }
        }
    }

    // Step 5: Delete selected items in safe order
    let mut admin_queue: Vec<&UninstallItem> = Vec::new();
    let mut processed = 0usize;

    let mut ordered_items = selected_items.clone();
    ordered_items.sort_by_key(|it| match it.category {
        UninstallCategory::Shortcuts => 0,
        UninstallCategory::SystemHooks => 1,
        UninstallCategory::Registry => 2,
        UninstallCategory::AppDataAndConfig => 3,
        UninstallCategory::SaveData => 4,
        UninstallCategory::GameDirectory => 5,
        UninstallCategory::GameVaultData => 6,
    });

    for item in ordered_items {
        processed += 1;
        let pct = if total_items == 0 {
            92.0
        } else {
            20.0 + (processed as f32 / total_items as f32) * 68.0
        };

        on_progress(UninstallProgress {
            stage: UninstallStage::CleaningItem {
                index: processed,
                total: total_items,
                label: item.label.clone(),
                category: item.category,
            },
            completed_items: processed.saturating_sub(1),
            total_items,
            freed_bytes,
            percent: pct,
            log_line: Some(format!(
                "{}Đang dọn: {}",
                if options.dry_run { "[DRY-RUN] " } else { "" },
                item.label
            )),
        });

        if options.dry_run {
            let safety_err = validate_item_safety(item).err();
            if let Some(err) = safety_err {
                failed_count += 1;
                results.push(ItemExecutionResult {
                    item_id: item.id.clone(),
                    label: item.label.clone(),
                    category: item.category,
                    success: false,
                    skipped_already_gone: false,
                    freed_bytes: 0,
                    error: Some(err),
                });
            } else {
                deleted_count += 1;
                freed_bytes = freed_bytes.saturating_add(item.size_bytes);
                results.push(ItemExecutionResult {
                    item_id: item.id.clone(),
                    label: item.label.clone(),
                    category: item.category,
                    success: true,
                    skipped_already_gone: false,
                    freed_bytes: item.size_bytes,
                    error: None,
                });
            }
            continue;
        }

        match delete_single_item(item, options.delete_mode) {
            DeleteOutcome::Deleted => {
                deleted_count += 1;
                freed_bytes = freed_bytes.saturating_add(item.size_bytes);
                record_prune_candidate(item, &mut prune_dir_candidates, &mut prune_reg_candidates);
                results.push(ItemExecutionResult {
                    item_id: item.id.clone(),
                    label: item.label.clone(),
                    category: item.category,
                    success: true,
                    skipped_already_gone: false,
                    freed_bytes: item.size_bytes,
                    error: None,
                });
            }
            DeleteOutcome::AlreadyGone => {
                skipped_count += 1;
                if native_uninstaller_ran {
                    freed_bytes = freed_bytes.saturating_add(item.size_bytes);
                }
                results.push(ItemExecutionResult {
                    item_id: item.id.clone(),
                    label: item.label.clone(),
                    category: item.category,
                    success: true,
                    skipped_already_gone: true,
                    freed_bytes: if native_uninstaller_ran {
                        item.size_bytes
                    } else {
                        0
                    },
                    error: None,
                });
            }
            DeleteOutcome::NeedsAdmin(_) => {
                admin_queue.push(item);
            }
            DeleteOutcome::Failed(err) => {
                if item.requires_admin {
                    admin_queue.push(item);
                } else {
                    failed_count += 1;
                    results.push(ItemExecutionResult {
                        item_id: item.id.clone(),
                        label: item.label.clone(),
                        category: item.category,
                        success: false,
                        skipped_already_gone: false,
                        freed_bytes: 0,
                        error: Some(err),
                    });
                }
            }
        }
    }

    // Step 6: Single batched UAC elevation if any items needed Administrator privileges
    if !admin_queue.is_empty() && !options.dry_run {
        on_progress(UninstallProgress {
            stage: UninstallStage::ElevatingAdminCleanup {
                count: admin_queue.len(),
            },
            completed_items: processed.saturating_sub(admin_queue.len()),
            total_items,
            freed_bytes,
            percent: 90.0,
            log_line: Some(format!(
                "Yêu cầu quyền Admin (UAC) để dọn {} mục hệ thống...",
                admin_queue.len()
            )),
        });

        #[cfg(windows)]
        {
            admin_elevation_used = true;
            let elevated_results = run_elevated_cleanup_batch(&admin_queue, options.delete_mode);
            for item in admin_queue {
                match elevated_results.get(&item.id) {
                    Some(Ok(())) => {
                        deleted_count += 1;
                        freed_bytes = freed_bytes.saturating_add(item.size_bytes);
                        record_prune_candidate(
                            item,
                            &mut prune_dir_candidates,
                            &mut prune_reg_candidates,
                        );
                        results.push(ItemExecutionResult {
                            item_id: item.id.clone(),
                            label: item.label.clone(),
                            category: item.category,
                            success: true,
                            skipped_already_gone: false,
                            freed_bytes: item.size_bytes,
                            error: None,
                        });
                    }
                    Some(Err(err)) => {
                        failed_count += 1;
                        results.push(ItemExecutionResult {
                            item_id: item.id.clone(),
                            label: item.label.clone(),
                            category: item.category,
                            success: false,
                            skipped_already_gone: false,
                            freed_bytes: 0,
                            error: Some(err.clone()),
                        });
                    }
                    None => {
                        failed_count += 1;
                        results.push(ItemExecutionResult {
                            item_id: item.id.clone(),
                            label: item.label.clone(),
                            category: item.category,
                            success: false,
                            skipped_already_gone: false,
                            freed_bytes: 0,
                            error: Some(
                                "Người dùng đã hủy UAC hoặc không có quyền Administrator"
                                    .to_string(),
                            ),
                        });
                    }
                }
            }
        }

        #[cfg(not(windows))]
        {
            for item in admin_queue {
                failed_count += 1;
                results.push(ItemExecutionResult {
                    item_id: item.id.clone(),
                    label: item.label.clone(),
                    category: item.category,
                    success: false,
                    skipped_already_gone: false,
                    freed_bytes: 0,
                    error: Some("Cần quyền quản trị để xóa mục này".to_string()),
                });
            }
        }
    }

    // Step 7: Prune now-empty vendor / Start Menu parent shells (Mole / BCUninstaller polish!)
    if !options.dry_run && (!prune_dir_candidates.is_empty() || !prune_reg_candidates.is_empty()) {
        on_progress(UninstallProgress {
            stage: UninstallStage::PruningEmptyShells,
            completed_items: total_items,
            total_items,
            freed_bytes,
            percent: 96.0,
            log_line: Some("Đang kiểm tra & dọn thư mục/key cha rỗng còn sót...".to_string()),
        });
        pruned_empty_parents =
            prune_empty_parents(&prune_dir_candidates, &prune_reg_candidates);
        if pruned_empty_parents > 0 {
            on_progress(UninstallProgress {
                stage: UninstallStage::PruningEmptyShells,
                completed_items: total_items,
                total_items,
                freed_bytes,
                percent: 98.0,
                log_line: Some(format!(
                    "Đã dọn gọn {pruned_empty_parents} thư mục/key cha trống rỗng."
                )),
            });
        }
    }

    on_progress(UninstallProgress {
        stage: UninstallStage::Finalizing,
        completed_items: total_items,
        total_items,
        freed_bytes,
        percent: 100.0,
        log_line: Some(if options.dry_run {
            format!(
                "[DRY-RUN] Mô phỏng xong: sẽ dọn {deleted_count} mục, giải phóng {}.",
                format_bytes(freed_bytes)
            )
        } else {
            format!(
                "Hoàn tất gỡ sạch! Đã dọn {deleted_count} mục, giải phóng {}.",
                format_bytes(freed_bytes)
            )
        }),
    });

    UninstallReport {
        game_id: plan.game_id.clone(),
        game_name: plan.game_name.clone(),
        dry_run: options.dry_run,
        deleted_count,
        skipped_count,
        failed_count,
        pruned_empty_parents,
        freed_bytes,
        saved_backup_paths,
        registry_backup_path,
        native_uninstaller_ran,
        admin_elevation_used,
        results,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

fn validate_item_safety(item: &UninstallItem) -> Result<(), String> {
    match &item.target {
        UninstallTarget::Path(p) => {
            if is_unsafe_uninstall_path(p) {
                Err(format!("Đường dẫn hệ thống được bảo vệ: {}", p.display()))
            } else {
                Ok(())
            }
        }
        UninstallTarget::RegistryKey { hive, subkey } => {
            if is_unsafe_registry_subkey(subkey) {
                Err(format!(
                    "Registry key hệ thống được bảo vệ: {}\\{subkey}",
                    hive.short_name()
                ))
            } else {
                Ok(())
            }
        }
        UninstallTarget::RegistryValue { .. } | UninstallTarget::ScheduledTask(_) => Ok(()),
    }
}

fn record_prune_candidate(
    item: &UninstallItem,
    dir_out: &mut Vec<PathBuf>,
    reg_out: &mut Vec<(RegHive, String)>,
) {
    if !item.prune_empty_parent {
        return;
    }
    match &item.target {
        UninstallTarget::Path(p) => {
            if let Some(parent) = p.parent() {
                dir_out.push(parent.to_path_buf());
            }
        }
        UninstallTarget::RegistryKey { hive, subkey } => {
            if let Some((parent, _)) = subkey.rsplit_once('\\') {
                reg_out.push((*hive, parent.to_string()));
            }
        }
        _ => {}
    }
}

fn prune_empty_parents(dirs: &[PathBuf], reg_keys: &[(RegHive, String)]) -> usize {
    let mut pruned = 0usize;
    let mut seen_dirs = HashSet::new();

    for dir in dirs {
        let key = normalize_path_key(dir);
        if !seen_dirs.insert(key) {
            continue;
        }
        if is_unsafe_uninstall_path(dir) || !dir.is_dir() {
            continue;
        }
        if let Ok(mut rd) = fs::read_dir(dir) {
            if rd.next().is_none() && fs::remove_dir(dir).is_ok() {
                pruned += 1;
            }
        }
    }

    #[cfg(windows)]
    {
        let mut seen_reg = HashSet::new();
        for (hive, subkey) in reg_keys {
            let key = format!("{:?}:{subkey}", hive).to_ascii_lowercase();
            if !seen_reg.insert(key) || is_unsafe_registry_subkey(subkey) {
                continue;
            }
            if win_registry::is_key_completely_empty(*hive, subkey)
                && win_registry::delete_registry_key(*hive, subkey).is_ok_and(|d| d)
            {
                pruned += 1;
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = reg_keys;
    }

    pruned
}

enum DeleteOutcome {
    Deleted,
    AlreadyGone,
    NeedsAdmin(String),
    Failed(String),
}

fn delete_single_item(item: &UninstallItem, mode: DeleteMode) -> DeleteOutcome {
    match &item.target {
        UninstallTarget::Path(path) => {
            if is_unsafe_uninstall_path(path) {
                return DeleteOutcome::Failed(format!(
                    "Từ chối xóa đường dẫn hệ thống được bảo vệ: {}",
                    path.display()
                ));
            }
            if !path.exists() && fs::symlink_metadata(path).is_err() {
                return DeleteOutcome::AlreadyGone;
            }
            match mode {
                DeleteMode::RecycleBin => match cleaner::move_to_recycle_bin(path) {
                    Ok(()) => DeleteOutcome::Deleted,
                    Err(e) => {
                        let msg = e.to_string();
                        if item.requires_admin || is_access_denied_msg(&msg) {
                            DeleteOutcome::NeedsAdmin(msg)
                        } else {
                            DeleteOutcome::Failed(msg)
                        }
                    }
                },
                DeleteMode::Permanent => match remove_path_permanently(path) {
                    Ok(()) => DeleteOutcome::Deleted,
                    Err(e) => {
                        let msg = e.to_string();
                        if item.requires_admin || is_access_denied_msg(&msg) {
                            DeleteOutcome::NeedsAdmin(msg)
                        } else {
                            DeleteOutcome::Failed(msg)
                        }
                    }
                },
            }
        }
        UninstallTarget::RegistryKey { hive, subkey } => {
            if is_unsafe_registry_subkey(subkey) {
                return DeleteOutcome::Failed(format!(
                    "Từ chối xóa Registry key hệ thống: {}\\{subkey}",
                    hive.short_name()
                ));
            }
            #[cfg(windows)]
            {
                match win_registry::delete_registry_key(*hive, subkey) {
                    Ok(true) => DeleteOutcome::Deleted,
                    Ok(false) => DeleteOutcome::AlreadyGone,
                    Err(err) if is_access_denied_msg(&err) => DeleteOutcome::NeedsAdmin(err),
                    Err(err) => DeleteOutcome::Failed(err),
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (hive, subkey);
                DeleteOutcome::AlreadyGone
            }
        }
        UninstallTarget::RegistryValue {
            hive,
            subkey,
            value_name,
        } => {
            #[cfg(windows)]
            {
                match win_registry::delete_registry_value(*hive, subkey, value_name) {
                    Ok(true) => DeleteOutcome::Deleted,
                    Ok(false) => DeleteOutcome::AlreadyGone,
                    Err(err) if is_access_denied_msg(&err) => DeleteOutcome::NeedsAdmin(err),
                    Err(err) => DeleteOutcome::Failed(err),
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (hive, subkey, value_name);
                DeleteOutcome::AlreadyGone
            }
        }
        UninstallTarget::ScheduledTask(task_name) => {
            #[cfg(windows)]
            {
                let output = hidden_command("schtasks.exe")
                    .args(["/Delete", "/TN", task_name, "/F"])
                    .output();
                match output {
                    Ok(o) if o.status.success() => DeleteOutcome::Deleted,
                    Ok(o) => {
                        let stderr = String::from_utf8_lossy(&o.stderr).to_string();
                        let low = stderr.to_ascii_lowercase();
                        if low.contains("cannot find") || low.contains("does not exist") {
                            DeleteOutcome::AlreadyGone
                        } else if low.contains("access is denied") || item.requires_admin {
                            DeleteOutcome::NeedsAdmin(stderr)
                        } else {
                            DeleteOutcome::Failed(stderr)
                        }
                    }
                    Err(e) => DeleteOutcome::Failed(e.to_string()),
                }
            }
            #[cfg(not(windows))]
            {
                let _ = task_name;
                DeleteOutcome::AlreadyGone
            }
        }
    }
}

/// Converts a Windows absolute path to an extended-length `\\?\` path when needed
/// so removing deeply nested (>260 char) modded/Unreal game trees never fails.
#[cfg(windows)]
fn to_extended_length_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        return path.to_path_buf();
    }
    let abs = if path.is_absolute() {
        normalize_lexical(path)
    } else if let Ok(cwd) = std::env::current_dir() {
        normalize_lexical(&cwd.join(path))
    } else {
        return path.to_path_buf();
    };
    let abs_str = abs.to_string_lossy().replace('/', "\\");
    if let Some(unc_rest) = abs_str.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{unc_rest}"))
    } else if abs_str.len() >= 2 && abs_str.as_bytes()[1] == b':' {
        PathBuf::from(format!(r"\\?\{abs_str}"))
    } else {
        abs
    }
}

/// Permanently deletes a file or directory, clearing read-only attributes and supporting >260 char Windows paths.
pub fn remove_path_permanently(path: &Path) -> Result<()> {
    if is_unsafe_uninstall_path(path) {
        bail!(
            "Từ chối xóa đường dẫn gốc hoặc thư mục hệ thống: {}",
            path.display()
        );
    }

    #[cfg(windows)]
    let target = to_extended_length_path(path);
    #[cfg(not(windows))]
    let target = path.to_path_buf();

    let meta = match fs::symlink_metadata(&target) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(e)
                .with_context(|| format!("Không thể đọc metadata: {}", path.display()));
        }
    };

    if meta.is_dir() && !meta.file_type().is_symlink() {
        clear_readonly_recursive(&target);
        fs::remove_dir_all(&target)
            .with_context(|| format!("Không thể xóa thư mục: {}", path.display()))?;
    } else {
        clear_readonly_single(&target);
        fs::remove_file(&target)
            .with_context(|| format!("Không thể xóa file: {}", path.display()))?;
    }
    Ok(())
}

fn clear_readonly_single(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn clear_readonly_recursive(dir: &Path) {
    clear_readonly_single(dir);
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_symlink() {
                clear_readonly_single(&path);
            } else if ft.is_dir() {
                clear_readonly_recursive(&path);
            } else {
                clear_readonly_single(&path);
            }
        }
    }
}

fn detect_local_native_uninstaller(
    game_dir: &Path,
    display_name: &str,
) -> Option<NativeUninstaller> {
    if !game_dir.is_dir() {
        return None;
    }

    for candidate in NATIVE_UNINSTALLER_NAMES {
        let p = game_dir.join(candidate);
        if p.is_file() {
            return Some(NativeUninstaller {
                display_name: format!("{display_name} ({candidate})"),
                command: format!("\"{}\"", p.display()),
                source: "Trong thư mục game".to_string(),
                registry_key: None,
                requires_admin: path_likely_requires_admin(&p),
            });
        }
    }

    if let Ok(rd) = fs::read_dir(game_dir) {
        for entry in rd.flatten() {
            if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".exe")
                && (name.starts_with("unins") || name.contains("uninstall"))
            {
                let p = entry.path();
                return Some(NativeUninstaller {
                    display_name: format!(
                        "{display_name} ({})",
                        entry.file_name().to_string_lossy()
                    ),
                    command: format!("\"{}\"", p.display()),
                    source: "Trong thư mục game".to_string(),
                    registry_key: None,
                    requires_admin: path_likely_requires_admin(&p),
                });
            }
        }
    }

    None
}

fn collect_extended_save_paths(
    game: &GameEntry,
    name_variants: &[String],
    roots: &SystemScanRoots,
    out: &mut Vec<(String, PathBuf, UninstallConfidence, String)>,
) {
    // 1. Steam AppID based saves (emulators & Steam userdata)
    if let Some(appid) = game.steam_appid {
        let id = appid.to_string();

        for pub_docs in &roots.public_documents {
            let emu_dirs = [
                ("Steam RUNE (Public)", pub_docs.join("Steam").join("RUNE").join(&id)),
                ("Steam CODEX (Public)", pub_docs.join("Steam").join("CODEX").join(&id)),
                ("Steam EMPRESS (Public)", pub_docs.join("Steam").join("EMPRESS").join(&id)),
                ("Steam TENOKE (Public)", pub_docs.join("Steam").join("TENOKE").join(&id)),
                ("Steam FLT (Public)", pub_docs.join("Steam").join("FLT").join(&id)),
                ("OnlineFix (Public)", pub_docs.join("OnlineFix").join(&id)),
                ("EMPRESS Saves (Public)", pub_docs.join("EMPRESS").join(&id)),
            ];
            for (label, path) in emu_dirs {
                if path.is_dir() {
                    out.push((
                        label.to_string(),
                        path,
                        UninstallConfidence::High,
                        format!("Khớp chính xác Steam AppID {id}"),
                    ));
                }
            }
        }

        if let Some(ref roaming) = roots.roaming_appdata {
            let emu_roaming = [
                ("Goldberg SteamEmu", roaming.join("Goldberg SteamEmu Saves").join(&id)),
                ("GSE Saves", roaming.join("GSE Saves").join(&id)),
                ("Steam CODEX (AppData)", roaming.join("Steam").join("CODEX").join(&id)),
                ("SmartSteamEmu", roaming.join("SmartSteamEmu").join(&id)),
                ("EMPRESS Saves (AppData)", roaming.join("EMPRESS").join(&id)),
                ("FLT Saves", roaming.join("FLT").join(&id)),
            ];
            for (label, path) in emu_roaming {
                if path.is_dir() {
                    out.push((
                        label.to_string(),
                        path,
                        UninstallConfidence::High,
                        format!("Khớp chính xác Steam AppID {id}"),
                    ));
                }
            }
        }

        if let Some(ref userdata) = roots.steam_userdata_dir {
            if let Ok(rd) = fs::read_dir(userdata) {
                for user_entry in rd.flatten() {
                    if !user_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                        continue;
                    }
                    let app_save = user_entry.path().join(&id);
                    if app_save.is_dir() {
                        out.push((
                            format!("Steam Userdata ({id})"),
                            app_save,
                            UninstallConfidence::High,
                            format!("Thư mục Steam userdata khớp chính xác AppID {id}"),
                        ));
                    }
                }
            }
        }
    }

    // 2. Documents / My Games / Saved Games name matches (guarded by collision blocklist)
    for name in name_variants {
        if !is_safe_match_token(&normalize_name_token(name)) {
            continue;
        }
        for docs in &roots.documents_dirs {
            let my_games = docs.join("My Games").join(name);
            if my_games.is_dir() {
                out.push((
                    format!("Documents\\My Games\\{name}"),
                    my_games,
                    UninstallConfidence::High,
                    "Thư mục save chuẩn trong Documents\\My Games".to_string(),
                ));
            }
            let direct_doc = docs.join(name);
            if direct_doc.is_dir() {
                out.push((
                    format!("Documents\\{name}"),
                    direct_doc,
                    UninstallConfidence::High,
                    "Thư mục save/cấu hình trong Documents".to_string(),
                ));
            }
        }
        if let Some(ref home) = roots.user_profile {
            let sg = home.join("Saved Games").join(name);
            if sg.is_dir() {
                out.push((
                    format!("Saved Games\\{name}"),
                    sg,
                    UninstallConfidence::High,
                    "Thư mục save trong Windows Saved Games".to_string(),
                ));
            }
        }
    }
}

fn collect_appdata_and_cache_leftovers(
    game: &GameEntry,
    normalized_variants: &HashSet<String>,
    pe_identity: &PeIdentity,
    roots: &SystemScanRoots,
    seen_paths: &mut HashSet<String>,
    items: &mut Vec<UninstallItem>,
) {
    let pe_company_tok = pe_identity
        .company_name
        .as_deref()
        .map(normalize_name_token)
        .filter(|t| is_safe_match_token(t));
    let pe_product_tok = pe_identity
        .product_name
        .as_deref()
        .map(normalize_name_token)
        .filter(|t| is_safe_match_token(t));

    let search_bases: Vec<(&str, Option<&PathBuf>, bool, bool)> = vec![
        ("AppData\\Local", roots.local_appdata.as_ref(), false, true),
        ("AppData\\LocalLow", roots.locallow_appdata.as_ref(), false, true),
        ("AppData\\Roaming", roots.roaming_appdata.as_ref(), false, true),
        ("ProgramData", roots.program_data.as_ref(), true, false),
        ("Temp", roots.temp_dir.as_ref(), false, false),
    ];

    for (base_label, base_opt, requires_admin, scan_depth_2) in search_bases {
        let Some(base_dir) = base_opt else {
            continue;
        };
        if !base_dir.is_dir() {
            continue;
        }
        let Ok(rd) = fs::read_dir(base_dir) else {
            continue;
        };

        for entry in rd.flatten() {
            if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let dir_lower = dir_name.to_ascii_lowercase();
            if is_protected_top_dir(&dir_lower) {
                continue;
            }
            let path = entry.path();
            if is_unsafe_uninstall_path(&path) || is_inside_path(&path, &game.path) {
                continue;
            }

            let token = normalize_name_token(&dir_name);
            if is_safe_match_token(&token) && normalized_variants.contains(&token) {
                let key = normalize_path_key(&path);
                if seen_paths.insert(key) {
                    let size_bytes = compute_path_size(&path);
                    let via_pe = pe_product_tok.as_deref() == Some(token.as_str());
                    items.push(UninstallItem {
                        id: make_item_id("appdata", &path.to_string_lossy()),
                        category: UninstallCategory::AppDataAndConfig,
                        confidence: UninstallConfidence::High,
                        label: format!("{base_label}\\{dir_name}"),
                        detail: path.to_string_lossy().into_owned(),
                        reason: if via_pe {
                            format!(
                                "Khớp chính xác PE ProductName của .exe trong {base_label}"
                            )
                        } else {
                            format!("Khớp chính xác tên game trong {base_label}")
                        },
                        target: UninstallTarget::Path(path),
                        size_bytes,
                        requires_admin,
                        default_selected: true,
                        prune_empty_parent: false,
                    });
                }
                continue;
            }

            // Depth-2 scan for `<Publisher>\<GameName>` (Unity LocalLow & Unreal/AAA Local/Roaming)
            if scan_depth_2 {
                let is_pe_company = pe_company_tok.as_deref() == Some(token.as_str());
                if let Ok(sub_rd) = fs::read_dir(&path) {
                    for sub_entry in sub_rd.flatten() {
                        if !sub_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                            continue;
                        }
                        let sub_name = sub_entry.file_name().to_string_lossy().into_owned();
                        let sub_token = normalize_name_token(&sub_name);
                        let matched_name =
                            is_safe_match_token(&sub_token) && normalized_variants.contains(&sub_token);
                        if matched_name {
                            let sub_path = sub_entry.path();
                            if is_unsafe_uninstall_path(&sub_path) {
                                continue;
                            }
                            let key = normalize_path_key(&sub_path);
                            if seen_paths.insert(key) {
                                let size_bytes = compute_path_size(&sub_path);
                                items.push(UninstallItem {
                                    id: make_item_id("appdata2", &sub_path.to_string_lossy()),
                                    category: UninstallCategory::AppDataAndConfig,
                                    confidence: UninstallConfidence::High,
                                    label: format!("{base_label}\\{dir_name}\\{sub_name}"),
                                    detail: sub_path.to_string_lossy().into_owned(),
                                    reason: if is_pe_company {
                                        format!(
                                            "Khớp chính xác hãng '{dir_name}' + game từ metadata PE (.exe)"
                                        )
                                    } else {
                                        format!(
                                            "Thư mục game nằm trong thư mục hãng '{dir_name}' ({base_label})"
                                        )
                                    },
                                    target: UninstallTarget::Path(sub_path),
                                    size_bytes,
                                    requires_admin,
                                    default_selected: true,
                                    // Prune `<Publisher>` automatically if it becomes completely empty!
                                    prune_empty_parent: true,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Check `%LOCALAPPDATA%\CrashDumps` for `<exe_name>.*.dmp`
    if let (Some(local), Some(exe)) = (roots.local_appdata.as_ref(), game.executable.as_ref()) {
        if let Some(exe_name) = exe.file_name().and_then(|s| s.to_str()) {
            let exe_lower = exe_name.to_ascii_lowercase();
            let dumps_dir = local.join("CrashDumps");
            if dumps_dir.is_dir() && exe_lower.len() >= 5 {
                if let Ok(rd) = fs::read_dir(&dumps_dir) {
                    for entry in rd.flatten() {
                        if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                            continue;
                        }
                        let fname = entry.file_name().to_string_lossy().into_owned();
                        let fl = fname.to_ascii_lowercase();
                        if fl.starts_with(&exe_lower) && fl.ends_with(".dmp") {
                            let p = entry.path();
                            if seen_paths.insert(normalize_path_key(&p)) {
                                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                                items.push(UninstallItem {
                                    id: make_item_id("dmp", &p.to_string_lossy()),
                                    category: UninstallCategory::AppDataAndConfig,
                                    confidence: UninstallConfidence::High,
                                    label: format!("CrashDump: {fname}"),
                                    detail: p.to_string_lossy().into_owned(),
                                    reason: format!(
                                        "File crash dump phát sinh từ tiến trình {exe_name}"
                                    ),
                                    target: UninstallTarget::Path(p),
                                    size_bytes,
                                    requires_admin: false,
                                    default_selected: true,
                                    prune_empty_parent: false,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

fn collect_shortcut_leftovers(
    game: &GameEntry,
    roots: &SystemScanRoots,
    seen_paths: &mut HashSet<String>,
    items: &mut Vec<UninstallItem>,
) {
    let mut shortcut_roots: Vec<(PathBuf, bool, usize, &str)> = Vec::new();
    for (dir, req_admin) in &roots.desktop_dirs {
        shortcut_roots.push((dir.clone(), *req_admin, 0, "Desktop"));
    }
    for (dir, req_admin) in &roots.start_menu_dirs {
        shortcut_roots.push((dir.clone(), *req_admin, 2, "Start Menu"));
    }

    for (root_dir, req_admin, max_depth, area_label) in shortcut_roots {
        if !root_dir.is_dir() {
            continue;
        }
        scan_shortcuts_in_dir(
            game,
            &root_dir,
            0,
            max_depth,
            req_admin,
            area_label,
            seen_paths,
            items,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_shortcuts_in_dir(
    game: &GameEntry,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    req_admin: bool,
    area_label: &str,
    seen_paths: &mut HashSet<String>,
    items: &mut Vec<UninstallItem>,
) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };

    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_dir() {
            if depth < max_depth {
                scan_shortcuts_in_dir(
                    game,
                    &path,
                    depth + 1,
                    max_depth,
                    req_admin,
                    area_label,
                    seen_paths,
                    items,
                );
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        let lower = fname.to_ascii_lowercase();

        let match_reason: Option<String> = if lower.ends_with(".lnk") {
            extract_lnk_target_paths(&path).into_iter().find_map(|target| {
                if is_same_or_inside_path(&target, &game.path) {
                    Some(format!(
                        "Shortcut {area_label} trỏ trực tiếp tới {}",
                        target.display()
                    ))
                } else {
                    None
                }
            })
        } else if lower.ends_with(".url") {
            match_url_shortcut(&path, game, area_label)
        } else {
            None
        };

        if let Some(reason) = match_reason {
            if seen_paths.insert(normalize_path_key(&path)) {
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                items.push(UninstallItem {
                    id: make_item_id("lnk", &path.to_string_lossy()),
                    category: UninstallCategory::Shortcuts,
                    confidence: UninstallConfidence::High,
                    label: format!("{area_label}: {fname}"),
                    detail: path.to_string_lossy().into_owned(),
                    reason,
                    target: UninstallTarget::Path(path),
                    size_bytes,
                    requires_admin: req_admin,
                    default_selected: true,
                    // If shortcut lives inside a Start Menu subfolder (depth > 0), prune folder if empty!
                    prune_empty_parent: depth > 0,
                });
            }
        }
    }
}

/// Scans `%WINDIR%\System32\Tasks` XML definitions for Scheduled Tasks whose `<Command>`
/// points directly inside `game.path` (BCUninstaller-style exact-evidence detection!).
fn collect_scheduled_task_leftovers(
    game: &GameEntry,
    roots: &SystemScanRoots,
    items: &mut Vec<UninstallItem>,
) {
    let Some(ref tasks_root) = roots.windows_tasks_dir else {
        return;
    };
    if !tasks_root.is_dir() {
        return;
    }
    let game_path_norm = normalize_path_key(&game.path);
    if game_path_norm.is_empty() {
        return;
    }
    scan_tasks_dir_recursive(tasks_root, tasks_root, 0, &game_path_norm, items);
}

fn scan_tasks_dir_recursive(
    tasks_root: &Path,
    dir: &Path,
    depth: usize,
    game_path_norm: &str,
    items: &mut Vec<UninstallItem>,
) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            // Skip built-in Microsoft/Windows system task trees for speed & safety
            if depth == 0 && name.eq_ignore_ascii_case("Microsoft") {
                continue;
            }
            if depth < 2 {
                scan_tasks_dir_recursive(tasks_root, &path, depth + 1, game_path_norm, items);
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        // Task XML files are tiny (1-16 KB) and UTF-16LE or UTF-8
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() == 0 || meta.len() > 256 * 1024 {
            continue;
        }
        let Some(xml_text) = read_utf16_or_utf8_file(&path) else {
            continue;
        };
        if xml_command_references_game_path(&xml_text, game_path_norm) {
            if let Ok(rel) = path.strip_prefix(tasks_root) {
                let task_name = format!("\\{}", rel.to_string_lossy().replace('/', "\\"));
                items.push(UninstallItem {
                    id: make_item_id("task", &task_name),
                    category: UninstallCategory::SystemHooks,
                    confidence: UninstallConfidence::High,
                    label: format!("Scheduled Task: {name}"),
                    detail: format!("Task Scheduler -> {task_name}"),
                    reason: "Tác vụ chạy ngầm Windows Task Scheduler trỏ vào file trong thư mục game"
                        .to_string(),
                    target: UninstallTarget::ScheduledTask(task_name),
                    size_bytes: 0,
                    requires_admin: true,
                    default_selected: true,
                    prune_empty_parent: false,
                });
            }
        }
    }
}

fn xml_command_references_game_path(xml: &str, game_path_norm: &str) -> bool {
    let lower = xml.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(start_idx) = rest.find("<command>") {
        let after = &rest[start_idx + "<command>".len()..];
        if let Some(end_idx) = after.find("</command>") {
            let cmd = after[..end_idx]
                .trim()
                .trim_matches('"')
                .replace('/', "\\");
            if cmd.starts_with(game_path_norm)
                && matches!(
                    cmd.as_bytes().get(game_path_norm.len()),
                    None | Some(&b'\\')
                )
            {
                return true;
            }
            rest = &after[end_idx + "</command>".len()..];
        } else {
            break;
        }
    }
    false
}

fn read_utf16_or_utf8_file(path: &Path) -> Option<String> {
    let raw = fs::read(path).ok()?;
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else {
        Some(String::from_utf8_lossy(&raw).into_owned())
    }
}

fn match_url_shortcut(url_file: &Path, game: &GameEntry, area_label: &str) -> Option<String> {
    let text = fs::read_to_string(url_file).ok()?;
    let appid_needle = game
        .steam_appid
        .map(|id| format!("steam://rungameid/{id}"));
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(ref needle) = appid_needle {
            if lower.contains(needle) {
                return Some(format!(
                    "Shortcut {area_label} khởi chạy Steam AppID {}",
                    game.steam_appid.unwrap_or_default()
                ));
            }
        }
        if let Some(icon_val) = trimmed
            .strip_prefix("IconFile=")
            .or_else(|| trimmed.strip_prefix("iconfile="))
        {
            let p = PathBuf::from(icon_val.trim().trim_matches('"'));
            if is_same_or_inside_path(&p, &game.path) {
                return Some(format!(
                    "Shortcut {area_label} sử dụng icon từ thư mục game"
                ));
            }
        }
    }
    None
}

/// Parses a Windows `.lnk` (MS-SHLLINK) binary file in pure Rust to extract referenced
/// local target paths (from LinkInfo `LocalBasePath` / `LocalBasePathUnicode` and UTF-16/ANSI
/// embedded path strings).
pub fn extract_lnk_target_paths(lnk_path: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = fs::read(lnk_path) else {
        return Vec::new();
    };
    if bytes.len() < 76 {
        return Vec::new();
    }
    let header_size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if header_size != 0x4C {
        return Vec::new();
    }

    let flags = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let has_id_list = (flags & 0x01) != 0;
    let has_link_info = (flags & 0x02) != 0;
    let has_name = (flags & 0x04) != 0;
    let has_rel_path = (flags & 0x08) != 0;
    let has_working_dir = (flags & 0x10) != 0;
    let is_unicode = (flags & 0x80) != 0;

    let mut pos = 76usize;
    let mut found: Vec<PathBuf> = Vec::new();

    if has_id_list {
        if pos + 2 > bytes.len() {
            return found;
        }
        let id_list_size = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos = pos.saturating_add(2 + id_list_size);
    }

    if has_link_info && pos + 28 <= bytes.len() {
        let li_size = u32::from_le_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        let li_header_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let li_flags = u32::from_le_bytes([
            bytes[pos + 8],
            bytes[pos + 9],
            bytes[pos + 10],
            bytes[pos + 11],
        ]);
        let local_base_off = u32::from_le_bytes([
            bytes[pos + 16],
            bytes[pos + 17],
            bytes[pos + 18],
            bytes[pos + 19],
        ]) as usize;
        let common_suffix_off = u32::from_le_bytes([
            bytes[pos + 24],
            bytes[pos + 25],
            bytes[pos + 26],
            bytes[pos + 27],
        ]) as usize;

        if (li_flags & 0x01) != 0 && li_size >= 28 && pos + li_size <= bytes.len() {
            if li_header_size >= 0x24 && pos + 36 <= bytes.len() {
                let uni_base_off = u32::from_le_bytes([
                    bytes[pos + 28],
                    bytes[pos + 29],
                    bytes[pos + 30],
                    bytes[pos + 31],
                ]) as usize;
                let uni_suffix_off = u32::from_le_bytes([
                    bytes[pos + 32],
                    bytes[pos + 33],
                    bytes[pos + 34],
                    bytes[pos + 35],
                ]) as usize;
                if let Some(base) = read_utf16le_z(&bytes, pos + uni_base_off, pos + li_size) {
                    let suffix = read_utf16le_z(&bytes, pos + uni_suffix_off, pos + li_size)
                        .unwrap_or_default();
                    let full = combine_lnk_path(&base, &suffix);
                    if !full.is_empty() {
                        found.push(PathBuf::from(full));
                    }
                }
            }

            if let Some(base) = read_ansi_z(&bytes, pos + local_base_off, pos + li_size) {
                let suffix =
                    read_ansi_z(&bytes, pos + common_suffix_off, pos + li_size).unwrap_or_default();
                let full = combine_lnk_path(&base, &suffix);
                if !full.is_empty() {
                    found.push(PathBuf::from(full));
                }
            }
        }
        pos = pos.saturating_add(li_size);
    }

    let read_counted = |pos: &mut usize| -> Option<String> {
        if *pos + 2 > bytes.len() {
            return None;
        }
        let count = u16::from_le_bytes([bytes[*pos], bytes[*pos + 1]]) as usize;
        *pos += 2;
        if is_unicode {
            let byte_len = count.checked_mul(2)?;
            if *pos + byte_len > bytes.len() {
                return None;
            }
            let units: Vec<u16> = bytes[*pos..*pos + byte_len]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            *pos += byte_len;
            Some(String::from_utf16_lossy(&units))
        } else {
            if *pos + count > bytes.len() {
                return None;
            }
            let s = String::from_utf8_lossy(&bytes[*pos..*pos + count]).into_owned();
            *pos += count;
            Some(s)
        }
    };

    if has_name {
        let _ = read_counted(&mut pos);
    }
    let rel_path = if has_rel_path {
        read_counted(&mut pos)
    } else {
        None
    };
    let working_dir = if has_working_dir {
        read_counted(&mut pos)
    } else {
        None
    };

    if let Some(wd) = working_dir {
        let trimmed = wd.trim();
        if trimmed.len() >= 3 {
            found.push(PathBuf::from(trimmed));
        }
    }
    if let (Some(rel), Some(parent)) = (rel_path, lnk_path.parent()) {
        let trimmed = rel.trim();
        if !trimmed.is_empty() {
            found.push(normalize_lexical(&parent.join(trimmed)));
        }
    }

    found
}

fn read_ansi_z(bytes: &[u8], start: usize, limit: usize) -> Option<String> {
    if start >= limit || limit > bytes.len() {
        return None;
    }
    let slice = &bytes[start..limit];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    if end == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&slice[..end]).into_owned())
}

fn read_utf16le_z(bytes: &[u8], start: usize, limit: usize) -> Option<String> {
    if start + 2 > limit || limit > bytes.len() {
        return None;
    }
    let mut units = Vec::new();
    let mut i = start;
    while i + 2 <= limit {
        let u = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
        i += 2;
    }
    if units.is_empty() {
        return None;
    }
    Some(String::from_utf16_lossy(&units))
}

fn combine_lnk_path(base: &str, suffix: &str) -> String {
    let b = base.trim();
    let s = suffix.trim();
    if b.is_empty() {
        return String::new();
    }
    if s.is_empty() {
        return b.to_string();
    }
    if b.ends_with('\\') || s.starts_with('\\') {
        format!("{b}{s}")
    } else {
        format!("{b}\\{s}")
    }
}

fn collect_gamevault_internal_data(
    game: &GameEntry,
    seen_paths: &mut HashSet<String>,
    items: &mut Vec<UninstallItem>,
) {
    if let Some(cover) = steam_art::cached_cover_path(&game.id) {
        if seen_paths.insert(normalize_path_key(&cover)) {
            let size_bytes = fs::metadata(&cover).map(|m| m.len()).unwrap_or(0);
            items.push(UninstallItem {
                id: make_item_id("gv_cover", &cover.to_string_lossy()),
                category: UninstallCategory::GameVaultData,
                confidence: UninstallConfidence::High,
                label: "Ảnh bìa cache (Cover)".to_string(),
                detail: cover.to_string_lossy().into_owned(),
                reason: "Ảnh bìa game đã tải trong bộ nhớ đệm GameVault".to_string(),
                target: UninstallTarget::Path(cover),
                size_bytes,
                requires_admin: false,
                default_selected: true,
                prune_empty_parent: false,
            });
        }
    }

    if let Some(banner) = steam_art::cached_banner_path(&game.id) {
        if seen_paths.insert(normalize_path_key(&banner)) {
            let size_bytes = fs::metadata(&banner).map(|m| m.len()).unwrap_or(0);
            items.push(UninstallItem {
                id: make_item_id("gv_banner", &banner.to_string_lossy()),
                category: UninstallCategory::GameVaultData,
                confidence: UninstallConfidence::High,
                label: "Ảnh nền cache (Banner)".to_string(),
                detail: banner.to_string_lossy().into_owned(),
                reason: "Ảnh banner game trong bộ nhớ đệm GameVault".to_string(),
                target: UninstallTarget::Path(banner),
                size_bytes,
                requires_admin: false,
                default_selected: true,
                prune_empty_parent: false,
            });
        }
    }

    let icon_path = icons::icons_cache_dir().join(format!("{}.png", game.id));
    if icon_path.is_file() && seen_paths.insert(normalize_path_key(&icon_path)) {
        let size_bytes = fs::metadata(&icon_path).map(|m| m.len()).unwrap_or(0);
        items.push(UninstallItem {
            id: make_item_id("gv_icon", &icon_path.to_string_lossy()),
            category: UninstallCategory::GameVaultData,
            confidence: UninstallConfidence::High,
            label: "Icon cache".to_string(),
            detail: icon_path.to_string_lossy().into_owned(),
            reason: "Biểu tượng game đã trích xuất trong GameVault".to_string(),
            target: UninstallTarget::Path(icon_path),
            size_bytes,
            requires_admin: false,
            default_selected: true,
            prune_empty_parent: false,
        });
    }

    let safe_id: String = game
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !safe_id.is_empty() {
        let backup_dir = save_manager::backups_root_dir().join(&safe_id);
        if backup_dir.is_dir() && seen_paths.insert(normalize_path_key(&backup_dir)) {
            let size_bytes = compute_path_size(&backup_dir);
            items.push(UninstallItem {
                id: make_item_id("gv_saves", &backup_dir.to_string_lossy()),
                category: UninstallCategory::GameVaultData,
                confidence: UninstallConfidence::Medium,
                label: "Các bản sao lưu Save cũ trong GameVault".to_string(),
                detail: backup_dir.to_string_lossy().into_owned(),
                reason: "Mặc định bỏ chọn để giữ lại bản backup save cũ (tick nếu muốn xóa sạch 100%)".to_string(),
                target: UninstallTarget::Path(backup_dir),
                size_bytes,
                requires_admin: false,
                default_selected: false,
                prune_empty_parent: false,
            });
        }
    }
}

fn export_registry_backup(game_id: &str, reg_items: &[&UninstallItem]) -> Result<PathBuf> {
    let dir = uninstall_backups_dir();
    fs::create_dir_all(&dir)?;
    let safe_id: String = game_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    let backup_path = dir.join(format!("{safe_id}_{ts}.reg"));

    let mut content = String::from("Windows Registry Editor Version 5.00\r\n");
    content.push_str(&format!(
        "; GameVault Deep Uninstaller automatic Registry backup ({ts})\r\n\r\n"
    ));

    #[cfg(windows)]
    {
        for item in reg_items {
            match &item.target {
                UninstallTarget::RegistryKey { hive, subkey } => {
                    let full_key = format!("{}\\{subkey}", hive.full_name());
                    let tmp_part = dir.join(format!("_tmp_{safe_id}_{ts}.reg"));
                    let status = hidden_command("reg.exe")
                        .args(["export", &full_key, &tmp_part.to_string_lossy(), "/y"])
                        .status();
                    if status.is_ok_and(|s| s.success()) {
                        if let Some(text) = read_utf16_or_utf8_file(&tmp_part) {
                            for line in text.lines().skip(1) {
                                content.push_str(line);
                                content.push_str("\r\n");
                            }
                            content.push_str("\r\n");
                        }
                    }
                    let _ = fs::remove_file(&tmp_part);
                }
                UninstallTarget::RegistryValue {
                    hive,
                    subkey,
                    value_name,
                } => {
                    content.push_str(&format!("[{}\\{subkey}]\r\n", hive.full_name()));
                    if let Some(val) = win_registry::read_string_value(*hive, subkey, value_name) {
                        let escaped_name = escape_reg_str(value_name);
                        let escaped_val = escape_reg_str(&val);
                        content.push_str(&format!("\"{escaped_name}\"=\"{escaped_val}\"\r\n\r\n"));
                    } else {
                        content.push_str(&format!("; Value: {value_name}\r\n\r\n"));
                    }
                }
                UninstallTarget::Path(_) | UninstallTarget::ScheduledTask(_) => {}
            }
        }
    }

    #[cfg(not(windows))]
    {
        let _ = reg_items;
    }

    fs::write(&backup_path, content)?;
    Ok(backup_path)
}

fn escape_reg_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Splits a Windows `UninstallString` into `(executable, arguments)` handling quoted paths,
/// unquoted paths with spaces (`C:\Program Files\Game\unins000.exe /SILENT`), and `MsiExec.exe`.
pub fn split_uninstall_command(command: &str) -> Option<(String, String)> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            let exe = rest[..end_q].trim().to_string();
            let args = rest[end_q + 1..].trim().to_string();
            if !exe.is_empty() {
                return Some((exe, args));
            }
        }
    }
    // Look for `.exe` boundary to handle unquoted paths with spaces (e.g. `C:\Program Files\Foo\unins000.exe /S`)
    let lower = trimmed.to_ascii_lowercase();
    if let Some(exe_idx) = lower.find(".exe") {
        let split_at = exe_idx + 4;
        if matches!(trimmed.as_bytes().get(split_at), None | Some(&b' ') | Some(&b'\t')) {
            let exe = trimmed[..split_at].trim().to_string();
            let args = trimmed[split_at..].trim().to_string();
            return Some((exe, args));
        }
    }
    match trimmed.split_once(char::is_whitespace) {
        Some((exe, args)) => Some((exe.trim().to_string(), args.trim().to_string())),
        None => Some((trimmed.to_string(), String::new())),
    }
}

/// Launches a native Windows uninstaller using `ShellExecuteExW` (`SEE_MASK_NOCLOSEPROCESS`)
/// so UAC-manifested executables (`unins000.exe`, NSIS, MSI) prompt smoothly instead of failing
/// with `ERROR_ELEVATION_REQUIRED (740)`.
fn run_native_uninstaller_blocking(command: &str) -> Result<()> {
    let Some((exe, args)) = split_uninstall_command(command) else {
        bail!("Lệnh gỡ cài đặt trống");
    };
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        #[repr(C)]
        struct ShellExecuteInfoW {
            cb_size: u32,
            f_mask: u32,
            hwnd: *mut c_void,
            lp_verb: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show: i32,
            h_inst_app: *mut c_void,
            lp_id_list: *mut c_void,
            lp_class: *const u16,
            hkey_class: *mut c_void,
            dw_hot_key: u32,
            h_icon_or_monitor: *mut c_void,
            h_process: *mut c_void,
        }

        const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
        const SW_SHOWNORMAL: i32 = 1;

        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteExW(p_exec_info: *mut ShellExecuteInfoW) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
            fn CloseHandle(h_object: *mut c_void) -> i32;
        }

        let to_wide = |s: &str| -> Vec<u16> {
            std::ffi::OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };

        let file_w = to_wide(&exe);
        let params_w = (!args.is_empty()).then(|| to_wide(&args));

        let mut sei = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: std::ptr::null_mut(),
            lp_verb: std::ptr::null(),
            lp_file: file_w.as_ptr(),
            lp_parameters: params_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            lp_directory: std::ptr::null(),
            n_show: SW_SHOWNORMAL,
            h_inst_app: std::ptr::null_mut(),
            lp_id_list: std::ptr::null_mut(),
            lp_class: std::ptr::null(),
            hkey_class: std::ptr::null_mut(),
            dw_hot_key: 0,
            h_icon_or_monitor: std::ptr::null_mut(),
            h_process: std::ptr::null_mut(),
        };

        let ok = unsafe { ShellExecuteExW(&mut sei) };
        if ok == 0 {
            bail!("Không thể khởi chạy '{exe}' (có thể người dùng đã hủy UAC)");
        }
        if !sei.h_process.is_null() {
            unsafe {
                WaitForSingleObject(sei.h_process, 600_000);
                CloseHandle(sei.h_process);
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, args);
        Ok(())
    }
}

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Checks whether a filesystem path is protected and MUST NEVER be deleted by Deep Uninstaller.
pub fn is_unsafe_uninstall_path(path: &Path) -> bool {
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

    let mut segs: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                if segs.pop().is_none() {
                    return true;
                }
            }
            Component::Normal(seg) => {
                segs.push(seg.to_string_lossy().to_ascii_lowercase());
            }
        }
    }

    if segs.is_empty() {
        return true;
    }

    if segs.len() == 1 {
        if matches!(
            segs[0].as_str(),
            "windows"
                | "users"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "$recycle.bin"
                | "system volume information"
                | "games"
                | "steamlibrary"
        ) {
            return true;
        }
    }

    if segs[0] == "users" {
        if segs.len() <= 2 {
            return true;
        }
        if segs.len() == 3
            && matches!(
                segs[2].as_str(),
                "appdata"
                    | "documents"
                    | "desktop"
                    | "downloads"
                    | "saved games"
                    | "pictures"
                    | "videos"
                    | "music"
                    | "contacts"
                    | "favorites"
            )
        {
            return true;
        }
        if segs.len() == 4
            && segs[2] == "appdata"
            && matches!(segs[3].as_str(), "roaming" | "local" | "locallow")
        {
            return true;
        }
        if segs.len() == 4
            && segs[2] == "documents"
            && matches!(segs[3].as_str(), "my games" | "steam")
        {
            return true;
        }
        if segs.len() == 5
            && segs[2] == "appdata"
            && segs[3] == "local"
            && matches!(
                segs[4].as_str(),
                "gamevault" | "temp" | "microsoft" | "packages" | "crashdumps"
            )
        {
            return true;
        }
        if segs.len() == 5
            && segs[2] == "appdata"
            && segs[3] == "roaming"
            && matches!(
                segs[4].as_str(),
                "microsoft"
                    | "goldberg steamemu saves"
                    | "gse saves"
                    | "steam"
                    | "empress"
            )
        {
            return true;
        }
    }

    // Protect Start Menu Programs root itself (allow deleting subfolders inside Programs)
    if segs.last().map(String::as_str) == Some("programs")
        && segs.iter().any(|s| s == "start menu")
    {
        return true;
    }

    if segs.last().map(String::as_str) == Some("steam")
        || segs.last().map(String::as_str) == Some("userdata")
        || segs.last().map(String::as_str) == Some("steamapps")
        || segs.last().map(String::as_str) == Some("common")
    {
        return true;
    }

    false
}

/// Ensures we never delete broad Windows Registry parent keys.
pub fn is_unsafe_registry_subkey(subkey: &str) -> bool {
    let norm = subkey.trim().trim_matches('\\').to_ascii_lowercase();
    if norm.is_empty() {
        return true;
    }
    let parts: Vec<&str> = norm.split('\\').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return true;
    }
    if norm.ends_with("\\uninstall")
        || norm.ends_with("\\app paths")
        || norm.ends_with("\\propertystore")
        || norm.ends_with("\\children")
        || norm == "software\\microsoft"
        || norm == "software\\classes"
        || norm == "software\\policies"
        || norm == "software\\wow6432node"
        || norm == "software\\wow6432node\\microsoft"
        || norm.starts_with("system\\currentcontrolset")
        || norm.starts_with("hardware\\")
    {
        return true;
    }
    if parts[0] == "software" && parts.len() == 2 && is_protected_top_dir(parts[1]) {
        return true;
    }
    false
}

fn is_protected_top_dir(lower_name: &str) -> bool {
    PROTECTED_TOP_DIR_NAMES.contains(&lower_name)
}

/// Mole-style safety floor for name-based matching: at least 4 alphanumeric characters
/// and never a generic collision word.
pub fn is_safe_match_token(token: &str) -> bool {
    token.len() >= 4 && !GENERIC_COLLISION_TOKENS.contains(&token)
}

fn path_likely_requires_admin(path: &Path) -> bool {
    let lower = normalize_path_key(path);
    lower.contains(":\\program files\\")
        || lower.contains(":\\program files (x86)\\")
        || lower.contains(":\\programdata\\")
        || lower.contains(":\\windows\\")
        || lower.contains("\\users\\public\\desktop\\")
}

fn is_access_denied_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("access is denied")
        || lower.contains("permission denied")
        || lower.contains("os error 5")
        || lower.contains("error 5")
        || lower.contains("0x5")
        || lower.contains("không có quyền")
}

fn build_name_variants(game: &GameEntry, pe: &PeIdentity) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut raw_sources = vec![
        game.display_name().to_string(),
        clean_game_name(game.display_name()),
        clean_game_name(&game.folder_name),
        game.folder_name.clone(),
    ];
    if let Some(ref prod) = pe.product_name {
        raw_sources.push(prod.clone());
        raw_sources.push(clean_game_name(prod));
    }

    for raw in raw_sources {
        let cleaned: String = raw
            .chars()
            .map(|c| {
                if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                    || c.is_control()
                {
                    ' '
                } else {
                    c
                }
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");

        let push = |s: String, out: &mut Vec<String>, seen: &mut HashSet<String>| {
            let trimmed = s.trim().trim_matches('.').to_string();
            if trimmed.len() >= 3 && seen.insert(trimmed.to_ascii_lowercase()) {
                out.push(trimmed);
            }
        };

        push(cleaned.clone(), &mut out, &mut seen);
        let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
        push(compact, &mut out, &mut seen);
        let alnum: String = cleaned.chars().filter(|c| c.is_alphanumeric()).collect();
        push(alnum, &mut out, &mut seen);
    }

    out
}

fn normalize_name_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn confidence_rank(c: UninstallConfidence) -> u8 {
    match c {
        UninstallConfidence::High => 0,
        UninstallConfidence::Medium => 1,
    }
}

fn compute_path_size(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => scanner::compute_dir_size(path),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn push_unique_dir(list: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidate.is_dir() {
        return;
    }
    let key = normalize_path_key(&candidate);
    if !list.iter().any(|p| normalize_path_key(p) == key) {
        list.push(candidate);
    }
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
    normalize_lexical(path)
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_same_or_inside_path(candidate: &Path, root: &Path) -> bool {
    let c = normalize_path_key(candidate);
    let r = normalize_path_key(root);
    if r.is_empty() || c.is_empty() {
        return false;
    }
    c == r || (c.starts_with(&r) && c.as_bytes().get(r.len()) == Some(&b'\\'))
}

fn is_inside_path(candidate: &Path, root: &Path) -> bool {
    let c = normalize_path_key(candidate);
    let r = normalize_path_key(root);
    if r.is_empty() || c.is_empty() {
        return false;
    }
    c.starts_with(&r) && c.as_bytes().get(r.len()) == Some(&b'\\')
}

fn path_str_references_dir(raw: &str, game_path_norm: &str) -> bool {
    if game_path_norm.is_empty() {
        return false;
    }
    let low = raw.replace('/', "\\").to_ascii_lowercase();
    if let Some(pos) = low.find(game_path_norm) {
        let after = pos + game_path_norm.len();
        matches!(
            low.as_bytes().get(after),
            None | Some(&b'\\') | Some(&b'"') | Some(&b'|') | Some(&b' ') | Some(&b'.')
        )
    } else {
        false
    }
}

fn make_item_id(prefix: &str, key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in prefix
        .bytes()
        .chain(std::iter::once(b':'))
        .chain(key.to_ascii_lowercase().bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{prefix}_{h:016x}")
}

/// Find running processes whose executable image lives inside `game_dir`.
pub fn find_running_processes_in_dir(game_dir: &Path) -> Vec<RunningProcessInfo> {
    #[cfg(windows)]
    {
        win_process::find_processes_in_dir(game_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = game_dir;
        Vec::new()
    }
}

/// Terminate running game processes cleanly so their files are unlocked before deletion.
pub fn terminate_running_processes(procs: &[RunningProcessInfo]) -> usize {
    #[cfg(windows)]
    {
        win_process::terminate_processes(procs)
    }
    #[cfg(not(windows))]
    {
        let _ = procs;
        0
    }
}

#[cfg(windows)]
mod win_process {
    use super::{RunningProcessInfo, is_same_or_inside_path};
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            h_process: *mut c_void,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub fn find_processes_in_dir(game_dir: &Path) -> Vec<RunningProcessInfo> {
        let mut results = Vec::new();
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return results;
        }

        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };

        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        let my_pid = std::process::id();

        while ok != 0 {
            let pid = entry.th32_process_id;
            if pid != 0 && pid != my_pid {
                let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if !h.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    let queried =
                        unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) };
                    unsafe { CloseHandle(h) };
                    if queried != 0 && len > 0 {
                        let exe_path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                        if is_same_or_inside_path(&exe_path, game_dir) {
                            let name_end = entry
                                .sz_exe_file
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(entry.sz_exe_file.len());
                            let name = String::from_utf16_lossy(&entry.sz_exe_file[..name_end]);
                            results.push(RunningProcessInfo {
                                pid,
                                name,
                                exe_path,
                            });
                        }
                    }
                }
            }
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }

        unsafe { CloseHandle(snap) };
        results
    }

    pub fn terminate_processes(procs: &[RunningProcessInfo]) -> usize {
        let mut killed = 0usize;
        for p in procs {
            let h = unsafe { OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, p.pid) };
            if !h.is_null() {
                if unsafe { TerminateProcess(h, 1) } != 0 {
                    unsafe { WaitForSingleObject(h, 4000) };
                    killed += 1;
                }
                unsafe { CloseHandle(h) };
            }
        }
        killed
    }
}

#[cfg(windows)]
mod win_registry {
    use super::{
        NativeUninstaller, PeIdentity, RegHive, UninstallCategory, UninstallConfidence,
        UninstallItem, UninstallTarget, is_protected_top_dir, is_safe_match_token,
        is_same_or_inside_path, is_unsafe_registry_subkey, make_item_id, normalize_name_token,
        normalize_path_key, path_str_references_dir,
    };
    use crate::models::GameEntry;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    type Hkey = *mut c_void;

    const HKEY_CURRENT_USER: Hkey = 0x8000_0001usize as Hkey;
    const HKEY_LOCAL_MACHINE: Hkey = 0x8000_0002usize as Hkey;

    const KEY_READ: u32 = 0x0002_0019;
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_ALL_ACCESS: u32 = 0x000F_003F;
    const KEY_WOW64_64KEY: u32 = 0x0100;

    const ERROR_SUCCESS: i32 = 0;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_MORE_DATA: i32 = 234;
    const ERROR_NO_MORE_ITEMS: i32 = 259;

    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            hkey: Hkey,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut Hkey,
        ) -> i32;
        fn RegCloseKey(hkey: Hkey) -> i32;
        fn RegEnumKeyExW(
            hkey: Hkey,
            dw_index: u32,
            lp_name: *mut u16,
            lpcch_name: *mut u32,
            lp_reserved: *mut u32,
            lp_class: *mut u16,
            lpcch_class: *mut u32,
            lpft_last_write_time: *mut c_void,
        ) -> i32;
        fn RegEnumValueW(
            hkey: Hkey,
            dw_index: u32,
            lp_value_name: *mut u16,
            lpcch_value_name: *mut u32,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            hkey: Hkey,
            lp_value_name: *const u16,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegDeleteTreeW(hkey: Hkey, lp_sub_key: *const u16) -> i32;
        fn RegDeleteKeyExW(
            hkey: Hkey,
            lp_sub_key: *const u16,
            sam_desired: u32,
            reserved: u32,
        ) -> i32;
        fn RegDeleteValueW(hkey: Hkey, lp_value_name: *const u16) -> i32;
    }

    fn hive_handle(hive: RegHive) -> Hkey {
        match hive {
            RegHive::Hkcu => HKEY_CURRENT_USER,
            RegHive::Hklm => HKEY_LOCAL_MACHINE,
        }
    }

    fn to_wide_z(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn open_key(hive: RegHive, subkey: &str, access: u32) -> Result<Hkey, i32> {
        let wide = to_wide_z(subkey);
        let mut h: Hkey = std::ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                hive_handle(hive),
                wide.as_ptr(),
                0,
                access | KEY_WOW64_64KEY,
                &mut h,
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(h)
        } else {
            Err(rc)
        }
    }

    pub fn is_key_completely_empty(hive: RegHive, subkey: &str) -> bool {
        let Ok(h) = open_key(hive, subkey, KEY_READ) else {
            return false;
        };
        let mut kbuf = [0u16; 64];
        let mut klen = kbuf.len() as u32;
        let rc_k = unsafe {
            RegEnumKeyExW(
                h,
                0,
                kbuf.as_mut_ptr(),
                &mut klen,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        let mut vbuf = [0u16; 64];
        let mut vlen = vbuf.len() as u32;
        let rc_v = unsafe {
            RegEnumValueW(
                h,
                0,
                vbuf.as_mut_ptr(),
                &mut vlen,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        unsafe { RegCloseKey(h) };
        rc_k == ERROR_NO_MORE_ITEMS && rc_v == ERROR_NO_MORE_ITEMS
    }

    fn enum_subkeys(hive: RegHive, subkey: &str) -> Vec<String> {
        let Ok(h) = open_key(hive, subkey, KEY_READ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    h,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            idx += 1;
            if idx > 8192 {
                break;
            }
        }
        unsafe { RegCloseKey(h) };
        out
    }

    fn enum_value_names(hive: RegHive, subkey: &str) -> Vec<String> {
        let Ok(h) = open_key(hive, subkey, KEY_READ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumValueW(
                    h,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            idx += 1;
            if idx > 8192 {
                break;
            }
        }
        unsafe { RegCloseKey(h) };
        out
    }

    fn enum_string_values(hive: RegHive, subkey: &str) -> Vec<(String, String)> {
        let Ok(h) = open_key(hive, subkey, KEY_READ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 512];
            let mut name_len = name_buf.len() as u32;
            let mut val_type = 0u32;
            let mut data_buf = [0u8; 4096];
            let mut data_len = data_buf.len() as u32;
            let rc = unsafe {
                RegEnumValueW(
                    h,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    &mut val_type,
                    data_buf.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == ERROR_SUCCESS && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let units: Vec<u16> = data_buf[..data_len as usize]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                let val = String::from_utf16_lossy(&units[..end]);
                out.push((name, val));
            }
            idx += 1;
            if idx > 16384 {
                break;
            }
        }
        unsafe { RegCloseKey(h) };
        out
    }

    pub fn read_string_value(hive: RegHive, subkey: &str, value_name: &str) -> Option<String> {
        let h = open_key(hive, subkey, KEY_READ).ok()?;
        let res = read_string_value_from_handle(h, value_name);
        unsafe { RegCloseKey(h) };
        res
    }

    fn read_string_value_from_handle(h: Hkey, value_name: &str) -> Option<String> {
        let wide_name = to_wide_z(value_name);
        let mut val_type = 0u32;
        let mut byte_len = 0u32;
        let rc = unsafe {
            RegQueryValueExW(
                h,
                wide_name.as_ptr(),
                std::ptr::null_mut(),
                &mut val_type,
                std::ptr::null_mut(),
                &mut byte_len,
            )
        };
        if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
            return None;
        }
        if (val_type != REG_SZ && val_type != REG_EXPAND_SZ) || byte_len == 0 || byte_len > 65536 {
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let rc2 = unsafe {
            RegQueryValueExW(
                h,
                wide_name.as_ptr(),
                std::ptr::null_mut(),
                &mut val_type,
                buf.as_mut_ptr(),
                &mut byte_len,
            )
        };
        if rc2 != ERROR_SUCCESS {
            return None;
        }
        let units: Vec<u16> = buf[..byte_len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    pub fn delete_registry_key(hive: RegHive, subkey: &str) -> Result<bool, String> {
        if is_unsafe_registry_subkey(subkey) {
            return Err(format!(
                "Registry key được bảo vệ: {}\\{subkey}",
                hive.short_name()
            ));
        }
        let h = match open_key(hive, subkey, KEY_ALL_ACCESS) {
            Ok(h) => h,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(false),
            Err(ERROR_ACCESS_DENIED) => {
                return Err(format!(
                    "Access is denied (OS error 5) khi mở {}\\{subkey}",
                    hive.short_name()
                ));
            }
            Err(rc) => {
                return Err(format!(
                    "Không thể mở {}\\{subkey} (mã lỗi {rc})",
                    hive.short_name()
                ));
            }
        };
        let rc_tree = unsafe { RegDeleteTreeW(h, std::ptr::null()) };
        unsafe { RegCloseKey(h) };
        if rc_tree != ERROR_SUCCESS && rc_tree != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteTreeW thất bại cho {}\\{subkey} (mã lỗi {rc_tree})",
                hive.short_name()
            ));
        }

        let wide = to_wide_z(subkey);
        let rc_key =
            unsafe { RegDeleteKeyExW(hive_handle(hive), wide.as_ptr(), KEY_WOW64_64KEY, 0) };
        if rc_key == ERROR_SUCCESS || rc_key == ERROR_FILE_NOT_FOUND {
            Ok(true)
        } else if rc_key == ERROR_ACCESS_DENIED {
            Err(format!(
                "Access is denied (OS error 5) khi xóa {}\\{subkey}",
                hive.short_name()
            ))
        } else {
            Err(format!(
                "RegDeleteKeyExW thất bại cho {}\\{subkey} (mã lỗi {rc_key})",
                hive.short_name()
            ))
        }
    }

    pub fn delete_registry_value(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
    ) -> Result<bool, String> {
        let h = match open_key(hive, subkey, KEY_SET_VALUE) {
            Ok(h) => h,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(false),
            Err(ERROR_ACCESS_DENIED) => {
                return Err(format!(
                    "Access is denied (OS error 5) khi mở {}\\{subkey}",
                    hive.short_name()
                ));
            }
            Err(rc) => {
                return Err(format!(
                    "Không thể mở {}\\{subkey} (mã lỗi {rc})",
                    hive.short_name()
                ));
            }
        };
        let wide_val = to_wide_z(value_name);
        let rc = unsafe { RegDeleteValueW(h, wide_val.as_ptr()) };
        unsafe { RegCloseKey(h) };
        if rc == ERROR_SUCCESS {
            Ok(true)
        } else if rc == ERROR_FILE_NOT_FOUND {
            Ok(false)
        } else if rc == ERROR_ACCESS_DENIED {
            Err(format!(
                "Access is denied (OS error 5) khi xóa giá trị '{value_name}'"
            ))
        } else {
            Err(format!(
                "RegDeleteValueW thất bại cho '{value_name}' (mã lỗi {rc})"
            ))
        }
    }

    pub fn scan_registry_leftovers(
        game: &GameEntry,
        normalized_variants: &HashSet<String>,
        pe_identity: &PeIdentity,
        seen_reg: &mut HashSet<String>,
        items: &mut Vec<UninstallItem>,
    ) -> Option<NativeUninstaller> {
        let mut detected_uninstaller: Option<NativeUninstaller> = None;
        let game_path_norm = normalize_path_key(&game.path);
        let pe_company_tok = pe_identity
            .company_name
            .as_deref()
            .map(normalize_name_token)
            .filter(|t| is_safe_match_token(t));

        // 1. Uninstall Registry keys (HKCU, HKLM, HKLM WOW6432Node)
        let uninstall_roots = [
            (
                RegHive::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                false,
            ),
            (
                RegHive::Hklm,
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                true,
            ),
            (
                RegHive::Hklm,
                r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
                true,
            ),
        ];

        for (hive, root_subkey, req_admin) in uninstall_roots {
            for child in enum_subkeys(hive, root_subkey) {
                let full_subkey = format!("{root_subkey}\\{child}");
                let Ok(h) = open_key(hive, &full_subkey, KEY_READ) else {
                    continue;
                };
                let display_name = read_string_value_from_handle(h, "DisplayName");
                let install_loc = read_string_value_from_handle(h, "InstallLocation");
                let uninstall_str = read_string_value_from_handle(h, "UninstallString");
                let quiet_uninstall = read_string_value_from_handle(h, "QuietUninstallString");
                let display_icon = read_string_value_from_handle(h, "DisplayIcon");
                unsafe { RegCloseKey(h) };

                let loc_matches = install_loc.as_deref().is_some_and(|loc| {
                    let p = PathBuf::from(loc.trim().trim_matches('"'));
                    !loc.trim().is_empty() && is_same_or_inside_path(&p, &game.path)
                });
                let str_matches = [&uninstall_str, &quiet_uninstall, &display_icon]
                    .iter()
                    .any(|opt| {
                        opt.as_deref()
                            .is_some_and(|s| path_str_references_dir(s, &game_path_norm))
                    });
                let appid_matches = game.steam_appid.is_some_and(|id| {
                    child.eq_ignore_ascii_case(&format!("Steam App {id}"))
                });
                let name_matches = display_name.as_deref().is_some_and(|dn| {
                    let tok = normalize_name_token(dn);
                    tok.len() >= 5 && is_safe_match_token(&tok) && normalized_variants.contains(&tok)
                });

                if !(loc_matches || str_matches || appid_matches || name_matches) {
                    continue;
                }

                let confidence = if loc_matches || str_matches || appid_matches {
                    UninstallConfidence::High
                } else {
                    UninstallConfidence::Medium
                };

                if detected_uninstaller.is_none() && confidence == UninstallConfidence::High {
                    if let Some(cmd) = uninstall_str.clone().or(quiet_uninstall.clone()) {
                        let trimmed_cmd = cmd.trim();
                        if !trimmed_cmd.is_empty() {
                            detected_uninstaller = Some(NativeUninstaller {
                                display_name: display_name
                                    .clone()
                                    .unwrap_or_else(|| game.display_name().to_string()),
                                command: trimmed_cmd.to_string(),
                                source: format!("Windows Registry ({})", hive.short_name()),
                                registry_key: Some((hive, full_subkey.clone())),
                                requires_admin: req_admin,
                            });
                        }
                    }
                }

                let reg_key_id =
                    format!("{}\\{full_subkey}", hive.short_name()).to_ascii_lowercase();
                if seen_reg.insert(reg_key_id) {
                    let shown_name = display_name.unwrap_or_else(|| child.clone());
                    let reason = if loc_matches || str_matches {
                        "Entry Uninstall trỏ trực tiếp tới thư mục cài đặt game".to_string()
                    } else if appid_matches {
                        format!(
                            "Entry Steam Uninstall khớp chính xác AppID {}",
                            game.steam_appid.unwrap_or_default()
                        )
                    } else {
                        "Entry Uninstall có tên khớp với game (cần kiểm tra trước khi xóa)"
                            .to_string()
                    };

                    items.push(UninstallItem {
                        id: make_item_id("reg_uninst", &format!("{:?}:{full_subkey}", hive)),
                        category: UninstallCategory::Registry,
                        confidence,
                        label: format!("Uninstall Entry: {shown_name}"),
                        detail: format!("{}\\{full_subkey}", hive.short_name()),
                        reason,
                        target: UninstallTarget::RegistryKey {
                            hive,
                            subkey: full_subkey,
                        },
                        size_bytes: 0,
                        requires_admin: req_admin,
                        default_selected: confidence == UninstallConfidence::High,
                        prune_empty_parent: false,
                    });
                }
            }
        }

        // 2. HKCU\Software\<Game> and HKCU\Software\<Publisher>\<Game> (with empty parent pruning)
        for top in enum_subkeys(RegHive::Hkcu, "Software") {
            let top_lower = top.to_ascii_lowercase();
            if is_protected_top_dir(&top_lower) {
                continue;
            }
            let top_token = normalize_name_token(&top);
            let top_subkey = format!("Software\\{top}");
            if is_safe_match_token(&top_token) && normalized_variants.contains(&top_token) {
                if !is_unsafe_registry_subkey(&top_subkey) {
                    let id_key = format!("hkcu\\{top_subkey}").to_ascii_lowercase();
                    if seen_reg.insert(id_key) {
                        items.push(UninstallItem {
                            id: make_item_id("reg_sw", &top_subkey),
                            category: UninstallCategory::Registry,
                            confidence: UninstallConfidence::High,
                            label: format!("HKCU\\Software\\{top}"),
                            detail: format!("HKCU\\{top_subkey}"),
                            reason: "Key cấu hình của game trong HKCU\\Software".to_string(),
                            target: UninstallTarget::RegistryKey {
                                hive: RegHive::Hkcu,
                                subkey: top_subkey,
                            },
                            size_bytes: 0,
                            requires_admin: false,
                            default_selected: true,
                            prune_empty_parent: false,
                        });
                    }
                }
                continue;
            }

            let is_pe_company = pe_company_tok.as_deref() == Some(top_token.as_str());
            for child in enum_subkeys(RegHive::Hkcu, &top_subkey) {
                let child_token = normalize_name_token(&child);
                if is_safe_match_token(&child_token) && normalized_variants.contains(&child_token) {
                    let full_subkey = format!("Software\\{top}\\{child}");
                    if is_unsafe_registry_subkey(&full_subkey) {
                        continue;
                    }
                    let id_key = format!("hkcu\\{full_subkey}").to_ascii_lowercase();
                    if seen_reg.insert(id_key) {
                        items.push(UninstallItem {
                            id: make_item_id("reg_sw2", &full_subkey),
                            category: UninstallCategory::Registry,
                            confidence: UninstallConfidence::High,
                            label: format!("HKCU\\Software\\{top}\\{child}"),
                            detail: format!("HKCU\\{full_subkey}"),
                            reason: if is_pe_company {
                                format!("Khớp chính xác hãng '{top}' + game từ PE metadata")
                            } else {
                                format!("Key cấu hình game nằm trong nhánh hãng '{top}'")
                            },
                            target: UninstallTarget::RegistryKey {
                                hive: RegHive::Hkcu,
                                subkey: full_subkey,
                            },
                            size_bytes: 0,
                            requires_admin: false,
                            default_selected: true,
                            prune_empty_parent: true,
                        });
                    }
                }
            }
        }

        // 3. Per-executable path-keyed Registry values (Compatibility, MuiCache, DirectX, Explorer)
        if !game_path_norm.is_empty() {
            let value_buckets = [
                (
                    r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
                    "AppCompatFlags",
                    "Cấu hình tương thích (Compatibility) của file thực thi game",
                ),
                (
                    r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
                    "Compat Assistant",
                    "Lịch sử Compatibility Assistant của file thực thi game",
                ),
                (
                    r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache",
                    "MuiCache",
                    "Cache tên ứng dụng Windows Shell trỏ vào thư mục game",
                ),
                (
                    r"Software\Microsoft\DirectX\UserGpuPreferences",
                    "DirectX GPU Prefs",
                    "Tùy chọn GPU DirectX của file thực thi game",
                ),
                (
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppSwitched",
                    "Explorer AppSwitched",
                    "Lịch sử mở ứng dụng Windows Explorer trỏ vào thư mục game",
                ),
            ];

            for (subkey, short_bucket, reason_txt) in value_buckets {
                for val_name in enum_value_names(RegHive::Hkcu, subkey) {
                    let val_low = val_name.replace('/', "\\").to_ascii_lowercase();
                    if val_low.starts_with(&game_path_norm)
                        && matches!(
                            val_low.as_bytes().get(game_path_norm.len()),
                            None | Some(&b'\\') | Some(&b'.')
                        )
                    {
                        let dedup = format!("hkcu\\{subkey}\\{val_name}").to_ascii_lowercase();
                        if seen_reg.insert(dedup) {
                            let short_file = val_name
                                .rsplit('\\')
                                .next()
                                .unwrap_or(&val_name)
                                .to_string();
                            items.push(UninstallItem {
                                id: make_item_id("reg_val", &format!("{subkey}:{val_name}")),
                                category: UninstallCategory::Registry,
                                confidence: UninstallConfidence::High,
                                label: format!("{short_bucket}: {short_file}"),
                                detail: format!("HKCU\\{subkey} -> {val_name}"),
                                reason: reason_txt.to_string(),
                                target: UninstallTarget::RegistryValue {
                                    hive: RegHive::Hkcu,
                                    subkey: subkey.to_string(),
                                    value_name: val_name,
                                },
                                size_bytes: 0,
                                requires_admin: false,
                                default_selected: true,
                                prune_empty_parent: false,
                            });
                        }
                    }
                }
            }

            // 4. BCUninstaller-style Exact-Evidence System Hooks:
            //    a) Windows Defender Firewall Rules (`App=<inside game.path>`)
            let fw_subkey =
                r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
            for (rule_name, rule_val) in enum_string_values(RegHive::Hklm, fw_subkey) {
                if firewall_rule_references_game(&rule_val, &game_path_norm) {
                    let dedup = format!("hklm\\{fw_subkey}\\{rule_name}").to_ascii_lowercase();
                    if seen_reg.insert(dedup) {
                        let friendly = extract_firewall_rule_name(&rule_val)
                            .unwrap_or_else(|| rule_name.clone());
                        items.push(UninstallItem {
                            id: make_item_id("fw_rule", &rule_name),
                            category: UninstallCategory::SystemHooks,
                            confidence: UninstallConfidence::High,
                            label: format!("Firewall Rule: {friendly}"),
                            detail: format!("HKLM\\...\\FirewallRules -> {rule_name}"),
                            reason: "Quy tắc Windows Defender Firewall trỏ chính xác vào .exe của game"
                                .to_string(),
                            target: UninstallTarget::RegistryValue {
                                hive: RegHive::Hklm,
                                subkey: fw_subkey.to_string(),
                                value_name: rule_name,
                            },
                            size_bytes: 0,
                            requires_admin: true,
                            default_selected: true,
                            prune_empty_parent: false,
                        });
                    }
                }
            }

            //    b) Windows Xbox Game Bar / GameConfigStore (`MatchedExeFullPath` inside `game.path`)
            let gcs_root = r"System\GameConfigStore\Children";
            for child in enum_subkeys(RegHive::Hkcu, gcs_root) {
                let full_subkey = format!("{gcs_root}\\{child}");
                if let Some(matched_exe) =
                    read_string_value(RegHive::Hkcu, &full_subkey, "MatchedExeFullPath")
                {
                    let p = PathBuf::from(matched_exe.trim().trim_matches('"'));
                    if is_same_or_inside_path(&p, &game.path) {
                        let dedup = format!("hkcu\\{full_subkey}").to_ascii_lowercase();
                        if seen_reg.insert(dedup) {
                            let exe_name = p
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_else(|| child.clone());
                            items.push(UninstallItem {
                                id: make_item_id("gamebar", &full_subkey),
                                category: UninstallCategory::SystemHooks,
                                confidence: UninstallConfidence::High,
                                label: format!("Windows Game Bar: {exe_name}"),
                                detail: format!("HKCU\\{full_subkey}"),
                                reason: format!(
                                    "Cấu hình GameDVR / Fullscreen Optimization của {}",
                                    p.display()
                                ),
                                target: UninstallTarget::RegistryKey {
                                    hive: RegHive::Hkcu,
                                    subkey: full_subkey,
                                },
                                size_bytes: 0,
                                requires_admin: false,
                                default_selected: true,
                                prune_empty_parent: false,
                            });
                        }
                    }
                }
            }

            //    c) Windows Audio Mixer per-app session (`PropertyStore\*` whose default string contains `game.path`)
            let audio_root =
                r"Software\Microsoft\Internet Explorer\LowRegistry\Audio\PolicyConfig\PropertyStore";
            for child in enum_subkeys(RegHive::Hkcu, audio_root) {
                let full_subkey = format!("{audio_root}\\{child}");
                if let Some(default_val) = read_string_value(RegHive::Hkcu, &full_subkey, "") {
                    if path_str_references_dir(&default_val, &game_path_norm) {
                        let dedup = format!("hkcu\\{full_subkey}").to_ascii_lowercase();
                        if seen_reg.insert(dedup) {
                            items.push(UninstallItem {
                                id: make_item_id("audio_mix", &full_subkey),
                                category: UninstallCategory::SystemHooks,
                                confidence: UninstallConfidence::High,
                                label: format!("Volume Mixer Session: {}", game.display_name()),
                                detail: format!("HKCU\\...\\Audio\\PropertyStore\\{child}"),
                                reason: "Lịch sử cấu hình âm lượng (Volume Mixer) của file .exe game"
                                    .to_string(),
                                target: UninstallTarget::RegistryKey {
                                    hive: RegHive::Hkcu,
                                    subkey: full_subkey,
                                },
                                size_bytes: 0,
                                requires_admin: false,
                                default_selected: true,
                                prune_empty_parent: false,
                            });
                        }
                    }
                }
            }

            //    d) Startup / Autorun entries (`Run`) referencing `game.path`
            let run_roots = [
                (
                    RegHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                    false,
                ),
                (
                    RegHive::Hklm,
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                    true,
                ),
            ];
            for (hive, subkey, req_admin) in run_roots {
                for (val_name, val_data) in enum_string_values(hive, subkey) {
                    if path_str_references_dir(&val_data, &game_path_norm) {
                        let dedup = format!("{:?}\\{subkey}\\{val_name}", hive).to_ascii_lowercase();
                        if seen_reg.insert(dedup) {
                            items.push(UninstallItem {
                                id: make_item_id("autorun", &format!("{:?}:{val_name}", hive)),
                                category: UninstallCategory::SystemHooks,
                                confidence: UninstallConfidence::High,
                                label: format!("Startup Entry: {val_name}"),
                                detail: format!("{}\\{subkey} -> {val_name}", hive.short_name()),
                                reason: "Mục tự khởi động cùng Windows trỏ vào thư mục game"
                                    .to_string(),
                                target: UninstallTarget::RegistryValue {
                                    hive,
                                    subkey: subkey.to_string(),
                                    value_name: val_name,
                                },
                                size_bytes: 0,
                                requires_admin: req_admin,
                                default_selected: true,
                                prune_empty_parent: false,
                            });
                        }
                    }
                }
            }

            //    e) App Paths (`Software\Microsoft\Windows\CurrentVersion\App Paths\*`)
            let app_path_roots = [
                (
                    RegHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\App Paths",
                    false,
                ),
                (
                    RegHive::Hklm,
                    r"Software\Microsoft\Windows\CurrentVersion\App Paths",
                    true,
                ),
            ];
            for (hive, root, req_admin) in app_path_roots {
                for child in enum_subkeys(hive, root) {
                    let full_subkey = format!("{root}\\{child}");
                    let def_v = read_string_value(hive, &full_subkey, "");
                    let path_v = read_string_value(hive, &full_subkey, "Path");
                    let matched = [&def_v, &path_v].iter().any(|opt| {
                        opt.as_deref()
                            .is_some_and(|v| path_str_references_dir(v, &game_path_norm))
                    });
                    if matched {
                        let dedup = format!("{:?}\\{full_subkey}", hive).to_ascii_lowercase();
                        if seen_reg.insert(dedup) {
                            items.push(UninstallItem {
                                id: make_item_id("apppath", &format!("{:?}:{full_subkey}", hive)),
                                category: UninstallCategory::Registry,
                                confidence: UninstallConfidence::High,
                                label: format!("App Paths: {child}"),
                                detail: format!("{}\\{full_subkey}", hive.short_name()),
                                reason: "Đăng ký Windows App Path trỏ vào thư mục game".to_string(),
                                target: UninstallTarget::RegistryKey {
                                    hive,
                                    subkey: full_subkey,
                                },
                                size_bytes: 0,
                                requires_admin: req_admin,
                                default_selected: true,
                                prune_empty_parent: false,
                            });
                        }
                    }
                }
            }
        }

        detected_uninstaller
    }

    pub(super) fn firewall_rule_references_game(rule_val: &str, game_path_norm: &str) -> bool {
        for segment in rule_val.split('|') {
            if let Some(app_path) = segment
                .strip_prefix("App=")
                .or_else(|| segment.strip_prefix("app="))
            {
                let low = app_path.trim().replace('/', "\\").to_ascii_lowercase();
                if low.starts_with(game_path_norm)
                    && matches!(
                        low.as_bytes().get(game_path_norm.len()),
                        None | Some(&b'\\')
                    )
                {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn extract_firewall_rule_name(rule_val: &str) -> Option<String> {
        for segment in rule_val.split('|') {
            if let Some(name) = segment
                .strip_prefix("Name=")
                .or_else(|| segment.strip_prefix("name="))
            {
                let t = name.trim();
                if !t.is_empty() && !t.starts_with('@') {
                    return Some(t.to_string());
                }
            }
        }
        None
    }
}

#[cfg(windows)]
fn run_elevated_cleanup_batch(
    items: &[&UninstallItem],
    delete_mode: DeleteMode,
) -> HashMap<String, Result<(), String>> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut c_void,
        h_process: *mut c_void,
    }

    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SW_HIDE: i32 = 0;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteExW(p_exec_info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    let mut map: HashMap<String, Result<(), String>> = HashMap::new();
    let ts = Utc::now().timestamp_millis();
    let temp = std::env::temp_dir();
    let ps_script_path = temp.join(format!("gv_elevated_uninstall_{ts}.ps1"));
    let result_path = temp.join(format!("gv_elevated_result_{ts}.json"));

    let mut script = String::from("$ErrorActionPreference = 'Stop'\r\n$results = @{}\r\n");
    if delete_mode == DeleteMode::RecycleBin {
        script.push_str("Add-Type -AssemblyName Microsoft.VisualBasic\r\n");
    }

    for item in items {
        let id_esc = ps_single_quote(&item.id);
        match &item.target {
            UninstallTarget::Path(p) => {
                if is_unsafe_uninstall_path(p) {
                    continue;
                }
                let p_esc = ps_single_quote(&p.to_string_lossy());
                if delete_mode == DeleteMode::RecycleBin {
                    script.push_str(&format!(
                        "try {{ if (Test-Path -LiteralPath '{p_esc}' -PathType Container) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('{p_esc}', 'OnlyErrorDialogs', 'SendToRecycleBin') }} elseif (Test-Path -LiteralPath '{p_esc}' -PathType Leaf) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{p_esc}', 'OnlyErrorDialogs', 'SendToRecycleBin') }}; $results['{id_esc}'] = 'OK' }} catch {{ $results['{id_esc}'] = $_.Exception.Message }}\r\n"
                    ));
                } else {
                    script.push_str(&format!(
                        "try {{ if (Test-Path -LiteralPath '{p_esc}') {{ Remove-Item -LiteralPath '{p_esc}' -Recurse -Force }}; $results['{id_esc}'] = 'OK' }} catch {{ $results['{id_esc}'] = $_.Exception.Message }}\r\n"
                    ));
                }
            }
            UninstallTarget::RegistryKey { hive, subkey } => {
                if is_unsafe_registry_subkey(subkey) {
                    continue;
                }
                let ps_hive = match hive {
                    RegHive::Hkcu => "HKCU:",
                    RegHive::Hklm => "HKLM:",
                };
                let full_esc = ps_single_quote(&format!("{ps_hive}\\{subkey}"));
                script.push_str(&format!(
                    "try {{ if (Test-Path -LiteralPath '{full_esc}') {{ Remove-Item -LiteralPath '{full_esc}' -Recurse -Force }}; $results['{id_esc}'] = 'OK' }} catch {{ $results['{id_esc}'] = $_.Exception.Message }}\r\n"
                ));
            }
            UninstallTarget::RegistryValue {
                hive,
                subkey,
                value_name,
            } => {
                let ps_hive = match hive {
                    RegHive::Hkcu => "HKCU:",
                    RegHive::Hklm => "HKLM:",
                };
                let full_esc = ps_single_quote(&format!("{ps_hive}\\{subkey}"));
                let val_esc = ps_single_quote(value_name);
                script.push_str(&format!(
                    "try {{ if (Test-Path -LiteralPath '{full_esc}') {{ Remove-ItemProperty -LiteralPath '{full_esc}' -Name '{val_esc}' -Force -ErrorAction SilentlyContinue }}; $results['{id_esc}'] = 'OK' }} catch {{ $results['{id_esc}'] = $_.Exception.Message }}\r\n"
                ));
            }
            UninstallTarget::ScheduledTask(task_name) => {
                let tn_esc = ps_single_quote(task_name);
                script.push_str(&format!(
                    "try {{ & schtasks.exe /Delete /TN '{tn_esc}' /F | Out-Null; $results['{id_esc}'] = 'OK' }} catch {{ $results['{id_esc}'] = $_.Exception.Message }}\r\n"
                ));
            }
        }
    }

    let res_esc = ps_single_quote(&result_path.to_string_lossy());
    script.push_str(&format!(
        "$results | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath '{res_esc}' -Encoding UTF8\r\n"
    ));

    if fs::write(&ps_script_path, &script).is_err() {
        return map;
    }

    let to_wide = |s: &str| -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };

    let verb = to_wide("runas");
    let file = to_wide("powershell.exe");
    let params = to_wide(&format!(
        "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
        ps_script_path.display()
    ));

    let mut sei = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: std::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: SW_HIDE,
        h_inst_app: std::ptr::null_mut(),
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: std::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon_or_monitor: std::ptr::null_mut(),
        h_process: std::ptr::null_mut(),
    };

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok != 0 && !sei.h_process.is_null() {
        unsafe {
            WaitForSingleObject(sei.h_process, 120_000);
            CloseHandle(sei.h_process);
        }
    }

    if let Ok(raw) = fs::read_to_string(&result_path) {
        let trimmed = raw.trim_start_matches('\u{feff}');
        if let Ok(parsed) = serde_json::from_str::<HashMap<String, String>>(trimmed) {
            for (k, v) in parsed {
                if v == "OK" {
                    map.insert(k, Ok(()));
                } else {
                    map.insert(k, Err(v));
                }
            }
        }
    }

    let _ = fs::remove_file(&ps_script_path);
    let _ = fs::remove_file(&result_path);
    map
}

#[cfg(windows)]
fn ps_single_quote(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, UpdateStatus, VersionSource};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_root(label: &str) -> PathBuf {
        let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "gamevault_uninstall_test_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn make_test_game(path: PathBuf, name: &str, appid: Option<u32>) -> GameEntry {
        GameEntry {
            id: format!("test_{}", normalize_name_token(name)),
            name: name.to_string(),
            folder_name: path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| name.to_string()),
            path: path.clone(),
            scan_root: path.parent().unwrap_or(&path).to_path_buf(),
            drive: "D:".to_string(),
            executable: Some(path.join("GameMain.exe")),
            detected_version: Some("1.0.0".to_string()),
            version_source: VersionSource::Unknown,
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
            play_status: PlayStatus::default(),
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
    fn safety_guards_block_system_and_user_roots_and_collision_words() {
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\")));
        assert!(is_unsafe_uninstall_path(Path::new(r"D:\")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Windows")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Program Files")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Users\Alice")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Users\Alice\AppData\Local")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Users\Alice\Documents\My Games")));
        assert!(is_unsafe_uninstall_path(Path::new(r"C:\Users\Alice\AppData\Local\GameVault")));
        assert!(is_unsafe_uninstall_path(Path::new(
            r"C:\Users\Alice\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"
        )));
        assert!(!is_unsafe_uninstall_path(Path::new(r"D:\Games\Cyberpunk 2077")));
        assert!(!is_unsafe_uninstall_path(Path::new(
            r"C:\Users\Alice\Documents\My Games\Cyberpunk 2077"
        )));

        assert!(is_unsafe_registry_subkey(""));
        assert!(is_unsafe_registry_subkey("Software"));
        assert!(is_unsafe_registry_subkey("Software\\Microsoft"));
        assert!(is_unsafe_registry_subkey(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall"
        ));
        assert!(is_unsafe_registry_subkey(r"System\GameConfigStore\Children"));
        assert!(!is_unsafe_registry_subkey(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\EldenRing_is1"
        ));
        assert!(!is_unsafe_registry_subkey(r"Software\FromSoftware\EldenRing"));

        // Mole collision word guard
        assert!(!is_safe_match_token("game"));
        assert!(!is_safe_match_token("data"));
        assert!(!is_safe_match_token("demo"));
        assert!(!is_safe_match_token("unity"));
        assert!(!is_safe_match_token("abc"));
        assert!(is_safe_match_token("hollowknight"));
        assert!(is_safe_match_token("eldenring"));
    }

    #[test]
    fn splits_quoted_and_unquoted_uninstall_commands_cleanly() {
        assert_eq!(
            split_uninstall_command(r#""C:\Program Files\My Game\unins000.exe" /SILENT"#),
            Some((
                r"C:\Program Files\My Game\unins000.exe".to_string(),
                "/SILENT".to_string()
            ))
        );
        assert_eq!(
            split_uninstall_command(r"C:\Program Files\My Game\unins000.exe /VERYSILENT"),
            Some((
                r"C:\Program Files\My Game\unins000.exe".to_string(),
                "/VERYSILENT".to_string()
            ))
        );
        assert_eq!(
            split_uninstall_command("MsiExec.exe /I{1234-5678}"),
            Some(("MsiExec.exe".to_string(), "/I{1234-5678}".to_string()))
        );
    }

    #[test]
    fn firewall_and_task_xml_matchers_are_exact_evidence() {
        let game_norm = r"d:\games\elden ring";
        #[cfg(windows)]
        {
            let rule = r"v2.31|Action=Allow|Active=TRUE|Dir=In|App=D:\Games\Elden Ring\Game\eldenring.exe|Name=Elden Ring|";
            assert!(win_registry::firewall_rule_references_game(rule, game_norm));
            assert_eq!(
                win_registry::extract_firewall_rule_name(rule).as_deref(),
                Some("Elden Ring")
            );
            let other = r"v2.31|Action=Allow|App=D:\Games\Elden Ring 2\game.exe|Name=Elden Ring 2|";
            assert!(!win_registry::firewall_rule_references_game(other, game_norm));
        }

        let xml = r#"<Task><Actions><Exec><Command>"D:\Games\Elden Ring\updater.exe"</Command></Exec></Actions></Task>"#;
        assert!(xml_command_references_game_path(xml, game_norm));
        let other_xml = r#"<Task><Actions><Exec><Command>D:\Games\Elden Ring 2\updater.exe</Command></Exec></Actions></Task>"#;
        assert!(!xml_command_references_game_path(other_xml, game_norm));
    }

    #[test]
    fn lnk_parser_extracts_local_base_path() {
        let root = make_temp_root("lnk");
        let lnk = root.join("PlayGame.lnk");

        let target = b"D:\\Games\\Hades II\\Hades2.exe\0";
        let mut buf = vec![0u8; 76];
        buf[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        buf[20..24].copy_from_slice(&0x02u32.to_le_bytes());

        let li_header_size = 28u32;
        let local_base_off = li_header_size;
        let common_suffix_off = local_base_off + target.len() as u32;
        let li_size = common_suffix_off + 1;

        buf.extend_from_slice(&li_size.to_le_bytes());
        buf.extend_from_slice(&li_header_size.to_le_bytes());
        buf.extend_from_slice(&0x01u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&local_base_off.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&common_suffix_off.to_le_bytes());
        buf.extend_from_slice(target);
        buf.push(0);

        fs::write(&lnk, &buf).expect("write lnk");

        let targets = extract_lnk_target_paths(&lnk);
        assert!(
            targets
                .iter()
                .any(|p| p.to_string_lossy().eq_ignore_ascii_case(r"D:\Games\Hades II\Hades2.exe")),
            "expected extracted target path, got: {targets:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deep_scan_dry_run_and_permanent_uninstall_prune_empty_vendor_shells_and_steam_artifacts() {
        let root = make_temp_root("e2e_v2");
        let steamapps = root.join("SteamLibrary").join("steamapps");
        let game_dir = steamapps.join("common").join("Hollow Knight");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("GameMain.exe"), vec![0u8; 4096]).unwrap();
        fs::write(game_dir.join("unins000.exe"), vec![0u8; 1024]).unwrap();

        // Steam manifest & shader cache
        let acf = steamapps.join("appmanifest_367520.acf");
        fs::write(&acf, "\"AppState\"\n{\n\t\"appid\"\t\"367520\"\n\t\"installdir\"\t\"Hollow Knight\"\n}\n").unwrap();
        let shader = steamapps.join("shadercache").join("367520");
        fs::create_dir_all(&shader).unwrap();
        fs::write(shader.join("dxvk.cache"), b"shaderbytes").unwrap();

        let local_appdata = root.join("AppData").join("Local");
        let locallow = root.join("AppData").join("LocalLow");
        let roaming = root.join("AppData").join("Roaming");
        let docs = root.join("Documents");
        let pub_docs = root.join("PublicDocs");
        let desktop = root.join("Desktop");

        // Publisher\Game in LocalLow (Unity style) — parent "Team Cherry" should be pruned when empty!
        let vendor_parent = locallow.join("Team Cherry");
        let unity_cfg = vendor_parent.join("Hollow Knight");
        fs::create_dir_all(&unity_cfg).unwrap();
        fs::write(unity_cfg.join("player.log"), b"logdata").unwrap();

        // Save in Documents\My Games\Hollow Knight
        let save_dir = docs.join("My Games").join("Hollow Knight");
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("user1.dat"), b"savedata12345").unwrap();

        // Emulator save by Steam AppID
        let emu_save = pub_docs.join("Steam").join("RUNE").join("367520");
        fs::create_dir_all(&emu_save).unwrap();
        fs::write(emu_save.join("slot1.sav"), b"slot1").unwrap();

        // Crash dump
        let dumps = local_appdata.join("CrashDumps");
        fs::create_dir_all(&dumps).unwrap();
        let dmp_file = dumps.join("GameMain.exe.1234.dmp");
        fs::write(&dmp_file, b"dump").unwrap();

        // URL shortcut pointing to Steam AppID
        fs::create_dir_all(&desktop).unwrap();
        let url_lnk = desktop.join("Hollow Knight.url");
        fs::write(
            &url_lnk,
            "[InternetShortcut]\r\nURL=steam://rungameid/367520\r\n",
        )
        .unwrap();

        let roots = SystemScanRoots {
            roaming_appdata: Some(roaming),
            local_appdata: Some(local_appdata),
            locallow_appdata: Some(locallow),
            program_data: None,
            user_profile: Some(root.clone()),
            documents_dirs: vec![docs],
            public_documents: vec![pub_docs],
            desktop_dirs: vec![(desktop, false)],
            start_menu_dirs: Vec::new(),
            temp_dir: None,
            steam_userdata_dir: None,
            windows_tasks_dir: None,
        };

        let game = make_test_game(game_dir.clone(), "Hollow Knight", Some(367520));
        let plan = scan_deep_uninstall_with_roots(&game, &roots, false);

        assert!(plan.steam_install.is_some());
        assert!(plan.native_uninstaller.is_some());
        assert!(plan.items.iter().any(|i| i.label.contains("Steam Manifest")));
        assert!(plan.items.iter().any(|i| i.label.contains("Steam Shader Cache")));

        // 1. Dry-run MUST NOT delete anything on disk!
        let dry_opts = UninstallOptions {
            selected_item_ids: plan.default_selected_ids(),
            delete_mode: DeleteMode::Permanent,
            run_native_uninstaller: false,
            backup_saves_before_delete: false,
            backup_registry_before_delete: false,
            kill_running_processes: false,
            remove_from_library: false,
            dry_run: true,
        };
        let dry_report = execute_deep_uninstall(&plan, &dry_opts, |_| {});
        assert!(dry_report.dry_run);
        assert_eq!(dry_report.failed_count, 0);
        assert!(game_dir.exists(), "dry-run must never delete game_dir");
        assert!(unity_cfg.exists(), "dry-run must never delete AppData");

        // 2. Real permanent execution deletes everything AND prunes empty `Team Cherry` parent!
        let real_opts = UninstallOptions {
            dry_run: false,
            ..dry_opts
        };
        let report = execute_deep_uninstall(&plan, &real_opts, |_| {});
        assert!(!report.dry_run);
        assert_eq!(report.failed_count, 0);
        assert!(report.deleted_count >= 7);
        assert_eq!(report.pruned_empty_parents, 1);
        assert!(!game_dir.exists());
        assert!(!acf.exists());
        assert!(!shader.exists());
        assert!(!unity_cfg.exists());
        assert!(
            !vendor_parent.exists(),
            "empty vendor parent 'Team Cherry' should be pruned automatically"
        );
        assert!(!save_dir.exists());
        assert!(!emu_save.exists());
        assert!(!dmp_file.exists());
        assert!(!url_lnk.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
