//! Deep Game Engine, Localization Technology & Feasibility Scanner + Playbook Generator.
//!
//! Scans installed game folders locally in milliseconds (parallelized via Rayon) to detect:
//! - Game Engine & Runtime (Unity Mono vs IL2CPP, Unreal 4/5 Pak vs IoStore, RPG Maker MV/MZ/VX Ace/XP,
//!   Ren'Py, Godot 3/4, GameMaker, RE Engine, CryEngine, Source, Electron/NW.js, Kirikiri, Custom Native)
//! - Binary architecture (x64 / x86) directly from PE headers
//! - Localization text files (RPG Maker JSON, Ren'Py `.rpy`, `.locres`, `.json`, `.csv`, `.po`, `.srt`, `.xml`, `.ini`)
//! - Built-in Vietnamese language presence & Font system risk (TTF/OTF, TextMeshPro, Bitmap/Packed)
//! - Existing mod loaders (`BepInEx`, `XUnity.AutoTranslator`, `MelonLoader`, `UE4SS`, `~mods`, `REFramework`)
//! - Protections / Anti-Cheat / DRM (`EasyAntiCheat`, `BattlEye`, `Denuvo`, `IoStore`, encrypted `.pak`/`.pck`)
//! - Actionable Feasibility rating + Tailored step-by-step localization Playbook & recommended tools.

#![allow(dead_code)]

use crate::models::GameEntry;
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameEngineKind {
    UnityMono,
    UnityIl2Cpp,
    Unreal4,
    Unreal5,
    RpgMakerMv,
    RpgMakerMz,
    RpgMakerVxAce,
    RpgMakerXp,
    RenPy,
    Godot3,
    Godot4,
    GameMaker,
    ReEngine,
    CryEngine,
    SourceEngine,
    ElectronOrNwjs,
    Kirikiri,
    CustomNative,
}

impl GameEngineKind {
    pub const FILTER_ALL: [Self; 12] = [
        Self::UnityMono,
        Self::UnityIl2Cpp,
        Self::Unreal4,
        Self::Unreal5,
        Self::RpgMakerMv,
        Self::RpgMakerMz,
        Self::RenPy,
        Self::Godot4,
        Self::Godot3,
        Self::GameMaker,
        Self::ReEngine,
        Self::CustomNative,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::UnityMono => "Unity (Mono)",
            Self::UnityIl2Cpp => "Unity (IL2CPP)",
            Self::Unreal4 => "Unreal Engine 4",
            Self::Unreal5 => "Unreal Engine 5",
            Self::RpgMakerMv => "RPG Maker MV",
            Self::RpgMakerMz => "RPG Maker MZ",
            Self::RpgMakerVxAce => "RPG Maker VX Ace",
            Self::RpgMakerXp => "RPG Maker XP",
            Self::RenPy => "Ren'Py (Visual Novel)",
            Self::Godot3 => "Godot 3",
            Self::Godot4 => "Godot 4",
            Self::GameMaker => "GameMaker",
            Self::ReEngine => "RE Engine",
            Self::CryEngine => "CryEngine",
            Self::SourceEngine => "Source Engine",
            Self::ElectronOrNwjs => "Electron / NW.js",
            Self::Kirikiri => "Kirikiri / KAG",
            Self::CustomNative => "Custom / Native C++",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::UnityMono => "Unity Mono",
            Self::UnityIl2Cpp => "Unity IL2CPP",
            Self::Unreal4 => "UE4",
            Self::Unreal5 => "UE5",
            Self::RpgMakerMv => "RM MV",
            Self::RpgMakerMz => "RM MZ",
            Self::RpgMakerVxAce => "RM VX Ace",
            Self::RpgMakerXp => "RM XP",
            Self::RenPy => "Ren'Py",
            Self::Godot3 => "Godot 3",
            Self::Godot4 => "Godot 4",
            Self::GameMaker => "GameMaker",
            Self::ReEngine => "RE Engine",
            Self::CryEngine => "CryEngine",
            Self::SourceEngine => "Source",
            Self::ElectronOrNwjs => "Electron",
            Self::Kirikiri => "Kirikiri",
            Self::CustomNative => "Native",
        }
    }

    pub fn is_unity(self) -> bool {
        matches!(self, Self::UnityMono | Self::UnityIl2Cpp)
    }

    pub fn is_unreal(self) -> bool {
        matches!(self, Self::Unreal4 | Self::Unreal5)
    }

    pub fn is_rpg_maker_json(self) -> bool {
        matches!(self, Self::RpgMakerMv | Self::RpgMakerMz)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryArch {
    X64,
    X86,
    Unknown,
}

impl BinaryArch {
    pub fn label(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::X86 => "x86 (32-bit)",
            Self::Unknown => "Chưa rõ",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FeasibilityLevel {
    /// Can translate files directly inside GameVault (RPG Maker MV/MZ, Ren'Py `.rpy`, loose `.locres`, open JSON/CSV/PO/XML/SRT).
    DirectTranslatable,
    /// Supports 1-Click Real-time Auto-Translator (Unity Mono / IL2CPP without kernel Anti-Cheat).
    AutoTranslateReady,
    /// Requires external unpack/repack tools (Unreal Pak/IoStore, Godot PCK, GameMaker, RE Engine, RPG Maker encrypted).
    ToolRequired,
    /// Protected by Anti-Cheat (EAC/BattlEye/Vanguard), heavy DRM, or opaque custom binary engine with no loose text.
    ProtectedOrHard,
}

impl FeasibilityLevel {
    pub const ALL: [Self; 4] = [
        Self::DirectTranslatable,
        Self::AutoTranslateReady,
        Self::ToolRequired,
        Self::ProtectedOrHard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DirectTranslatable => "Tự dịch trực tiếp",
            Self::AutoTranslateReady => "Auto-Translate 1-Click",
            Self::ToolRequired => "Cần tool Unpack/Repack",
            Self::ProtectedOrHard => "Khó / Có bảo vệ",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::DirectTranslatable => "Dễ • Tự dịch",
            Self::AutoTranslateReady => "Auto-VH 1-Click",
            Self::ToolRequired => "Cần Tool ngoài",
            Self::ProtectedOrHard => "Khó / Bảo vệ",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontRisk {
    Low,
    Medium,
    High,
}

impl FontRisk {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Thấp (Font mở / Hệ thống)",
            Self::Medium => "Trung bình (Có thể override / TMP)",
            Self::High => "Cao (Font đóng gói / Bitmap)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslatableFormat {
    RpgMakerJson,
    RenPyScript,
    UnrealLocres,
    Json,
    Csv,
    Po,
    Srt,
    Xml,
    Ini,
}

impl TranslatableFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::RpgMakerJson => "RPG Maker JSON",
            Self::RenPyScript => "Ren'Py Script",
            Self::UnrealLocres => "Unreal .locres",
            Self::Json => "JSON Text",
            Self::Csv => "CSV Table",
            Self::Po => "Gettext .po",
            Self::Srt => "Phụ đề .srt",
            Self::Xml => "XML Strings",
            Self::Ini => "INI / Properties",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TranslatableFileInfo {
    pub path: PathBuf,
    pub rel_path: String,
    pub format: TranslatableFormat,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ModLoaderState {
    pub has_bepinex: bool,
    pub has_xunity_autotranslator: bool,
    pub has_melonloader: bool,
    pub has_ue4ss: bool,
    pub has_unreal_mods_dir: bool,
    pub has_reframework: bool,
    pub xunity_config_path: Option<PathBuf>,
    pub unreal_paks_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct PlaybookStep {
    pub step_num: usize,
    pub title: String,
    pub detail: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecommendedTool {
    pub name: String,
    pub role: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct GameTechProfile {
    pub game_id: String,
    pub game_name: String,
    pub game_path: PathBuf,
    pub drive: String,
    pub engine: GameEngineKind,
    pub engine_version: Option<String>,
    pub arch: BinaryArch,
    pub feasibility: FeasibilityLevel,
    pub feasibility_reason: String,
    pub font_risk: FontRisk,
    pub font_notes: String,
    pub fonts_found: Vec<String>,
    pub has_vietnamese_builtin: bool,
    pub has_textmeshpro: bool,
    pub has_iostore: bool,
    pub has_pak_files: bool,
    pub pak_encrypted_hint: bool,
    pub pck_encrypted_hint: bool,
    pub mod_loaders: ModLoaderState,
    pub protections: Vec<String>,
    pub translatable_files: Vec<TranslatableFileInfo>,
    pub playbook_steps: Vec<PlaybookStep>,
    pub recommended_tools: Vec<RecommendedTool>,
    pub can_install_unity_autotranslator: bool,
    pub can_direct_translate: bool,
    pub scanned_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct LibraryTechReport {
    pub profiles: Vec<GameTechProfile>,
    pub scanned_games: usize,
    pub direct_count: usize,
    pub auto_translate_count: usize,
    pub tool_required_count: usize,
    pub protected_count: usize,
    pub scanned_at: DateTime<Utc>,
}

const SKIP_DIRS: &[&str] = &[
    "_commonredist",
    "__pycache__",
    "redist",
    "directx",
    "vcredist",
    "dotnet",
    "crashreportclient",
    "crashdumps",
    "logs",
    "log",
    "cache",
    "shadercache",
    "movies",
    "videos",
    "video",
    "audio",
    "sound",
    "sounds",
    "music",
    "bgm",
    "bgs",
    "me",
    "se",
    "img",
    "textures",
    "models",
    "meshes",
    "animations",
    "saves",
    "save",
    "node_modules",
    ".git",
];

fn is_junk_non_game_folder(game: &GameEntry) -> bool {
    let check = |s: &str| {
        let lc = s.trim().to_ascii_lowercase();
        matches!(
            lc.as_str(),
            "download"
                | "downloads"
                | "temp"
                | "tmp"
                | "_tmp"
                | "redist"
                | "_commonredist"
                | "backup"
                | "backups"
                | "patches"
                | "mods"
        )
    };
    check(&game.folder_name) || check(&game.name) || check(game.display_name())
}

/// Parallel scan of every game in the user's library.
pub fn scan_library_tech(games: &[GameEntry]) -> LibraryTechReport {
    let mut profiles: Vec<GameTechProfile> = games
        .par_iter()
        .filter(|g| g.path.exists() && !is_junk_non_game_folder(g))
        .map(analyze_game_tech)
        .collect();

    // Sort by easiest feasibility first, then alphabetically
    profiles.sort_by(|a, b| {
        a.feasibility
            .cmp(&b.feasibility)
            .then_with(|| a.game_name.to_lowercase().cmp(&b.game_name.to_lowercase()))
    });

    let mut direct_count = 0;
    let mut auto_translate_count = 0;
    let mut tool_required_count = 0;
    let mut protected_count = 0;
    for p in &profiles {
        match p.feasibility {
            FeasibilityLevel::DirectTranslatable => direct_count += 1,
            FeasibilityLevel::AutoTranslateReady => auto_translate_count += 1,
            FeasibilityLevel::ToolRequired => tool_required_count += 1,
            FeasibilityLevel::ProtectedOrHard => protected_count += 1,
        }
    }

    LibraryTechReport {
        scanned_games: profiles.len(),
        profiles,
        direct_count,
        auto_translate_count,
        tool_required_count,
        protected_count,
        scanned_at: Utc::now(),
    }
}

/// Deep local technology & localization analysis of a single installed game.
pub fn analyze_game_tech(game: &GameEntry) -> GameTechProfile {
    let root = &game.path;
    let mut state = ScanAccum::default();
    walk_game_tree(root, root, 0, 5, &mut state);

    // 1. Determine Engine + Version
    let (engine, engine_version) = classify_engine(root, &state);

    // 2. Detect binary architecture (x64 vs x86)
    let arch = detect_binary_arch(root, game.executable.as_deref(), &state);

    // 3. Check Denuvo / large protected PE sections on main exe
    let mut protections = state.protections.into_iter().collect::<Vec<_>>();
    if let Some(exe) = game.executable.as_deref().or(state.first_exe.as_deref()) {
        if let Some(drm) = inspect_pe_for_drm(exe) {
            if !protections.iter().any(|p| p == &drm) {
                protections.push(drm);
            }
        }
    }
    if state.has_iostore {
        protections.push("Unreal IoStore (.utoc/.ucas)".to_string());
    }
    if state.pak_encrypted_hint {
        protections.push("Unreal Pak có thể mã hóa AES".to_string());
    }
    if state.pck_encrypted_hint {
        protections.push("Godot .pck bị mã hóa".to_string());
    }
    protections.sort();

    // 4. Filter & prioritize translatable files based on detected engine
    let translatable_files = finalize_translatable_files(engine, state.translatable_files);

    // 5. Determine Anti-Cheat presence
    let has_kernel_anticheat = protections.iter().any(|p| {
        let lc = p.to_ascii_lowercase();
        lc.contains("easyanticheat")
            || lc.contains("ea anticheat")
            || lc.contains("battleye")
            || lc.contains("vanguard")
            || lc.contains("gameguard")
            || lc.contains("ricochet")
            || lc.contains("xigncode")
    });

    let can_install_unity_autotranslator = engine.is_unity() && !has_kernel_anticheat;
    let can_direct_translate = !translatable_files.is_empty();

    // 6. Font Risk analysis
    let (font_risk, font_notes) = evaluate_font_risk(
        engine,
        state.has_textmeshpro,
        &state.fonts_found,
        state.mod_loaders.has_xunity_autotranslator,
    );

    // 7. Feasibility rating & explanation
    let (feasibility, feasibility_reason) = evaluate_feasibility(
        engine,
        has_kernel_anticheat,
        state.has_iostore,
        state.pak_encrypted_hint,
        state.pck_encrypted_hint,
        can_direct_translate,
        can_install_unity_autotranslator,
        translatable_files.len(),
        state.has_rpa_only,
    );

    // 8. Build tailored Playbook steps & recommended tools
    let (playbook_steps, recommended_tools) = build_playbook_and_tools(
        engine,
        arch,
        feasibility,
        state.has_textmeshpro,
        state.has_iostore,
        state.pak_encrypted_hint,
        has_kernel_anticheat,
        state.has_vietnamese_builtin,
        &state.mod_loaders,
        &translatable_files,
        &state.fonts_found,
    );

    GameTechProfile {
        game_id: game.id.clone(),
        game_name: game.display_name().to_string(),
        game_path: root.clone(),
        drive: game.drive.clone(),
        engine,
        engine_version,
        arch,
        feasibility,
        feasibility_reason,
        font_risk,
        font_notes,
        fonts_found: state.fonts_found,
        has_vietnamese_builtin: state.has_vietnamese_builtin,
        has_textmeshpro: state.has_textmeshpro,
        has_iostore: state.has_iostore,
        has_pak_files: state.has_pak_files,
        pak_encrypted_hint: state.pak_encrypted_hint,
        pck_encrypted_hint: state.pck_encrypted_hint,
        mod_loaders: state.mod_loaders,
        protections,
        translatable_files,
        playbook_steps,
        recommended_tools,
        can_install_unity_autotranslator,
        can_direct_translate,
        scanned_at: Utc::now(),
    }
}

#[derive(Default)]
struct ScanAccum {
    // Unity signals
    has_unity_player: bool,
    unity_player_path: Option<PathBuf>,
    has_game_assembly: bool,
    game_assembly_path: Option<PathBuf>,
    has_il2cpp_metadata: bool,
    has_managed_dir: bool,
    unity_data_dir: Option<PathBuf>,
    has_textmeshpro: bool,

    // Unreal signals
    has_unreal_engine_dir: bool,
    has_unreal_shipping_exe: bool,
    unreal_shipping_exe: Option<PathBuf>,
    has_pak_files: bool,
    has_iostore: bool,
    pak_encrypted_hint: bool,
    checked_pak_sample: bool,

    // RPG Maker signals
    has_rm_mv_system: bool,
    has_rm_mz_system: bool,
    has_rm_mz_core_js: bool,
    has_rm_vxace: bool,
    has_rm_xp: bool,

    // Ren'Py signals
    has_renpy_dir: bool,
    has_rpa: bool,
    has_rpy: bool,
    has_rpa_only: bool,

    // Godot signals
    godot_pck_version: Option<u32>,
    pck_encrypted_hint: bool,

    // Other engines
    has_gamemaker_win: bool,
    has_re_engine_pak: bool,
    has_cry_engine: bool,
    has_source_engine: bool,
    has_electron_asar: bool,
    has_kirikiri_xp3: bool,

    // General
    first_exe: Option<PathBuf>,
    fonts_found: Vec<String>,
    has_vietnamese_builtin: bool,
    mod_loaders: ModLoaderState,
    protections: HashSet<String>,
    translatable_files: Vec<TranslatableFileInfo>,
    visited_entries: usize,
}

fn walk_game_tree(
    root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    acc: &mut ScanAccum,
) {
    if acc.visited_entries > 4500 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };

    for entry in rd.flatten() {
        acc.visited_entries += 1;
        if acc.visited_entries > 4500 {
            break;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let rel = path
            .strip_prefix(root)
            .ok()
            .map(|p| p.to_string_lossy().replace('/', "\\"))
            .unwrap_or_else(|| name.to_string());
        let rel_lc = rel.to_ascii_lowercase();

        if ft.is_dir() {
            // Detect mod loaders & protection folders
            match lower.as_str() {
                "bepinex" => acc.mod_loaders.has_bepinex = true,
                "melonloader" => acc.mod_loaders.has_melonloader = true,
                "ue4ss" => acc.mod_loaders.has_ue4ss = true,
                "~mods" => acc.mod_loaders.has_unreal_mods_dir = true,
                "reframework" => acc.mod_loaders.has_reframework = true,
                "easyanticheat" | "easyanticheat_eos" => {
                    acc.protections.insert("EasyAntiCheat (EAC)".to_string());
                }
                "eaanticheat" | "ea anticheat" | "__installer" if lower.contains("anticheat") => {
                    acc.protections.insert("EA AntiCheat (Javelin)".to_string());
                }
                "battleye" => {
                    acc.protections.insert("BattlEye Anti-Cheat".to_string());
                }
                "gameguard" => {
                    acc.protections.insert("nProtect GameGuard".to_string());
                }
                "renpy" if depth <= 1 => acc.has_renpy_dir = true,
                "engine" if depth == 0 && path.join("Binaries").is_dir() => {
                    acc.has_unreal_engine_dir = true;
                }
                "managed" if rel_lc.contains("_data\\managed") => {
                    acc.has_managed_dir = true;
                }
                "paks" if rel_lc.contains("content\\paks") => {
                    if acc.mod_loaders.unreal_paks_dir.is_none() {
                        acc.mod_loaders.unreal_paks_dir = Some(path.clone());
                    }
                }
                _ => {}
            }

            if lower.contains("xunity.autotranslator") {
                acc.mod_loaders.has_xunity_autotranslator = true;
            }
            if lower.ends_with("_data") && depth <= 1 && acc.unity_data_dir.is_none() {
                if path.join("globalgamemanagers").is_file()
                    || path.join("data.unity3d").is_file()
                    || path.join("Managed").is_dir()
                    || path.join("il2cpp_data").is_dir()
                {
                    acc.unity_data_dir = Some(path.clone());
                }
            }
            if matches!(lower.as_str(), "vi" | "vi-vn" | "vi_vn" | "vietnamese")
                && (rel_lc.contains("local")
                    || rel_lc.contains("lang")
                    || rel_lc.contains("\\tl\\")
                    || rel_lc.contains("text"))
            {
                acc.has_vietnamese_builtin = true;
            }

            if depth < max_depth && !SKIP_DIRS.contains(&lower.as_str()) {
                // Keep deep traversal focused on relevant folders past depth 2
                let allow_deep = depth < 2
                    || matches!(
                        lower.as_str(),
                        "data"
                            | "www"
                            | "game"
                            | "tl"
                            | "content"
                            | "paks"
                            | "localization"
                            | "localizations"
                            | "lang"
                            | "languages"
                            | "locale"
                            | "locales"
                            | "strings"
                            | "text"
                            | "texts"
                            | "dialogue"
                            | "dialogues"
                            | "subtitles"
                            | "fonts"
                            | "font"
                            | "binaries"
                            | "win64"
                            | "win32"
                            | "managed"
                            | "il2cpp_data"
                            | "metadata"
                            | "bepinex"
                            | "plugins"
                            | "config"
                            | "resources"
                            | "streamingassets"
                            | "js"
                            | "en"
                            | "english"
                            | "vi"
                            | "vietnamese"
                    )
                    || lower.ends_with("_data");
                if allow_deep {
                    walk_game_tree(root, &path, depth + 1, max_depth, acc);
                }
            }
            continue;
        }

        // File checks
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);

        if lower == "unityplayer.dll" {
            acc.has_unity_player = true;
            acc.unity_player_path = Some(path.clone());
        } else if lower == "gameassembly.dll" {
            acc.has_game_assembly = true;
            acc.game_assembly_path = Some(path.clone());
        } else if lower == "global-metadata.dat" {
            acc.has_il2cpp_metadata = true;
        } else if lower.contains("textmeshpro") {
            acc.has_textmeshpro = true;
        } else if lower == "autotranslatorconfig.ini" {
            acc.mod_loaders.has_xunity_autotranslator = true;
            acc.mod_loaders.xunity_config_path = Some(path.clone());
        } else if lower.contains("xunity.autotranslator") && lower.ends_with(".dll") {
            acc.mod_loaders.has_xunity_autotranslator = true;
        } else if lower.ends_with("-win64-shipping.exe") || lower.ends_with("-win32-shipping.exe") {
            acc.has_unreal_shipping_exe = true;
            acc.unreal_shipping_exe = Some(path.clone());
        } else if lower.ends_with(".utoc") || lower.ends_with(".ucas") {
            acc.has_iostore = true;
        } else if lower.ends_with(".pak") {
            if lower.starts_with("re_chunk_") {
                acc.has_re_engine_pak = true;
            } else {
                acc.has_pak_files = true;
                if !acc.checked_pak_sample && size_bytes > 256 && size_bytes < 512 * 1024 * 1024 {
                    acc.checked_pak_sample = true;
                    if check_unreal_pak_encrypted(&path) {
                        acc.pak_encrypted_hint = true;
                    }
                }
            }
        } else if lower == "system.json" {
            if rel_lc.contains("www\\data\\system.json") {
                acc.has_rm_mv_system = true;
            } else if rel_lc.ends_with("data\\system.json") {
                acc.has_rm_mz_system = true;
            }
        } else if lower == "rmmz_core.js" {
            acc.has_rm_mz_core_js = true;
        } else if lower == "game.rgss3a" || lower == "system.rvdata2" {
            acc.has_rm_vxace = true;
        } else if lower == "game.rgssad" || lower == "system.rxdata" {
            acc.has_rm_xp = true;
        } else if lower.ends_with(".rpa") {
            acc.has_rpa = true;
        } else if lower.ends_with(".rpy") {
            acc.has_rpy = true;
        } else if lower.ends_with(".pck") && depth <= 2 {
            if let Some((ver, enc)) = inspect_godot_pck(&path) {
                acc.godot_pck_version = Some(ver);
                if enc {
                    acc.pck_encrypted_hint = true;
                }
            }
        } else if lower == "data.win" && depth <= 1 {
            if check_magic(&path, b"FORM") {
                acc.has_gamemaker_win = true;
            }
        } else if lower == "crysystem.dll" || lower.starts_with("cryrenderd3d") {
            acc.has_cry_engine = true;
        } else if lower == "tier0.dll" || lower.ends_with(".vpk") {
            acc.has_source_engine = true;
        } else if lower == "app.asar" {
            acc.has_electron_asar = true;
        } else if lower.ends_with(".xp3") {
            acc.has_kirikiri_xp3 = true;
        } else if lower == "start_protected_game.exe" || lower.contains("easyanticheat") {
            acc.protections.insert("EasyAntiCheat (EAC)".to_string());
        } else if lower.contains("eaanticheat") || lower.contains("eajavelin") {
            acc.protections.insert("EA AntiCheat (Javelin)".to_string());
        } else if lower.contains("beservice") || lower.contains("beclient") {
            acc.protections.insert("BattlEye Anti-Cheat".to_string());
        } else if lower == "vgk.sys" || lower == "vgc.exe" {
            acc.protections.insert("Riot Vanguard".to_string());
        } else if lower.contains("xigncode") {
            acc.protections.insert("XIGNCODE3 Anti-Cheat".to_string());
        }

        if lower.ends_with(".exe") && depth <= 1 && acc.first_exe.is_none() {
            if !lower.contains("unins") && !lower.contains("crash") && !lower.contains("setup") {
                acc.first_exe = Some(path.clone());
            }
        }

        // Fonts discovered
        if (lower.ends_with(".ttf")
            || lower.ends_with(".otf")
            || lower.ends_with(".woff2")
            || lower.ends_with(".ufont"))
            && acc.fonts_found.len() < 12
        {
            acc.fonts_found.push(rel.clone());
        }

        // Built-in Vietnamese language file check
        if !acc.has_vietnamese_builtin
            && (lower.contains("vietnamese")
                || lower.starts_with("vi_vn.")
                || lower.starts_with("vi-vn.")
                || lower == "vi.json"
                || lower == "vi.po"
                || lower == "vi.csv"
                || lower == "vi.xml")
        {
            acc.has_vietnamese_builtin = true;
        }

        // Collect directly translatable text files (cap at 180 to keep UI snappy)
        if acc.translatable_files.len() < 180 && size_bytes > 16 && size_bytes <= 25 * 1024 * 1024 {
            if let Some(fmt) = classify_translatable_file(&rel_lc, &lower) {
                acc.translatable_files.push(TranslatableFileInfo {
                    path,
                    rel_path: rel,
                    format: fmt,
                    size_bytes,
                });
            }
        }
    }

    if acc.has_renpy_dir && acc.has_rpa && !acc.has_rpy {
        acc.has_rpa_only = true;
    }
}

fn classify_translatable_file(rel_lc: &str, file_lc: &str) -> Option<TranslatableFormat> {
    if file_lc.ends_with(".locres") {
        return Some(TranslatableFormat::UnrealLocres);
    }
    if file_lc.ends_with(".po") {
        return Some(TranslatableFormat::Po);
    }
    if file_lc.ends_with(".srt") {
        return Some(TranslatableFormat::Srt);
    }
    if file_lc.ends_with(".rpy") && !file_lc.starts_with("options.") {
        return Some(TranslatableFormat::RenPyScript);
    }
    // RPG Maker data JSON files
    if file_lc.ends_with(".json")
        && (rel_lc.starts_with("www\\data\\") || rel_lc.starts_with("data\\"))
    {
        let stem = file_lc.trim_end_matches(".json");
        let is_rm_data = matches!(
            stem,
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
            && stem[3..].chars().all(|c| c.is_ascii_digit()));
        if is_rm_data {
            return Some(TranslatableFormat::RpgMakerJson);
        }
    }

    // Skip UI widget layout schemas / non-localization metadata JSONs (e.g. AoE II `widgetui\dialogconfirm*.json`)
    if rel_lc.contains("widgetui\\")
        || rel_lc.contains("ui_layout")
        || rel_lc.contains("telemetry")
        || file_lc.starts_with("dialogconfirm")
        || file_lc.contains("schema")
        || file_lc.contains("keybind")
        || file_lc.contains("controller")
        || file_lc.contains("benchmark")
    {
        return None;
    }

    // Open localization files in language/localization/text folders or explicitly named
    let in_loc_folder = rel_lc.contains("local")
        || rel_lc.contains("lang")
        || rel_lc.contains("string")
        || rel_lc.contains("text")
        || rel_lc.contains("dialog")
        || rel_lc.contains("subtitle")
        || rel_lc.contains("i18n")
        || rel_lc.contains("streamingassets");
    let has_loc_name = file_lc.contains("lang")
        || file_lc.contains("local")
        || file_lc.contains("english")
        || file_lc.contains("strings")
        || file_lc.contains("dialogue")
        || file_lc.contains("dialog")
        || file_lc.contains("subtitle")
        || file_lc.starts_with("en.")
        || file_lc.starts_with("en_us.")
        || file_lc.starts_with("en-us.")
        || file_lc.starts_with("en_gb.");

    if !(in_loc_folder || has_loc_name) {
        return None;
    }

    // Ignore known technical JSON/INI/XML files
    if matches!(
        file_lc,
        "package.json"
            | "package-lock.json"
            | "manifest.json"
            | "tsconfig.json"
            | "steam_emu.ini"
            | "onlinefix.ini"
            | "doorstop_config.ini"
            | "settings.json"
            | "config.json"
            | "options.ini"
    ) {
        return None;
    }

    if file_lc.ends_with(".json") {
        Some(TranslatableFormat::Json)
    } else if file_lc.ends_with(".csv") {
        Some(TranslatableFormat::Csv)
    } else if file_lc.ends_with(".xml") {
        Some(TranslatableFormat::Xml)
    } else if file_lc.ends_with(".ini") || file_lc.ends_with(".properties") {
        Some(TranslatableFormat::Ini)
    } else {
        None
    }
}

fn finalize_translatable_files(
    engine: GameEngineKind,
    mut files: Vec<TranslatableFileInfo>,
) -> Vec<TranslatableFileInfo> {
    if !engine.is_rpg_maker_json() {
        // Re-tag any mistakenly classified RpgMakerJson as regular Json if engine isn't RPG Maker
        for f in &mut files {
            if f.format == TranslatableFormat::RpgMakerJson {
                f.format = TranslatableFormat::Json;
            }
        }
    }
    files.sort_by(|a, b| a.rel_path.to_lowercase().cmp(&b.rel_path.to_lowercase()));
    files
}

fn classify_engine(root: &Path, acc: &ScanAccum) -> (GameEngineKind, Option<String>) {
    // 1. Unity (Mono vs IL2CPP)
    if acc.has_unity_player || acc.has_game_assembly || acc.unity_data_dir.is_some() {
        let ver = detect_unity_engine_version(root, acc);
        if acc.has_game_assembly || acc.has_il2cpp_metadata {
            return (GameEngineKind::UnityIl2Cpp, ver);
        }
        return (GameEngineKind::UnityMono, ver);
    }

    // 2. RPG Maker (must check before Electron/NW.js since MV/MZ run on NW.js)
    if acc.has_rm_mv_system {
        return (GameEngineKind::RpgMakerMv, Some("NW.js / JSON".to_string()));
    }
    if acc.has_rm_mz_system || acc.has_rm_mz_core_js {
        return (GameEngineKind::RpgMakerMz, Some("NW.js / JSON".to_string()));
    }
    if acc.has_rm_vxace {
        return (GameEngineKind::RpgMakerVxAce, Some("RGSS3".to_string()));
    }
    if acc.has_rm_xp {
        return (GameEngineKind::RpgMakerXp, Some("RGSS".to_string()));
    }

    // 3. Unreal Engine 4 / 5
    if acc.has_unreal_engine_dir
        || acc.has_unreal_shipping_exe
        || acc.has_iostore
        || acc.mod_loaders.unreal_paks_dir.is_some()
    {
        let ver = acc
            .unreal_shipping_exe
            .as_deref()
            .and_then(read_pe_product_version);
        let is_ue5 = acc.has_iostore
            || ver
                .as_deref()
                .map(|v| v.starts_with("5."))
                .unwrap_or(false);
        return (
            if is_ue5 {
                GameEngineKind::Unreal5
            } else {
                GameEngineKind::Unreal4
            },
            ver,
        );
    }

    // 4. Ren'Py
    if acc.has_renpy_dir || (acc.has_rpa && root.join("game").is_dir()) {
        return (GameEngineKind::RenPy, None);
    }

    // 5. Godot
    if let Some(pck_ver) = acc.godot_pck_version {
        if pck_ver >= 2 {
            return (GameEngineKind::Godot4, Some(format!("PCK v{pck_ver}")));
        }
        return (GameEngineKind::Godot3, Some(format!("PCK v{pck_ver}")));
    }

    // 6. RE Engine
    if acc.has_re_engine_pak {
        return (GameEngineKind::ReEngine, None);
    }

    // 7. GameMaker
    if acc.has_gamemaker_win {
        return (GameEngineKind::GameMaker, Some("data.win".to_string()));
    }

    // 8. CryEngine
    if acc.has_cry_engine {
        return (GameEngineKind::CryEngine, None);
    }

    // 9. Source Engine
    if acc.has_source_engine {
        return (GameEngineKind::SourceEngine, None);
    }

    // 10. Kirikiri
    if acc.has_kirikiri_xp3 {
        return (GameEngineKind::Kirikiri, Some("XP3".to_string()));
    }

    // 11. Electron / NW.js
    if acc.has_electron_asar {
        return (GameEngineKind::ElectronOrNwjs, Some("ASAR".to_string()));
    }

    (GameEngineKind::CustomNative, None)
}

fn detect_unity_engine_version(root: &Path, acc: &ScanAccum) -> Option<String> {
    if let Some(data_dir) = &acc.unity_data_dir {
        let ggm = data_dir.join("globalgamemanagers");
        if let Ok(mut f) = File::open(&ggm) {
            let mut buf = [0u8; 96];
            if let Ok(n) = f.read(&mut buf) {
                let s = String::from_utf8_lossy(&buf[..n]);
                for tok in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '.') {
                    if (tok.starts_with("201")
                        || tok.starts_with("202")
                        || tok.starts_with("6000."))
                        && tok.contains('.')
                        && tok.len() >= 6
                    {
                        return Some(tok.to_string());
                    }
                }
            }
        }
    }
    if let Some(up) = acc.unity_player_path.as_deref() {
        if let Some(v) = read_pe_product_version(up) {
            return Some(v);
        }
    }
    let _ = root;
    None
}

/// Fast PE architecture check reading only the first 4KB (zero heavy memory allocation).
pub fn detect_pe_arch(path: &Path) -> BinaryArch {
    let Ok(mut f) = File::open(path) else {
        return BinaryArch::Unknown;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = f.read(&mut buf) else {
        return BinaryArch::Unknown;
    };
    if n < 64 || &buf[0..2] != b"MZ" {
        return BinaryArch::Unknown;
    }
    let pe_off = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
    if pe_off + 6 > n || &buf[pe_off..pe_off + 4] != b"PE\0\0" {
        return BinaryArch::Unknown;
    }
    let machine = u16::from_le_bytes([buf[pe_off + 4], buf[pe_off + 5]]);
    match machine {
        0x8664 | 0xAA64 => BinaryArch::X64,
        0x014C => BinaryArch::X86,
        _ => BinaryArch::Unknown,
    }
}

fn detect_binary_arch(
    _root: &Path,
    main_exe: Option<&Path>,
    acc: &ScanAccum,
) -> BinaryArch {
    let candidates = [
        acc.unity_player_path.as_deref(),
        acc.game_assembly_path.as_deref(),
        acc.unreal_shipping_exe.as_deref(),
        main_exe,
        acc.first_exe.as_deref(),
    ];
    for c in candidates.into_iter().flatten() {
        let arch = detect_pe_arch(c);
        if arch != BinaryArch::Unknown {
            return arch;
        }
    }
    BinaryArch::Unknown
}

fn read_pe_product_version(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 80 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let pe = pelite::PeFile::from_bytes(&bytes).ok()?;
    let res = pe.resources().ok()?;
    let ver = res.version_info().ok()?;
    let mut out = None;
    for lang in ver.translation() {
        ver.strings(*lang, |k, v| {
            if out.is_none()
                && (k.eq_ignore_ascii_case("ProductVersion")
                    || k.eq_ignore_ascii_case("FileVersion"))
                && !v.trim().is_empty()
            {
                out = Some(v.trim().to_string());
            }
        });
    }
    out
}

fn inspect_pe_for_drm(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let size = meta.len();
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 8192];
    let n = f.read(&mut buf).ok()?;
    if n < 64 || &buf[0..2] != b"MZ" {
        return None;
    }
    let header_str = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
    if header_str.contains(".denuvo") || header_str.contains(".arch\0") && size > 180 * 1024 * 1024
    {
        return Some("Denuvo Anti-Tamper".to_string());
    }
    if header_str.contains(".vmp0") || header_str.contains(".vmp1") {
        return Some("VMProtect / Executable Packer".to_string());
    }
    None
}

fn check_magic(path: &Path, expected: &[u8]) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut buf = vec![0u8; expected.len()];
    f.read_exact(&mut buf).is_ok() && buf == expected
}

/// Inspect Godot `.pck` header (`GDPC`, format_version, major, minor, patch, flags).
fn inspect_godot_pck(path: &Path) -> Option<(u32, bool)> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 24];
    f.read_exact(&mut buf).ok()?;
    if &buf[0..4] != b"GDPC" {
        return None;
    }
    let format_ver = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let flags = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
    let encrypted = format_ver >= 2 && (flags & 1) != 0;
    Some((format_ver, encrypted))
}

/// Best-effort check for Unreal `.pak` encrypted index flag near end of file.
fn check_unreal_pak_encrypted(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return false;
    };
    let tail_len = len.min(256) as usize;
    if tail_len < 48 {
        return false;
    }
    if f.seek(SeekFrom::End(-(tail_len as i64))).is_err() {
        return false;
    }
    let mut tail = vec![0u8; tail_len];
    if f.read_exact(&mut tail).is_err() {
        return false;
    }
    // Unreal Pak magic 0x5A6F12E1 (LE: E1 12 6F 5A)
    let magic = [0xE1u8, 0x12, 0x6F, 0x5A];
    if let Some(pos) = tail.windows(4).rposition(|w| w == magic) {
        // In UE4.20+ PakInfo, `bEncryptedIndex` is 1 byte right before magic (or at offset -17 with GUID)
        if pos >= 1 && tail[pos - 1] == 1 {
            return true;
        }
    }
    false
}

fn evaluate_font_risk(
    engine: GameEngineKind,
    has_tmp: bool,
    fonts_found: &[String],
    has_xunity: bool,
) -> (FontRisk, String) {
    match engine {
        GameEngineKind::RpgMakerMv | GameEngineKind::RpgMakerMz => (
            FontRisk::Low,
            "RPG Maker dùng font TTF/WOFF mở trong thư mục fonts/ — GameVault có thể đổi sang font tiếng Việt 1-click.".to_string(),
        ),
        GameEngineKind::RenPy => (
            FontRisk::Low,
            "Ren'Py hỗ trợ đầy đủ Unicode UTF-8, chỉ cần chép font .ttf tiếng Việt và khai báo trong game/tl/vietnamese/font_vi.rpy.".to_string(),
        ),
        GameEngineKind::UnityMono | GameEngineKind::UnityIl2Cpp => {
            if has_tmp {
                let extra = if has_xunity {
                    " (Đã cài XUnity — có thể thêm FallbackFontTextMeshPro)"
                } else {
                    ""
                };
                (
                    FontRisk::Medium,
                    format!(
                        "Game dùng TextMeshPro (SDF Font): dễ bị ô vuông ở dấu tiếng Việt nếu chưa cấu hình FallbackFontTextMeshPro / OverrideFont{extra}."
                    ),
                )
            } else {
                (
                    FontRisk::Medium,
                    "Unity uGUI thường nhận font hệ thống (Segoe UI / Arial) thông qua OverrideFont trong XUnity.AutoTranslator.".to_string(),
                )
            }
        }
        GameEngineKind::Unreal4 | GameEngineKind::Unreal5 => (
            FontRisk::Medium,
            "Unreal Engine dùng font `.ufont` / `.uasset` (Slate/UMG). Nhiều game UE4/UE5 mới đã sẵn glyph Latin mở rộng; nếu thiếu dấu cần thay `.ufont` trong ~mods.".to_string(),
        ),
        GameEngineKind::GameMaker => (
            FontRisk::High,
            "GameMaker thường nướng font thành Texture Page (Bitmap Font) bên trong `data.win`, cần UndertaleModTool vẽ lại dải ký tự tiếng Việt.".to_string(),
        ),
        _ => {
            if !fonts_found.is_empty() {
                (
                    FontRisk::Low,
                    format!(
                        "Phát hiện {} file font mở ({}) — dễ thay bằng font Unicode tiếng Việt.",
                        fonts_found.len(),
                        fonts_found[0]
                    ),
                )
            } else {
                (
                    FontRisk::High,
                    "Không thấy file font `.ttf/.otf` rời — font có thể được đóng gói trong archive của engine.".to_string(),
                )
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_feasibility(
    engine: GameEngineKind,
    has_kernel_anticheat: bool,
    has_iostore: bool,
    pak_encrypted: bool,
    pck_encrypted: bool,
    can_direct_translate: bool,
    can_unity_auto: bool,
    translatable_count: usize,
    has_rpa_only: bool,
) -> (FeasibilityLevel, String) {
    if has_kernel_anticheat {
        return (
            FeasibilityLevel::ProtectedOrHard,
            "Phát hiện Anti-Cheat cấp nhân (EAC/BattlEye/Vanguard) — KHÔNG nên cài DLL hook (BepInEx/XUnity) vì có nguy cơ bị khóa tài khoản hoặc chặn khởi chạy.".to_string(),
        );
    }

    if can_direct_translate {
        let desc = match engine {
            GameEngineKind::RpgMakerMv | GameEngineKind::RpgMakerMz => format!(
                "RPG Maker lưu toàn bộ hội thoại & dữ liệu trong {translatable_count} file JSON mở — có thể tự dịch trực tiếp bằng AI/Sub ngay trong GameVault!"
            ),
            GameEngineKind::RenPy => format!(
                "Tìm thấy {translatable_count} file script Ren'Py `.rpy` mở — có thể dịch thẳng trong GameVault kèm tự động vá font tiếng Việt."
            ),
            _ => format!(
                "Phát hiện {translatable_count} file text/ngôn ngữ mở nằm rời — có thể dịch trực tiếp ngay trong GameVault (kèm tự động backup)."
            ),
        };
        return (FeasibilityLevel::DirectTranslatable, desc);
    }

    if can_unity_auto {
        let rt = if engine == GameEngineKind::UnityIl2Cpp {
            "IL2CPP"
        } else {
            "Mono"
        };
        return (
            FeasibilityLevel::AutoTranslateReady,
            format!(
                "Unity {rt} không có Anti-Cheat — hỗ trợ cài đặt 1-Click BepInEx + XUnity.AutoTranslator (dùng Google hoặc GameVault AI/Sub Bridge dịch thời gian thực!)."
            ),
        );
    }

    if engine.is_unreal() {
        if has_iostore || pak_encrypted {
            return (
                FeasibilityLevel::ToolRequired,
                "Unreal Engine dùng IoStore (.utoc/.ucas) hoặc Pak mã hóa — cần FModel + AES key tách `.locres`, sau đó nạp file `.locres` vào GameVault để AI dịch hàng loạt và đóng lại vào `~mods`.".to_string(),
            );
        }
        return (
            FeasibilityLevel::ToolRequired,
            "Unreal Engine đóng gói trong `.pak` — dùng FModel tách `.locres`, nạp vào trình dịch `.locres` tích hợp của GameVault rồi đóng `.pak` vào `~mods`.".to_string(),
        );
    }

    if engine == GameEngineKind::RenPy && has_rpa_only {
        return (
            FeasibilityLevel::ToolRequired,
            "Ren'Py đã đóng gói script trong `.rpa` — dùng `unrpa` hoặc Ren'Py SDK tạo thư mục `game/tl/vietnamese/`, sau đó GameVault dịch trực tiếp toàn bộ `.rpy`.".to_string(),
        );
    }

    if matches!(
        engine,
        GameEngineKind::Godot3
            | GameEngineKind::Godot4
            | GameEngineKind::GameMaker
            | GameEngineKind::ReEngine
            | GameEngineKind::RpgMakerVxAce
            | GameEngineKind::RpgMakerXp
            | GameEngineKind::ElectronOrNwjs
            | GameEngineKind::Kirikiri
            | GameEngineKind::SourceEngine
            | GameEngineKind::CryEngine
    ) {
        let extra = if pck_encrypted {
            " (Lưu ý: file .pck có cờ mã hóa, cần trích xuất key từ binary)."
        } else {
            ""
        };
        return (
            FeasibilityLevel::ToolRequired,
            format!(
                "{} đóng gói tài nguyên trong archive riêng — cần tool chuyên dụng của engine để giải nén text rồi nạp vào trình dịch của GameVault.{extra}",
                engine.label()
            ),
        );
    }

    (
        FeasibilityLevel::ProtectedOrHard,
        "Engine tùy biến hoặc native C++ không có file text/localization rời rõ ràng — cần phân tích định dạng archive riêng hoặc tìm bản Việt hóa cộng đồng.".to_string(),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_playbook_and_tools(
    engine: GameEngineKind,
    arch: BinaryArch,
    feasibility: FeasibilityLevel,
    has_tmp: bool,
    has_iostore: bool,
    pak_encrypted: bool,
    has_anticheat: bool,
    has_vi_builtin: bool,
    mod_loaders: &ModLoaderState,
    translatable_files: &[TranslatableFileInfo],
    fonts_found: &[String],
) -> (Vec<PlaybookStep>, Vec<RecommendedTool>) {
    let mut steps = Vec::new();
    let mut tools = Vec::new();

    if has_vi_builtin {
        steps.push(PlaybookStep {
            step_num: 1,
            title: "Kiểm tra mục ngôn ngữ trong game trước!".to_string(),
            detail: "Hệ thống phát hiện file/thư mục có dấu hiệu Tiếng Việt sẵn trong thư mục game. Hãy mở Settings -> Language trong game trước khi mất công Việt hóa lại.".to_string(),
            hint: None,
        });
    }

    if has_anticheat {
        steps.push(PlaybookStep {
            step_num: steps.len() + 1,
            title: "Cảnh báo Anti-Cheat — Không dùng DLL Hook".to_string(),
            detail: "Game có Anti-Cheat bảo vệ bộ nhớ. Không cài BepInEx/XUnity/ReShade hook vào game này; chỉ sử dụng bản dịch chính thức hoặc tool dịch màn hình ngoài (OCR overlay) nếu muốn an toàn.".to_string(),
            hint: Some("Tránh chỉnh sửa file .exe/.dll trong thư mục game".to_string()),
        });
        return (steps, tools);
    }

    match engine {
        GameEngineKind::UnityMono | GameEngineKind::UnityIl2Cpp => {
            let is_il2cpp = engine == GameEngineKind::UnityIl2Cpp;
            let bepin_ver = if is_il2cpp {
                "BepInEx 6 (IL2CPP)"
            } else {
                "BepInEx 5.4 (Mono)"
            };
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: format!("Cách nhanh nhất: Cài 1-Click {bepin_ver} + XUnity.AutoTranslator"),
                detail: format!(
                    "Game dùng {} ({}). Bấm nút 'Cài Auto-Translator 1-Click' ngay bên dưới để GameVault tự tải đúng bản {}, tạo cấu hình tiếng Việt và hỗ trợ nối thẳng sang AI/Sub Bridge.",
                    engine.label(),
                    arch.label(),
                    bepin_ver
                ),
                hint: Some(if mod_loaders.has_xunity_autotranslator {
                    "Đã phát hiện XUnity.AutoTranslator sẵn trong game!".to_string()
                } else {
                    "Hỗ trợ gỡ sạch 1-click nếu muốn quay về bản gốc".to_string()
                }),
            });
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Chọn nguồn dịch: Google Free hoặc GameVault AI/Sub Bridge".to_string(),
                detail: "Để dịch mượt đúng ngữ cảnh game (hỗ trợ Claude Pro, ChatGPT Plus, Gemini Sub, Ollama hoặc API Key), bật 'Local AI Bridge' ở tab Cấu hình AI & Sub rồi chọn Endpoint = GameVault AI Bridge.".to_string(),
                hint: Some("Phím tắt trong game: ALT+0 mở menu XUnity, ALT+T bật/tắt dịch".to_string()),
            });
            if has_tmp {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Xử lý lỗi dấu tiếng Việt cho TextMeshPro (TMP)".to_string(),
                    detail: "Game sử dụng TextMeshPro. Nếu thấy ô vuông ở chữ có dấu, đặt AssetBundle font TMP tiếng Việt (như arialuni_sdf_u2019) vào thư mục game và khai báo FallbackFontTextMeshPro trong AutoTranslatorConfig.ini.".to_string(),
                    hint: Some("File cấu hình: BepInEx\\config\\AutoTranslatorConfig.ini".to_string()),
                });
            }
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Cách chuyên sâu (Patch cứng không cần hook)".to_string(),
                detail: "Dùng UABEA hoặc AssetRipper mở `resources.assets` / `sharedassets*.assets` trong thư mục `*_Data` để trích xuất TextAsset / I2Localization, dịch hàng loạt rồi nhập ngược lại.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "BepInEx".to_string(),
                role: format!("Mod framework cho {}", engine.label()),
                url: "https://github.com/BepInEx/BepInEx/releases".to_string(),
            });
            tools.push(RecommendedTool {
                name: "XUnity.AutoTranslator".to_string(),
                role: "Dịch tự động thời gian thực cho Unity".to_string(),
                url: "https://github.com/bbepis/XUnity.AutoTranslator/releases".to_string(),
            });
            tools.push(RecommendedTool {
                name: "UABEAvalonia (UABEA)".to_string(),
                role: "Chỉnh sửa TextAsset & Font TMP trực tiếp".to_string(),
                url: "https://github.com/nesrak1/UABEA/releases".to_string(),
            });
        }
        GameEngineKind::RpgMakerMv | GameEngineKind::RpgMakerMz => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Dịch trực tiếp JSON ngay trong GameVault".to_string(),
                detail: format!(
                    "Đã tìm thấy {} file dữ liệu RPG Maker (Map, Items, Skills, Actors, System...). Dùng mục 'Tự dịch file trực tiếp' bên dưới — GameVault tự khóa mã lệnh \\N[1], \\C[2], \\V[1] để không lỗi game và tự backup bản gốc.",
                    translatable_files.len()
                ),
                hint: Some("Nên thử dịch 1 file (System.json hoặc Map001.json) trước để kiểm tra văn phong".to_string()),
            });
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Vá Font tiếng Việt 1-Click".to_string(),
                detail: "Bấm nút 'Vá Font Tiếng Việt (RPG Maker)' để tự động chép font Unicode hệ thống (Segoe UI / Tahoma) và cập nhật `fonts/gamefont.css` tránh vỡ dấu.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "Translator++".to_string(),
                role: "Công cụ quản lý dự án dịch RPG Maker nâng cao (nếu cần biên tập tay)".to_string(),
                url: "https://dreamsavior.net/download/".to_string(),
            });
        }
        GameEngineKind::Unreal4 | GameEngineKind::Unreal5 => {
            let locres_found = translatable_files
                .iter()
                .any(|f| f.format == TranslatableFormat::UnrealLocres);
            if locres_found {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Phát hiện file .locres rời — Dịch trực tiếp trong GameVault!".to_string(),
                    detail: "GameVault tích hợp sẵn bộ đọc/ghi định dạng nhị phân Unreal `.locres` (UTF-16LE). Bạn có thể dịch thẳng bằng AI/Sub bên dưới mà không cần tool ngoài!".to_string(),
                    hint: None,
                });
            } else {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Bước 1: Giải nén file ngôn ngữ `.locres` bằng FModel".to_string(),
                    detail: if has_iostore || pak_encrypted {
                        "Mở thư mục game trong FModel (nhập AES Key nếu game mã hóa — tìm tại kho AES cộng đồng), tìm tới `Content/Localization/Game/en/Game.locres` và Export Raw Data.".to_string()
                    } else {
                        "Mở thư mục `Content/Paks` trong FModel, tìm file `Game.locres` trong `Content/Localization/` và xuất Raw Data.".to_string()
                    },
                    hint: mod_loaders
                        .unreal_paks_dir
                        .as_ref()
                        .map(|p| format!("Thư mục Paks: {}", p.display())),
                });
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Bước 2: Nạp file `.locres` vào GameVault để AI/Sub dịch hàng loạt".to_string(),
                    detail: "Bấm nút 'Dịch file rời (.locres / JSON / CSV...)' ngay bên dưới, chọn file `Game.locres` vừa xuất. GameVault sẽ đọc toàn bộ bảng chuỗi nhị phân, dịch bằng Claude/ChatGPT/Gemini Sub hoặc API rồi ghi lại file `.locres` chuẩn UTF-16LE!".to_string(),
                    hint: Some("Không cần chuyển đổi qua CSV trung gian dễ lỗi định dạng".to_string()),
                });
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: if has_iostore {
                        "Bước 3: Đóng gói Mod & thả vào `Content/Paks/~mods`".to_string()
                    } else {
                        "Bước 3: Đóng gói `.pak` và cài bằng Patch Manager của GameVault".to_string()
                    },
                    detail: if has_iostore {
                        "Đặt file `.locres` đã dịch theo đúng cấu trúc thư mục gốc, dùng `UnrealPak` (hoặc `retoc` cho UE5 IoStore) đóng thành `VietHoa_P.pak` rồi cài vào `Content/Paks/~mods` bằng trình Cài Patch của GameVault.".to_string()
                    } else {
                        "Đóng gói thành `VietHoa_P.pak` bằng UnrealPak (hoặc repak), sau đó chọn file `.pak` đó trong mục 'Cài Patch' của GameVault — app tự đặt vào `~mods` và hỗ trợ gỡ 1-click.".to_string()
                    },
                    hint: Some("Nếu game chặn mod rời, thêm tham số khởi chạy `-fileopenlog` hoặc cài UE4SS".to_string()),
                });
            }
            tools.push(RecommendedTool {
                name: "FModel".to_string(),
                role: "Duyệt & trích xuất `.locres`, Font từ Unreal Pak/IoStore".to_string(),
                url: "https://fmodel.app/".to_string(),
            });
            tools.push(RecommendedTool {
                name: "repak (Unreal Pak Tool)".to_string(),
                role: "Đóng gói file `.pak` nhanh cho `~mods`".to_string(),
                url: "https://github.com/trumank/repak/releases".to_string(),
            });
            if has_iostore {
                tools.push(RecommendedTool {
                    name: "retoc (UE5 IoStore Mod Tool)".to_string(),
                    role: "Chuyển đổi & đóng gói `.utoc/.ucas` cho Unreal Engine 5".to_string(),
                    url: "https://github.com/trumank/retoc/releases".to_string(),
                });
            }
            tools.push(RecommendedTool {
                name: "UE4LocalizationsTool".to_string(),
                role: "Công cụ dự phòng biên tập `.locres` / `.uasset`".to_string(),
                url: "https://github.com/amrshaheen61/UE4LocalizationsTool/releases".to_string(),
            });
        }
        GameEngineKind::RenPy => {
            if !translatable_files.is_empty() {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Dịch trực tiếp file `.rpy` trong GameVault".to_string(),
                    detail: "Chọn các file trong `game/tl/vietnamese/` (hoặc file `.rpy` hiện có) ở mục 'Tự dịch file trực tiếp' bên dưới. GameVault tự giữ nguyên các thẻ `{b}`, `{color=...}`, `[biến]`.".to_string(),
                    hint: None,
                });
            } else {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Giải nén `.rpa` & tạo khung dịch `tl/vietnamese`".to_string(),
                    detail: "Dùng `unrpa` giải nén `game/*.rpa` và `unrpyc` dịch ngược `.rpyc`, hoặc mở game bằng Ren'Py SDK -> Generate Translations -> nhập `vietnamese`.".to_string(),
                    hint: None,
                });
            }
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Cài Font tiếng Việt cho Ren'Py 1-Click".to_string(),
                detail: "Bấm nút 'Vá Font Tiếng Việt (Ren'Py)' để tự chép font hỗ trợ đầy đủ dấu tiếng Việt vào `game/fonts/` và tạo file `game/tl/vietnamese/00_font_vi.rpy`.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "Ren'Py SDK".to_string(),
                role: "Tạo khung bản dịch `tl/vietnamese` chuẩn chính chủ".to_string(),
                url: "https://www.renpy.org/latest.html".to_string(),
            });
            tools.push(RecommendedTool {
                name: "unrpa".to_string(),
                role: "Giải nén gói `.rpa` của game Ren'Py".to_string(),
                url: "https://github.com/Lattyware/unrpa".to_string(),
            });
        }
        GameEngineKind::Godot3 | GameEngineKind::Godot4 => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Giải nén gói `.pck` bằng GDRE Tools".to_string(),
                detail: "Mở file `.pck` (hoặc `.exe` nhúng pck) bằng Godot RE Tools để trích xuất file `.csv`, `.po` hoặc `.translation`.".to_string(),
                hint: None,
            });
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Dịch file `.csv` / `.po` bằng GameVault".to_string(),
                detail: "Dùng nút 'Dịch file rời' bên dưới chọn file `.csv` hoặc `.po` đã xuất để AI/Sub dịch tự động, sau đó đóng lại `.pck` bằng GDRE Tools.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "Godot RE Tools (GDRE)".to_string(),
                role: "Unpack & Repack file `.pck` cho Godot 3/4".to_string(),
                url: "https://github.com/GDRETools/gdsdecomp/releases".to_string(),
            });
        }
        GameEngineKind::GameMaker => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Xuất chuỗi & chỉnh Font bằng UndertaleModTool".to_string(),
                detail: "Mở `data.win` bằng UndertaleModTool -> chạy script `ExportAllStrings.csx` -> nạp file text vào GameVault dịch bằng AI/Sub -> nhập lại bằng `ImportAllStrings.csx`.".to_string(),
                hint: Some("Nhớ thêm dải Unicode tiếng Việt (U+00C0–U+1EF9) vào Font trong data.win!".to_string()),
            });
            tools.push(RecommendedTool {
                name: "UndertaleModTool".to_string(),
                role: "Chỉnh sửa `data.win`, strings và Font Texture của GameMaker".to_string(),
                url: "https://github.com/UnderminersTeam/UndertaleModTool/releases".to_string(),
            });
        }
        GameEngineKind::ReEngine => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Tách file `.msg` từ `re_chunk_000.pak`".to_string(),
                detail: "Dùng REtool kèm file list của game để tách các file hội thoại `.msg.*` trong thư mục `natives/STM/message/`. Dùng REasy / RE_MSG_Editor xuất sang CSV/JSON rồi dịch bằng GameVault.".to_string(),
                hint: Some("Cài mod đã đóng gói bằng Fluffy Mod Manager hoặc Patch Manager".to_string()),
            });
            tools.push(RecommendedTool {
                name: "REtool & Fluffy Mod Manager".to_string(),
                role: "Unpack/Repack file `.pak` và cài mod cho RE Engine".to_string(),
                url: "https://www.fluffyquack.com/".to_string(),
            });
            tools.push(RecommendedTool {
                name: "RE_MSG_Editor".to_string(),
                role: "Chuyển đổi file hội thoại `.msg` của Capcom RE Engine".to_string(),
                url: "https://github.com/dtlnor/RE_MSG_Editor".to_string(),
            });
        }
        GameEngineKind::RpgMakerVxAce | GameEngineKind::RpgMakerXp => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Giải nén gói `.rgss3a` / `.rgssad`".to_string(),
                detail: "Dùng RPGMakerDecrypter giải nén archive RGSS thành thư mục `Data/*.rvdata2`, sau đó dùng Translator++ để xuất JSON/CSV và dịch bằng AI.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "RPGMakerDecrypter".to_string(),
                role: "Giải nén archive `.rgss3a` / `.rgssad`".to_string(),
                url: "https://github.com/uuksu/RPGMakerDecrypter/releases".to_string(),
            });
        }
        GameEngineKind::ElectronOrNwjs => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Giải nén `resources/app.asar`".to_string(),
                detail: "Chạy `npx @electron/asar extract resources/app.asar app_unpacked` để lấy toàn bộ file JSON/JS ngôn ngữ, dịch bằng GameVault rồi đóng lại bằng `asar pack`.".to_string(),
                hint: Some("HTML/CSS hỗ trợ tiếng Việt sẵn, rất ít khi lỗi font!".to_string()),
            });
        }
        GameEngineKind::Kirikiri => {
            steps.push(PlaybookStep {
                step_num: steps.len() + 1,
                title: "Giải nén file `.xp3` bằng GARbro".to_string(),
                detail: "Dùng GARbro giải nén file `.ks` / `.tjs` kịch bản Visual Novel, dịch bằng AI/Sub rồi đặt vào thư mục `patch/` hoặc đóng gói lại `.xp3`.".to_string(),
                hint: None,
            });
            tools.push(RecommendedTool {
                name: "GARbro".to_string(),
                role: "Giải nén tài nguyên Visual Novel (.xp3, .arc, .pfs...)".to_string(),
                url: "https://github.com/morkt/GARbro/releases".to_string(),
            });
        }
        _ => {
            if !translatable_files.is_empty() {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Dịch trực tiếp các file text mở đã quét được".to_string(),
                    detail: format!(
                        "GameVault đã phát hiện {} file ngôn ngữ/text mở. Hãy chọn file ở danh sách bên dưới và bấm 'Dịch bằng AI/Sub' (tự động sao lưu bản gốc trước khi ghi).",
                        translatable_files.len()
                    ),
                    hint: None,
                });
            } else {
                steps.push(PlaybookStep {
                    step_num: steps.len() + 1,
                    title: "Kiểm tra bản dịch cộng đồng hoặc quét archive bằng QuickBMS".to_string(),
                    detail: "Game dùng engine riêng và không để lộ file text rời. Nên kiểm tra tab 'Tìm theo tên' trước; nếu muốn tự Việt hóa, dùng QuickBMS / AssetStudio / x64dbg để tìm định dạng gói tài nguyên.".to_string(),
                    hint: if !fonts_found.is_empty() {
                        Some(format!("Phát hiện font mở: {}", fonts_found[0]))
                    } else {
                        None
                    },
                });
                tools.push(RecommendedTool {
                    name: "QuickBMS".to_string(),
                    role: "Hỗ trợ giải nén hàng ngàn định dạng archive game PC".to_string(),
                    url: "https://aluigi.altervista.org/quickbms.htm".to_string(),
                });
            }
        }
    }

    let _ = feasibility;
    (steps, tools)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GamePlatform, PlayStatus, UpdateStatus, VersionSource};

    fn dummy_game(path: PathBuf) -> GameEntry {
        GameEntry {
            id: "test-game".into(),
            name: "Test Game".into(),
            folder_name: "Test Game".into(),
            path,
            scan_root: PathBuf::from("."),
            drive: "E:".into(),
            executable: None,
            detected_version: None,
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
            steam_appid: None,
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
            platform: GamePlatform::Unknown,
            gog_product_id: None,
            official_update: None,
        }
    }

    #[test]
    fn detects_rpg_maker_mv_as_direct_translatable() {
        let tmp = std::env::temp_dir().join(format!("gv_tech_rm_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("www").join("data")).unwrap();
        fs::write(
            tmp.join("www").join("data").join("System.json"),
            r#"{"gameTitle":"Demo RPG","terms":{"basic":["HP","MP"]}}"#,
        )
        .unwrap();
        fs::write(
            tmp.join("www").join("data").join("Items.json"),
            r#"[null,{"id":1,"name":"Potion","description":"Restores HP."}]"#,
        )
        .unwrap();

        let prof = analyze_game_tech(&dummy_game(tmp.clone()));
        assert_eq!(prof.engine, GameEngineKind::RpgMakerMv);
        assert_eq!(prof.feasibility, FeasibilityLevel::DirectTranslatable);
        assert!(prof.can_direct_translate);
        assert_eq!(prof.translatable_files.len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_unity_il2cpp_and_anticheat() {
        let tmp = std::env::temp_dir().join(format!("gv_tech_uni_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("Demo_Data").join("il2cpp_data").join("Metadata")).unwrap();
        fs::write(tmp.join("UnityPlayer.dll"), b"MZ").unwrap();
        fs::write(tmp.join("GameAssembly.dll"), b"MZ").unwrap();
        fs::write(
            tmp.join("Demo_Data")
                .join("il2cpp_data")
                .join("Metadata")
                .join("global-metadata.dat"),
            b"meta",
        )
        .unwrap();

        let prof = analyze_game_tech(&dummy_game(tmp.clone()));
        assert_eq!(prof.engine, GameEngineKind::UnityIl2Cpp);
        assert_eq!(prof.feasibility, FeasibilityLevel::AutoTranslateReady);
        assert!(prof.can_install_unity_autotranslator);

        // Now add EasyAntiCheat -> must downgrade to ProtectedOrHard
        fs::create_dir_all(tmp.join("EasyAntiCheat")).unwrap();
        let prof_eac = analyze_game_tech(&dummy_game(tmp.clone()));
        assert_eq!(prof_eac.feasibility, FeasibilityLevel::ProtectedOrHard);
        assert!(!prof_eac.can_install_unity_autotranslator);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_unreal5_iostore() {
        let tmp = std::env::temp_dir().join(format!("gv_tech_ue5_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("MyGame").join("Content").join("Paks")).unwrap();
        fs::write(
            tmp.join("MyGame")
                .join("Content")
                .join("Paks")
                .join("MyGame-Windows.utoc"),
            b"utoc",
        )
        .unwrap();

        let prof = analyze_game_tech(&dummy_game(tmp.clone()));
        assert_eq!(prof.engine, GameEngineKind::Unreal5);
        assert!(prof.has_iostore);
        assert_eq!(prof.feasibility, FeasibilityLevel::ToolRequired);

        let _ = fs::remove_dir_all(&tmp);
    }
}
