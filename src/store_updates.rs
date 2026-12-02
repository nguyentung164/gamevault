#![allow(dead_code)]

use crate::models::{GameEntry, GamePlatform, OfficialUpdateInfo, RemoteInfo, SiteSource, UpdateStatus};
use crate::scanner::{detect_game_platform, detect_gog_root_product_id};
use crate::scraper_engine::{self, parse_web_date};
use crate::steam_art::resolve_steam_appid;
use crate::steam_news::clean_steam_news_text;
use crate::version::{clean_game_name, extract_version, title_similarity};
use chrono::{DateTime, Utc};
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::sync::LazyLock;
use std::time::Duration;

const MIN_STORE_MATCH_SCORE: f32 = 0.75;
const STORE_HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub struct StoreUpdateLookupResult {
    pub official_update: Option<OfficialUpdateInfo>,
    pub resolved_steam_appid: Option<u32>,
    pub resolved_gog_id: Option<String>,
    pub detected_platform: Option<GamePlatform>,
}

/// Combined update check: scrapes configured web sources AND queries the game's official storefront
/// (Steam PICS + Patch Notes, GOGDB, Epic egdata.app) for exact/latest official update dates.
pub async fn check_game_with_store_updates(
    client: &Client,
    game: &GameEntry,
    sites: &[SiteSource],
) -> (UpdateStatus, Option<RemoteInfo>, StoreUpdateLookupResult) {
    // Detect platform on the fly for existing libraries that haven't been re-scanned yet.
    let mut enriched_game = game.clone();
    let mut detected_platform = None;
    if enriched_game.path.is_dir() {
        if enriched_game.platform == GamePlatform::Unknown {
            let (plat, gog_id) = detect_game_platform(
                &enriched_game.path,
                enriched_game.executable.as_deref(),
                enriched_game.steam_appid,
            );
            if plat != GamePlatform::Unknown {
                enriched_game.platform = plat;
                detected_platform = Some(plat);
            }
            if enriched_game.gog_product_id.is_none() && gog_id.is_some() {
                enriched_game.gog_product_id = gog_id;
            }
        } else if enriched_game.platform == GamePlatform::Gog || enriched_game.gog_product_id.is_some() {
            // Self-heal stale DLC GOG product IDs from older scans by reading `rootGameId` from disk.
            if let Some(root_id) = detect_gog_root_product_id(&enriched_game.path) {
                enriched_game.gog_product_id = Some(root_id);
            }
        }
    }

    let (status, remote) = scraper_engine::check_game_update(client, &enriched_game, sites).await;
    // If the scraped web post embedded a Steam Store link (`store.steampowered.com/app/<id>`),
    // adopt it whenever the game doesn't already have a Steam AppID (helps F2P, Chinese indie, software).
    if enriched_game.steam_appid.is_none() {
        if let Some(html_appid) = remote.as_ref().and_then(|r| r.detected_steam_appid) {
            enriched_game.steam_appid = Some(html_appid);
        }
    }
    let web_ver = remote
        .as_ref()
        .and_then(|r| r.latest_version.as_deref());
    let mut store_res = fetch_official_update_info(client, &enriched_game, web_ver).await;
    store_res.detected_platform = detected_platform;
    if store_res.resolved_gog_id.is_none() && enriched_game.gog_product_id.is_some() {
        store_res.resolved_gog_id = enriched_game.gog_product_id;
    }

    (status, remote, store_res)
}

/// Fetch official store update timestamp & build metadata for a game across Steam (PICS + Patch Notes),
/// GOG (GOG Catalog + GOGDB), and Epic Games (egdata.app), tailored to the game's detected platform.
pub async fn fetch_official_update_info(
    client: &Client,
    game: &GameEntry,
    web_version: Option<&str>,
) -> StoreUpdateLookupResult {
    let clean_name = clean_game_name(game.display_name());
    let mut out = StoreUpdateLookupResult {
        official_update: None,
        resolved_steam_appid: game.steam_appid,
        resolved_gog_id: game.gog_product_id.clone(),
        detected_platform: None,
    };

    // Route 1: GOG-native game -> check GOGDB first, fallback to Steam
    if game.platform == GamePlatform::Gog || game.gog_product_id.is_some() {
        let (gog_id, gog_info) =
            fetch_gog_update(client, &clean_name, game.gog_product_id.as_deref(), web_version)
                .await;
        if gog_id.is_some() {
            out.resolved_gog_id = gog_id;
        }
        if let Some(info) = gog_info {
            out.official_update = Some(info);
            return out;
        }
    }

    // Route 2: Epic-native game -> check egdata.app first, fallback to Steam
    if game.platform == GamePlatform::Epic {
        if let Some(info) = fetch_epic_update(client, &clean_name, web_version).await {
            out.official_update = Some(info);
            return out;
        }
    }

    // Route 3: Steam primary (also covers modern Ubisoft / EA / Xbox titles released on Steam)
    let steam_appid = match out.resolved_steam_appid {
        Some(id) if id > 0 => Some(id),
        _ => resolve_steam_appid(client, game.display_name()).await,
    };
    if let Some(appid) = steam_appid {
        let (resolved_appid, steam_info) = fetch_steam_update(client, appid, web_version).await;
        out.resolved_steam_appid = Some(resolved_appid);
        if let Some(info) = steam_info {
            out.official_update = Some(info);
            return out;
        }
    }

    // Route 4: Fallback to GOG & Epic concurrently for games absent from Steam (e.g. Epic exclusives)
    let try_gog = game.platform != GamePlatform::Gog && game.gog_product_id.is_none();
    let try_epic = game.platform != GamePlatform::Epic;

    if try_gog && try_epic {
        let ((gog_id, gog_info), epic_info) = tokio::join!(
            fetch_gog_update(client, &clean_name, None, web_version),
            fetch_epic_update(client, &clean_name, web_version),
        );
        if gog_id.is_some() {
            out.resolved_gog_id = gog_id;
        }
        out.official_update = pick_preferred_store_info(gog_info, epic_info);
    } else if try_gog {
        let (gog_id, gog_info) = fetch_gog_update(client, &clean_name, None, web_version).await;
        if gog_id.is_some() {
            out.resolved_gog_id = gog_id;
        }
        out.official_update = gog_info;
    } else if try_epic {
        out.official_update = fetch_epic_update(client, &clean_name, web_version).await;
    }

    out
}

fn pick_preferred_store_info(
    a: Option<OfficialUpdateInfo>,
    b: Option<OfficialUpdateInfo>,
) -> Option<OfficialUpdateInfo> {
    match (a, b) {
        (Some(ia), Some(ib)) => {
            if ia.matched_web_version != ib.matched_web_version {
                if ia.matched_web_version {
                    Some(ia)
                } else {
                    Some(ib)
                }
            } else if ib.updated_at > ia.updated_at {
                Some(ib)
            } else {
                Some(ia)
            }
        }
        (Some(ia), None) => Some(ia),
        (None, Some(ib)) => Some(ib),
        (None, None) => None,
    }
}

// ── Steam (Anonymous PICS via api.steamcmd.net + Steam Patch Notes) ─────────

#[derive(Debug, Clone, PartialEq, Eq)]
struct SteamPicsBranch {
    build_id: String,
    time_updated: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
struct SteamPicsParsed {
    public: Option<SteamPicsBranch>,
    named_branches: Vec<(String, SteamPicsBranch)>,
    dlc_parent_appid: Option<u32>,
}

#[derive(Debug, Clone)]
struct SteamAnnouncement {
    title: String,
    contents: String,
    published_at: DateTime<Utc>,
    is_patchnotes: bool,
}

#[derive(Debug, Deserialize)]
struct SteamNewsRawResp {
    #[serde(default)]
    appnews: Option<SteamNewsRawApp>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsRawApp {
    #[serde(default)]
    newsitems: Vec<SteamNewsRawItem>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsRawItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    contents: String,
    #[serde(default)]
    date: i64,
    #[serde(default)]
    tags: Vec<String>,
}

async fn fetch_steam_update(
    client: &Client,
    appid: u32,
    web_version: Option<&str>,
) -> (u32, Option<OfficialUpdateInfo>) {
    let mut effective_appid = appid;
    let mut pics_parsed = fetch_steam_pics_info(client, appid).await;

    // If the appid came from a DLC link (e.g. Sims 4 kit linked in a repack post), follow parent to base game!
    if let Some(parent_id) = pics_parsed.dlc_parent_appid {
        if parent_id > 0 && parent_id != appid {
            effective_appid = parent_id;
            pics_parsed = fetch_steam_pics_info(client, parent_id).await;
        }
    }

    let announcements = fetch_steam_patch_announcements(client, effective_appid).await;
    let info = resolve_steam_official_info(&pics_parsed, &announcements, web_version, Utc::now());
    (effective_appid, info)
}

async fn fetch_steam_pics_info(client: &Client, appid: u32) -> SteamPicsParsed {
    let url = format!("https://api.steamcmd.net/v1/info/{appid}");
    let Ok(resp) = client
        .get(&url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
    else {
        return SteamPicsParsed::default();
    };
    if !resp.status().is_success() {
        return SteamPicsParsed::default();
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return SteamPicsParsed::default();
    };
    parse_steamcmd_pics_info(&val, appid)
}

fn parse_steamcmd_branch_obj(branch_obj: &serde_json::Value) -> Option<SteamPicsBranch> {
    let build_id = json_value_as_string(branch_obj.get("buildid"))?
        .trim()
        .to_string();
    if build_id.is_empty() {
        return None;
    }
    let ts = json_value_as_i64(branch_obj.get("timeupdated"))
        .or_else(|| json_value_as_i64(branch_obj.get("timebuildupdated")))?;
    if ts <= 0 {
        return None;
    }
    let time_updated = DateTime::<Utc>::from_timestamp(ts, 0)?;
    Some(SteamPicsBranch {
        build_id,
        time_updated,
    })
}

fn parse_steamcmd_pics_info(val: &serde_json::Value, appid: u32) -> SteamPicsParsed {
    let key = appid.to_string();
    let Some(app_obj) = val.get("data").and_then(|d| d.get(&key)) else {
        return SteamPicsParsed::default();
    };

    let mut parsed = SteamPicsParsed::default();

    let is_dlc = app_obj
        .get("common")
        .and_then(|c| c.get("type"))
        .and_then(|t| t.as_str())
        .is_some_and(|t| t.eq_ignore_ascii_case("dlc"));
    if is_dlc {
        let parent = app_obj
            .get("common")
            .and_then(|c| json_value_as_i64(c.get("parent")))
            .or_else(|| {
                app_obj
                    .get("extended")
                    .and_then(|e| json_value_as_i64(e.get("dlcforappid")))
            })
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        parsed.dlc_parent_appid = parent;
    }

    if let Some(branches) = app_obj
        .get("depots")
        .and_then(|d| d.get("branches"))
        .and_then(|b| b.as_object())
    {
        if let Some(pub_val) = branches.get("public") {
            parsed.public = parse_steamcmd_branch_obj(pub_val);
        }
        for (bname, bval) in branches {
            if bname == "public" {
                continue;
            }
            if let Some(br) = parse_steamcmd_branch_obj(bval) {
                parsed.named_branches.push((bname.clone(), br));
            }
        }
    }

    parsed
}

async fn fetch_steam_patch_announcements(
    client: &Client,
    appid: u32,
) -> Vec<SteamAnnouncement> {
    let url = format!(
        "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={appid}&count=20&maxlength=350&feeds=steam_community_announcements&format=json"
    );
    let Ok(resp) = client
        .get(&url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(payload) = resp.json::<SteamNewsRawResp>().await else {
        return Vec::new();
    };
    let Some(appnews) = payload.appnews else {
        return Vec::new();
    };

    let mut out: Vec<SteamAnnouncement> = appnews
        .newsitems
        .into_iter()
        .filter_map(|item| {
            let published_at = DateTime::<Utc>::from_timestamp(item.date, 0)?;
            let is_patchnotes = item
                .tags
                .iter()
                .any(|t| t.eq_ignore_ascii_case("patchnotes"));
            Some(SteamAnnouncement {
                title: clean_steam_news_text(&item.title),
                contents: clean_steam_news_text(&item.contents),
                published_at,
                is_patchnotes,
            })
        })
        .collect();
    out.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    out
}

fn resolve_steam_official_info(
    pics_parsed: &SteamPicsParsed,
    announcements: &[SteamAnnouncement],
    web_version: Option<&str>,
    now: DateTime<Utc>,
) -> Option<OfficialUpdateInfo> {
    let pics = pics_parsed.public.as_ref();
    let web_ver_clean = web_version.map(str::trim).filter(|s| !s.is_empty());
    let web_build_id = web_ver_clean.and_then(extract_steam_build_id);

    // 1. Exact Steam BuildID match against public PICS branch (or any named branch)!
    if let Some(wb) = web_build_id {
        if let Some(p) = pics {
            if p.build_id == wb {
                let nearby_note = find_nearby_patch_title(announcements, p.time_updated);
                return Some(OfficialUpdateInfo {
                    store: GamePlatform::Steam,
                    updated_at: p.time_updated,
                    matched_web_version: true,
                    version_label: Some(format!("Build {}", p.build_id)),
                    steam_build_id: Some(p.build_id.clone()),
                    note_title: nearby_note,
                    checked_at: now,
                });
            }
        }
        if let Some((_, br)) = pics_parsed
            .named_branches
            .iter()
            .find(|(_, b)| b.build_id == wb)
        {
            let nearby_note = find_nearby_patch_title(announcements, br.time_updated);
            return Some(OfficialUpdateInfo {
                store: GamePlatform::Steam,
                updated_at: br.time_updated,
                matched_web_version: true,
                version_label: Some(format!("Build {}", br.build_id)),
                steam_build_id: pics.map(|p| p.build_id.clone()).or_else(|| Some(br.build_id.clone())),
                note_title: nearby_note,
                checked_at: now,
            });
        }
    }

    // 2. Match web version token against Steam patch notes / community announcements
    if let Some(wv) = web_ver_clean {
        if let Some(matched) = find_matching_steam_announcement(announcements, wv) {
            return Some(OfficialUpdateInfo {
                store: GamePlatform::Steam,
                updated_at: matched.published_at,
                matched_web_version: true,
                version_label: Some(wv.to_string()),
                steam_build_id: pics.map(|p| p.build_id.clone()),
                note_title: Some(matched.title.clone()),
                checked_at: now,
            });
        }

        // 2b. Match web version against named PICS version branches (e.g. Stellaris branch "4.5.2")
        if let Some((bname, br)) = pics_parsed
            .named_branches
            .iter()
            .find(|(name, _)| version_matches_text(wv, name))
        {
            let nearby_note = find_nearby_patch_title(announcements, br.time_updated);
            return Some(OfficialUpdateInfo {
                store: GamePlatform::Steam,
                updated_at: br.time_updated,
                matched_web_version: true,
                version_label: Some(bname.clone()),
                steam_build_id: pics.map(|p| p.build_id.clone()),
                note_title: nearby_note,
                checked_at: now,
            });
        }
    }

    // 3. Fallback: latest official Steam update (prefer PICS public branch timestamp, enriched with patch note)
    if let Some(p) = pics {
        let note_title = find_nearby_patch_title(announcements, p.time_updated).or_else(|| {
            announcements
                .iter()
                .find(|a| a.is_patchnotes || looks_like_update_title(&a.title))
                .map(|a| a.title.clone())
        });
        return Some(OfficialUpdateInfo {
            store: GamePlatform::Steam,
            updated_at: p.time_updated,
            matched_web_version: false,
            version_label: Some(format!("Build {}", p.build_id)),
            steam_build_id: Some(p.build_id.clone()),
            note_title,
            checked_at: now,
        });
    }

    // 4. Fallback if PICS unavailable (e.g. `_missing_token: true`): newest patchnotes or update announcement
    let latest_patch = announcements
        .iter()
        .find(|a| a.is_patchnotes || looks_like_update_title(&a.title))?;

    Some(OfficialUpdateInfo {
        store: GamePlatform::Steam,
        updated_at: latest_patch.published_at,
        matched_web_version: false,
        version_label: extract_version(&latest_patch.title),
        steam_build_id: None,
        note_title: Some(latest_patch.title.clone()),
        checked_at: now,
    })
}

fn find_nearby_patch_title(
    announcements: &[SteamAnnouncement],
    target: DateTime<Utc>,
) -> Option<String> {
    const WINDOW_SECS: i64 = 4 * 86_400; // within 4 days
    announcements
        .iter()
        .filter(|a| a.is_patchnotes || looks_like_update_title(&a.title))
        .filter(|a| (a.published_at.timestamp() - target.timestamp()).abs() <= WINDOW_SECS)
        .min_by_key(|a| (a.published_at.timestamp() - target.timestamp()).abs())
        .map(|a| a.title.clone())
}

fn find_matching_steam_announcement<'a>(
    announcements: &'a [SteamAnnouncement],
    web_ver: &str,
) -> Option<&'a SteamAnnouncement> {
    // Prefer tagged patchnotes matching title first
    if let Some(hit) = announcements
        .iter()
        .find(|a| a.is_patchnotes && version_matches_text(web_ver, &a.title))
    {
        return Some(hit);
    }
    // Then update-titled announcements matching title (many publishers omit the `patchnotes` tag)
    if let Some(hit) = announcements
        .iter()
        .find(|a| looks_like_update_title(&a.title) && version_matches_text(web_ver, &a.title))
    {
        return Some(hit);
    }
    // Then tagged patchnotes or update-titled announcements matching summary body
    announcements.iter().find(|a| {
        (a.is_patchnotes || looks_like_update_title(&a.title))
            && version_matches_text(web_ver, &a.contents)
    })
}

fn looks_like_update_title(title: &str) -> bool {
    let lc = title.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "patch",
        "update",
        "hotfix",
        "changelog",
        "release notes",
        "build ",
        "fix ",
        "fixes",
        "version ",
        "v0.",
        "v1.",
        "v2.",
        "v3.",
        "v4.",
        "v5.",
        "v6.",
        "v7.",
        "v8.",
        "v9.",
    ];
    if KEYWORDS.iter().any(|kw| lc.contains(kw)) {
        return true;
    }
    // CJK patch/update keywords (covers Chinese/Japanese/Korean Steam titles like Destiny of Immortal, 鬼谷八荒)
    const CJK_KEYWORDS: &[&str] = &["更新", "补丁", "修复", "版本", "アップデート", "パッチ", "업데이트", "패치"];
    CJK_KEYWORDS.iter().any(|kw| title.contains(kw))
}

// ── GOG (GOG Catalog + GOGDB product.json) ──────────────────────────────────

#[derive(Debug, Deserialize)]
struct GogCatalogResp {
    #[serde(default)]
    products: Vec<GogCatalogItem>,
}

#[derive(Debug, Deserialize)]
struct GogCatalogItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
}

#[derive(Debug, Deserialize)]
struct GogDbProduct {
    #[serde(default)]
    builds: Vec<GogDbBuild>,
    #[serde(default)]
    changelog: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GogDbBuild {
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    public: Option<bool>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    date_published: Option<String>,
}

async fn fetch_gogdb_product(client: &Client, id: &str) -> Option<GogDbProduct> {
    let url = format!("https://www.gogdb.org/data/products/{id}/product.json");
    let resp = client
        .get(&url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<GogDbProduct>().await.ok()
}

async fn fetch_gog_update(
    client: &Client,
    clean_name: &str,
    known_gog_id: Option<&str>,
    web_version: Option<&str>,
) -> (Option<String>, Option<OfficialUpdateInfo>) {
    let known = known_gog_id.map(str::trim).filter(|s| !s.is_empty());

    // 1. Try known GOG product ID first
    if let Some(id) = known {
        if let Some(product) = fetch_gogdb_product(client, id).await {
            if let Some(info) = resolve_gog_official_info(&product, web_version, Utc::now()) {
                return (Some(id.to_string()), Some(info));
            }
        }
    }

    // 2. Fallback to GOG Catalog search (also self-heals stale DLC IDs whose GOGDB `builds` array is empty)
    let Some(catalog_id) = resolve_gog_product_id(client, clean_name).await else {
        return (known.map(String::from), None);
    };
    if known == Some(catalog_id.as_str()) {
        return (Some(catalog_id), None);
    }

    if let Some(product) = fetch_gogdb_product(client, &catalog_id).await {
        let info = resolve_gog_official_info(&product, web_version, Utc::now());
        if info.is_some() {
            return (Some(catalog_id), info);
        }
    }
    (Some(catalog_id), None)
}

async fn resolve_gog_product_id(client: &Client, clean_name: &str) -> Option<String> {
    let term = clean_name.trim();
    if term.len() < 2 {
        return None;
    }
    let url = format!(
        "https://catalog.gog.com/v1/catalog?limit=5&query=like%3A{}&productType=in%3Agame",
        urlencoding::encode(term)
    );
    let resp = client
        .get(&url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let payload: GogCatalogResp = resp.json().await.ok()?;
    let mut best: Option<(String, f32)> = None;
    for item in payload.products {
        if item.id.trim().is_empty() {
            continue;
        }
        let score = title_similarity(term, &item.title);
        if score >= MIN_STORE_MATCH_SCORE && best.as_ref().is_none_or(|(_, s)| score > *s) {
            best = Some((item.id, score));
        }
    }
    best.map(|(id, _)| id)
}

fn resolve_gog_official_info(
    product: &GogDbProduct,
    web_version: Option<&str>,
    now: DateTime<Utc>,
) -> Option<OfficialUpdateInfo> {
    let mut win_builds: Vec<(DateTime<Utc>, Option<String>)> = product
        .builds
        .iter()
        .filter(|b| {
            b.os.as_deref()
                .is_none_or(|os| os.eq_ignore_ascii_case("windows"))
                && b.public.unwrap_or(true)
        })
        .filter_map(|b| {
            let dt = b.date_published.as_deref().and_then(parse_web_date)?;
            let ver = b
                .version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            Some((dt, ver))
        })
        .collect();

    win_builds.sort_by(|a, b| b.0.cmp(&a.0));

    let web_ver_clean = web_version.map(str::trim).filter(|s| !s.is_empty());

    // 1. Exact version match against GOG Windows build history
    if let Some(wv) = web_ver_clean {
        if let Some((dt, ver)) = win_builds
            .iter()
            .find(|(_, v)| v.as_deref().is_some_and(|bv| version_matches_text(wv, bv)))
        {
            return Some(OfficialUpdateInfo {
                store: GamePlatform::Gog,
                updated_at: *dt,
                matched_web_version: true,
                version_label: ver.clone().or_else(|| Some(wv.to_string())),
                steam_build_id: None,
                note_title: None,
                checked_at: now,
            });
        }

        // 2. Check GOG changelog headings like `<h4>4.6.1 (2026-12-01)</h4>`
        if let Some(cl) = product.changelog.as_deref() {
            if let Some((dt, heading)) = find_matching_gog_changelog(cl, wv) {
                return Some(OfficialUpdateInfo {
                    store: GamePlatform::Gog,
                    updated_at: dt,
                    matched_web_version: true,
                    version_label: Some(wv.to_string()),
                    steam_build_id: None,
                    note_title: Some(heading),
                    checked_at: now,
                });
            }
        }
    }

    // 3. Latest official Windows build on GOG
    let (latest_dt, latest_ver) = win_builds.first()?.clone();
    Some(OfficialUpdateInfo {
        store: GamePlatform::Gog,
        updated_at: latest_dt,
        matched_web_version: false,
        version_label: latest_ver,
        steam_build_id: None,
        note_title: None,
        checked_at: now,
    })
}

fn find_matching_gog_changelog(changelog_html: &str, web_ver: &str) -> Option<(DateTime<Utc>, String)> {
    static RE_H4: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<h[2-5][^>]*>(.*?)</h[2-5]>").unwrap());
    static RE_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(20\d{2}-\d{2}-\d{2}|\d{1,2}\s+[A-Za-z]+\s+20\d{2}|\d{2}[./]\d{2}[./]20\d{2})")
            .unwrap()
    });

    for cap in RE_H4.captures_iter(changelog_html) {
        let heading = cap[1].trim();
        if !version_matches_text(web_ver, heading) {
            continue;
        }
        if let Some(dcap) = RE_DATE.captures(heading) {
            if let Some(dt) = parse_web_date(&dcap[1]) {
                return Some((dt, heading.to_string()));
            }
        }
    }
    None
}

// ── Epic Games Store (egdata.app public v2 API) ─────────────────────────────

#[derive(Debug, Deserialize)]
struct EgSearchResp {
    #[serde(default)]
    offers: Vec<EgOffer>,
}

#[derive(Debug, Deserialize)]
struct EgOffer {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "lastModifiedDate")]
    last_modified_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EgOfferItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "entitlementType")]
    entitlement_type: String,
}

#[derive(Debug, Deserialize)]
struct EgBuild {
    #[serde(default, rename = "buildVersion")]
    build_version: String,
    #[serde(default, rename = "createdAt")]
    created_at: Option<String>,
    #[serde(default, rename = "updatedAt")]
    updated_at: Option<String>,
    #[serde(default, rename = "labelName")]
    label_name: Option<String>,
}

async fn fetch_epic_update(
    client: &Client,
    clean_name: &str,
    web_version: Option<&str>,
) -> Option<OfficialUpdateInfo> {
    let term = clean_name.trim();
    if term.len() < 2 {
        return None;
    }

    let search_url = format!(
        "https://api.egdata.app/search/v2/search?title={}&offerType=BASE_GAME&limit=6",
        urlencoding::encode(term)
    );
    let resp = client
        .get(&search_url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let search: EgSearchResp = resp.json().await.ok()?;
    let best_offer = pick_best_epic_offer(term, &search.offers)?;

    // Fetch executable item(s) under this offer
    let items_url = format!("https://api.egdata.app/offers/{}/items", best_offer.id);
    let items_resp = client
        .get(&items_url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !items_resp.status().is_success() {
        return None;
    }
    let items: Vec<EgOfferItem> = items_resp.json().await.ok()?;
    let exec_item = pick_best_epic_executable_item(term, &items)?;

    // Fetch build history for the executable item
    let builds_url = format!("https://api.egdata.app/items/{}/builds", exec_item.id);
    let builds_resp = client
        .get(&builds_url)
        .timeout(STORE_HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !builds_resp.status().is_success() {
        return None;
    }
    let builds: Vec<EgBuild> = builds_resp.json().await.ok()?;

    resolve_epic_official_info(&builds, web_version, Utc::now())
}

fn pick_best_epic_offer<'a>(term: &str, offers: &'a [EgOffer]) -> Option<&'a EgOffer> {
    let mut best: Option<(&EgOffer, f32, i64)> = None;
    for offer in offers {
        if offer.id.trim().is_empty() {
            continue;
        }
        let lc = offer.title.to_ascii_lowercase();
        if lc.contains("press") || lc.contains("staging") || lc.contains("qa ") || lc.contains("beta") {
            continue;
        }
        let score = title_similarity(term, &offer.title);
        if score < MIN_STORE_MATCH_SCORE {
            continue;
        }
        let mod_ts = offer
            .last_modified_date
            .as_deref()
            .and_then(parse_web_date)
            .map(|d| d.timestamp())
            .unwrap_or(0);
        let better = match best {
            None => true,
            Some((_, bs, bts)) => (score > bs + 0.01) || ((score - bs).abs() <= 0.01 && mod_ts > bts),
        };
        if better {
            best = Some((offer, score, mod_ts));
        }
    }
    best.map(|(o, _, _)| o)
}

fn pick_best_epic_executable_item<'a>(term: &str, items: &'a [EgOfferItem]) -> Option<&'a EgOfferItem> {
    items
        .iter()
        .filter(|i| !i.id.trim().is_empty() && i.entitlement_type.eq_ignore_ascii_case("EXECUTABLE"))
        .max_by(|a, b| {
            let sa = title_similarity(term, &a.title);
            let sb = title_similarity(term, &b.title);
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        })
}

fn resolve_epic_official_info(
    builds: &[EgBuild],
    web_version: Option<&str>,
    now: DateTime<Utc>,
) -> Option<OfficialUpdateInfo> {
    let has_win_label = builds.iter().any(|b| {
        b.label_name
            .as_deref()
            .is_some_and(|l| l.to_ascii_lowercase().contains("windows"))
    });

    let mut parsed: Vec<(DateTime<Utc>, String)> = builds
        .iter()
        .filter(|b| {
            !has_win_label
                || b.label_name
                    .as_deref()
                    .is_some_and(|l| l.to_ascii_lowercase().contains("windows"))
        })
        .filter_map(|b| {
            let dt = b
                .created_at
                .as_deref()
                .and_then(parse_web_date)
                .or_else(|| b.updated_at.as_deref().and_then(parse_web_date))?;
            Some((dt, b.build_version.trim().to_string()))
        })
        .collect();

    parsed.sort_by(|a, b| b.0.cmp(&a.0));

    let web_ver_clean = web_version.map(str::trim).filter(|s| !s.is_empty());
    if let Some(wv) = web_ver_clean {
        if let Some((dt, ver)) = parsed
            .iter()
            .find(|(_, bv)| !bv.is_empty() && version_matches_text(wv, bv))
        {
            return Some(OfficialUpdateInfo {
                store: GamePlatform::Epic,
                updated_at: *dt,
                matched_web_version: true,
                version_label: Some(ver.clone()),
                steam_build_id: None,
                note_title: None,
                checked_at: now,
            });
        }
    }

    let (latest_dt, latest_ver) = parsed.first()?.clone();
    Some(OfficialUpdateInfo {
        store: GamePlatform::Epic,
        updated_at: latest_dt,
        matched_web_version: false,
        version_label: (!latest_ver.is_empty()).then_some(latest_ver),
        steam_build_id: None,
        note_title: None,
        checked_at: now,
    })
}

// ── Shared Version / BuildID Matching Helpers ───────────────────────────────

pub fn extract_steam_build_id(ver: &str) -> Option<&str> {
    static RE_BUILD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:build|b)[\s._-]*(\d{6,9})\b").unwrap());
    static RE_PURE_BUILD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(\d{7,9})\s*$").unwrap());

    if let Some(cap) = RE_BUILD.captures(ver) {
        return cap.get(1).map(|m| m.as_str());
    }
    if let Some(cap) = RE_PURE_BUILD.captures(ver) {
        return cap.get(1).map(|m| m.as_str());
    }
    None
}

/// Returns true if `web_ver` (e.g. `"v1.6.4"`, `"Build 26641864"`, `"v4.5.2"`) appears as an exact
/// boundary-delimited version token inside `haystack` (so `"1.2"` never falsely matches `"1.20"` or `"21.2"`).
pub fn version_matches_text(web_ver: &str, haystack: &str) -> bool {
    if let Some(bid) = extract_steam_build_id(web_ver) {
        return contains_bounded_token(haystack, bid);
    }

    let core = web_ver
        .trim()
        .trim_start_matches(|c: char| matches!(c, 'v' | 'V' | 'r' | 'R' | ' '));
    if core.len() < 3 {
        return false;
    }

    if contains_bounded_token(haystack, core) {
        return true;
    }

    // Also try numeric-dot core without trailing letter/build suffix if it has >= 2 dot parts (e.g. "1.017.001" from "v1.017.001.126767")
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() >= 3 {
        let short3 = format!("{}.{}.{}", parts[0], parts[1], parts[2]);
        if short3.len() >= 4 && contains_bounded_token(haystack, &short3) {
            return true;
        }
    }
    false
}

fn contains_bounded_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let hay_lc = haystack.to_ascii_lowercase();
    let tok_lc = token.to_ascii_lowercase();
    let hay_bytes = hay_lc.as_bytes();
    let tok_len = tok_lc.len();

    let mut start = 0usize;
    while let Some(rel) = hay_lc[start..].find(&tok_lc) {
        let idx = start + rel;
        let end = idx + tok_len;
        let left_ok = idx == 0 || !is_version_char(hay_bytes[idx - 1]);
        let right_ok = end == hay_bytes.len() || !is_version_char(hay_bytes[end]);
        // Allow preceding `v` directly before digit (e.g. `v1.6.4` matching `1.6.4`)
        let left_v_ok = idx > 0
            && hay_bytes[idx - 1] == b'v'
            && (idx == 1 || !is_version_char(hay_bytes[idx - 2]));
        if (left_ok || left_v_ok) && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn is_version_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.'
}

fn json_value_as_string(v: Option<&serde_json::Value>) -> Option<String> {
    let val = v?;
    if let Some(s) = val.as_str() {
        Some(s.to_string())
    } else if let Some(n) = val.as_i64() {
        Some(n.to_string())
    } else {
        val.as_u64().map(|n| n.to_string())
    }
}

fn json_value_as_i64(v: Option<&serde_json::Value>) -> Option<i64> {
    let val = v?;
    if let Some(n) = val.as_i64() {
        Some(n)
    } else if let Some(s) = val.as_str() {
        s.trim().parse::<i64>().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steamcmd_pics_public_branch() {
        let json = serde_json::json!({
            "data": {
                "1669000": {
                    "depots": {
                        "branches": {
                            "public": {
                                "buildid": "26731706",
                                "timebuildupdated": "1794922744",
                                "timeupdated": "1795093114"
                            }
                        }
                    }
                }
            }
        });

        let parsed = parse_steamcmd_pics_info(&json, 1669000);
        let branch = parsed.public.expect("must parse public branch");
        assert_eq!(branch.build_id, "26731706");
        assert_eq!(branch.time_updated.timestamp(), 1795093114);

        // DLC entry resolves parent base AppID
        let dlc_json = serde_json::json!({
            "data": {
                "4766050": {
                    "common": { "type": "DLC", "parent": "1222670" },
                    "extended": { "dlcforappid": "1222670" }
                }
            }
        });
        let dlc_parsed = parse_steamcmd_pics_info(&dlc_json, 4766050);
        assert_eq!(dlc_parsed.dlc_parent_appid, Some(1222670));
    }

    #[test]
    fn steam_resolution_matches_build_id_and_version_boundaries() {
        let now = Utc::now();
        let pics = SteamPicsParsed {
            public: Some(SteamPicsBranch {
                build_id: "26731706".into(),
                time_updated: DateTime::<Utc>::from_timestamp(1795093114, 0).unwrap(),
            }),
            named_branches: vec![(
                "4.5.2".into(),
                SteamPicsBranch {
                    build_id: "25000001".into(),
                    time_updated: DateTime::<Utc>::from_timestamp(1791000000, 0).unwrap(),
                },
            )],
            dlc_parent_appid: None,
        };
        let anns = vec![
            SteamAnnouncement {
                title: "Update v1.20.0 Released".into(),
                contents: "Lots of fixes".into(),
                published_at: DateTime::<Utc>::from_timestamp(1795100000, 0).unwrap(),
                is_patchnotes: true,
            },
            SteamAnnouncement {
                title: "Hotfix v1.2.4 Notes".into(),
                contents: "Fixed crash".into(),
                published_at: DateTime::<Utc>::from_timestamp(1794000000, 0).unwrap(),
                is_patchnotes: true,
            },
        ];

        // Exact BuildID match
        let hit_build = resolve_steam_official_info(&pics, &anns, Some("Build 26731706"), now)
            .expect("build match");
        assert!(hit_build.matched_web_version);
        assert_eq!(hit_build.updated_at.timestamp(), 1795093114);
        assert_eq!(hit_build.version_label.as_deref(), Some("Build 26731706"));

        // Exact version match in patch notes
        let hit_ver = resolve_steam_official_info(&pics, &anns, Some("v1.2.4"), now)
            .expect("ver match");
        assert!(hit_ver.matched_web_version);
        assert_eq!(hit_ver.updated_at.timestamp(), 1794000000);
        assert_eq!(hit_ver.steam_build_id.as_deref(), Some("26731706"));

        // Exact named branch match (like Stellaris branch "4.5.2")
        let hit_branch = resolve_steam_official_info(&pics, &anns, Some("v4.5.2"), now)
            .expect("branch match");
        assert!(hit_branch.matched_web_version);
        assert_eq!(hit_branch.updated_at.timestamp(), 1791000000);

        // CJK update title fallback when PICS has no branches
        let empty_pics = SteamPicsParsed::default();
        let cjk_anns = vec![SteamAnnouncement {
            title: "EA版本第28次更新-0.13.46测试分支".into(),
            contents: "".into(),
            published_at: DateTime::<Utc>::from_timestamp(1795666646, 0).unwrap(),
            is_patchnotes: false,
        }];
        let hit_cjk = resolve_steam_official_info(&empty_pics, &cjk_anns, None, now)
            .expect("cjk patch fallback");
        assert_eq!(hit_cjk.updated_at.timestamp(), 1795666646);

        // Must NOT falsely match "v1.2" against "v1.20.0" or "v1.2.4"
        assert!(!version_matches_text("v1.2", "Update v1.20.0 Released"));
        assert!(!version_matches_text("v1.2", "Hotfix v1.2.4 Notes"));
        assert!(version_matches_text("v1.2.4", "Hotfix v1.2.4 Notes"));
    }

    #[test]
    fn resolves_gog_windows_build_exact_and_latest() {
        let now = Utc::now();
        let product = GogDbProduct {
            builds: vec![
                GogDbBuild {
                    os: Some("windows".into()),
                    public: Some(true),
                    version: Some("4.5.2".into()),
                    date_published: Some("2026-10-15T12:00:00+00:00".into()),
                },
                GogDbBuild {
                    os: Some("windows".into()),
                    public: Some(true),
                    version: Some("4.6.1".into()),
                    date_published: Some("2026-11-26T13:46:27+07:00".into()),
                },
                GogDbBuild {
                    os: Some("osx".into()),
                    public: Some(true),
                    version: Some("4.6.2".into()),
                    date_published: Some("2026-11-28T13:46:27+07:00".into()),
                },
            ],
            changelog: None,
        };

        let exact = resolve_gog_official_info(&product, Some("v4.5.2"), now).expect("exact gog");
        assert!(exact.matched_web_version);
        assert_eq!(exact.version_label.as_deref(), Some("4.5.2"));
        assert_eq!(exact.updated_at.format("%Y-%m-%d").to_string(), "2026-10-15");

        let latest = resolve_gog_official_info(&product, Some("v9.9.9"), now).expect("latest gog");
        assert!(!latest.matched_web_version);
        assert_eq!(latest.version_label.as_deref(), Some("4.6.1"));
        assert_eq!(latest.updated_at.format("%Y-%m-%d").to_string(), "2026-11-26");
    }

    #[test]
    fn resolves_epic_windows_build_exact_and_latest() {
        let now = Utc::now();
        let builds = vec![
            EgBuild {
                build_version: "1.2.4".into(),
                created_at: Some("2024-11-19T11:08:39Z".into()),
                updated_at: None,
                label_name: Some("Live-Windows".into()),
            },
            EgBuild {
                build_version: "1.2.6".into(),
                created_at: Some("2024-12-04T11:08:40Z".into()),
                updated_at: None,
                label_name: Some("Live-Windows".into()),
            },
        ];

        let exact = resolve_epic_official_info(&builds, Some("v1.2.4"), now).expect("epic exact");
        assert!(exact.matched_web_version);
        assert_eq!(exact.version_label.as_deref(), Some("1.2.4"));
        assert_eq!(exact.updated_at.format("%Y-%m-%d").to_string(), "2024-11-19");

        let latest = resolve_epic_official_info(&builds, None, now).expect("epic latest");
        assert!(!latest.matched_web_version);
        assert_eq!(latest.version_label.as_deref(), Some("1.2.6"));
        assert_eq!(latest.updated_at.format("%Y-%m-%d").to_string(), "2024-12-04");
    }
}
