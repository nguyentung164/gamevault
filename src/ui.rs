use crate::analytics;
use crate::app_updater::AppReleaseInfo;
use crate::automation::{self, FolderWatcher};
use crate::cleaner::{CleanerReport, JunkKind};
use crate::disk::{self, DriveDiskInfo};
use crate::icons;
use crate::link_tools::LinkHealth;
use crate::models::{
    AppData, GameEntry, PlayStatus, ScanFolder, SiteMode, SiteSource, SiteTestResult, SortBy,
    SortDirection, UpdateStatus, ViewMode, filter_and_sort_games, format_playtime,
};
use crate::move_game::MoveProgress;
use crate::pcgw::PcgwGameInfo;
use crate::release_feed::ReleaseFeedReport;
use crate::save_manager::SaveBackupInfo;
use crate::scanner::{self, extract_drive_label};
use crate::scraper_engine;
use crate::steam_art::{self, SteamSearchCandidate};
use crate::steam_news::PatchNoteItem;
use crate::storage;
use crate::tray::TrayController;
use crate::ui_uninstaller::UninstallModalState;
use chrono::{DateTime, Utc};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    input::{InputEvent, InputState},
    notification::Notification,
};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, MouseMoveEvent, ParentElement as _, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _,
};
use rayon::prelude::*;
use reqwest::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

gpui_kit::actions!(
    gamevault,
    [
        FocusSearch,
        OpenCommandPalette,
        CloseOverlay,
        ScanFolders,
        CheckUpdates,
        SelectPrevGame,
        SelectNextGame,
        LaunchSelectedGame,
    ]
);

enum EnrichUpdate {
    Local {
        id: String,
        name: String,
        size: u64,
        installed_at: Option<DateTime<Utc>>,
        icon_path: Option<PathBuf>,
    },
    Artwork {
        id: String,
        name: String,
        steam_appid: Option<u32>,
        cover_path: Option<PathBuf>,
        banner_path: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Dashboard,
    Library,
    Updates,
    History,
    VietHoa,
    Cleaner,
    DiskUsage,
    Folders,
    Sites,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdatesSubTab {
    #[default]
    UpdateAvailable,
    NeedsReview,
    StoreNewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Downloads,
    Scanning,
    Tray,
    Updates,
    Shortcuts,
    About,
}

impl SettingsSection {
    pub const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Downloads,
        Self::Scanning,
        Self::Tray,
        Self::Updates,
        Self::Shortcuts,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Giao diện",
            Self::Downloads => "Tải xuống & Host",
            Self::Scanning => "Quét & Theo dõi",
            Self::Tray => "Khay & Thông báo",
            Self::Updates => "Cập nhật app",
            Self::Shortcuts => "Phím tắt",
            Self::About => "Giới thiệu",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VietHoaSubTab {
    #[default]
    Search,
    LibraryScan,
    TechLab,
    AiHub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryRangeFilter {
    #[default]
    All,
    Today,
    Last7Days,
    Last30Days,
}

impl HistoryRangeFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::Today => "Hôm nay",
            Self::Last7Days => "7 ngày",
            Self::Last30Days => "30 ngày",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistorySyncFilter {
    #[default]
    All,
    PendingUpdate,
    Synced,
}

impl HistorySyncFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Mọi trạng thái",
            Self::PendingUpdate => "Chờ cập nhật",
            Self::Synced => "Đã đồng bộ",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeedSubTab {
    #[default]
    WebReleases,
    Wishlist,
    LocalHistory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeedMatchFilter {
    #[default]
    All,
    OwnedOnly,
    NewerForOwned,
    NewDiscovery,
}

impl FeedMatchFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::OwnedOnly => "Game bạn cài",
            Self::NewerForOwned => "Bản mới cho bạn",
            Self::NewDiscovery => "Game mới",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Overview,
    PatchNotes,
    SaveAndMove,
    History,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    All,
    UpdateAvailable,
    NeedsReview,
    UpToDate,
    Unchecked,
}

impl StatusFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::UpdateAvailable => "Có bản mới",
            Self::NeedsReview => "Cần đối chiếu",
            Self::UpToDate => "Mới nhất",
            Self::Unchecked => "Chưa kiểm tra",
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppUpdateUiState {
    Idle,
    Checking,
    UpToDate {
        checked_at: DateTime<Utc>,
        latest_tag: Option<String>,
    },
    NoReleasesYet {
        checked_at: DateTime<Utc>,
    },
    Available(AppReleaseInfo),
    Downloading {
        release: AppReleaseInfo,
        downloaded: u64,
        total: Option<u64>,
        stage_label: String,
    },
    Installing {
        release: AppReleaseInfo,
    },
    Error {
        message: String,
        release: Option<AppReleaseInfo>,
    },
}

pub struct DriveGroup {
    pub drive: String,
    pub games: Vec<GameEntry>,
    pub total_size: u64,
    pub updates_count: usize,
}

pub struct GameVaultApp {
    pub data: AppData,
    pub runtime: Arc<Runtime>,
    pub http_client: Client,
    pub focus_handle: FocusHandle,

    pub active_tab: ActiveTab,
    pub updates_sub_tab: UpdatesSubTab,
    pub settings_section: SettingsSection,
    pub settings_search_query: String,
    pub settings_search_input: Entity<InputState>,
    pub sites_add_drawer_open: bool,
    pub cleaner_enabled_kinds: HashSet<JunkKind>,
    pub cleaner_drive_filter: Option<String>,
    pub hero_featured_index: usize,
    pub dashboard_audit_filter: u8,
    pub theme_menu_open: bool,
    pub toast_message: Option<(ToastTone, String, u64)>,
    pub toast_seq: u64,
    pub status_filter: StatusFilter,
    pub favorites_only: bool,
    pub play_status_filter: Option<PlayStatus>,
    pub tag_filter: Option<String>,
    pub drive_filter: Option<String>,
    pub search_query: String,
    pub selected_game_id: Option<String>,
    pub selected_bulk_ids: HashSet<String>,
    pub collapsed_drives: BTreeSet<String>,
    pub sidebar_collapsed_override: Option<bool>,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub is_resizing_inspector: bool,
    pub show_filter_drawer: bool,
    pub show_table_columns_drawer: bool,
    pub resizing_table_col: Option<(crate::models::TableColumn, f32, f32)>,
    pub bulk_select_mode: bool,

    // Real Windows drive free/total disk space stats & active playtime session
    pub drive_stats: HashMap<String, DriveDiskInfo>,
    pub(crate) disk_usage: crate::ui_disk_usage::DiskUsageState,
    pub folder_exists: HashMap<String, bool>,
    pub running_game_id: Option<String>,
    art_checked_ids: HashSet<String>,

    // Wave 1 & 2 Pro feature state
    pub cleaner_report: Option<CleanerReport>,
    pub cleaner_selected_ids: HashSet<String>,
    pub cleaner_kind_filter: Option<JunkKind>,
    pub is_scanning_junk: bool,
    pub is_cleaning_junk: bool,

    // Dedicated Release Radar (Web Feed), Wishlist & Local Update History page state
    pub feed_sub_tab: FeedSubTab,
    pub feed_match_filter: FeedMatchFilter,
    pub feed_site_filter: Option<String>,
    pub feed_links_only: bool,
    pub release_feed: Option<ReleaseFeedReport>,
    pub is_loading_feed: bool,
    pub history_range: HistoryRangeFilter,
    pub history_sync_filter: HistorySyncFilter,
    pub history_site_filter: Option<String>,
    pub history_search_query: String,
    pub history_search_input: Entity<InputState>,

    // Steam Match & Custom Artwork Picker modal state (A1)
    pub steam_picker_game_id: Option<String>,
    pub steam_picker_input: Entity<InputState>,
    pub steam_picker_results: Vec<SteamSearchCandidate>,
    pub is_searching_steam: bool,
    pub is_applying_steam_art: bool,

    // Windows System Tray controller (A4)
    pub tray_controller: Option<TrayController>,
    pub force_quit: bool,

    // In-app self-updater state (GitHub Releases)
    pub app_update_state: AppUpdateUiState,
    pub app_update_modal_open: bool,
    pub app_update_notes_scroll: ScrollHandle,

    // Deep Uninstaller visual modal & queue state
    pub uninstall_modal: Option<UninstallModalState>,
    pub uninstall_scroll: ScrollHandle,
    pub uninstall_queue: Vec<String>,

    // Dedicated Vietnamese Localization (Việt hóa) Finder & Library Scanner state
    pub viethoa_sub_tab: VietHoaSubTab,
    pub viethoa_search_input: Entity<InputState>,
    pub viethoa_search_report: Option<crate::viethoa::VietHoaSearchReport>,
    pub is_searching_viethoa: bool,
    pub viethoa_source_filter: Option<crate::viethoa::VietHoaSource>,
    pub viethoa_free_only: bool,
    pub viethoa_library_scan: Option<crate::viethoa::LibraryVietHoaScanReport>,
    pub is_scanning_viethoa_library: bool,
    pub viethoa_game_cache: HashMap<String, crate::viethoa::VietHoaSearchReport>,
    pub is_loading_game_viethoa: bool,

    // VietHoa Tech Scanner, 1-Click Unity Auto-Translator, Built-in AI/Sub Translator & Patch Rollback state
    pub viethoa_tech_report: Option<crate::viethoa_tech::LibraryTechReport>,
    pub viethoa_tech_cache: HashMap<String, crate::viethoa_tech::GameTechProfile>,
    pub is_scanning_viethoa_tech: bool,
    pub viethoa_tech_selected_game_id: Option<String>,
    pub viethoa_tech_feasibility_filter: Option<crate::viethoa_tech::FeasibilityLevel>,
    pub viethoa_tech_engine_filter: Option<crate::viethoa_tech::GameEngineKind>,
    pub viethoa_tech_search_query: String,
    pub viethoa_tech_search_input: Entity<InputState>,
    pub viethoa_selected_files: HashSet<PathBuf>,
    pub viethoa_game_patches: HashMap<String, Vec<crate::viethoa_patch::InstalledPatchRecord>>,
    pub viethoa_managed_patch_game_ids: HashSet<String>,
    pub is_installing_unity_auto: bool,
    pub unity_auto_status: Option<String>,
    pub unity_auto_endpoint: crate::viethoa_unity::UnityAutoEndpoint,
    pub is_translating_files: bool,
    pub translation_progress: Option<(usize, usize, String)>,
    pub last_translation_summary: Option<crate::viethoa_translator::FileTranslationSummary>,
    pub web_prompt_session: Option<crate::viethoa_translator::WebPromptSession>,
    pub web_prompt_response_input: Entity<InputState>,
    pub detected_sub_clis: Vec<crate::viethoa_ai::DetectedCliStatus>,
    pub is_testing_ai: bool,
    pub ai_test_output: Option<Result<String, String>>,
    pub ai_show_api_key: bool,
    pub ai_bridge_handle: Option<crate::viethoa_ai::LocalBridgeHandle>,
    pub ai_model_input: Entity<InputState>,
    pub ai_endpoint_input: Entity<InputState>,
    pub ai_api_key_input: Entity<InputState>,
    pub ai_cli_path_input: Entity<InputState>,
    pub ai_glossary_input: Entity<InputState>,
    pub ai_bridge_port_input: Entity<InputState>,
    pub ai_test_sample_input: Entity<InputState>,
    pub viethoa_ai_drawer_open: bool,
    pub viethoa_studio_step: u8,
    pub viethoa_show_tech_details: bool,
    pub viethoa_show_hard_group: bool,
    pub viethoa_show_advanced_ai: bool,

    // Persistent Scroll Handles across all tabs + virtualized Library List (B1)
    pub library_scroll: ScrollHandle,
    pub library_list_scroll: UniformListScrollHandle,
    pub dashboard_scroll: ScrollHandle,
    pub feed_scroll: ScrollHandle,
    pub viethoa_scroll: ScrollHandle,
    pub cleaner_scroll: ScrollHandle,
    pub folders_scroll: ScrollHandle,
    pub sites_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,

    pub patch_notes_cache: HashMap<u32, Vec<PatchNoteItem>>,
    pub is_loading_patch_notes: bool,
    pub pcgw_cache: HashMap<String, PcgwGameInfo>,
    pub is_loading_pcgw: bool,
    pub sidebar_drive_idx: usize,
    pub dashboard_pick_seed: usize,
    pub link_health_map: HashMap<String, LinkHealth>,
    pub is_checking_links: bool,
    pub save_backups: Vec<SaveBackupInfo>,
    pub is_backing_up_save: bool,
    pub move_progress: Option<(String, MoveProgress)>,

    pub command_palette_open: bool,
    pub command_palette_query: String,
    pub command_palette_selected: usize,
    pub command_palette_scroll: ScrollHandle,
    pub quick_version_game_id: Option<String>,
    pub folder_watcher: Option<FolderWatcher>,

    // Transient async UI status & live streaming progress
    pub is_scanning: bool,
    pub enrich_progress: Option<(usize, usize, String)>,
    pub is_checking_all: bool,
    pub check_progress: Option<(usize, usize, String)>,
    pub is_testing_site: bool,
    pub site_test_result: Option<SiteTestResult>,
    pub show_advanced_site_fields: bool,
    pub editing_site_id: Option<String>,
    pub new_site_mode: SiteMode,
    pub show_manual_edit: bool,
    pub status_banner: Option<String>,

    // Retained GPUI InputState entities
    pub search_input: Entity<InputState>,
    pub folder_path_input: Entity<InputState>,
    pub command_palette_input: Entity<InputState>,
    pub quick_version_input: Entity<InputState>,
    pub new_tag_input: Entity<InputState>,
    pub new_watch_url_input: Entity<InputState>,
    pub downloader_cmd_input: Entity<InputState>,
    pub new_collection_input: Entity<InputState>,

    // Inspector manual override & personal notes inputs
    pub edit_name_input: Entity<InputState>,
    pub edit_version_input: Entity<InputState>,
    pub edit_url_input: Entity<InputState>,
    pub edit_notes_input: Entity<InputState>,

    // Site form inputs
    pub site_name_input: Entity<InputState>,
    pub site_url_input: Entity<InputState>,
    pub site_search_tpl_input: Entity<InputState>,
    pub site_result_sel_input: Entity<InputState>,
    pub site_ver_sel_input: Entity<InputState>,
    pub site_ver_regex_input: Entity<InputState>,
    pub site_dl_sel_input: Entity<InputState>,
    pub site_hosts_input: Entity<InputState>,
    pub site_test_query_input: Entity<InputState>,

    _subscriptions: Vec<Subscription>,
}

impl Focusable for GameVaultApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl GameVaultApp {
    pub fn new(
        data: AppData,
        runtime: Arc<Runtime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let http_client = scraper_engine::build_http_client().expect("build reqwest client");
        let focus_handle = cx.focus_handle();

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Lọc trong danh sách... (Ctrl+F)")
        });
        let settings_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Tìm cài đặt...")
        });
        let history_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Tìm game, phiên bản hoặc nguồn...")
        });
        let folder_path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("VD: D:\\Games hoặc E:\\Indie Games")
        });
        let command_palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Gõ tên game hoặc lệnh nhanh (> quét, > lưới, > theme, > dọn rác)...")
        });
        let quick_version_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Nhập version nhanh (VD: v1.4.2 hoặc Build 24079586)")
        });
        let steam_picker_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Nhập tên game chuẩn trên Steam (VD: Cyberpunk 2077)...")
        });
        let viethoa_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Nhập tên game muốn tìm Việt hóa (VD: Hades II, Witcher 3, Red Dead)...")
        });
        let viethoa_tech_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Lọc tên game hoặc engine...")
        });
        let web_prompt_response_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Dán JSON kết quả dịch từ ChatGPT / Claude / Gemini Web vào đây...")
        });
        let init_ai = data.viethoa_ai_config.clone();
        let ai_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Để trống = model mặc định của gói Sub / Provider")
                .default_value(init_ai.model.clone())
        });
        let ai_endpoint_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("VD: http://127.0.0.1:11434/v1/chat/completions hoặc URL Sub Proxy")
                .default_value(init_ai.endpoint_url.clone())
        });
        let ai_api_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Chỉ cần khi dùng API Key trực tiếp (để trống nếu dùng gói Sub / Ollama)")
                .default_value(init_ai.api_key.clone())
        });
        let ai_cli_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Tự động tìm trên máy (tuỳ chọn nhập đường dẫn claude/codex/gemini/copilot)")
                .default_value(init_ai.cli_path_override.clone())
        });
        let ai_glossary_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("VD: Hero=Anh Hùng; Gold=Vàng; Mana=Pháp Lực (phân cách bằng dấu ; hoặc dòng)")
                .default_value(init_ai.glossary.clone())
        });
        let ai_bridge_port_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("18765")
                .default_value(init_ai.bridge_port.to_string())
        });
        let ai_test_sample_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Nhập câu thoại game mẫu để test dịch...")
                .default_value("Welcome, traveler! Press [E] to speak with \\N[1] and claim 500 Gold.")
        });
        let new_tag_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Thêm thẻ mới (VD: Việt hóa, Co-op)...")
        });
        let new_watch_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Dán URL bài viết từ trang khác để theo dõi song song...")
        });
        let init_dl_cmd = data.host_prefs.external_downloader_cmd.clone();
        let downloader_cmd_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("VD: \"C:\\Program Files (x86)\\Internet Download Manager\\IDMan.exe\" /d {url} /n")
                .default_value(init_dl_cmd)
        });
        let new_collection_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Tên bộ sưu tập / thẻ mới...")
        });

        let edit_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Tên chuẩn để tìm trên web"));
        let edit_version_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("VD: v1.4.2 hoặc Build 15432100"));
        let edit_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Dán link bài viết game cụ thể để check trực tiếp (tuỳ chọn)")
        });
        let edit_notes_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Ghi chú cá nhân (Việt hóa, mods, thư mục save...)")
        });

        let site_name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("VD: OVAgames / SKIDROW / Site..."));
        let site_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("VD: https://example-games.com"));
        let site_search_tpl_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("VD: https://example-games.com/?s={query}")
        });
        let site_result_sel_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("CSS selector kết quả tìm (để trống = tự động)")
        });
        let site_ver_sel_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("CSS selector vùng version (để trống = tự động)")
        });
        let site_ver_regex_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Regex bắt version (tuỳ chọn, group 1)")
        });
        let site_dl_sel_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("CSS selector vùng link tải (để trống = lọc mọi link host)")
        });
        let site_hosts_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Host thêm ngoài mặc định, cách nhau dấu phẩy (vd: myhost.io, dl.site)")
        });
        let default_test_query = data
            .games
            .first()
            .map(|g| g.display_name().to_string())
            .unwrap_or_else(|| "Hades II".to_string());
        let site_test_query_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Tên game để thử tìm trên web...")
                .default_value(default_test_query)
        });

        let search_sub = cx.subscribe_in(&search_input, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_query = state.read(cx).value().to_string();
                cx.notify();
            }
        });

        let history_search_sub =
            cx.subscribe_in(&history_search_input, window, |this, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.history_search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            });

        let notes_sub =
            cx.subscribe_in(&edit_notes_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.save_selected_game_notes(false, window, cx);
                }
            });

        let palette_sub =
            cx.subscribe_in(&command_palette_input, window, |this, state, event, window, cx| {
                match event {
                    InputEvent::Change => {
                        this.command_palette_query = state.read(cx).value().to_string();
                        this.command_palette_selected = 0;
                        this.command_palette_scroll.scroll_to_item(0);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.execute_selected_palette_item(window, cx);
                    }
                    _ => {}
                }
            });

        let quick_ver_sub =
            cx.subscribe_in(&quick_version_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.commit_quick_version_edit(window, cx);
                }
            });

        let steam_picker_sub =
            cx.subscribe_in(&steam_picker_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.run_steam_picker_search(window, cx);
                }
            });

        let viethoa_search_sub =
            cx.subscribe_in(&viethoa_search_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.run_viethoa_search(window, cx);
                }
            });

        let viethoa_tech_search_sub = cx.subscribe_in(
            &viethoa_tech_search_input,
            window,
            |this, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.viethoa_tech_search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );

        let settings_search_sub = cx.subscribe_in(
            &settings_search_input,
            window,
            |this, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.settings_search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );

        let selected_game_id = data.games.first().map(|g| g.id.clone());

        let mut app = Self {
            data,
            runtime,
            http_client,
            focus_handle,
            active_tab: ActiveTab::Dashboard,
            updates_sub_tab: UpdatesSubTab::UpdateAvailable,
            settings_section: SettingsSection::Appearance,
            settings_search_query: String::new(),
            settings_search_input,
            sites_add_drawer_open: false,
            cleaner_enabled_kinds: [
                JunkKind::RedistFolder,
                JunkKind::OriginalBackup,
                JunkKind::LeftoverArchive,
                JunkKind::ForeignLanguagePack,
            ]
            .into_iter()
            .collect(),
            cleaner_drive_filter: None,
            hero_featured_index: 0,
            dashboard_audit_filter: 0,
            theme_menu_open: false,
            toast_message: None,
            toast_seq: 0,
            status_filter: StatusFilter::All,
            favorites_only: false,
            play_status_filter: None,
            tag_filter: None,
            drive_filter: None,
            search_query: String::new(),
            selected_game_id,
            selected_bulk_ids: HashSet::new(),
            collapsed_drives: BTreeSet::new(),
            sidebar_collapsed_override: None,
            inspector_open: true,
            inspector_tab: InspectorTab::Overview,
            is_resizing_inspector: false,
            show_filter_drawer: false,
            show_table_columns_drawer: false,
            resizing_table_col: None,
            bulk_select_mode: false,
            drive_stats: HashMap::new(),
            disk_usage: crate::ui_disk_usage::DiskUsageState::default(),
            folder_exists: HashMap::new(),
            running_game_id: None,
            art_checked_ids: HashSet::new(),
            cleaner_report: None,
            cleaner_selected_ids: HashSet::new(),
            cleaner_kind_filter: None,
            is_scanning_junk: false,
            is_cleaning_junk: false,
            feed_sub_tab: FeedSubTab::WebReleases,
            feed_match_filter: FeedMatchFilter::All,
            feed_site_filter: None,
            feed_links_only: false,
            release_feed: None,
            is_loading_feed: false,
            history_range: HistoryRangeFilter::All,
            history_sync_filter: HistorySyncFilter::All,
            history_site_filter: None,
            history_search_query: String::new(),
            history_search_input,
            steam_picker_game_id: None,
            steam_picker_input,
            steam_picker_results: Vec::new(),
            is_searching_steam: false,
            is_applying_steam_art: false,
            tray_controller: None,
            force_quit: false,
            app_update_state: AppUpdateUiState::Idle,
            app_update_modal_open: false,
            app_update_notes_scroll: ScrollHandle::new(),
            uninstall_modal: None,
            uninstall_scroll: ScrollHandle::new(),
            uninstall_queue: Vec::new(),
            viethoa_sub_tab: VietHoaSubTab::Search,
            viethoa_search_input,
            viethoa_search_report: None,
            is_searching_viethoa: false,
            viethoa_source_filter: None,
            viethoa_free_only: false,
            viethoa_library_scan: None,
            is_scanning_viethoa_library: false,
            viethoa_game_cache: HashMap::new(),
            is_loading_game_viethoa: false,
            viethoa_tech_report: None,
            viethoa_tech_cache: HashMap::new(),
            is_scanning_viethoa_tech: false,
            viethoa_tech_selected_game_id: None,
            viethoa_tech_feasibility_filter: None,
            viethoa_tech_engine_filter: None,
            viethoa_tech_search_query: String::new(),
            viethoa_tech_search_input,
            viethoa_selected_files: HashSet::new(),
            viethoa_game_patches: HashMap::new(),
            viethoa_managed_patch_game_ids: crate::viethoa_patch::list_all_managed_patch_game_ids(),
            is_installing_unity_auto: false,
            unity_auto_status: None,
            unity_auto_endpoint: crate::viethoa_unity::UnityAutoEndpoint::GameVaultAiBridge,
            is_translating_files: false,
            translation_progress: None,
            last_translation_summary: None,
            web_prompt_session: None,
            web_prompt_response_input,
            detected_sub_clis: Vec::new(),
            is_testing_ai: false,
            ai_test_output: None,
            ai_show_api_key: false,
            ai_bridge_handle: None,
            ai_model_input,
            ai_endpoint_input,
            ai_api_key_input,
            ai_cli_path_input,
            ai_glossary_input,
            ai_bridge_port_input,
            ai_test_sample_input,
            viethoa_ai_drawer_open: false,
            viethoa_studio_step: 1,
            viethoa_show_tech_details: false,
            viethoa_show_hard_group: false,
            viethoa_show_advanced_ai: false,
            library_scroll: ScrollHandle::new(),
            library_list_scroll: UniformListScrollHandle::new(),
            dashboard_scroll: ScrollHandle::new(),
            feed_scroll: ScrollHandle::new(),
            viethoa_scroll: ScrollHandle::new(),
            cleaner_scroll: ScrollHandle::new(),
            folders_scroll: ScrollHandle::new(),
            sites_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            patch_notes_cache: HashMap::new(),
            is_loading_patch_notes: false,
            pcgw_cache: HashMap::new(),
            is_loading_pcgw: false,
            sidebar_drive_idx: 0,
            dashboard_pick_seed: 0,
            link_health_map: HashMap::new(),
            is_checking_links: false,
            save_backups: Vec::new(),
            is_backing_up_save: false,
            move_progress: None,
            command_palette_open: false,
            command_palette_query: String::new(),
            command_palette_selected: 0,
            command_palette_scroll: ScrollHandle::new(),
            quick_version_game_id: None,
            folder_watcher: None,
            is_scanning: false,
            enrich_progress: None,
            is_checking_all: false,
            check_progress: None,
            is_testing_site: false,
            site_test_result: None,
            show_advanced_site_fields: false,
            editing_site_id: None,
            new_site_mode: SiteMode::WordPressJson,
            show_manual_edit: false,
            status_banner: None,
            search_input,
            folder_path_input,
            command_palette_input,
            quick_version_input,
            new_tag_input,
            new_watch_url_input,
            downloader_cmd_input,
            new_collection_input,
            edit_name_input,
            edit_version_input,
            edit_url_input,
            edit_notes_input,
            site_name_input,
            site_url_input,
            site_search_tpl_input,
            site_result_sel_input,
            site_ver_sel_input,
            site_ver_regex_input,
            site_dl_sel_input,
            site_hosts_input,
            site_test_query_input,
            _subscriptions: vec![
                search_sub,
                history_search_sub,
                notes_sub,
                palette_sub,
                quick_ver_sub,
                steam_picker_sub,
                viethoa_search_sub,
                viethoa_tech_search_sub,
                settings_search_sub,
            ],
        };

        app.refresh_drive_stats();
        let init_font_sz = crate::models::clamp_ui_font_size(app.data.ui_font_size_px);
        window.set_rem_size(gpui_kit::px(init_font_sz));
        app.focus_handle.focus(window, cx);

        if let Some(id) = app.selected_game_id.clone() {
            app.sync_inspector_inputs(&id, window, cx);
            app.refresh_selected_save_backups();
        }

        #[cfg(debug_assertions)]
        let shot_tour = crate::shot_tour::is_shot_tour_active();
        #[cfg(not(debug_assertions))]
        let shot_tour = false;

        if !shot_tour {
            // Start Windows System Tray + intercept Close (×) when minimize_to_tray is enabled
            app.init_system_tray(window, cx);
            let app_weak_close = cx.entity().downgrade();
            window.on_window_should_close(cx, move |_window, cx| {
                if let Some(ent) = app_weak_close.upgrade() {
                    let state = ent.read(cx);
                    if state.data.minimize_to_tray && !state.force_quit {
                        if let Some(tray) = state.tray_controller.as_ref() {
                            if tray.hide_main_window() {
                                return false;
                            }
                        }
                    }
                }
                true
            });

            // Start optional background folder watcher & periodic auto-check scheduler
            app.restart_folder_watcher(window, cx);
            app.start_periodic_auto_check_loop(window, cx);

            // Silently check GitHub Releases for a newer version of GameVault on startup
            if app.data.auto_check_app_updates {
                app.schedule_startup_app_update_check(window, cx);
            }

            // Automatically enrich any games missing logo / folder size / install date / Steam artwork right on startup!
            if app.has_games_needing_enrichment() {
                app.start_background_enrichment(false, window, cx);
            }
        }

        #[cfg(debug_assertions)]
        crate::shot_tour::maybe_start_shot_tour(&mut app, window, cx);

        app
    }

    pub fn refresh_drive_stats(&mut self) {
        let mut drives = Vec::new();
        for g in &self.data.games {
            if g.drive.trim().is_empty() {
                drives.push(extract_drive_label(&g.path));
            } else {
                drives.push(g.drive.clone());
            }
        }
        self.folder_exists.clear();
        for f in &self.data.scan_folders {
            drives.push(extract_drive_label(&f.path));
            self.folder_exists.insert(f.id.clone(), f.path.exists());
        }
        self.drive_stats = disk::collect_drive_stats(drives);
    }

    pub fn persist(&self) {
        if let Err(err) = storage::save_app_data(&self.data) {
            eprintln!("Failed to persist GameVault data: {err:#}");
        }
    }

    pub fn has_games_needing_enrichment(&self) -> bool {
        self.data.games.iter().any(|g| {
            g.size_bytes.is_none()
                || g.installed_at.is_none()
                || g.icon_path.as_ref().is_none_or(|p| !p.is_file())
                || (!self.art_checked_ids.contains(&g.id)
                    && (g.cover_path.as_ref().is_none_or(|p| !p.is_file())
                        || g.banner_path.as_ref().is_none_or(|p| !p.is_file())))
        })
    }

    pub fn available_drives(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for g in &self.data.games {
            set.insert(g.drive.clone());
        }
        set.into_iter().collect()
    }

    pub fn total_library_size(&self) -> u64 {
        self.data
            .games
            .iter()
            .filter_map(|g| g.size_bytes)
            .sum()
    }

    pub fn count_updates(&self) -> usize {
        self.data
            .games
            .iter()
            .filter(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
            .count()
    }

    pub fn count_needs_review(&self) -> usize {
        self.data
            .games
            .iter()
            .filter(|g| matches!(g.status, UpdateStatus::NeedsReview))
            .count()
    }

    pub fn count_favorites(&self) -> usize {
        self.data.games.iter().filter(|g| g.favorite).count()
    }

    pub fn count_history_events(&self) -> usize {
        self.data
            .games
            .iter()
            .map(|g| g.update_history.len())
            .sum()
    }

    pub fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        if self.data.view_mode != mode {
            self.data.view_mode = mode;
            self.persist();
            cx.notify();
        }
    }

    pub fn toggle_favorites_only(&mut self, cx: &mut Context<Self>) {
        self.favorites_only = !self.favorites_only;
        if self.favorites_only {
            self.active_tab = ActiveTab::Library;
        }
        cx.notify();
    }

    pub fn toggle_favorite(&mut self, game_id: &str, cx: &mut Context<Self>) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.favorite = !game.favorite;
            self.persist();
            cx.notify();
        }
    }

    pub fn set_play_status(&mut self, game_id: &str, status: PlayStatus, cx: &mut Context<Self>) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.play_status = status;
            self.persist();
            cx.notify();
        }
    }

    pub fn save_selected_game_notes(
        &mut self,
        show_toast: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        let new_notes = self.edit_notes_input.read(cx).value().trim().to_string();
        let mut changed = false;
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            if game.notes != new_notes {
                game.notes = new_notes;
                changed = true;
            }
        }
        if changed {
            self.persist();
            cx.notify();
        }
        if show_toast {
            window.push_notification(Notification::success("Đã lưu ghi chú cho game"), cx);
        }
    }

    pub fn launch_game(&mut self, game_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(running_id) = &self.running_game_id {
            if running_id == &game_id {
                window.push_notification(Notification::info("Game này đang chạy..."), cx);
            } else {
                let running_name = self
                    .data
                    .games
                    .iter()
                    .find(|g| g.id == *running_id)
                    .map(|g| g.display_name().to_string())
                    .unwrap_or_else(|| "một game khác".to_string());
                window.push_notification(
                    Notification::warning(format!(
                        "Đang chạy {running_name}. Hãy đóng game đó trước để tính giờ chơi chính xác."
                    )),
                    cx,
                );
            }
            return;
        }

        let Some((name, exe)) = self
            .data
            .games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| (g.display_name().to_string(), g.executable.clone()))
        else {
            return;
        };

        let Some(exe_path) = exe.filter(|p| p.is_file()) else {
            window.push_notification(
                Notification::warning("Không tìm thấy file .exe hợp lệ để khởi chạy game này"),
                cx,
            );
            return;
        };

        let mut cmd = std::process::Command::new(&exe_path);
        if let Some(parent) = exe_path.parent() {
            cmd.current_dir(parent);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                window.push_notification(
                    Notification::error(format!("Không thể chạy {name}: {err}")),
                    cx,
                );
                return;
            }
        };

        self.running_game_id = Some(game_id.clone());
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.last_played_at = Some(Utc::now());
        }
        self.persist();
        window.push_notification(
            Notification::info(format!("Đang chạy {name} — tự động tính giờ chơi")),
            cx,
        );
        cx.notify();

        let started = Instant::now();
        let (tx, rx) = tokio::sync::oneshot::channel::<u64>();
        std::thread::spawn(move || {
            let _ = child.wait();
            let elapsed = started.elapsed().as_secs();
            let _ = tx.send(elapsed);
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(elapsed_secs) = rx.await else {
                return;
            };
            let session_secs = elapsed_secs.max(1);
            let _ = this.update_in(cx, |app, window, cx| {
                if app.running_game_id.as_deref() == Some(game_id.as_str()) {
                    app.running_game_id = None;
                }
                if let Some(game) = app.data.games.iter_mut().find(|g| g.id == game_id) {
                    game.playtime_seconds = game.playtime_seconds.saturating_add(session_secs);
                    game.last_played_at = Some(Utc::now());
                }
                app.persist();
                window.push_notification(
                    Notification::success(format!(
                        "Đã đóng {name} • Phiên chơi: {}",
                        format_playtime(session_secs)
                    )),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_adjacent_game(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.active_tab, ActiveTab::Library | ActiveTab::Updates) {
            return;
        }
        let ordered_ids: Vec<String> =
            if self.data.group_by_drive && self.drive_filter.is_none() {
                self.grouped_filtered_games()
                    .into_iter()
                    .filter(|grp| !self.collapsed_drives.contains(&grp.drive))
                    .flat_map(|grp| grp.games.into_iter().map(|g| g.id))
                    .collect()
            } else {
                self.filtered_games()
                    .into_iter()
                    .map(|g| g.id.clone())
                    .collect()
            };

        if ordered_ids.is_empty() {
            return;
        }

        let next_idx = match self
            .selected_game_id
            .as_deref()
            .and_then(|id| ordered_ids.iter().position(|x| x == id))
        {
            Some(cur) => {
                let target = cur as isize + delta;
                target.clamp(0, (ordered_ids.len() - 1) as isize) as usize
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    ordered_ids.len() - 1
                }
            }
        };

        let next_id = ordered_ids[next_idx].clone();
        if self.selected_game_id.as_deref() != Some(next_id.as_str()) {
            self.select_game(next_id, window, cx);
        }
    }

    pub fn set_sort_by(&mut self, sort_by: SortBy, cx: &mut Context<Self>) {
        if self.data.sort_by == sort_by {
            self.data.sort_dir = self.data.sort_dir.toggled();
        } else {
            self.data.sort_by = sort_by;
            self.data.sort_dir = match sort_by {
                SortBy::Alphabet => SortDirection::Asc,
                SortBy::Size
                | SortBy::InstallDate
                | SortBy::Playtime
                | SortBy::WebUpdatedAt
                | SortBy::OfficialUpdatedAt => SortDirection::Desc,
            };
        }
        self.persist();
        cx.notify();
    }

    pub fn toggle_sort_dir(&mut self, cx: &mut Context<Self>) {
        self.data.sort_dir = self.data.sort_dir.toggled();
        self.persist();
        cx.notify();
    }

    pub fn toggle_group_by_drive(&mut self, cx: &mut Context<Self>) {
        self.data.group_by_drive = !self.data.group_by_drive;
        self.persist();
        cx.notify();
    }

    pub fn count_store_newer(&self) -> usize {
        self.data
            .games
            .iter()
            .filter(|g| {
                let web_ts = g.remote.as_ref().and_then(|r| r.effective_web_date());
                let off_ts = g.official_update.as_ref().map(|o| o.updated_at);
                match (off_ts, web_ts) {
                    (Some(off), Some(web)) => off > web + chrono::Duration::hours(12),
                    _ => false,
                }
            })
            .count()
    }

    pub fn show_toast(
        &mut self,
        tone: ToastTone,
        msg: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast_message = Some((tone, msg.into(), seq));
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.toast_message.as_ref().map(|t| t.2) == Some(seq) {
                    app.toast_message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn clear_toast(&mut self, cx: &mut Context<Self>) {
        if self.toast_message.take().is_some() {
            cx.notify();
        }
    }

    pub fn render_bottom_toast(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let (tone, msg, _) = self.toast_message.as_ref()?;
        let (accent, icon) = match tone {
            ToastTone::Success => (cx.theme().success, gpui_kit::component::IconName::CircleCheck),
            ToastTone::Warning => (cx.theme().warning, gpui_kit::component::IconName::TriangleAlert),
            ToastTone::Error => (cx.theme().danger, gpui_kit::component::IconName::CircleX),
            ToastTone::Info => (cx.theme().info, gpui_kit::component::IconName::Info),
        };
        use gpui_kit::component::Sizable as _;
        Some(
            div()
                .id("gv-bottom-toast")
                .occlude()
                .absolute()
                .bottom(gpui_kit::px(18.))
                .right(gpui_kit::px(18.))
                .max_w(gpui_kit::px(420.))
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .px_3p5()
                .py_2p5()
                .rounded_2xl()
                .bg(cx.theme().popover)
                .shadow_xl()
                .child(
                    gpui_kit::component::Icon::new(icon)
                        .small()
                        .text_color(accent),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().foreground)
                        .child(msg.clone()),
                )
                .child(
                    div()
                        .id("gv-toast-close")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_toast(cx);
                        }))
                        .child(
                            gpui_kit::component::Icon::new(gpui_kit::component::IconName::Close)
                                .xsmall()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .into_any_element(),
        )
    }

    pub fn toggle_drive_collapsed(&mut self, drive: &str, cx: &mut Context<Self>) {
        if !self.collapsed_drives.remove(drive) {
            self.collapsed_drives.insert(drive.to_string());
        }
        cx.notify();
    }

    pub fn filtered_games(&self) -> Vec<&GameEntry> {
        let base = filter_and_sort_games(
            &self.data.games,
            self.favorites_only,
            self.play_status_filter,
            self.drive_filter.as_deref(),
            &self.search_query,
            self.data.sort_by,
            self.data.sort_dir,
        );

        base.into_iter()
            .filter(|g| {
                if !analytics::matches_tag_and_play_status(
                    g,
                    self.tag_filter.as_deref(),
                    self.play_status_filter,
                ) {
                    return false;
                }
                if self.active_tab == ActiveTab::Updates {
                    match self.updates_sub_tab {
                        UpdatesSubTab::UpdateAvailable => {
                            matches!(g.status, UpdateStatus::UpdateAvailable)
                        }
                        UpdatesSubTab::NeedsReview => matches!(g.status, UpdateStatus::NeedsReview),
                        UpdatesSubTab::StoreNewer => {
                            let web_ts = g.remote.as_ref().and_then(|r| r.effective_web_date());
                            let off_ts = g.official_update.as_ref().map(|o| o.updated_at);
                            match (off_ts, web_ts) {
                                (Some(off), Some(web)) => off > web + chrono::Duration::hours(12),
                                _ => false,
                            }
                        }
                    }
                } else {
                    match self.status_filter {
                        StatusFilter::All => true,
                        StatusFilter::UpdateAvailable => {
                            matches!(g.status, UpdateStatus::UpdateAvailable)
                        }
                        StatusFilter::NeedsReview => matches!(g.status, UpdateStatus::NeedsReview),
                        StatusFilter::UpToDate => matches!(g.status, UpdateStatus::UpToDate),
                        StatusFilter::Unchecked => matches!(
                            g.status,
                            UpdateStatus::Unchecked
                                | UpdateStatus::NotFound
                                | UpdateStatus::Error(_)
                        ),
                    }
                }
            })
            .collect()
    }

    pub fn grouped_filtered_games(&self) -> Vec<DriveGroup> {
        let mut by_drive: BTreeMap<String, Vec<GameEntry>> = BTreeMap::new();
        for g in self.filtered_games() {
            by_drive.entry(g.drive.clone()).or_default().push(g.clone());
        }
        by_drive
            .into_iter()
            .map(|(drive, games)| {
                let total_size = games.iter().filter_map(|g| g.size_bytes).sum();
                let updates_count = games
                    .iter()
                    .filter(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
                    .count();
                DriveGroup {
                    drive,
                    games,
                    total_size,
                    updates_count,
                }
            })
            .collect()
    }

    pub fn selected_game(&self) -> Option<&GameEntry> {
        let id = self.selected_game_id.as_deref()?;
        self.data.games.iter().find(|g| g.id == id)
    }

    pub fn select_game(&mut self, game_id: String, window: &mut Window, cx: &mut Context<Self>) {
        // Persist any pending note edits on the previously selected game before switching
        self.save_selected_game_notes(false, window, cx);
        self.selected_game_id = Some(game_id.clone());
        self.inspector_open = true;
        self.show_manual_edit = false;
        self.sync_inspector_inputs(&game_id, window, cx);
        self.refresh_selected_save_backups();
        if self.inspector_tab == InspectorTab::PatchNotes {
            self.fetch_patch_notes_for_selected(false, window, cx);
            self.fetch_pcgw_for_selected(false, window, cx);
            self.fetch_viethoa_for_selected(false, window, cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn is_sidebar_compact(&self, window: &Window) -> bool {
        let vw: f32 = window.viewport_size().width.into();
        self.sidebar_collapsed_override.unwrap_or(vw < 1080.0)
    }

    pub fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        let next = !self.is_sidebar_compact(window);
        self.sidebar_collapsed_override = Some(next);
        cx.notify();
    }

    pub fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        cx.notify();
    }

    pub fn sync_inspector_inputs(
        &self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id) else {
            return;
        };
        let name_val = game
            .manual_name
            .clone()
            .unwrap_or_else(|| game.name.clone());
        let ver_val = game
            .manual_version
            .clone()
            .or_else(|| game.detected_version.clone())
            .unwrap_or_default();
        let url_val = game
            .pinned_url
            .clone()
            .or_else(|| game.remote.as_ref().map(|r| r.page_url.clone()))
            .unwrap_or_default();
        let notes_val = game.notes.clone();

        self.edit_name_input
            .update(cx, |s, cx| s.set_value(name_val, window, cx));
        self.edit_version_input
            .update(cx, |s, cx| s.set_value(ver_val, window, cx));
        self.edit_url_input
            .update(cx, |s, cx| s.set_value(url_val, window, cx));
        self.edit_notes_input
            .update(cx, |s, cx| s.set_value(notes_val, window, cx));
    }

    #[allow(dead_code)]
    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.data.theme_preset.toggled_counterpart();
        self.apply_theme_preset_ui(next, window, cx);
    }

    pub fn pick_folder_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Chọn thư mục chứa game để quét")
                        .pick_folder()
                })
                .await;

            if let Some(path) = picked {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.add_scan_folder(path, window, cx);
                });
            }
        })
        .detach();
    }

    pub fn add_folder_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.folder_path_input.read(cx).value().to_string();
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            window.push_notification(Notification::warning("Vui lòng nhập đường dẫn thư mục"), cx);
            return;
        }
        let path = PathBuf::from(trimmed);
        if !path.is_dir() {
            window.push_notification(
                Notification::error(format!("Không tìm thấy thư mục: {}", path.display())),
                cx,
            );
            return;
        }
        self.folder_path_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.add_scan_folder(path, window, cx);
    }

    pub fn add_scan_folder(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = path.to_string_lossy().to_ascii_lowercase();
        if self
            .data
            .scan_folders
            .iter()
            .any(|f| f.path.to_string_lossy().to_ascii_lowercase() == key)
        {
            window.push_notification(Notification::info("Thư mục này đã có trong danh sách"), cx);
            return;
        }

        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(String::from)
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let id = format!("dir_{}", chrono::Utc::now().timestamp_millis());
        self.data.scan_folders.push(ScanFolder {
            id,
            path,
            label,
            enabled: true,
        });
        self.refresh_drive_stats();
        self.persist();
        self.restart_folder_watcher(window, cx);
        cx.notify();
        self.run_scan(window, cx);
    }

    pub fn toggle_scan_folder(
        &mut self,
        id: &str,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(f) = self.data.scan_folders.iter_mut().find(|f| f.id == id) {
            f.enabled = enabled;
            self.persist();
            self.restart_folder_watcher(window, cx);
            cx.notify();
        }
    }

    pub fn toggle_exe_version_fallback(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.use_exe_version_fallback = enabled;
        self.persist();
        cx.notify();
        self.run_scan(window, cx);
    }

    pub fn remove_scan_folder(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.data.scan_folders.retain(|f| f.id != id);
        self.refresh_drive_stats();
        self.persist();
        self.restart_folder_watcher(window, cx);
        cx.notify();
        self.run_scan(window, cx);
    }

    /// Phase 1: Ultra-fast parallel scan across drives -> Phase 2: Streaming background sizes + logo extraction.
    pub fn run_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_scanning {
            return;
        }
        if self.data.scan_folders.iter().all(|f| !f.enabled) {
            self.data.games.clear();
            self.selected_game_id = None;
            self.persist();
            window.push_notification(
                Notification::info("Hãy thêm ít nhất 1 thư mục chứa game ở mục Thư mục quét"),
                cx,
            );
            cx.notify();
            return;
        }

        self.is_scanning = true;
        self.status_banner = Some("Đang quét song song các ổ đĩa...".to_string());
        cx.notify();

        let folders = self.data.scan_folders.clone();
        let existing = self.data.games.clone();
        let use_exe_fallback = self.data.use_exe_version_fallback;

        cx.spawn_in(window, async move |this, cx| {
            let output = cx
                .background_executor()
                .spawn(async move {
                    scanner::scan_all_folders(&folders, &existing, use_exe_fallback)
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let count = output.games.len();
                let ms = output.elapsed_ms;
                app.data.games = output.games;
                app.data.last_scan_ms = Some(ms);
                app.is_scanning = false;
                app.art_checked_ids.clear();
                app.refresh_drive_stats();
                app.status_banner = Some(format!("Quét xong {count} game trong {ms} ms"));

                let keep_selection = app
                    .selected_game_id
                    .as_deref()
                    .is_some_and(|id| app.data.games.iter().any(|g| g.id == id));
                if !keep_selection {
                    app.selected_game_id = app.data.games.first().map(|g| g.id.clone());
                }
                if let Some(id) = app.selected_game_id.clone() {
                    app.sync_inspector_inputs(&id, window, cx);
                }

                app.persist();
                window.push_notification(
                    Notification::success(format!("Quét xong {count} game trong {ms} ms")),
                    cx,
                );
                cx.notify();

                // Kick off Phase 2: refresh sizes, logos & Steam cover/banner artwork in background!
                if !app.data.games.is_empty() {
                    app.start_background_enrichment(true, window, cx);
                }
            });
        })
        .detach();
    }

    /// Background parallel pass to extract crisp game logos (.exe / local PNG), compute exact folder sizes,
    /// install timestamps, and fetch/cache Steam cover & hero banner artwork, streaming live progress to UI.
    pub fn start_background_enrichment(
        &mut self,
        force_refresh: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.enrich_progress.is_some() {
            return;
        }

        let local_targets: Vec<(String, String, PathBuf, Option<PathBuf>)> = self
            .data
            .games
            .iter()
            .filter(|g| {
                force_refresh
                    || g.size_bytes.is_none()
                    || g.installed_at.is_none()
                    || g.icon_path.as_ref().is_none_or(|p| !p.is_file())
            })
            .map(|g| {
                (
                    g.id.clone(),
                    g.display_name().to_string(),
                    g.path.clone(),
                    g.executable.clone(),
                )
            })
            .collect();

        let art_targets: Vec<(
            String,
            String,
            Option<u32>,
            Option<PathBuf>,
            Option<PathBuf>,
        )> = self
            .data
            .games
            .iter()
            .filter(|g| {
                let needs_cover = g.cover_path.as_ref().is_none_or(|p| !p.is_file());
                let needs_banner = g.banner_path.as_ref().is_none_or(|p| !p.is_file());
                (needs_cover || needs_banner)
                    && (force_refresh || !self.art_checked_ids.contains(&g.id))
            })
            .map(|g| {
                (
                    g.id.clone(),
                    g.display_name().to_string(),
                    g.steam_appid,
                    g.cover_path.clone(),
                    g.banner_path.clone(),
                )
            })
            .collect();

        for (id, ..) in &art_targets {
            self.art_checked_ids.insert(id.clone());
        }

        let total = local_targets.len() + art_targets.len();
        if total == 0 {
            return;
        }

        self.enrich_progress = Some((0, total, "Đang chuẩn bị...".to_string()));
        cx.notify();

        let (tx, rx) = std::sync::mpsc::channel::<EnrichUpdate>();
        let rx = Arc::new(Mutex::new(rx));
        let client = self.http_client.clone();
        let rt = self.runtime.clone();

        // Producer 1: Local disk sizes + icons across Rayon threads
        let tx_local = tx.clone();
        cx.background_executor()
            .spawn(async move {
                local_targets.into_par_iter().for_each_with(
                    tx_local,
                    |sender, (id, name, path, exe)| {
                        let size = scanner::compute_dir_size(&path);
                        let installed_at = scanner::read_dir_install_time(&path);
                        let icon_path = icons::extract_game_icon(&id, &path, exe.as_deref());
                        let _ = sender.send(EnrichUpdate::Local {
                            id,
                            name,
                            size,
                            installed_at,
                            icon_path,
                        });
                    },
                );
            })
            .detach();

        // Producer 2: Concurrent Steam cover & hero banner fetching on Tokio
        let tx_art = tx;
        cx.background_executor()
            .spawn(async move {
                if art_targets.is_empty() {
                    return;
                }
                rt.block_on(async move {
                    let sem = Arc::new(Semaphore::new(4));
                    let mut handles = Vec::with_capacity(art_targets.len());
                    for (id, name, appid, cover, banner) in art_targets {
                        let permit_sem = sem.clone();
                        let c = client.clone();
                        let sender = tx_art.clone();
                        handles.push(tokio::spawn(async move {
                            let _permit = permit_sem.acquire_owned().await;
                            let res = steam_art::fetch_and_cache_artwork(
                                &c,
                                &id,
                                &name,
                                appid,
                                cover.as_deref(),
                                banner.as_deref(),
                            )
                            .await;
                            let _ = sender.send(EnrichUpdate::Artwork {
                                id,
                                name,
                                steam_appid: res.steam_appid,
                                cover_path: res.cover_path,
                                banner_path: res.banner_path,
                            });
                        }));
                    }
                    drop(tx_art);
                    for h in handles {
                        let _ = h.await;
                    }
                });
            })
            .detach();

        // Consumer streams live progress into GPUI
        cx.spawn_in(window, async move |this, cx| {
            let mut done = 0usize;
            loop {
                let rx_clone = rx.clone();
                let next_item = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;

                let Some(update) = next_item else {
                    break;
                };
                done += 1;

                let updated = this.update(cx, |app, cx| {
                    let label = match update {
                        EnrichUpdate::Local {
                            id,
                            name,
                            size,
                            installed_at,
                            icon_path,
                        } => {
                            if let Some(g) = app.data.games.iter_mut().find(|g| g.id == id) {
                                g.size_bytes = Some(size);
                                if installed_at.is_some() {
                                    g.installed_at = installed_at;
                                }
                                if icon_path.is_some() {
                                    g.icon_path = icon_path;
                                }
                            }
                            name
                        }
                        EnrichUpdate::Artwork {
                            id,
                            name,
                            steam_appid,
                            cover_path,
                            banner_path,
                        } => {
                            if let Some(g) = app.data.games.iter_mut().find(|g| g.id == id) {
                                if steam_appid.is_some() && g.steam_appid.is_none() {
                                    g.steam_appid = steam_appid;
                                }
                                if cover_path.is_some() {
                                    g.cover_path = cover_path;
                                }
                                if banner_path.is_some() {
                                    g.banner_path = banner_path;
                                }
                            }
                            format!("Ảnh bìa: {name}")
                        }
                    };
                    app.enrich_progress = Some((done, total, label));
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |app, cx| {
                app.enrich_progress = None;
                app.refresh_drive_stats();
                app.persist();
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_single_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) else {
            return;
        };
        if game.pinned_url.as_deref().unwrap_or("").trim().is_empty()
            && game.watched_sources.is_empty()
            && !self.data.sites.iter().any(|s| s.enabled)
        {
            window.push_notification(
                Notification::warning(
                    "Chưa có trang web nguồn nào! Hãy thêm trang web ở mục Trang web nguồn.",
                ),
                cx,
            );
            return;
        }

        game.status = UpdateStatus::Checking;
        let game_clone = game.clone();
        let sites = self.data.sites.clone();
        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let (status, remote, store_res) = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::store_updates::check_game_with_store_updates(
                        &client,
                        &game_clone,
                        &sites,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                if let Some(g) = app.data.games.iter_mut().find(|g| g.id == game_id) {
                    g.status = status.clone();
                    if let Some(r) = remote {
                        if matches!(status, UpdateStatus::UpdateAvailable) {
                            if let Some(ver) = &r.latest_version {
                                automation::record_update_history(g, ver, &r.site_name);
                            }
                        }
                        g.remote = Some(r);
                    }
                    if let Some(off) = store_res.official_update {
                        g.official_update = Some(off);
                    }
                    if g.steam_appid.is_none() && store_res.resolved_steam_appid.is_some() {
                        g.steam_appid = store_res.resolved_steam_appid;
                    }
                    if let Some(new_gog_id) = store_res.resolved_gog_id {
                        g.gog_product_id = Some(new_gog_id);
                    }
                    if g.platform == crate::models::GamePlatform::Unknown {
                        if let Some(p) = store_res.detected_platform {
                            g.platform = p;
                        }
                    }
                    let name = g.display_name().to_string();
                    match &status {
                        UpdateStatus::UpdateAvailable => {
                            let ver = g
                                .remote
                                .as_ref()
                                .and_then(|r| r.latest_version.as_deref())
                                .unwrap_or("mới");
                            window.push_notification(
                                Notification::success(format!("{name}: Có bản mới ({ver})!")),
                                cx,
                            );
                        }
                        UpdateStatus::UpToDate => {
                            window.push_notification(
                                Notification::info(format!("{name}: Đang là bản mới nhất")),
                                cx,
                            );
                        }
                        UpdateStatus::NotFound => {
                            window.push_notification(
                                Notification::warning(format!(
                                    "{name}: Không tìm thấy trên các trang nguồn"
                                )),
                                cx,
                            );
                        }
                        UpdateStatus::Error(e) => {
                            window.push_notification(
                                Notification::error(format!("{name}: {e}")),
                                cx,
                            );
                        }
                        _ => {}
                    }
                }
                app.persist();
                cx.notify();
            });
        })
        .detach();
    }

    /// Check all games concurrently with live streaming progress bar & real-time per-row updates!
    pub fn check_all_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_checking_all {
            return;
        }
        if self.data.games.is_empty() {
            window.push_notification(Notification::info("Chưa có game nào để kiểm tra"), cx);
            return;
        }
        let has_sites = self.data.sites.iter().any(|s| s.enabled);
        let has_any_pinned = self.data.games.iter().any(|g| {
            !g.pinned_url.as_deref().unwrap_or("").trim().is_empty()
                || !g.watched_sources.is_empty()
        });
        if !has_sites && !has_any_pinned {
            window.push_notification(
                Notification::warning(
                    "Hãy thêm & bật ít nhất 1 trang web tải game ở mục Trang web nguồn trước!",
                ),
                cx,
            );
            self.active_tab = ActiveTab::Sites;
            cx.notify();
            return;
        }

        let tracked_ids: HashSet<String> = self
            .data
            .games
            .iter()
            .filter(|g| g.track_updates)
            .map(|g| g.id.clone())
            .collect();
        if tracked_ids.is_empty() {
            window.push_notification(
                Notification::info("Không có game nào đang bật theo dõi cập nhật"),
                cx,
            );
            return;
        }

        let total = tracked_ids.len();
        self.is_checking_all = true;
        self.check_progress = Some((0, total, "Đang kết nối tới các trang nguồn...".to_string()));
        for g in &mut self.data.games {
            if tracked_ids.contains(&g.id) {
                g.status = UpdateStatus::Checking;
            }
        }
        cx.notify();

        let games_snapshot: Vec<GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| tracked_ids.contains(&g.id))
            .cloned()
            .collect();
        let sites_snapshot = self.data.sites.clone();
        let client = self.http_client.clone();
        let rt = self.runtime.clone();

        let (tx, rx) = std::sync::mpsc::channel::<(
            String,
            String,
            UpdateStatus,
            Option<crate::models::RemoteInfo>,
            crate::store_updates::StoreUpdateLookupResult,
        )>();
        let rx = Arc::new(Mutex::new(rx));

        // Producer runs concurrent checks on Tokio and streams each finished game immediately
        cx.background_executor()
            .spawn(async move {
                rt.block_on(async move {
                    let sem = Arc::new(Semaphore::new(6));
                    let mut handles = Vec::with_capacity(games_snapshot.len());
                    for g in games_snapshot {
                        let permit_sem = sem.clone();
                        let c = client.clone();
                        let sites = sites_snapshot.clone();
                        let tx_one = tx.clone();
                        handles.push(tokio::spawn(async move {
                            let _permit = permit_sem.acquire_owned().await;
                            let id = g.id.clone();
                            let name = g.display_name().to_string();
                            let (status, remote, store_res) =
                                crate::store_updates::check_game_with_store_updates(&c, &g, &sites)
                                    .await;
                            let _ = tx_one.send((id, name, status, remote, store_res));
                        }));
                    }
                    drop(tx);
                    for h in handles {
                        let _ = h.await;
                    }
                });
            })
            .detach();

        // Consumer updates UI live as each game finishes!
        cx.spawn_in(window, async move |this, cx| {
            let mut done = 0usize;
            let mut updates_found = 0usize;

            loop {
                let rx_clone = rx.clone();
                let next_item = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;

                let Some((id, name, status, remote, store_res)) = next_item else {
                    break;
                };
                done += 1;
                if matches!(status, UpdateStatus::UpdateAvailable) {
                    updates_found += 1;
                }

                let updated = this.update(cx, |app, cx| {
                    if let Some(g) = app.data.games.iter_mut().find(|g| g.id == id) {
                        g.status = status;
                        if let Some(r) = remote {
                            if matches!(g.status, UpdateStatus::UpdateAvailable) {
                                if let Some(ver) = &r.latest_version {
                                    automation::record_update_history(g, ver, &r.site_name);
                                }
                            }
                            g.remote = Some(r);
                        }
                        if let Some(off) = store_res.official_update {
                            g.official_update = Some(off);
                        }
                        if g.steam_appid.is_none() && store_res.resolved_steam_appid.is_some() {
                            g.steam_appid = store_res.resolved_steam_appid;
                        }
                        if let Some(new_gog_id) = store_res.resolved_gog_id {
                            g.gog_product_id = Some(new_gog_id);
                        }
                        if g.platform == crate::models::GamePlatform::Unknown {
                            if let Some(p) = store_res.detected_platform {
                                g.platform = p;
                            }
                        }
                    }
                    app.check_progress = Some((done, total, name));
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update_in(cx, |app, window, cx| {
                app.is_checking_all = false;
                app.check_progress = None;
                app.data.last_auto_check_at = Some(Utc::now());
                app.status_banner = Some(format!(
                    "Đã kiểm tra {total} game — tìm thấy {updates_found} bản cập nhật mới"
                ));
                app.persist();
                if updates_found > 0 {
                    automation::send_windows_toast(
                        "GameVault — Có bản cập nhật game mới!",
                        &format!("Phát hiện {updates_found}/{total} game đã có phiên bản mới."),
                    );
                }
                window.push_notification(
                    if updates_found > 0 {
                        Notification::success(format!(
                            "Hoàn tất! Có {updates_found} game đã có phiên bản mới."
                        ))
                    } else {
                        Notification::info(format!(
                            "Đã kiểm tra xong {total} game, chưa phát hiện bản mới."
                        ))
                    },
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_manual_game_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        let new_name = self.edit_name_input.read(cx).value().trim().to_string();
        let new_ver = self.edit_version_input.read(cx).value().trim().to_string();
        let new_url = self.edit_url_input.read(cx).value().trim().to_string();

        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.manual_name = if new_name.is_empty() || new_name == game.name {
                None
            } else {
                Some(new_name)
            };
            game.manual_version = if new_ver.is_empty() {
                None
            } else {
                Some(new_ver)
            };
            game.pinned_url = if new_url.is_empty() {
                None
            } else {
                Some(new_url)
            };
            if let Some(remote_ver) = game.remote.as_ref().and_then(|r| r.latest_version.as_deref())
            {
                game.status = automation::resolve_status_with_ignore(
                    game.effective_version(),
                    Some(remote_ver),
                    game.ignored_version.as_deref(),
                );
            }
        }
        self.show_manual_edit = false;
        self.persist();
        window.push_notification(
            Notification::success("Đã lưu thông tin tùy chỉnh cho game"),
            cx,
        );
        cx.notify();
    }

    pub fn pin_candidate_and_check(
        &mut self,
        game_id: String,
        site_id: String,
        page_url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.pinned_site_id = Some(site_id);
            game.pinned_url = Some(page_url);
        }
        self.persist();
        self.sync_inspector_inputs(&game_id, window, cx);
        self.check_single_game(game_id, window, cx);
    }

    pub fn unpin_game_url(&mut self, game_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.pinned_url = None;
            game.pinned_site_id = None;
        }
        self.persist();
        self.sync_inspector_inputs(game_id, window, cx);
        window.push_notification(Notification::info("Đã gỡ ghim trang bài viết"), cx);
        cx.notify();
    }

    pub fn apply_site_preset(
        &mut self,
        mode: SiteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_site_mode = mode;
        let current_url = self.site_url_input.read(cx).value().trim().to_string();
        let base = if current_url.is_empty() {
            "https://example-games.com".to_string()
        } else {
            current_url.trim_end_matches('/').to_string()
        };

        match mode {
            SiteMode::WordPressJson => {
                self.site_search_tpl_input
                    .update(cx, |s, cx| s.set_value(format!("{base}/?s={{query}}"), window, cx));
                self.site_result_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.site_ver_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.site_dl_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.show_advanced_site_fields = false;
            }
            SiteMode::HtmlScrape => {
                self.site_search_tpl_input
                    .update(cx, |s, cx| s.set_value(format!("{base}/?s={{query}}"), window, cx));
                self.site_result_sel_input.update(cx, |s, cx| {
                    s.set_value(
                        "article h2 a, .post-title a, .entry-title a, h2 a, h3 a",
                        window,
                        cx,
                    )
                });
                self.site_ver_sel_input
                    .update(cx, |s, cx| s.set_value("h1, .entry-title, .post-title", window, cx));
                self.site_dl_sel_input.update(cx, |s, cx| {
                    s.set_value(
                        "article a, .entry-content a, .post-content a, main a",
                        window,
                        cx,
                    )
                });
                self.show_advanced_site_fields = true;
            }
            SiteMode::RssFeed => {
                self.site_search_tpl_input
                    .update(cx, |s, cx| s.set_value(format!("{base}/feed/?s={{query}}"), window, cx));
                self.site_result_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.site_ver_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.site_dl_sel_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.show_advanced_site_fields = false;
            }
        }
        cx.notify();
    }

    pub fn build_site_from_form(&self, cx: &Context<Self>) -> Option<SiteSource> {
        let mut base_url = self.site_url_input.read(cx).value().trim().to_string();
        if base_url.is_empty() {
            return None;
        }
        if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
            base_url = format!("https://{base_url}");
        }
        base_url = base_url.trim_end_matches('/').to_string();

        let name_raw = self.site_name_input.read(cx).value().trim().to_string();
        let name = if name_raw.is_empty() {
            url::Url::parse(&base_url)
                .ok()
                .and_then(|u| u.host_str().map(String::from))
                .unwrap_or_else(|| "Trang web mới".to_string())
        } else {
            name_raw
        };

        let mut search_tpl = self.site_search_tpl_input.read(cx).value().trim().to_string();
        if search_tpl.is_empty() {
            search_tpl = format!("{base_url}/?s={{query}}");
        }

        let id = self
            .editing_site_id
            .clone()
            .unwrap_or_else(|| format!("site_{}", chrono::Utc::now().timestamp_millis()));

        Some(SiteSource {
            id,
            name,
            base_url,
            mode: self.new_site_mode,
            search_url_template: search_tpl,
            result_selector: self.site_result_sel_input.read(cx).value().trim().to_string(),
            version_selector: self.site_ver_sel_input.read(cx).value().trim().to_string(),
            version_regex: self.site_ver_regex_input.read(cx).value().trim().to_string(),
            download_selector: self.site_dl_sel_input.read(cx).value().trim().to_string(),
            extra_hosts: self.site_hosts_input.read(cx).value().trim().to_string(),
            enabled: true,
        })
    }

    pub fn save_site_from_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(site) = self.build_site_from_form(cx) else {
            window.push_notification(
                Notification::warning("Vui lòng nhập địa chỉ URL của trang web nguồn"),
                cx,
            );
            return;
        };

        if let Some(existing_id) = self.editing_site_id.take() {
            if let Some(slot) = self.data.sites.iter_mut().find(|s| s.id == existing_id) {
                let was_enabled = slot.enabled;
                *slot = site;
                slot.enabled = was_enabled;
            }
            window.push_notification(Notification::success("Đã cập nhật cấu hình trang web"), cx);
        } else {
            let name = site.name.clone();
            self.data.sites.push(site);
            window.push_notification(
                Notification::success(format!("Đã thêm trang nguồn: {name}")),
                cx,
            );
        }

        self.clear_site_form(window, cx);
        self.persist();
        cx.notify();
    }

    pub fn load_site_into_form(
        &mut self,
        site_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(site) = self.data.sites.iter().find(|s| s.id == site_id).cloned() else {
            return;
        };
        self.editing_site_id = Some(site.id);
        self.new_site_mode = site.mode;
        self.show_advanced_site_fields = site.mode == SiteMode::HtmlScrape
            || !site.result_selector.is_empty()
            || !site.version_selector.is_empty()
            || !site.download_selector.is_empty();

        self.site_name_input
            .update(cx, |s, cx| s.set_value(site.name, window, cx));
        self.site_url_input
            .update(cx, |s, cx| s.set_value(site.base_url, window, cx));
        self.site_search_tpl_input
            .update(cx, |s, cx| s.set_value(site.search_url_template, window, cx));
        self.site_result_sel_input
            .update(cx, |s, cx| s.set_value(site.result_selector, window, cx));
        self.site_ver_sel_input
            .update(cx, |s, cx| s.set_value(site.version_selector, window, cx));
        self.site_ver_regex_input
            .update(cx, |s, cx| s.set_value(site.version_regex, window, cx));
        self.site_dl_sel_input
            .update(cx, |s, cx| s.set_value(site.download_selector, window, cx));
        self.site_hosts_input
            .update(cx, |s, cx| s.set_value(site.extra_hosts, window, cx));
        cx.notify();
    }

    pub fn clear_site_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_site_id = None;
        self.site_name_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.site_url_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.site_search_tpl_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.site_result_sel_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.site_ver_sel_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.site_ver_regex_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.site_dl_sel_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.site_hosts_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn toggle_site(&mut self, site_id: &str, enabled: bool, cx: &mut Context<Self>) {
        if let Some(s) = self.data.sites.iter_mut().find(|s| s.id == site_id) {
            s.enabled = enabled;
            self.persist();
            cx.notify();
        }
    }

    pub fn delete_site(&mut self, site_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.data.sites.retain(|s| s.id != site_id);
        if self.editing_site_id.as_deref() == Some(site_id) {
            self.clear_site_form(window, cx);
        }
        self.persist();
        window.push_notification(Notification::info("Đã xóa trang web nguồn"), cx);
        cx.notify();
    }

    pub fn run_test_site(
        &mut self,
        site: SiteSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_testing_site {
            return;
        }
        let mut query = self.site_test_query_input.read(cx).value().trim().to_string();
        if query.is_empty() {
            query = "Hades II".to_string();
        }

        self.is_testing_site = true;
        self.site_test_result = None;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(scraper_engine::test_site_source(&client, &site, &query))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                if let Some(err) = &res.error {
                    window.push_notification(Notification::error(err.clone()), cx);
                } else {
                    window.push_notification(
                        Notification::success(format!(
                            "Tìm thấy {} bài viết, {} link tải trên {}",
                            res.candidates.len(),
                            res.sample_links.len(),
                            res.site_name
                        )),
                        cx,
                    );
                }
                app.site_test_result = Some(res);
                app.is_testing_site = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn copy_text(&self, text: &str, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        window.push_notification(Notification::success(format!("Đã copy: {label}")), cx);
    }

    pub fn open_target(&self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = open::that(target) {
            window.push_notification(
                Notification::error(format!("Không mở được ({target}): {err}")),
                cx,
            );
        }
    }

    pub fn folder_game_count(&self, folder_path: &PathBuf) -> usize {
        let key = folder_path.to_string_lossy().to_ascii_lowercase();
        self.data
            .games
            .iter()
            .filter(|g| g.scan_root.to_string_lossy().to_ascii_lowercase() == key)
            .count()
    }

    pub fn folder_drive_label(path: &PathBuf) -> String {
        extract_drive_label(path)
    }
}

impl Render for GameVaultApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .key_context("GameVault")
            .track_focus(&self.focus_handle)
            .when(
                self.is_resizing_inspector || self.resizing_table_col.is_some(),
                |el| {
                    el.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                        let mx: f32 = ev.position.x.into();
                        if this.is_resizing_inspector {
                            let vw: f32 = window.viewport_size().width.into();
                            let new_w = (vw - mx).clamp(290.0, 620.0);
                            this.set_inspector_width_px(new_w, cx);
                        } else if let Some((col, start_x, start_w)) = this.resizing_table_col {
                            let new_w = start_w + (mx - start_x);
                            this.set_table_column_width(col, new_w, cx);
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.is_resizing_inspector = false;
                        this.resizing_table_col = None;
                        this.persist();
                        cx.notify();
                    }))
                },
            )
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.command_palette_open
                    || this.quick_version_game_id.is_some()
                    || this.steam_picker_game_id.is_some()
                    || this.app_update_modal_open
                    || this.uninstall_modal.is_some()
                {
                    return;
                }
                this.theme_menu_open = false;
                if !matches!(this.active_tab, ActiveTab::Library | ActiveTab::Updates) {
                    this.active_tab = ActiveTab::Library;
                    cx.notify();
                }
                this.search_input.update(cx, |s, cx| s.focus(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                if this.uninstall_modal.is_some() {
                    return;
                }
                this.open_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| {
                let can_close_uninstall = this.uninstall_modal.is_some()
                    && !matches!(
                        this.uninstall_modal,
                        Some(UninstallModalState::Executing { .. })
                    );
                if this.theme_menu_open
                    || this.command_palette_open
                    || this.quick_version_game_id.is_some()
                    || this.steam_picker_game_id.is_some()
                    || this.app_update_modal_open
                    || can_close_uninstall
                    || this.viethoa_ai_drawer_open
                {
                    this.close_overlays(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &ScanFolders, window, cx| {
                this.run_scan(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CheckUpdates, window, cx| {
                this.check_all_games(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectPrevGame, window, cx| {
                if window.has_focused_input(cx)
                    || this.theme_menu_open
                    || this.command_palette_open
                    || this.quick_version_game_id.is_some()
                    || this.steam_picker_game_id.is_some()
                    || this.app_update_modal_open
                    || this.uninstall_modal.is_some()
                    || this.viethoa_ai_drawer_open
                {
                    cx.propagate();
                    return;
                }
                this.select_adjacent_game(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNextGame, window, cx| {
                if window.has_focused_input(cx)
                    || this.theme_menu_open
                    || this.command_palette_open
                    || this.quick_version_game_id.is_some()
                    || this.steam_picker_game_id.is_some()
                    || this.app_update_modal_open
                    || this.uninstall_modal.is_some()
                    || this.viethoa_ai_drawer_open
                {
                    cx.propagate();
                    return;
                }
                this.select_adjacent_game(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &LaunchSelectedGame, window, cx| {
                if window.has_focused_input(cx)
                    || this.theme_menu_open
                    || this.command_palette_open
                    || this.quick_version_game_id.is_some()
                    || this.steam_picker_game_id.is_some()
                    || this.app_update_modal_open
                    || this.uninstall_modal.is_some()
                    || this.viethoa_ai_drawer_open
                {
                    cx.propagate();
                    return;
                }
                if !matches!(this.active_tab, ActiveTab::Library | ActiveTab::Updates) {
                    cx.propagate();
                    return;
                }
                if let Some(id) = this.selected_game_id.clone() {
                    this.launch_game(id, window, cx);
                }
            }))
            // FM27 Studio Full-Bleed 2-Column Tonal Architecture (Zero 1px Borders!)
            .flex()
            .flex_row()
            .size_full()
            .overflow_hidden()
            .font_family(cx.theme().font_family.clone())
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .bg(cx.theme().background)
                    .overflow_hidden()
                    .child(self.render_titlebar(window, cx))
                    .when_some(self.render_progress_strip(window, cx), |el, bar| {
                        el.child(bar)
                    })
                    .child(match self.active_tab {
                        ActiveTab::Dashboard => self.render_dashboard_view(window, cx),
                        ActiveTab::Library | ActiveTab::Updates => {
                            self.render_library_workspace(window, cx)
                        }
                        ActiveTab::History => self.render_history_view(window, cx),
                        ActiveTab::VietHoa => self.render_viethoa_view(window, cx),
                        ActiveTab::Cleaner => self.render_cleaner_view(window, cx),
                        ActiveTab::DiskUsage => self.render_disk_usage_view(window, cx),
                        ActiveTab::Folders => self.render_folders_view(window, cx),
                        ActiveTab::Sites => self.render_sites_view(window, cx),
                        ActiveTab::Settings => self.render_settings_view(window, cx),
                    }),
            )
            .when_some(self.render_theme_popover(window, cx), |el, pop| {
                el.child(pop)
            })
            .when_some(self.render_command_palette(window, cx), |el, overlay| {
                el.child(overlay)
            })
            .when_some(self.render_quick_version_popover(window, cx), |el, modal| {
                el.child(modal)
            })
            .when_some(self.render_steam_picker_modal(window, cx), |el, modal| {
                el.child(modal)
            })
            .when_some(self.render_app_update_modal(window, cx), |el, modal| {
                el.child(modal)
            })
            .when_some(self.render_uninstall_modal(window, cx), |el, modal| {
                el.child(modal)
            })
            .when_some(self.render_bottom_toast(cx), |el, toast| el.child(toast))
    }
}
