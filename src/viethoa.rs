//! Multi-source Vietnamese Game Localization (Việt hóa) Search & Library Scanner.
//!
//! Queries 5 major live Vietnamese localization communities concurrently:
//! 1. Cánh Cụt Team (`canhcutteam.com/games/`) — cached full PC catalog (Free / VIP)
//! 2. The Red Team (`theredteam.vn/list-game`) — cached full PC catalog
//! 3. Mê Việt Hóa (`meviethoa.com` WordPress REST API) — live ~1,000-project search
//! 4. Game Thuần Việt (`gamethuanviet.com` WooCommerce Store API) — live catalog search
//! 5. Việt Hóa Game Cổ (`viethoagameco.com/game/`) — cached JRPG/Classic Steam catalog
//!
//! Also provides instant 1-click fallback browser searches (Google Việt hóa, Steam Workshop/Guides,
//! Nexus Mods, Game Tiếng Việt / Hội Game Á Châu) and a fast Library-Wide Scanner that checks
//! every installed game on the user's PC against the cached catalogs in ~1-2 seconds!

#![allow(dead_code)]

use crate::models::GameEntry;
use crate::version::{clean_game_name, title_similarity};
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CATALOG_CACHE_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VietHoaSource {
    CanhCutTeam,
    TheRedTeam,
    MeVietHoa,
    GameThuanViet,
    VietHoaGameCo,
}

impl VietHoaSource {
    pub const ALL: [Self; 5] = [
        Self::CanhCutTeam,
        Self::TheRedTeam,
        Self::MeVietHoa,
        Self::GameThuanViet,
        Self::VietHoaGameCo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CanhCutTeam => "Cánh Cụt Team",
            Self::TheRedTeam => "The Red Team",
            Self::MeVietHoa => "Mê Việt Hóa",
            Self::GameThuanViet => "Game Thuần Việt",
            Self::VietHoaGameCo => "Việt Hóa Game Cổ",
        }
    }

    pub fn home_url(self) -> &'static str {
        match self {
            Self::CanhCutTeam => "https://canhcutteam.com/games/",
            Self::TheRedTeam => "https://theredteam.vn/list-game",
            Self::MeVietHoa => "https://meviethoa.com/",
            Self::GameThuanViet => "https://gamethuanviet.com/",
            Self::VietHoaGameCo => "https://viethoagameco.com/game/",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VietHoaAccess {
    Free,
    VipOrPaid,
    Unknown,
}

impl VietHoaAccess {
    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "Miễn phí",
            Self::VipOrPaid => "VIP / Donate",
            Self::Unknown => "Xem trên web",
        }
    }
}

#[derive(Debug, Clone)]
pub struct VietHoaMatch {
    pub source: VietHoaSource,
    pub title: String,
    pub clean_name: String,
    pub page_url: String,
    pub access: VietHoaAccess,
    pub subtitle: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub score: f32,
    pub matched_game_id: Option<String>,
    pub matched_game_name: Option<String>,
    pub matched_game_drive: Option<String>,
    pub already_tagged_viethoa: bool,
}

#[derive(Debug, Clone)]
pub struct VietHoaSourceStatus {
    pub source: VietHoaSource,
    pub count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct VietHoaSearchReport {
    pub query: String,
    pub results: Vec<VietHoaMatch>,
    pub source_statuses: Vec<VietHoaSourceStatus>,
    pub searched_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct LibraryVietHoaMatch {
    pub game_id: String,
    pub game_name: String,
    pub drive: String,
    pub already_tagged: bool,
    pub sources: Vec<VietHoaMatch>,
}

#[derive(Debug, Clone)]
pub struct LibraryVietHoaScanReport {
    pub matched_games: Vec<LibraryVietHoaMatch>,
    pub catalog_counts: Vec<(VietHoaSource, usize, Option<String>)>,
    pub scanned_games: usize,
    pub scanned_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct VietHoaQuickLink {
    pub label: &'static str,
    pub description: &'static str,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct CatalogEntry {
    source: VietHoaSource,
    title: String,
    clean_name: String,
    page_url: String,
    access: VietHoaAccess,
    subtitle: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WpPostItem {
    link: String,
    #[serde(default)]
    date_gmt: Option<String>,
    title: WpRendered,
    #[serde(default)]
    excerpt: Option<WpRendered>,
}

#[derive(Debug, Deserialize, Default)]
struct WpRendered {
    #[serde(default)]
    rendered: String,
}

#[derive(Debug, Deserialize)]
struct WcStoreProduct {
    name: String,
    permalink: String,
    #[serde(default)]
    prices: Option<WcStorePrices>,
    #[serde(default)]
    categories: Vec<WcStoreCategory>,
}

#[derive(Debug, Deserialize)]
struct WcStorePrices {
    #[serde(default)]
    price: String,
}

#[derive(Debug, Deserialize)]
struct WcStoreCategory {
    #[serde(default)]
    name: String,
}

static CANHCUT_CACHE: OnceLock<Mutex<Option<(Instant, Vec<CatalogEntry>)>>> = OnceLock::new();
static REDTEAM_CACHE: OnceLock<Mutex<Option<(Instant, Vec<CatalogEntry>)>>> = OnceLock::new();
static VHGC_CACHE: OnceLock<Mutex<Option<(Instant, Vec<CatalogEntry>)>>> = OnceLock::new();

fn read_cache(
    slot: &OnceLock<Mutex<Option<(Instant, Vec<CatalogEntry>)>>>,
) -> Option<Vec<CatalogEntry>> {
    let guard = slot.get_or_init(|| Mutex::new(None)).lock().ok()?;
    let (ts, data) = guard.as_ref()?;
    if ts.elapsed() < CATALOG_CACHE_TTL {
        Some(data.clone())
    } else {
        None
    }
}

fn write_cache(
    slot: &OnceLock<Mutex<Option<(Instant, Vec<CatalogEntry>)>>>,
    data: Vec<CatalogEntry>,
) {
    if let Ok(mut guard) = slot.get_or_init(|| Mutex::new(None)).lock() {
        *guard = Some((Instant::now(), data));
    }
}

/// Build 1-click fallback external search links for communities without public APIs
/// (Google Việt hóa, Steam Workshop/Guides, Nexus Mods, Game Tiếng Việt / Hội Game Á Châu).
pub fn build_fallback_search_links(
    query: &str,
    steam_appid: Option<u32>,
) -> Vec<VietHoaQuickLink> {
    let clean = clean_game_name(query);
    let q = if clean.trim().len() >= 2 {
        clean.trim()
    } else {
        query.trim()
    };
    let enc = urlencoding::encode(q);
    let google_vh = format!(
        "https://www.google.com/search?q={}",
        urlencoding::encode(&format!("\"{q}\" việt hóa PC"))
    );
    let forum_vh = format!(
        "https://www.google.com/search?q={}",
        urlencoding::encode(&format!(
            "\"{q}\" việt hóa site:gametiengviet.com OR site:hoigameachau.com OR site:nvpviethoa.com"
        ))
    );
    let steam_url = if let Some(appid) = steam_appid.filter(|&id| id > 0) {
        format!("https://steamcommunity.com/app/{appid}/guides/?searchText=vietnamese")
    } else {
        format!(
            "https://www.google.com/search?q={}",
            urlencoding::encode(&format!("site:steamcommunity.com \"{q}\" vietnamese OR \"việt hóa\""))
        )
    };
    let nexus_url = format!("https://www.nexusmods.com/search/?gsearch={enc}+vietnamese");

    vec![
        VietHoaQuickLink {
            label: "Google Việt hóa",
            description: "Tìm tổng hợp bản dịch PC mới nhất",
            url: google_vh,
        },
        VietHoaQuickLink {
            label: "Diễn đàn (GTV / HGAC)",
            description: "Tìm trên Game Tiếng Việt, Hội Game Á Châu, NVP",
            url: forum_vh,
        },
        VietHoaQuickLink {
            label: if steam_appid.is_some() {
                "Steam Guides / Mod"
            } else {
                "Steam Cộng đồng"
            },
            description: "Hướng dẫn & patch tiếng Việt từ cộng đồng Steam",
            url: steam_url,
        },
        VietHoaQuickLink {
            label: "Nexus Mods (VN)",
            description: "Mod ngôn ngữ tiếng Việt trên Nexus Mods",
            url: nexus_url,
        },
    ]
}

/// Search across all 5 live Vietnamese localization sources concurrently.
pub async fn search_viethoa_all_sources(
    client: &Client,
    raw_query: &str,
    installed_games: &[GameEntry],
) -> VietHoaSearchReport {
    let query = clean_game_name(raw_query);
    let effective_query = if query.trim().len() >= 2 {
        query.trim().to_string()
    } else {
        raw_query.trim().to_string()
    };

    if effective_query.len() < 2 {
        return VietHoaSearchReport {
            query: effective_query,
            results: Vec::new(),
            source_statuses: Vec::new(),
            searched_at: Utc::now(),
        };
    }

    let c1 = client.clone();
    let c2 = client.clone();
    let c3 = client.clone();
    let c4 = client.clone();
    let c5 = client.clone();
    let q1 = effective_query.clone();
    let q2 = effective_query.clone();
    let q3 = effective_query.clone();
    let q4 = effective_query.clone();
    let q5 = effective_query.clone();

    let (r_cc, r_rt, r_mvh, r_gtv, r_vhgc) = tokio::join!(
        tokio::spawn(async move {
            let cat = get_canhcut_catalog(&c1, false).await?;
            Ok::<_, anyhow::Error>(filter_catalog_by_query(&cat, &q1, 12))
        }),
        tokio::spawn(async move {
            let cat = get_redteam_catalog(&c2, false).await?;
            Ok::<_, anyhow::Error>(filter_catalog_by_query(&cat, &q2, 12))
        }),
        tokio::spawn(async move { search_meviethoa_live(&c3, &q3).await }),
        tokio::spawn(async move { search_gamethuanviet_live(&c4, &q4).await }),
        tokio::spawn(async move {
            let cat = get_vhgc_catalog(&c5, false).await?;
            Ok::<_, anyhow::Error>(filter_catalog_by_query(&cat, &q5, 10))
        }),
    );

    let pairs = [
        (VietHoaSource::CanhCutTeam, r_cc),
        (VietHoaSource::TheRedTeam, r_rt),
        (VietHoaSource::MeVietHoa, r_mvh),
        (VietHoaSource::GameThuanViet, r_gtv),
        (VietHoaSource::VietHoaGameCo, r_vhgc),
    ];

    let mut all_results = Vec::new();
    let mut source_statuses = Vec::new();
    let mut seen_urls = HashSet::new();

    for (src, join_res) in pairs {
        match join_res {
            Ok(Ok(items)) => {
                let count = items.len();
                source_statuses.push(VietHoaSourceStatus {
                    source: src,
                    count,
                    error: None,
                });
                for item in items {
                    let key = item.page_url.trim().trim_end_matches('/').to_ascii_lowercase();
                    if seen_urls.insert(key) {
                        all_results.push(item);
                    }
                }
            }
            Ok(Err(err)) => {
                source_statuses.push(VietHoaSourceStatus {
                    source: src,
                    count: 0,
                    error: Some(err.to_string()),
                });
            }
            Err(_) => {
                source_statuses.push(VietHoaSourceStatus {
                    source: src,
                    count: 0,
                    error: Some("Lỗi luồng tìm kiếm".to_string()),
                });
            }
        }
    }

    attach_local_library_info(&mut all_results, installed_games);

    // Sort highest relevance first, then Free before Unknown/VIP, then alphabetical
    all_results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| access_rank(a.access).cmp(&access_rank(b.access)))
            .then_with(|| a.clean_name.to_lowercase().cmp(&b.clean_name.to_lowercase()))
    });

    VietHoaSearchReport {
        query: effective_query,
        results: all_results,
        source_statuses,
        searched_at: Utc::now(),
    }
}

/// Fast Library-Wide Scanner: fetches the 3 full VN catalogs (Cánh Cụt Team, The Red Team,
/// Việt Hóa Game Cổ) in just 3 concurrent requests and matches ALL installed games on PC!
pub async fn scan_library_for_viethoa(
    client: &Client,
    games: &[GameEntry],
    force_refresh: bool,
) -> LibraryVietHoaScanReport {
    let c1 = client.clone();
    let c2 = client.clone();
    let c3 = client.clone();

    let (r_cc, r_rt, r_vhgc) = tokio::join!(
        tokio::spawn(async move { get_canhcut_catalog(&c1, force_refresh).await }),
        tokio::spawn(async move { get_redteam_catalog(&c2, force_refresh).await }),
        tokio::spawn(async move { get_vhgc_catalog(&c3, force_refresh).await }),
    );

    let mut catalogs: Vec<CatalogEntry> = Vec::new();
    let mut catalog_counts = Vec::new();

    for (src, res) in [
        (VietHoaSource::CanhCutTeam, r_cc),
        (VietHoaSource::TheRedTeam, r_rt),
        (VietHoaSource::VietHoaGameCo, r_vhgc),
    ] {
        match res {
            Ok(Ok(entries)) => {
                catalog_counts.push((src, entries.len(), None));
                catalogs.extend(entries);
            }
            Ok(Err(err)) => {
                catalog_counts.push((src, 0, Some(err.to_string())));
            }
            Err(_) => {
                catalog_counts.push((src, 0, Some("Lỗi tải danh mục".to_string())));
            }
        }
    }

    let mut matched_games = Vec::new();

    for game in games {
        let g_clean = clean_game_name(game.display_name());
        if g_clean.trim().len() < 3 {
            continue;
        }
        let already_tagged = game.tags.iter().any(|t| {
            let lc = t.trim().to_lowercase();
            lc.contains("việt hóa") || lc.contains("viet hoa")
        });

        let mut best_per_source: HashMap<VietHoaSource, VietHoaMatch> = HashMap::new();
        for entry in &catalogs {
            let s1 = title_similarity(&g_clean, &entry.clean_name);
            let s2 = title_similarity(game.display_name(), &entry.title);
            let score = s1.max(s2);
            if score >= 0.78 {
                let candidate = VietHoaMatch {
                    source: entry.source,
                    title: entry.title.clone(),
                    clean_name: entry.clean_name.clone(),
                    page_url: entry.page_url.clone(),
                    access: entry.access,
                    subtitle: entry.subtitle.clone(),
                    published_at: None,
                    score,
                    matched_game_id: Some(game.id.clone()),
                    matched_game_name: Some(game.display_name().to_string()),
                    matched_game_drive: Some(game.drive.clone()),
                    already_tagged_viethoa: already_tagged,
                };
                match best_per_source.get(&entry.source) {
                    Some(prev) if prev.score >= score => {}
                    _ => {
                        best_per_source.insert(entry.source, candidate);
                    }
                }
            }
        }

        if !best_per_source.is_empty() {
            let mut sources: Vec<VietHoaMatch> = best_per_source.into_values().collect();
            sources.sort_by(|a, b| {
                access_rank(a.access)
                    .cmp(&access_rank(b.access))
                    .then_with(|| {
                        b.score
                            .partial_cmp(&a.score)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });
            matched_games.push(LibraryVietHoaMatch {
                game_id: game.id.clone(),
                game_name: game.display_name().to_string(),
                drive: game.drive.clone(),
                already_tagged,
                sources,
            });
        }
    }

    // Actionable discoveries first (not yet tagged Việt hóa), then most sources, then A-Z
    matched_games.sort_by(|a, b| {
        a.already_tagged
            .cmp(&b.already_tagged)
            .then_with(|| b.sources.len().cmp(&a.sources.len()))
            .then_with(|| a.game_name.to_lowercase().cmp(&b.game_name.to_lowercase()))
    });

    LibraryVietHoaScanReport {
        matched_games,
        catalog_counts,
        scanned_games: games.len(),
        scanned_at: Utc::now(),
    }
}

fn access_rank(a: VietHoaAccess) -> u8 {
    match a {
        VietHoaAccess::Free => 0,
        VietHoaAccess::Unknown => 1,
        VietHoaAccess::VipOrPaid => 2,
    }
}

fn attach_local_library_info(items: &mut [VietHoaMatch], games: &[GameEntry]) {
    for item in items.iter_mut() {
        if item.clean_name.trim().len() < 3 {
            continue;
        }
        let mut best: Option<(&GameEntry, f32)> = None;
        for g in games {
            let s = title_similarity(g.display_name(), &item.clean_name)
                .max(title_similarity(g.display_name(), &item.title));
            if s >= 0.78 && best.is_none_or(|(_, bs)| s > bs) {
                best = Some((g, s));
            }
        }
        if let Some((g, _)) = best {
            item.matched_game_id = Some(g.id.clone());
            item.matched_game_name = Some(g.display_name().to_string());
            item.matched_game_drive = Some(g.drive.clone());
            item.already_tagged_viethoa = g.tags.iter().any(|t| {
                let lc = t.trim().to_lowercase();
                lc.contains("việt hóa") || lc.contains("viet hoa")
            });
        }
    }
}

fn filter_catalog_by_query(
    catalog: &[CatalogEntry],
    query: &str,
    limit: usize,
) -> Vec<VietHoaMatch> {
    let mut scored: Vec<VietHoaMatch> = catalog
        .iter()
        .filter_map(|e| {
            let score = score_viethoa_query(query, &e.title, &e.clean_name);
            if score >= 0.45 {
                Some(VietHoaMatch {
                    source: e.source,
                    title: e.title.clone(),
                    clean_name: e.clean_name.clone(),
                    page_url: e.page_url.clone(),
                    access: e.access,
                    subtitle: e.subtitle.clone(),
                    published_at: None,
                    score,
                    matched_game_id: None,
                    matched_game_name: None,
                    matched_game_drive: None,
                    already_tagged_viethoa: false,
                })
            } else {
                None
            }
        })
        .collect();

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.clean_name.len().cmp(&b.clean_name.len()))
    });
    scored.truncate(limit);
    scored
}

/// Combines `title_similarity` with clean token/substring matching so short queries
/// like `"Witcher"` or `"Hades"` find `"The Witcher 3: Wild Hunt"` reliably while exact
/// matches and sequel numbers still rank strictly on top.
pub fn score_viethoa_query(query: &str, raw_title: &str, clean_title: &str) -> f32 {
    let q_clean = clean_game_name(query).to_lowercase();
    let q_norm = normalize_search_tokens(&q_clean);
    let t_norm = normalize_search_tokens(&clean_title.to_lowercase());

    if q_norm.is_empty() || t_norm.is_empty() {
        return 0.0;
    }

    let sim = title_similarity(query, clean_title).max(title_similarity(query, raw_title));

    if q_norm == t_norm {
        return 1.0;
    }

    // Exact phrase containment check (word-boundary aware)
    let padded_t = format!(" {t_norm} ");
    let padded_q = format!(" {q_norm} ");
    let mut bonus = 0.0f32;
    if padded_t.contains(&padded_q) {
        let len_ratio = (q_norm.len() as f32 / t_norm.len() as f32).clamp(0.15, 0.95);
        bonus = 0.62 + len_ratio * 0.28;
    } else if t_norm.contains(&q_norm) && q_norm.len() >= 4 {
        bonus = 0.55;
    } else {
        // Multi-word AND containment (every meaningful query word appears in title)
        let q_words: Vec<&str> = q_norm.split_whitespace().filter(|w| w.len() >= 2).collect();
        if q_words.len() >= 2 && q_words.iter().all(|w| padded_t.contains(&format!(" {w} "))) {
            bonus = 0.70;
        }
    }

    sim.max(bonus)
}

fn normalize_search_tokens(input: &str) -> String {
    input
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ── Source 1: Cánh Cụt Team (canhcutteam.com/games/) ────────────────────────

async fn get_canhcut_catalog(client: &Client, force: bool) -> Result<Vec<CatalogEntry>> {
    if !force {
        if let Some(cached) = read_cache(&CANHCUT_CACHE) {
            return Ok(cached);
        }
    }
    let resp = client
        .get("https://canhcutteam.com/games/")
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Không kết nối được Cánh Cụt Team")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Cánh Cụt Team HTTP {}", resp.status().as_u16()));
    }
    let html = resp.text().await.context("read canhcutteam html")?;
    let parsed = parse_canhcut_games_html(&html);
    if !parsed.is_empty() {
        write_cache(&CANHCUT_CACHE, parsed.clone());
    }
    Ok(parsed)
}

pub fn parse_canhcut_games_html(html: &str) -> Vec<CatalogEntry> {
    let doc = Html::parse_document(html);
    let Ok(tile_sel) = Selector::parse("a.tile[href]") else {
        return Vec::new();
    };
    let nm_sel = Selector::parse(".nm").ok();
    let gn_sel = Selector::parse(".gn").ok();
    let tag_sel = Selector::parse(".tag").ok();

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for el in doc.select(&tile_sel) {
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        if !href.starts_with("/games/") || href.contains('?') {
            continue;
        }
        let page_url = format!("https://canhcutteam.com{href}");
        if !seen.insert(page_url.to_ascii_lowercase()) {
            continue;
        }

        let title = nm_sel
            .as_ref()
            .and_then(|s| el.select(s).next())
            .map(|n| collapse_ws(&n.text().collect::<Vec<_>>().join(" ")))
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        if title.len() < 2 {
            continue;
        }

        let genre = gn_sel
            .as_ref()
            .and_then(|s| el.select(s).next())
            .map(|n| collapse_ws(&n.text().collect::<Vec<_>>().join(" ")))
            .filter(|s| !s.is_empty());

        let access_attr = el
            .value()
            .attr("data-access")
            .unwrap_or("")
            .to_ascii_lowercase();
        let tag_txt = tag_sel
            .as_ref()
            .and_then(|s| el.select(s).next())
            .map(|n| n.text().collect::<Vec<_>>().join(" ").to_lowercase())
            .unwrap_or_default();

        let access = if access_attr == "free" || tag_txt.contains("miễn phí") {
            VietHoaAccess::Free
        } else if !access_attr.is_empty()
            || tag_txt.contains("vip")
            || tag_txt.contains("trả phí")
            || tag_txt.contains("donate")
            || tag_txt.contains("thành viên")
        {
            VietHoaAccess::VipOrPaid
        } else {
            VietHoaAccess::Unknown
        };

        let clean = clean_viethoa_title(&title);
        out.push(CatalogEntry {
            source: VietHoaSource::CanhCutTeam,
            title,
            clean_name: clean,
            page_url,
            access,
            subtitle: genre,
        });
    }

    out
}

// ── Source 2: The Red Team (theredteam.vn/list-game) ────────────────────────

async fn get_redteam_catalog(client: &Client, force: bool) -> Result<Vec<CatalogEntry>> {
    if !force {
        if let Some(cached) = read_cache(&REDTEAM_CACHE) {
            return Ok(cached);
        }
    }
    let resp = client
        .get("https://theredteam.vn/list-game")
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Không kết nối được The Red Team")?;
    if !resp.status().is_success() {
        return Err(anyhow!("The Red Team HTTP {}", resp.status().as_u16()));
    }
    let html = resp.text().await.context("read theredteam html")?;
    let parsed = parse_redteam_list_html(&html);
    if !parsed.is_empty() {
        write_cache(&REDTEAM_CACHE, parsed.clone());
    }
    Ok(parsed)
}

pub fn parse_redteam_list_html(html: &str) -> Vec<CatalogEntry> {
    static OBJ_RE: OnceLock<Regex> = OnceLock::new();
    let re = OBJ_RE.get_or_init(|| {
        Regex::new(r#"(?s)\{[^{}]*?name\s*:\s*"([^"]+)"[^{}]*?link\s*:\s*"([^"]+)"[^{}]*?\}"#)
            .expect("valid redteam regex")
    });
    static PLATFORM_RE: OnceLock<Regex> = OnceLock::new();
    let plat_re = PLATFORM_RE
        .get_or_init(|| Regex::new(r#"platform\s*:\s*\[([^\]]*)\]"#).expect("valid plat regex"));
    static TEAM_RE: OnceLock<Regex> = OnceLock::new();
    let team_re =
        TEAM_RE.get_or_init(|| Regex::new(r#"team\s*:\s*"([^"]*)""#).expect("valid team regex"));

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for cap in re.captures_iter(html) {
        let block = cap.get(0).map(|m| m.as_str()).unwrap_or("");
        let name = unescape_js_str(&cap[1]);
        let link = cap[2].trim();
        if name.len() < 2 || link.is_empty() {
            continue;
        }

        // Keep PC-compatible games (skip console-only titles like Switch-only/PS4-only)
        if let Some(pcap) = plat_re.captures(block) {
            let plats = pcap[1].to_ascii_lowercase();
            if !plats.trim().is_empty() && !plats.contains("pc") {
                continue;
            }
        }

        let page_url = if link.starts_with("http://") || link.starts_with("https://") {
            link.to_string()
        } else {
            format!("https://theredteam.vn/{}", link.trim_start_matches('/'))
        };
        if !seen.insert(page_url.to_ascii_lowercase()) {
            continue;
        }

        let subtitle = team_re
            .captures(block)
            .map(|c| unescape_js_str(&c[1]))
            .filter(|s| !s.is_empty());

        let clean = clean_viethoa_title(&name);
        out.push(CatalogEntry {
            source: VietHoaSource::TheRedTeam,
            title: name,
            clean_name: clean,
            page_url,
            access: VietHoaAccess::Unknown,
            subtitle,
        });
    }

    out
}

// ── Source 3: Mê Việt Hóa (meviethoa.com WP REST API) ───────────────────────

async fn search_meviethoa_live(client: &Client, query: &str) -> Result<Vec<VietHoaMatch>> {
    let url = format!(
        "https://meviethoa.com/wp-json/wp/v2/posts?search={}&per_page=10&_fields=title,link,date_gmt,excerpt",
        urlencoding::encode(query)
    );
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Không kết nối được Mê Việt Hóa")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Mê Việt Hóa HTTP {}", resp.status().as_u16()));
    }
    let posts: Vec<WpPostItem> = resp.json().await.context("parse meviethoa json")?;

    let mut out = Vec::new();
    for p in posts {
        let title = strip_html(&p.title.rendered);
        if title.len() < 2 {
            continue;
        }
        let excerpt = p
            .excerpt
            .map(|e| strip_html(&e.rendered))
            .filter(|s| !s.is_empty());
        let clean = clean_viethoa_title(&title);
        let score = score_viethoa_query(query, &title, &clean);
        if score < 0.42 {
            continue;
        }
        let access = classify_text_access(&title, excerpt.as_deref().unwrap_or(""));
        let published_at = p.date_gmt.as_deref().and_then(parse_wp_date);
        let short_sub = excerpt.map(|s| truncate_chars(&s, 110));

        out.push(VietHoaMatch {
            source: VietHoaSource::MeVietHoa,
            title,
            clean_name: clean,
            page_url: p.link,
            access,
            subtitle: short_sub,
            published_at,
            score,
            matched_game_id: None,
            matched_game_name: None,
            matched_game_drive: None,
            already_tagged_viethoa: false,
        });
    }

    Ok(out)
}

// ── Source 4: Game Thuần Việt (gamethuanviet.com WooCommerce Store API) ─────

async fn search_gamethuanviet_live(client: &Client, query: &str) -> Result<Vec<VietHoaMatch>> {
    let url = format!(
        "https://gamethuanviet.com/wp-json/wc/store/v1/products?search={}&per_page=10",
        urlencoding::encode(query)
    );
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Không kết nối được Game Thuần Việt")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Game Thuần Việt HTTP {}", resp.status().as_u16()));
    }
    let products: Vec<WcStoreProduct> = resp.json().await.context("parse gamethuanviet json")?;

    let mut out = Vec::new();
    for p in products {
        let title = strip_html(&p.name);
        if title.len() < 2 {
            continue;
        }
        let clean = clean_viethoa_title(&title);
        let score = score_viethoa_query(query, &title, &clean);
        if score < 0.42 {
            continue;
        }
        let access = classify_wc_price(p.prices.as_ref().map(|pr| pr.price.as_str()));
        let cats: Vec<String> = p
            .categories
            .into_iter()
            .map(|c| strip_html(&c.name))
            .filter(|s| !s.is_empty())
            .take(3)
            .collect();
        let subtitle = if cats.is_empty() {
            None
        } else {
            Some(cats.join(", "))
        };

        out.push(VietHoaMatch {
            source: VietHoaSource::GameThuanViet,
            title,
            clean_name: clean,
            page_url: p.permalink,
            access,
            subtitle,
            published_at: None,
            score,
            matched_game_id: None,
            matched_game_name: None,
            matched_game_drive: None,
            already_tagged_viethoa: false,
        });
    }

    Ok(out)
}

// ── Source 5: Việt Hóa Game Cổ (viethoagameco.com/game/) ────────────────────

async fn get_vhgc_catalog(client: &Client, force: bool) -> Result<Vec<CatalogEntry>> {
    if !force {
        if let Some(cached) = read_cache(&VHGC_CACHE) {
            return Ok(cached);
        }
    }
    let resp = client
        .get("https://viethoagameco.com/game/")
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Không kết nối được Việt Hóa Game Cổ")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Việt Hóa Game Cổ HTTP {}", resp.status().as_u16()));
    }
    let html = resp.text().await.context("read viethoagameco html")?;
    let parsed = parse_vhgc_games_html(&html);
    if !parsed.is_empty() {
        write_cache(&VHGC_CACHE, parsed.clone());
    }
    Ok(parsed)
}

pub fn parse_vhgc_games_html(html: &str) -> Vec<CatalogEntry> {
    let doc = Html::parse_document(html);
    let Ok(a_sel) = Selector::parse("a[href]") else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for el in doc.select(&a_sel) {
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        let path = if let Some(rest) = href.strip_prefix("https://viethoagameco.com") {
            rest
        } else {
            href
        };
        let Some(slug) = path.strip_prefix("/game/") else {
            continue;
        };
        let slug_trimmed = slug.trim_matches('/');
        if slug_trimmed.is_empty() || slug_trimmed.contains('/') || slug_trimmed.contains('?') {
            continue;
        }

        let page_url = format!("https://viethoagameco.com/game/{slug_trimmed}/");
        if !seen.insert(page_url.to_ascii_lowercase()) {
            continue;
        }

        let raw_text = collapse_ws(&el.text().collect::<Vec<_>>().join(" "));
        let title = if raw_text.len() >= 2 {
            raw_text
        } else {
            slug_trimmed.replace('-', " ")
        };
        if title.len() < 2 {
            continue;
        }

        let clean = clean_viethoa_title(&title);
        out.push(CatalogEntry {
            source: VietHoaSource::VietHoaGameCo,
            title,
            clean_name: clean,
            page_url,
            access: VietHoaAccess::Free,
            subtitle: Some("JRPG / Steam Cổ điển".to_string()),
        });
    }

    out
}

// ── Pure helpers ────────────────────────────────────────────────────────────

pub fn clean_viethoa_title(raw: &str) -> String {
    let mut s = raw
        .replace('®', "")
        .replace('™', "")
        .replace("Việt Hóa", "")
        .replace("Việt hoá", "")
        .replace("việt hóa", "")
        .replace("việt hoá", "")
        .replace("VIỆT HÓA", "")
        .replace("Viet Hoa", "")
        .replace("viet hoa", "")
        .replace("Tiếng Việt", "")
        .replace("[PC]", "")
        .replace("(PC)", "");
    s = collapse_ws(&s)
        .trim_matches(|c: char| matches!(c, '-' | '–' | '—' | '|' | ':' | '/'))
        .trim()
        .to_string();
    let cleaned = clean_game_name(&s);
    if cleaned.trim().len() >= 2 {
        cleaned
    } else if !s.is_empty() {
        s
    } else {
        raw.trim().to_string()
    }
}

pub fn classify_text_access(title: &str, excerpt: &str) -> VietHoaAccess {
    let hay = format!("{} {}", title, excerpt).to_lowercase();
    if hay.contains("v.i.p")
        || hay.contains(" vip")
        || hay.contains("[vip]")
        || hay.contains("(vip)")
        || hay.contains("trả phí")
        || hay.contains("bản quyền vip")
    {
        VietHoaAccess::VipOrPaid
    } else if hay.contains("miễn phí") || hay.contains("free") {
        VietHoaAccess::Free
    } else {
        VietHoaAccess::Unknown
    }
}

pub fn classify_wc_price(price_raw: Option<&str>) -> VietHoaAccess {
    match price_raw.and_then(|s| s.trim().parse::<i64>().ok()) {
        Some(0) => VietHoaAccess::Free,
        Some(p) if p > 0 => VietHoaAccess::VipOrPaid,
        _ => VietHoaAccess::Unknown,
    }
}

fn parse_wp_date(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    DateTime::parse_from_rfc3339(&format!("{trimmed}Z"))
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    collapse_ws(
        &out.replace("&amp;", "&")
            .replace("&#038;", "&")
            .replace("&quot;", "\"")
            .replace("&#8211;", "–")
            .replace("&#8212;", "—")
            .replace("&#8217;", "'")
            .replace("&#039;", "'")
            .replace("&nbsp;", " ")
            .replace("[&hellip;]", "..."),
    )
}

fn unescape_js_str(input: &str) -> String {
    collapse_ws(
        &input
            .replace("\\\"", "\"")
            .replace("\\'", "'")
            .replace("\\/", "/"),
    )
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let taken: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{}...", taken.trim_end())
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canhcut_tiles_with_free_and_vip_badges() {
        let html = r#"
        <html><body>
          <a class="tile" href="/games/?sort=new">Sort</a>
          <a class="tile" href="/games/hades-ii/" data-access="free">
            <span class="tag free"><b>Miễn Phí</b></span>
            <div class="cap"><div class="nm">Hades II</div><div class="gn">Roguelike, Hành Động</div></div>
          </a>
          <a class="tile" href="/games/baldurs-gate-3/" data-access="vip">
            <span class="tag vip"><b>VIP</b></span>
            <div class="cap"><div class="nm">Baldur's Gate 3</div><div class="gn">RPG</div></div>
          </a>
        </body></html>
        "#;
        let items = parse_canhcut_games_html(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Hades II");
        assert_eq!(items[0].access, VietHoaAccess::Free);
        assert_eq!(items[0].page_url, "https://canhcutteam.com/games/hades-ii/");
        assert_eq!(items[1].title, "Baldur's Gate 3");
        assert_eq!(items[1].access, VietHoaAccess::VipOrPaid);
    }

    #[test]
    fn parses_redteam_js_catalog_and_filters_pc_games() {
        let html = r#"
        <script>
        const games = [
          { name: "Like a Dragon: Infinite Wealth", link: "like-a-dragon-infinite-wealth-viet-hoa", platform: ["pc", "ps5"], team: "Hành Động" },
          { name: "Switch Exclusive RPG", link: "switch-only", platform: ["switch"], team: "RPG" },
          { name: "Red Dead Redemption 2®", link: "red-dead-redemption-2-viet-hoa", platform: ["pc"], team: "Thế Giới Mở" }
        ];
        </script>
        "#;
        let items = parse_redteam_list_html(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Like a Dragon: Infinite Wealth");
        assert_eq!(
            items[0].page_url,
            "https://theredteam.vn/like-a-dragon-infinite-wealth-viet-hoa"
        );
        assert_eq!(items[1].clean_name, "Red Dead Redemption 2");
    }

    #[test]
    fn parses_viethoagameco_catalog_cleanly() {
        let html = r#"
        <html><body>
          <a href="/game/">All Games</a>
          <a href="/game/dragon-quest-xi/">Dragon Quest XI S</a>
          <a href="/game/tales-of-arise/">Tales of Arise</a>
        </body></html>
        "#;
        let items = parse_vhgc_games_html(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Dragon Quest XI S");
        assert_eq!(items[0].access, VietHoaAccess::Free);
        assert_eq!(
            items[1].page_url,
            "https://viethoagameco.com/game/tales-of-arise/"
        );
    }

    #[test]
    fn classifies_access_and_scores_queries_cleanly() {
        assert_eq!(
            classify_text_access("Elden Ring Việt Hóa Free", ""),
            VietHoaAccess::Free
        );
        assert_eq!(
            classify_text_access("Metaphor ReFantazio", "Bản dịch V.I.P dành cho hội viên"),
            VietHoaAccess::VipOrPaid
        );
        assert_eq!(classify_wc_price(Some("0")), VietHoaAccess::Free);
        assert_eq!(classify_wc_price(Some("50000")), VietHoaAccess::VipOrPaid);
        assert_eq!(classify_wc_price(Some("-1")), VietHoaAccess::Unknown);

        let s_exact = score_viethoa_query("Witcher 3", "The Witcher 3: Wild Hunt Việt Hóa", "The Witcher 3 Wild Hunt");
        let s_unrelated = score_viethoa_query("Witcher 3", "Stardew Valley Việt Hóa", "Stardew Valley");
        assert!(s_exact >= 0.65, "expected high match, got {s_exact}");
        assert!(s_unrelated < 0.35, "expected low match, got {s_unrelated}");
    }

    #[test]
    fn builds_fallback_quick_links_with_and_without_steam_appid() {
        let with_id = build_fallback_search_links("Against the Storm", Some(1336490));
        assert_eq!(with_id.len(), 4);
        assert!(with_id[2].url.contains("steamcommunity.com/app/1336490/guides"));

        let without_id = build_fallback_search_links("Hades II", None);
        assert_eq!(without_id.len(), 4);
        assert!(without_id[0].url.contains("google.com/search"));
    }
}
