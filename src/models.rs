use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    List,
    Grid,
    Table,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum StudioAccent {
    #[default]
    Emerald,
    Sapphire,
    Gold,
    Crimson,
}

impl StudioAccent {
    pub const ALL: [Self; 4] = [Self::Emerald, Self::Sapphire, Self::Gold, Self::Crimson];

    pub fn label(self) -> &'static str {
        match self {
            Self::Emerald => "Emerald",
            Self::Sapphire => "Sapphire",
            Self::Gold => "Gold",
            Self::Crimson => "Crimson",
        }
    }

    pub fn swatch_hex(self) -> u32 {
        match self {
            Self::Emerald => 0x22d36b,
            Self::Sapphire => 0x3b93ff,
            Self::Gold => 0xf4b731,
            Self::Crimson => 0xff4d57,
        }
    }

    pub fn dark_primary_hex(self) -> (u32, u32) {
        match self {
            Self::Emerald => (0x22d36b, 0x04150a),
            Self::Sapphire => (0x3b93ff, 0xffffff),
            Self::Gold => (0xf4b731, 0x1a1102),
            Self::Crimson => (0xff4d57, 0xffffff),
        }
    }

    pub fn light_primary_hex(self) -> (u32, u32) {
        match self {
            Self::Emerald => (0x10a852, 0xffffff),
            Self::Sapphire => (0x1d6fe8, 0xffffff),
            Self::Gold => (0xb47409, 0xffffff),
            Self::Crimson => (0xdc2626, 0xffffff),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    DefaultDark,
    DefaultLight,
    CatppuccinMocha,
    CatppuccinLatte,
    #[serde(alias = "MidnightIndigo")]
    MatchaNight,
    #[serde(alias = "LinearPaper")]
    MatchaMilk,
    #[serde(alias = "OledBlack")]
    SakuraDusk,
    RosePineDawn,
    Nord,
    #[serde(alias = "NordSnow")]
    SkyCloud,
}

impl ThemePreset {
    pub const LIGHT: [Self; 5] = [
        Self::DefaultLight,
        Self::CatppuccinLatte,
        Self::MatchaMilk,
        Self::SkyCloud,
        Self::RosePineDawn,
    ];

    pub const DARK: [Self; 5] = [
        Self::DefaultDark,
        Self::CatppuccinMocha,
        Self::MatchaNight,
        Self::SakuraDusk,
        Self::Nord,
    ];

    pub const ALL: [Self; 10] = [
        Self::DefaultLight,
        Self::CatppuccinLatte,
        Self::MatchaMilk,
        Self::SkyCloud,
        Self::RosePineDawn,
        Self::DefaultDark,
        Self::CatppuccinMocha,
        Self::MatchaNight,
        Self::SakuraDusk,
        Self::Nord,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DefaultDark => "Studio Obsidian",
            Self::DefaultLight => "Studio Porcelain",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::CatppuccinLatte => "Catppuccin Latte",
            Self::MatchaNight => "Matcha Night",
            Self::MatchaMilk => "Matcha Milk",
            Self::SakuraDusk => "Sakura Dusk",
            Self::RosePineDawn => "Rosé Pine Dawn",
            Self::Nord => "Nord Frost",
            Self::SkyCloud => "Sky Cloud",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(
            self,
            Self::DefaultDark
                | Self::CatppuccinMocha
                | Self::MatchaNight
                | Self::SakuraDusk
                | Self::Nord
        )
    }

    /// Paired Light <-> Dark counterpart for the quick Sun/Moon toggle in Titlebar.
    #[allow(dead_code)]
    pub fn toggled_counterpart(self) -> Self {
        match self {
            Self::DefaultDark => Self::DefaultLight,
            Self::DefaultLight => Self::DefaultDark,
            Self::CatppuccinMocha => Self::CatppuccinLatte,
            Self::CatppuccinLatte => Self::CatppuccinMocha,
            Self::MatchaNight => Self::MatchaMilk,
            Self::MatchaMilk => Self::MatchaNight,
            Self::Nord => Self::SkyCloud,
            Self::SkyCloud => Self::Nord,
            Self::SakuraDusk => Self::RosePineDawn,
            Self::RosePineDawn => Self::SakuraDusk,
        }
    }
}

/// Curated UI sans-serif fonts (Plus Jakarta Sans & Inter bundled offline from FM27 Studio,
/// plus Windows system fonts — all verified 100% Vietnamese diacritics).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum UiFont {
    #[default]
    PlusJakartaSans,
    Inter,
    #[serde(alias = "SegoeVariable")]
    System,
    Calibri,
    #[serde(alias = "Montserrat")]
    BahnschriftCompact,
    Bahnschrift,
    Lato,
    Roboto,
}

impl UiFont {
    pub const ALL: [Self; 8] = [
        Self::PlusJakartaSans,
        Self::Inter,
        Self::System,
        Self::Calibri,
        Self::BahnschriftCompact,
        Self::Bahnschrift,
        Self::Lato,
        Self::Roboto,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlusJakartaSans => "Plus Jakarta Sans",
            Self::Inter => "Inter",
            Self::System => "Segoe UI",
            Self::Calibri => "Calibri",
            Self::BahnschriftCompact => "Bahnschrift Compact",
            Self::Bahnschrift => "Bahnschrift",
            Self::Lato => "Lato",
            Self::Roboto => "Roboto",
        }
    }

    pub fn style_tag(self) -> &'static str {
        match self {
            Self::PlusJakartaSans => "FM27 Studio",
            Self::Inter => "Hiện đại",
            Self::System => "Windows",
            Self::Calibri => "Gọn nhẹ",
            Self::BahnschriftCompact => "Siêu gọn DIN",
            Self::Bahnschrift => "Kỹ thuật DIN",
            Self::Lato => "Thanh lịch",
            Self::Roboto => "Business",
        }
    }

    /// Exact font family name passed to GPUI text system.
    pub fn family_name(self) -> &'static str {
        match self {
            Self::PlusJakartaSans => "Plus Jakarta Sans",
            Self::Inter => "Inter",
            Self::System => "Segoe UI",
            Self::Calibri => "Calibri",
            Self::BahnschriftCompact => "Bahnschrift SemiCondensed",
            Self::Bahnschrift => "Bahnschrift",
            Self::Lato => "Lato",
            Self::Roboto => "Roboto",
        }
    }
}

pub const UI_FONT_SIZE_MIN: f32 = 13.0;
pub const UI_FONT_SIZE_MAX: f32 = 20.0;
pub const UI_FONT_SIZE_DEFAULT: f32 = 16.0;

pub fn clamp_ui_font_size(size_px: f32) -> f32 {
    if !size_px.is_finite() {
        return UI_FONT_SIZE_DEFAULT;
    }
    size_px.round().clamp(UI_FONT_SIZE_MIN, UI_FONT_SIZE_MAX)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostPreferences {
    #[serde(default = "default_preferred_hosts")]
    pub preferred_order: Vec<String>,
    #[serde(default)]
    pub hidden_hosts: Vec<String>,
    #[serde(default)]
    pub external_downloader_cmd: String,
}

pub fn default_preferred_hosts() -> Vec<String> {
    vec![
        "Gofile".into(),
        "Buzzheavier".into(),
        "FuckingFast".into(),
        "Pixeldrain".into(),
        "DataNodes".into(),
        "MEGA".into(),
        "Google Drive".into(),
        "1Fichier".into(),
        "MediaFire".into(),
        "Direct Link".into(),
        "Magnet / Torrent".into(),
        "Torrent".into(),
    ]
}

impl Default for HostPreferences {
    fn default() -> Self {
        Self {
            preferred_order: default_preferred_hosts(),
            hidden_hosts: Vec::new(),
            external_downloader_cmd: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateHistoryEntry {
    pub from_version: Option<String>,
    pub to_version: String,
    pub site_name: String,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchedSource {
    pub site_id: String,
    pub site_name: String,
    pub page_url: String,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub checked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum PlayStatus {
    #[default]
    None,
    Playing,
    Backlog,
    Completed,
    Paused,
}

impl PlayStatus {
    pub const ALL: [Self; 5] = [
        Self::Playing,
        Self::Backlog,
        Self::Completed,
        Self::Paused,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Chưa gắn",
            Self::Playing => "Đang chơi",
            Self::Backlog => "Chờ chơi",
            Self::Completed => "Hoàn thành",
            Self::Paused => "Tạm dừng",
        }
    }

    pub fn pill_label(self) -> &'static str {
        match self {
            Self::None => "Bỏ",
            Self::Playing => "Đang chơi",
            Self::Backlog => "Chờ chơi",
            Self::Completed => "Hoàn thành",
            Self::Paused => "Tạm dừng",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Alphabet,
    Size,
    InstallDate,
    Playtime,
    WebUpdatedAt,
    OfficialUpdatedAt,
}

impl SortBy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alphabet => "A–Z",
            Self::Size => "Kích thước",
            Self::InstallDate => "Ngày cài",
            Self::Playtime => "Giờ chơi",
            Self::WebUpdatedAt => "Ngày web đăng",
            Self::OfficialUpdatedAt => "Update gốc",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum GamePlatform {
    #[default]
    Unknown,
    Steam,
    Gog,
    Epic,
    Ubisoft,
    Ea,
    Xbox,
}

impl GamePlatform {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Chưa rõ",
            Self::Steam => "Steam",
            Self::Gog => "GOG",
            Self::Epic => "Epic",
            Self::Ubisoft => "Ubisoft",
            Self::Ea => "EA",
            Self::Xbox => "Xbox / MS",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Unknown => "",
            Self::Steam => "Steam",
            Self::Gog => "GOG",
            Self::Epic => "Epic",
            Self::Ubisoft => "Ubi",
            Self::Ea => "EA",
            Self::Xbox => "Xbox",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfficialUpdateInfo {
    /// Store that supplied this official update timestamp (Steam, GOG, Epic).
    pub store: GamePlatform,
    /// Official update timestamp (exact version match when `matched_web_version == true`, else latest store update).
    pub updated_at: DateTime<Utc>,
    /// True when `updated_at` matched the game's web version / Steam BuildID specifically.
    #[serde(default)]
    pub matched_web_version: bool,
    /// Matched or latest official version / build string (e.g. "Build 26731706", "v4.6.1").
    #[serde(default)]
    pub version_label: Option<String>,
    /// Latest Steam public branch BuildID (from Steam Anonymous PICS).
    #[serde(default)]
    pub steam_build_id: Option<String>,
    /// Optional patch-note / announcement title from the store.
    #[serde(default)]
    pub note_title: Option<String>,
    /// When GameVault fetched this store update info.
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

impl SortDirection {
    pub fn toggled(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WishlistItem {
    pub id: String,
    pub title: String,
    pub clean_name: String,
    pub site_name: String,
    pub page_url: String,
    #[serde(default)]
    pub version: Option<String>,
    pub saved_at: DateTime<Utc>,
    #[serde(default)]
    pub latest_seen_version: Option<String>,
    #[serde(default)]
    pub latest_seen_url: Option<String>,
    #[serde(default)]
    pub latest_seen_site: Option<String>,
    #[serde(default)]
    pub has_new_release: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TableColumn {
    Name,
    Drive,
    Size,
    LocalVersion,
    RemoteVersion,
    WebUpdatedAt,
    OfficialUpdatedAt,
    Status,
    InstallDate,
    PlayStatus,
    Tags,
    SourceSite,
    DownloadLinks,
    Playtime,
    LastPlayed,
    SteamAppId,
    VersionSource,
    FolderPath,
    Notes,
    Actions,
}

impl TableColumn {
    pub const ALL: [Self; 20] = [
        Self::Name,
        Self::Drive,
        Self::Size,
        Self::LocalVersion,
        Self::RemoteVersion,
        Self::WebUpdatedAt,
        Self::OfficialUpdatedAt,
        Self::Status,
        Self::InstallDate,
        Self::PlayStatus,
        Self::Tags,
        Self::SourceSite,
        Self::DownloadLinks,
        Self::Playtime,
        Self::LastPlayed,
        Self::SteamAppId,
        Self::VersionSource,
        Self::FolderPath,
        Self::Notes,
        Self::Actions,
    ];

    pub const COMPACT: [Self; 6] = [
        Self::Name,
        Self::Drive,
        Self::Size,
        Self::LocalVersion,
        Self::Status,
        Self::Actions,
    ];

    pub const STANDARD: [Self; 12] = [
        Self::Name,
        Self::Drive,
        Self::Size,
        Self::LocalVersion,
        Self::RemoteVersion,
        Self::WebUpdatedAt,
        Self::OfficialUpdatedAt,
        Self::Status,
        Self::InstallDate,
        Self::PlayStatus,
        Self::Tags,
        Self::Actions,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Tên game",
            Self::Drive => "Ổ đĩa",
            Self::Size => "Dung lượng",
            Self::LocalVersion => "Bản máy",
            Self::RemoteVersion => "Bản web",
            Self::WebUpdatedAt => "Ngày web đăng",
            Self::OfficialUpdatedAt => "Update gốc",
            Self::Status => "Trạng thái",
            Self::InstallDate => "Ngày cài",
            Self::PlayStatus => "Tiến độ",
            Self::Tags => "Thẻ / Việt hóa",
            Self::SourceSite => "Nguồn web",
            Self::DownloadLinks => "Link tải",
            Self::Playtime => "Giờ chơi",
            Self::LastPlayed => "Chơi gần nhất",
            Self::SteamAppId => "Steam AppID",
            Self::VersionSource => "Nguồn ver",
            Self::FolderPath => "Thư mục",
            Self::Notes => "Ghi chú",
            Self::Actions => "Tác vụ",
        }
    }

    pub fn is_required(self) -> bool {
        matches!(self, Self::Name)
    }

    pub fn default_width(self) -> f32 {
        match self {
            Self::Name => 260.0,
            Self::Drive => 54.0,
            Self::Size => 90.0,
            Self::LocalVersion => 112.0,
            Self::RemoteVersion => 112.0,
            Self::WebUpdatedAt => 104.0,
            Self::OfficialUpdatedAt => 142.0,
            Self::Status => 102.0,
            Self::InstallDate => 96.0,
            Self::PlayStatus => 100.0,
            Self::Tags => 144.0,
            Self::SourceSite => 136.0,
            Self::DownloadLinks => 84.0,
            Self::Playtime => 86.0,
            Self::LastPlayed => 108.0,
            Self::SteamAppId => 96.0,
            Self::VersionSource => 116.0,
            Self::FolderPath => 240.0,
            Self::Notes => 180.0,
            Self::Actions => 88.0,
        }
    }

    pub fn min_width(self) -> f32 {
        match self {
            Self::Name => 150.0,
            Self::Drive => 44.0,
            Self::Actions => 74.0,
            Self::OfficialUpdatedAt => 96.0,
            Self::FolderPath | Self::Notes | Self::Tags => 90.0,
            _ => 64.0,
        }
    }

    pub fn max_width(self) -> f32 {
        match self {
            Self::Name | Self::FolderPath | Self::Notes => 640.0,
            Self::Tags | Self::SourceSite => 380.0,
            _ => 280.0,
        }
    }

    pub fn is_right_aligned(self) -> bool {
        matches!(
            self,
            Self::Size | Self::Playtime | Self::DownloadLinks | Self::Actions
        )
    }

    pub fn sort_key(self) -> Option<SortBy> {
        match self {
            Self::Name => Some(SortBy::Alphabet),
            Self::Size => Some(SortBy::Size),
            Self::WebUpdatedAt => Some(SortBy::WebUpdatedAt),
            Self::OfficialUpdatedAt => Some(SortBy::OfficialUpdatedAt),
            Self::InstallDate => Some(SortBy::InstallDate),
            Self::Playtime => Some(SortBy::Playtime),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TablePreferences {
    #[serde(default = "default_table_columns")]
    pub visible_columns: Vec<TableColumn>,
    #[serde(default = "default_column_order")]
    pub column_order: Vec<TableColumn>,
    #[serde(default)]
    pub column_widths: HashMap<TableColumn, f32>,
    #[serde(default)]
    pub v2_date_columns_migrated: bool,
}

pub fn default_table_columns() -> Vec<TableColumn> {
    TableColumn::STANDARD.to_vec()
}

pub fn default_column_order() -> Vec<TableColumn> {
    TableColumn::ALL.to_vec()
}

impl Default for TablePreferences {
    fn default() -> Self {
        Self {
            visible_columns: default_table_columns(),
            column_order: default_column_order(),
            column_widths: HashMap::new(),
            v2_date_columns_migrated: true,
        }
    }
}

impl TablePreferences {
    pub fn is_visible(&self, col: TableColumn) -> bool {
        col.is_required() || self.visible_columns.contains(&col)
    }

    pub fn width_of(&self, col: TableColumn) -> f32 {
        self.column_widths
            .get(&col)
            .copied()
            .unwrap_or_else(|| col.default_width())
            .clamp(col.min_width(), col.max_width())
    }

    pub fn set_width(&mut self, col: TableColumn, width: f32) {
        if !width.is_finite() {
            return;
        }
        let clamped = width.round().clamp(col.min_width(), col.max_width());
        self.column_widths.insert(col, clamped);
    }

    pub fn toggle_column(&mut self, col: TableColumn) {
        if col.is_required() {
            return;
        }
        if let Some(pos) = self.visible_columns.iter().position(|c| *c == col) {
            self.visible_columns.remove(pos);
        } else {
            self.visible_columns.push(col);
        }
    }

    pub fn set_columns(&mut self, cols: &[TableColumn]) {
        let mut next: Vec<TableColumn> = Vec::with_capacity(cols.len() + 1);
        for &c in cols {
            if !next.contains(&c) {
                next.push(c);
            }
        }
        if !next.contains(&TableColumn::Name) {
            next.insert(0, TableColumn::Name);
        }
        self.visible_columns = next;
    }

    pub fn matches_column_set(&self, cols: &[TableColumn]) -> bool {
        let current = self.ordered_visible(true);
        current.len() == cols.len() && cols.iter().all(|c| current.contains(c))
    }

    pub fn reset_widths(&mut self) {
        self.column_widths.clear();
    }

    pub fn sanitized_order(&self) -> Vec<TableColumn> {
        let mut out: Vec<TableColumn> = Vec::with_capacity(TableColumn::ALL.len());
        for &c in &self.column_order {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        for c in TableColumn::ALL {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }

    pub fn ordered_visible(&self, include_drive: bool) -> Vec<TableColumn> {
        self.sanitized_order()
            .into_iter()
            .filter(|c| self.is_visible(*c) && (include_drive || *c != TableColumn::Drive))
            .collect()
    }

    /// Move `from` column to the position of `to` column in `column_order`.
    pub fn move_column(&mut self, from: TableColumn, to: TableColumn) -> bool {
        if from == to {
            return false;
        }
        let mut order = self.sanitized_order();
        let Some(from_idx) = order.iter().position(|c| *c == from) else {
            return false;
        };
        let Some(to_idx) = order.iter().position(|c| *c == to) else {
            return false;
        };
        let item = order.remove(from_idx);
        order.insert(to_idx, item);
        self.column_order = order;
        true
    }

    /// Shift a visible column left (`delta = -1`) or right (`delta = 1`) relative to its visible neighbors.
    pub fn move_visible_column_by(
        &mut self,
        col: TableColumn,
        delta: isize,
        include_drive: bool,
    ) -> bool {
        if delta == 0 {
            return false;
        }
        let vis = self.ordered_visible(include_drive);
        let Some(pos) = vis.iter().position(|c| *c == col) else {
            return false;
        };
        let target_idx = pos as isize + delta;
        if target_idx < 0 || target_idx >= vis.len() as isize {
            return false;
        }
        let target_col = vis[target_idx as usize];
        self.move_column(col, target_col)
    }

    pub fn reset_order(&mut self) {
        self.column_order = default_column_order();
    }

    pub fn is_custom_order(&self) -> bool {
        self.sanitized_order().as_slice() != TableColumn::ALL
    }

    pub fn ensure_v2_date_columns(&mut self) {
        if self.v2_date_columns_migrated {
            return;
        }
        self.v2_date_columns_migrated = true;
        if !self.visible_columns.contains(&TableColumn::WebUpdatedAt) {
            self.visible_columns.push(TableColumn::WebUpdatedAt);
        }
        if !self.visible_columns.contains(&TableColumn::OfficialUpdatedAt) {
            self.visible_columns.push(TableColumn::OfficialUpdatedAt);
        }
        self.column_order = self.sanitized_order();
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum AiProviderKind {
    /// Tài khoản Claude Pro / Max thông qua Claude Code CLI (`claude -p`).
    ClaudeSubCli,
    /// Tài khoản ChatGPT Plus / Pro / Team thông qua OpenAI Codex CLI (`codex exec`).
    ChatGptSubCli,
    /// Tài khoản Google / Gemini Pro thông qua Gemini CLI (`gemini -p`).
    GeminiSubCli,
    /// Tài khoản GitHub Copilot thông qua Copilot CLI (`copilot` / `gh copilot`).
    CopilotSubCli,
    /// Ollama chạy cục bộ không cần API key (`http://127.0.0.1:11434/v1`).
    OllamaLocal,
    /// Endpoint chuẩn OpenAI-compatible (LM Studio, Sub Proxy cục bộ, DeepSeek, Groq, OpenRouter...).
    OpenAiCompatible,
    /// OpenAI API dùng API key trực tiếp.
    OpenAiApi,
    /// Anthropic Claude API dùng API key trực tiếp.
    AnthropicApi,
    /// Google Gemini API dùng API key trực tiếp.
    GeminiApi,
    /// Google Translate miễn phí (không cần tài khoản hay API key).
    #[default]
    GoogleFree,
}

impl AiProviderKind {
    pub const SUBSCRIPTION_CLIS: [Self; 4] = [
        Self::ClaudeSubCli,
        Self::ChatGptSubCli,
        Self::GeminiSubCli,
        Self::CopilotSubCli,
    ];

    #[allow(dead_code)]
    pub const LOCAL_AND_PROXY: [Self; 2] = [Self::OllamaLocal, Self::OpenAiCompatible];

    #[allow(dead_code)]
    pub const API_KEY_PROVIDERS: [Self; 3] =
        [Self::OpenAiApi, Self::AnthropicApi, Self::GeminiApi];

    #[allow(dead_code)]
    pub const ALL: [Self; 10] = [
        Self::ClaudeSubCli,
        Self::ChatGptSubCli,
        Self::GeminiSubCli,
        Self::CopilotSubCli,
        Self::OllamaLocal,
        Self::OpenAiCompatible,
        Self::OpenAiApi,
        Self::AnthropicApi,
        Self::GeminiApi,
        Self::GoogleFree,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeSubCli => "Claude Pro/Max (Sub CLI)",
            Self::ChatGptSubCli => "ChatGPT Plus/Pro (Codex Sub)",
            Self::GeminiSubCli => "Gemini Pro/Google (Sub CLI)",
            Self::CopilotSubCli => "GitHub Copilot (Sub CLI)",
            Self::OllamaLocal => "Ollama (Local LLM)",
            Self::OpenAiCompatible => "Custom / Sub Proxy (OpenAI API)",
            Self::OpenAiApi => "OpenAI API Key",
            Self::AnthropicApi => "Anthropic API Key",
            Self::GeminiApi => "Gemini API Key",
            Self::GoogleFree => "Google Translate (Miễn phí)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::ClaudeSubCli => "Claude Sub",
            Self::ChatGptSubCli => "ChatGPT Sub",
            Self::GeminiSubCli => "Gemini Sub",
            Self::CopilotSubCli => "Copilot Sub",
            Self::OllamaLocal => "Ollama",
            Self::OpenAiCompatible => "Sub Proxy/Custom",
            Self::OpenAiApi => "OpenAI API",
            Self::AnthropicApi => "Claude API",
            Self::GeminiApi => "Gemini API",
            Self::GoogleFree => "Google Free",
        }
    }

    #[allow(dead_code)]
    pub fn category_badge(self) -> &'static str {
        match self {
            Self::ClaudeSubCli
            | Self::ChatGptSubCli
            | Self::GeminiSubCli
            | Self::CopilotSubCli => "Gói Sub",
            Self::OllamaLocal | Self::OpenAiCompatible => "Local / Proxy",
            Self::OpenAiApi | Self::AnthropicApi | Self::GeminiApi => "API Key",
            Self::GoogleFree => "Miễn phí",
        }
    }

    pub fn is_sub_cli(self) -> bool {
        matches!(
            self,
            Self::ClaudeSubCli | Self::ChatGptSubCli | Self::GeminiSubCli | Self::CopilotSubCli
        )
    }

    pub fn needs_api_key(self) -> bool {
        matches!(self, Self::OpenAiApi | Self::AnthropicApi | Self::GeminiApi)
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::ClaudeSubCli => "sonnet",
            Self::ChatGptSubCli => "",
            Self::GeminiSubCli => "",
            Self::CopilotSubCli => "",
            Self::OllamaLocal => "qwen2.5:7b",
            Self::OpenAiCompatible => "gpt-4o-mini",
            Self::OpenAiApi => "gpt-4o-mini",
            Self::AnthropicApi => "claude-sonnet-4-5",
            Self::GeminiApi => "gemini-2.5-flash",
            Self::GoogleFree => "",
        }
    }

    pub fn default_endpoint(self) -> &'static str {
        match self {
            Self::OllamaLocal => "http://127.0.0.1:11434/v1/chat/completions",
            Self::OpenAiCompatible => "http://127.0.0.1:8317/v1/chat/completions",
            Self::OpenAiApi => "https://api.openai.com/v1/chat/completions",
            Self::AnthropicApi => "https://api.anthropic.com/v1/messages",
            Self::GeminiApi => "https://generativelanguage.googleapis.com/v1beta",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum TranslationTone {
    #[default]
    Auto,
    Modern,
    Fantasy,
    Wuxia,
    SciFi,
    VisualNovel,
}

impl TranslationTone {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Modern,
        Self::Fantasy,
        Self::Wuxia,
        Self::SciFi,
        Self::VisualNovel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Tự động theo ngữ cảnh",
            Self::Modern => "Hiện đại / Tự nhiên (Tôi - Bạn)",
            Self::Fantasy => "Huyền huyễn / RPG (Ta - Ngươi)",
            Self::Wuxia => "Kiếm hiệp / Cổ trang (Tại hạ - Các hạ)",
            Self::SciFi => "Khoa học viễn tưởng / Quân sự",
            Self::VisualNovel => "Visual Novel / Anime giàu cảm xúc",
        }
    }

    pub fn prompt_hint(self) -> &'static str {
        match self {
            Self::Auto => "Dùng văn phong game tự nhiên, mượt mà, phù hợp ngữ cảnh nhân vật.",
            Self::Modern => "Dùng văn phong hiện đại, tự nhiên, xưng hô Tôi/Cậu/Anh/Em tùy ngữ cảnh.",
            Self::Fantasy => "Dùng văn phong RPG Fantasy/Huyền huyễn, xưng hô Ta/Ngươi hoặc Ta/Các ngươi tự nhiên, giữ hào khí.",
            Self::Wuxia => "Dùng văn phong Kiếm hiệp/Cổ trang Hán-Việt mượt mà, xưng hô Tại hạ/Các hạ/Huynh/Muội.",
            Self::SciFi => "Dùng văn phong Sci-Fi/Kỹ thuật/Quân sự gọn gàng, chính xác, súc tích.",
            Self::VisualNovel => "Dùng văn phong Visual Novel/Anime giàu cảm xúc, đối thoại tự nhiên như người Việt nói.",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiTranslatorConfig {
    #[serde(default)]
    pub provider: AiProviderKind,
    /// Model name (optional for CLI tools — empty uses CLI's logged-in subscription default).
    #[serde(default)]
    pub model: String,
    /// Custom base URL / chat completions endpoint for Ollama, OpenAI-compatible or local sub proxy.
    #[serde(default = "default_ai_endpoint")]
    pub endpoint_url: String,
    /// Optional API key (required for direct API providers, optional for local proxies).
    #[serde(default)]
    pub api_key: String,
    /// Optional explicit executable path for subscription CLI (`claude`, `codex`, `gemini`, `copilot`).
    #[serde(default)]
    pub cli_path_override: String,
    /// Source language hint (`auto`, `en`, `ja`, `zh-CN`, `ko`).
    #[serde(default = "default_source_lang")]
    pub source_lang: String,
    /// Game dialogue translation tone / style.
    #[serde(default)]
    pub tone: TranslationTone,
    /// Glossary rules, one per line: `Term = Nghĩa giữ cố định` or `KeepName`.
    #[serde(default)]
    pub glossary: String,
    /// Number of strings per AI batch request (default 20).
    #[serde(default = "default_ai_batch_size")]
    pub batch_size: usize,
    /// Port for the GameVault Local AI Translation Bridge (used by XUnity.AutoTranslator CustomTranslate).
    #[serde(default = "default_bridge_port")]
    pub bridge_port: u16,
}

fn default_ai_endpoint() -> String {
    "http://127.0.0.1:11434/v1/chat/completions".to_string()
}

fn default_source_lang() -> String {
    "en".to_string()
}

fn default_ai_batch_size() -> usize {
    20
}

fn default_bridge_port() -> u16 {
    18765
}

impl Default for AiTranslatorConfig {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::GoogleFree,
            model: String::new(),
            endpoint_url: default_ai_endpoint(),
            api_key: String::new(),
            cli_path_override: String::new(),
            source_lang: default_source_lang(),
            tone: TranslationTone::Auto,
            glossary: String::new(),
            batch_size: default_ai_batch_size(),
            bridge_port: default_bridge_port(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppData {
    #[serde(default)]
    pub scan_folders: Vec<ScanFolder>,
    #[serde(default)]
    pub sites: Vec<SiteSource>,
    #[serde(default)]
    pub games: Vec<GameEntry>,
    #[serde(default = "default_dark_mode")]
    pub dark_mode: bool,
    #[serde(default)]
    pub use_exe_version_fallback: bool,
    #[serde(default = "default_true")]
    pub group_by_drive: bool,
    #[serde(default)]
    pub sort_by: SortBy,
    #[serde(default)]
    pub sort_dir: SortDirection,
    #[serde(default)]
    pub view_mode: ViewMode,
    #[serde(default)]
    pub theme_preset: ThemePreset,
    #[serde(default)]
    pub studio_accent: StudioAccent,
    #[serde(default)]
    pub ui_font: UiFont,
    #[serde(default = "default_ui_font_size")]
    pub ui_font_size_px: f32,
    #[serde(default)]
    pub inspector_width_px: Option<f32>,
    #[serde(default)]
    pub host_prefs: HostPreferences,
    #[serde(default = "default_true")]
    pub auto_watch_folders: bool,
    #[serde(default)]
    pub auto_check_interval_hours: u32,
    #[serde(default)]
    pub custom_collections: Vec<String>,
    #[serde(default)]
    pub last_auto_check_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_scan_ms: Option<u64>,
    #[serde(default)]
    pub wishlist: Vec<WishlistItem>,
    #[serde(default)]
    pub hidden_feed_urls: Vec<String>,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub auto_check_app_updates: bool,
    #[serde(default)]
    pub skipped_app_version: Option<String>,
    #[serde(default)]
    pub table_prefs: TablePreferences,
    #[serde(default)]
    pub viethoa_ai_config: AiTranslatorConfig,
}

fn default_dark_mode() -> bool {
    true
}

fn default_ui_font_size() -> f32 {
    UI_FONT_SIZE_DEFAULT
}

impl Default for AppData {
    fn default() -> Self {
        Self {
            scan_folders: Vec::new(),
            sites: Vec::new(),
            games: Vec::new(),
            dark_mode: true,
            use_exe_version_fallback: false,
            group_by_drive: true,
            sort_by: SortBy::Alphabet,
            sort_dir: SortDirection::Asc,
            view_mode: ViewMode::List,
            theme_preset: ThemePreset::DefaultDark,
            studio_accent: StudioAccent::Emerald,
            ui_font: UiFont::default(),
            ui_font_size_px: UI_FONT_SIZE_DEFAULT,
            inspector_width_px: None,
            host_prefs: HostPreferences::default(),
            auto_watch_folders: true,
            auto_check_interval_hours: 0,
            custom_collections: vec![
                "Co-op".into(),
                "Chiến thuật".into(),
                "Việt hóa".into(),
                "Game nặng".into(),
            ],
            last_auto_check_at: None,
            last_scan_ms: None,
            wishlist: Vec::new(),
            hidden_feed_urls: Vec::new(),
            minimize_to_tray: false,
            auto_check_app_updates: true,
            skipped_app_version: None,
            table_prefs: TablePreferences::default(),
            viethoa_ai_config: AiTranslatorConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanFolder {
    pub id: String,
    pub path: PathBuf,
    pub label: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum VersionSource {
    Manual,
    FolderName,
    VersionFile,
    UnityMeta,
    ExecutableMeta,
    Unknown,
}

impl VersionSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Sửa tay",
            Self::FolderName => "Tên thư mục",
            Self::VersionFile => "File cấu hình",
            Self::UnityMeta => "Unity Metadata",
            Self::ExecutableMeta => "File .exe (ước lượng)",
            Self::Unknown => "Chưa rõ",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum UpdateStatus {
    Unchecked,
    Checking,
    UpToDate,
    UpdateAvailable,
    NeedsReview,
    NotFound,
    Error(String),
}

impl UpdateStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unchecked => "Chưa kiểm tra",
            Self::Checking => "Đang kiểm tra...",
            Self::UpToDate => "Mới nhất",
            Self::UpdateAvailable => "Có bản mới",
            Self::NeedsReview => "Cần đối chiếu",
            Self::NotFound => "Không tìm thấy",
            Self::Error(_) => "Lỗi kiểm tra",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadLink {
    pub host: String,
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub is_torrent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteCandidate {
    pub site_id: String,
    pub site_name: String,
    pub title: String,
    pub page_url: String,
    pub score: f32,
    pub detected_version: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub site_id: String,
    pub site_name: String,
    pub page_url: String,
    pub post_title: String,
    pub latest_version: Option<String>,
    pub download_links: Vec<DownloadLink>,
    pub checked_at: DateTime<Utc>,
    #[serde(default)]
    pub candidates: Vec<RemoteCandidate>,
    /// Date/time the web source uploaded or last updated this release post.
    #[serde(default)]
    pub web_updated_at: Option<DateTime<Utc>>,
    /// Original publish date of the web post (when distinct from modified/updated date).
    #[serde(default)]
    pub web_published_at: Option<DateTime<Utc>>,
    /// Steam AppID extracted from links inside the scraped web post (if present).
    #[serde(default)]
    pub detected_steam_appid: Option<u32>,
}

impl RemoteInfo {
    pub fn effective_web_date(&self) -> Option<DateTime<Utc>> {
        self.web_updated_at.or(self.web_published_at)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameEntry {
    pub id: String,
    /// Clean normalized name used for display & searching.
    pub name: String,
    /// Original folder name on disk.
    pub folder_name: String,
    /// Absolute path to the game directory.
    pub path: PathBuf,
    /// Root scan folder path this game came from.
    pub scan_root: PathBuf,
    /// Drive letter or root label (e.g. "D:", "E:").
    pub drive: String,
    /// Main executable path if detected.
    pub executable: Option<PathBuf>,
    /// Auto-detected local version.
    pub detected_version: Option<String>,
    /// Where the detected version came from.
    pub version_source: VersionSource,
    /// User-pinned local version override (takes precedence if set).
    pub manual_version: Option<String>,
    /// User-pinned display/search name override.
    pub manual_name: Option<String>,
    /// User-pinned or matched page URL for direct update checks.
    pub pinned_url: Option<String>,
    /// Preferred site_id for pinned_url.
    pub pinned_site_id: Option<String>,
    /// Latest checked remote data (version + download links).
    pub remote: Option<RemoteInfo>,
    /// Current update status.
    pub status: UpdateStatus,
    /// Last local scan timestamp.
    pub scanned_at: DateTime<Utc>,
    /// Total disk size of the game directory in bytes (populated in background).
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// Folder install/creation timestamp on disk.
    #[serde(default)]
    pub installed_at: Option<DateTime<Utc>>,
    /// Cached PNG icon/logo extracted from .exe or local game folder.
    #[serde(default)]
    pub icon_path: Option<PathBuf>,
    /// Detected or Steam Store resolved AppID.
    #[serde(default)]
    pub steam_appid: Option<u32>,
    /// Cached vertical Steam poster cover image (`{id}_cover.jpg`).
    #[serde(default)]
    pub cover_path: Option<PathBuf>,
    /// Cached wide Steam hero banner image (`{id}_banner.jpg`).
    #[serde(default)]
    pub banner_path: Option<PathBuf>,
    /// User-marked favorite star.
    #[serde(default)]
    pub favorite: bool,
    /// User play progress status.
    #[serde(default)]
    pub play_status: PlayStatus,
    /// Personal notes (e.g. Việt hóa, mods, save location).
    #[serde(default)]
    pub notes: String,
    /// Accumulated tracked playtime in seconds.
    #[serde(default)]
    pub playtime_seconds: u64,
    /// Last timestamp the game was launched/played via GameVault.
    #[serde(default)]
    pub last_played_at: Option<DateTime<Utc>>,
    /// Remote version string explicitly ignored by the user (won't alert UpdateAvailable for this version).
    #[serde(default)]
    pub ignored_version: Option<String>,
    /// Whether this game participates in bulk update checks (defaults to true).
    #[serde(default = "default_true")]
    pub track_updates: bool,
    /// Additional pinned source pages watched simultaneously for multi-source update checks.
    #[serde(default)]
    pub watched_sources: Vec<WatchedSource>,
    /// Recorded timeline of updates applied / detected for this game.
    #[serde(default)]
    pub update_history: Vec<UpdateHistoryEntry>,
    /// User-configured or auto-detected save game folder path.
    #[serde(default)]
    pub save_path: Option<PathBuf>,
    /// User-defined tags / collections (e.g. "Việt hóa", "Co-op").
    #[serde(default)]
    pub tags: Vec<String>,
    /// Detected original store/platform from local game folder files.
    #[serde(default)]
    pub platform: GamePlatform,
    /// Optional GOG product ID detected locally from `goggame-<id>.info`.
    #[serde(default)]
    pub gog_product_id: Option<String>,
    /// Official store update timestamp & build metadata (Steam PICS/Patch Notes, GOGDB, Epic egdata).
    #[serde(default)]
    pub official_update: Option<OfficialUpdateInfo>,
}

pub fn format_playtime(seconds: u64) -> String {
    if seconds == 0 {
        return "Chưa chơi".to_string();
    }
    if seconds < 60 {
        return "< 1 phút".to_string();
    }
    let total_mins = seconds / 60;
    if total_mins < 60 {
        return format!("{total_mins} phút");
    }
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if mins == 0 {
        format!("{hours}g")
    } else {
        format!("{hours}g {mins}p")
    }
}

/// Pure helper to filter and sort games by favorites, optional play status, drive, search text, and sort settings.
pub fn filter_and_sort_games<'a>(
    games: &'a [GameEntry],
    favorites_only: bool,
    play_status_filter: Option<PlayStatus>,
    drive_filter: Option<&str>,
    search_query: &str,
    sort_by: SortBy,
    sort_dir: SortDirection,
) -> Vec<&'a GameEntry> {
    let q = search_query.trim().to_ascii_lowercase();
    let mut items: Vec<&GameEntry> = games
        .iter()
        .filter(|g| {
            if favorites_only && !g.favorite {
                return false;
            }
            if let Some(ps) = play_status_filter {
                if g.play_status != ps {
                    return false;
                }
            }
            if let Some(drive) = drive_filter {
                if g.drive != drive {
                    return false;
                }
            }
            if !q.is_empty() {
                let hay_name = g.display_name().to_ascii_lowercase();
                let hay_folder = g.folder_name.to_ascii_lowercase();
                let hay_path = g.path.to_string_lossy().to_ascii_lowercase();
                let hay_notes = g.notes.to_ascii_lowercase();
                if !hay_name.contains(&q)
                    && !hay_folder.contains(&q)
                    && !hay_path.contains(&q)
                    && !hay_notes.contains(&q)
                {
                    return false;
                }
            }
            true
        })
        .collect();

    let desc = sort_dir == SortDirection::Desc;
    items.sort_by(|a, b| {
        let ord = match sort_by {
            SortBy::Alphabet => a
                .display_name()
                .to_ascii_lowercase()
                .cmp(&b.display_name().to_ascii_lowercase()),
            SortBy::Size => a
                .size_bytes
                .unwrap_or(0)
                .cmp(&b.size_bytes.unwrap_or(0))
                .then_with(|| {
                    a.display_name()
                        .to_ascii_lowercase()
                        .cmp(&b.display_name().to_ascii_lowercase())
                }),
            SortBy::InstallDate => a
                .installed_at
                .map(|d| d.timestamp())
                .unwrap_or(0)
                .cmp(&b.installed_at.map(|d| d.timestamp()).unwrap_or(0))
                .then_with(|| {
                    a.display_name()
                        .to_ascii_lowercase()
                        .cmp(&b.display_name().to_ascii_lowercase())
                }),
            SortBy::Playtime => a
                .playtime_seconds
                .cmp(&b.playtime_seconds)
                .then_with(|| {
                    a.display_name()
                        .to_ascii_lowercase()
                        .cmp(&b.display_name().to_ascii_lowercase())
                }),
            SortBy::WebUpdatedAt => a
                .remote
                .as_ref()
                .and_then(|r| r.effective_web_date())
                .map(|d| d.timestamp())
                .unwrap_or(0)
                .cmp(
                    &b.remote
                        .as_ref()
                        .and_then(|r| r.effective_web_date())
                        .map(|d| d.timestamp())
                        .unwrap_or(0),
                )
                .then_with(|| {
                    a.display_name()
                        .to_ascii_lowercase()
                        .cmp(&b.display_name().to_ascii_lowercase())
                }),
            SortBy::OfficialUpdatedAt => a
                .official_update
                .as_ref()
                .map(|o| o.updated_at.timestamp())
                .unwrap_or(0)
                .cmp(
                    &b.official_update
                        .as_ref()
                        .map(|o| o.updated_at.timestamp())
                        .unwrap_or(0),
                )
                .then_with(|| {
                    a.display_name()
                        .to_ascii_lowercase()
                        .cmp(&b.display_name().to_ascii_lowercase())
                }),
        };
        if desc { ord.reverse() } else { ord }
    });

    items
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

impl GameEntry {
    pub fn display_name(&self) -> &str {
        self.manual_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.name)
    }

    pub fn effective_version(&self) -> Option<&str> {
        self.manual_version
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.detected_version.as_deref())
    }

    pub fn effective_version_source(&self) -> VersionSource {
        if self
            .manual_version
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            VersionSource::Manual
        } else {
            self.version_source
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SiteMode {
    /// WordPress REST API: `{base_url}/wp-json/wp/v2/posts?search={query}`
    WordPressJson,
    /// Generic HTML scraping via search URL template & CSS selectors
    HtmlScrape,
    /// Standard RSS / Atom XML feed (`{base_url}/feed/?s={query}` or direct feed URL)
    RssFeed,
}

impl SiteMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::WordPressJson => "WordPress API",
            Self::HtmlScrape => "HTML Selector",
            Self::RssFeed => "RSS / Atom Feed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteSource {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub mode: SiteMode,
    /// Used in HtmlScrape mode, e.g. `https://example.com/?s={query}`
    pub search_url_template: String,
    /// CSS selector for search result links (optional, has smart default)
    #[serde(default)]
    pub result_selector: String,
    /// CSS selector for version container on detail page (optional)
    #[serde(default)]
    pub version_selector: String,
    /// Optional regex with capture group 1 for version extraction
    #[serde(default)]
    pub version_regex: String,
    /// CSS selector for download links container (optional)
    #[serde(default)]
    pub download_selector: String,
    /// Comma-separated extra allowed host domains (optional; built-in hosts always recognized)
    #[serde(default)]
    pub extra_hosts: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct SiteTestResult {
    pub site_name: String,
    pub query: String,
    pub candidates: Vec<RemoteCandidate>,
    pub sample_version: Option<String>,
    pub sample_links: Vec<DownloadLink>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_game(
        id: &str,
        name: &str,
        favorite: bool,
        play_status: PlayStatus,
        playtime_seconds: u64,
    ) -> GameEntry {
        GameEntry {
            id: id.to_string(),
            name: name.to_string(),
            folder_name: name.to_string(),
            path: PathBuf::from(format!("D:\\Games\\{name}")),
            scan_root: PathBuf::from("D:\\Games"),
            drive: "D:".to_string(),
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
            size_bytes: Some(1024),
            installed_at: None,
            icon_path: None,
            steam_appid: None,
            cover_path: None,
            banner_path: None,
            favorite,
            play_status,
            notes: String::new(),
            playtime_seconds,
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
    fn formats_playtime_cleanly() {
        assert_eq!(format_playtime(0), "Chưa chơi");
        assert_eq!(format_playtime(1), "< 1 phút");
        assert_eq!(format_playtime(59), "< 1 phút");
        assert_eq!(format_playtime(60), "1 phút");
        assert_eq!(format_playtime(45 * 60), "45 phút");
        assert_eq!(format_playtime(3600), "1g");
        assert_eq!(format_playtime(12 * 3600 + 35 * 60), "12g 35p");
    }

    #[test]
    fn filters_favorites_play_status_and_sorts_by_playtime() {
        let games = vec![
            sample_game("1", "Alpha", true, PlayStatus::Playing, 1200),
            sample_game("2", "Beta", false, PlayStatus::Completed, 7200),
            sample_game("3", "Gamma", true, PlayStatus::Backlog, 5400),
            sample_game("4", "Delta", false, PlayStatus::Paused, 300),
        ];

        // Favorites filter + playtime descending
        let favs = filter_and_sort_games(
            &games,
            true,
            None,
            None,
            "",
            SortBy::Playtime,
            SortDirection::Desc,
        );
        assert_eq!(favs.len(), 2);
        assert_eq!(favs[0].name, "Gamma");
        assert_eq!(favs[1].name, "Alpha");

        // PlayStatus filter
        let playing = filter_and_sort_games(
            &games,
            false,
            Some(PlayStatus::Playing),
            None,
            "",
            SortBy::Alphabet,
            SortDirection::Asc,
        );
        assert_eq!(playing.len(), 1);
        assert_eq!(playing[0].name, "Alpha");

        // All sorted by playtime descending
        let by_time = filter_and_sort_games(
            &games,
            false,
            None,
            None,
            "",
            SortBy::Playtime,
            SortDirection::Desc,
        );
        let names: Vec<&str> = by_time.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Beta", "Gamma", "Alpha", "Delta"]);
    }

    #[test]
    fn deserializes_legacy_library_json_with_defaults() {
        let legacy_json = r#"{
            "scan_folders": [],
            "sites": [],
            "games": [{
                "id": "game_1",
                "name": "Hades II",
                "folder_name": "Hades II",
                "path": "D:\\Games\\Hades II",
                "scan_root": "D:\\Games",
                "drive": "D:",
                "executable": null,
                "detected_version": "v0.9",
                "version_source": "FolderName",
                "manual_version": null,
                "manual_name": null,
                "pinned_url": null,
                "pinned_site_id": null,
                "remote": null,
                "status": "Unchecked",
                "scanned_at": "2026-01-01T00:00:00Z"
            }],
            "dark_mode": true
        }"#;
        let parsed: AppData = serde_json::from_str(legacy_json).expect("legacy json must parse");
        assert_eq!(parsed.view_mode, ViewMode::List);
        assert_eq!(parsed.games.len(), 1);
        let g = &parsed.games[0];
        assert_eq!(g.steam_appid, None);
        assert_eq!(g.cover_path, None);
        assert_eq!(g.banner_path, None);
        assert!(!g.favorite);
        assert_eq!(g.play_status, PlayStatus::None);
        assert!(g.notes.is_empty());
        assert_eq!(g.playtime_seconds, 0);
        assert_eq!(g.last_played_at, None);
        assert_eq!(parsed.table_prefs, TablePreferences::default());
    }

    #[test]
    fn table_preferences_toggle_order_clamp_and_roundtrip() {
        let mut prefs = TablePreferences::default();
        assert_eq!(prefs.ordered_visible(true), TableColumn::STANDARD.to_vec());

        // Required Name column cannot be toggled off
        prefs.toggle_column(TableColumn::Name);
        assert!(prefs.is_visible(TableColumn::Name));

        // Toggling FolderPath on inserts it in canonical order
        prefs.toggle_column(TableColumn::FolderPath);
        assert!(prefs.is_visible(TableColumn::FolderPath));
        let vis = prefs.ordered_visible(true);
        let fp_idx = vis.iter().position(|c| *c == TableColumn::FolderPath).unwrap();
        let act_idx = vis.iter().position(|c| *c == TableColumn::Actions).unwrap();
        assert!(fp_idx < act_idx);

        // Width clamping & reset
        prefs.set_width(TableColumn::Name, 20.0);
        assert_eq!(prefs.width_of(TableColumn::Name), TableColumn::Name.min_width());
        prefs.set_width(TableColumn::Name, 2000.0);
        assert_eq!(prefs.width_of(TableColumn::Name), TableColumn::Name.max_width());
        prefs.set_width(TableColumn::LocalVersion, 185.4);
        assert_eq!(prefs.width_of(TableColumn::LocalVersion), 185.0);

        let json = serde_json::to_string(&prefs).unwrap();
        let decoded: TablePreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, prefs);

        prefs.reset_widths();
        assert_eq!(
            prefs.width_of(TableColumn::LocalVersion),
            TableColumn::LocalVersion.default_width()
        );

        // Custom column reordering (drag-and-drop & nudge left/right) + persistence + reset
        assert!(!prefs.is_custom_order());
        assert!(prefs.move_column(TableColumn::OfficialUpdatedAt, TableColumn::Size));
        assert!(prefs.is_custom_order());
        let vis_reordered = prefs.ordered_visible(true);
        let off_idx = vis_reordered
            .iter()
            .position(|c| *c == TableColumn::OfficialUpdatedAt)
            .unwrap();
        let size_idx = vis_reordered
            .iter()
            .position(|c| *c == TableColumn::Size)
            .unwrap();
        assert!(off_idx < size_idx);
        assert!(prefs.move_visible_column_by(TableColumn::OfficialUpdatedAt, 1, true));
        let vis_nudged = prefs.ordered_visible(true);
        assert_eq!(vis_nudged[off_idx + 1], TableColumn::OfficialUpdatedAt);

        let reordered_json = serde_json::to_string(&prefs).unwrap();
        let reordered_decoded: TablePreferences = serde_json::from_str(&reordered_json).unwrap();
        assert_eq!(reordered_decoded.ordered_visible(true), vis_nudged);

        prefs.reset_order();
        assert!(!prefs.is_custom_order());

        // Legacy TablePreferences migration automatically enables the new update date columns
        let legacy_prefs_json = r#"{"visible_columns":["Name","Drive","RemoteVersion","Status","Actions"]}"#;
        let mut legacy_prefs: TablePreferences = serde_json::from_str(legacy_prefs_json).unwrap();
        assert!(!legacy_prefs.v2_date_columns_migrated);
        legacy_prefs.ensure_v2_date_columns();
        assert!(legacy_prefs.v2_date_columns_migrated);
        assert!(legacy_prefs.is_visible(TableColumn::WebUpdatedAt));
        assert!(legacy_prefs.is_visible(TableColumn::OfficialUpdatedAt));
    }
}
