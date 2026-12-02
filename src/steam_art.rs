use crate::version::{clean_game_name, title_similarity};
use anyhow::{Context as _, Result, anyhow};
use chrono::Utc;
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering as AtomicOrdering};
use std::time::Duration;

const MIN_STEAM_MATCH_SCORE: f32 = 0.75;
const MIN_VALID_IMAGE_BYTES: usize = 512;

/// Circuit breaker for `store.steampowered.com` (blocked by some regional ISPs via DNS/TLS).
/// After 2 consecutive transport/TLS failures, skips StoreSearch for the rest of the session
/// and routes directly through unblocked CheapShark so batch checks stay fast.
static STEAM_STORE_NET_FAILS: AtomicU8 = AtomicU8::new(0);

#[derive(Debug, Clone, Default)]
pub struct SteamArtworkResult {
    pub steam_appid: Option<u32>,
    pub cover_path: Option<PathBuf>,
    pub banner_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamSearchCandidate {
    pub appid: u32,
    pub name: String,
    pub tiny_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StoreSearchResponse {
    #[serde(default)]
    items: Vec<StoreSearchItem>,
}

#[derive(Debug, Deserialize)]
struct StoreSearchItem {
    id: u32,
    name: String,
    #[serde(default)]
    tiny_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CheapSharkGame {
    #[serde(default, rename = "steamAppID")]
    steam_app_id: Option<String>,
    #[serde(default)]
    external: String,
    #[serde(default)]
    thumb: Option<String>,
}

pub fn covers_cache_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("covers")
}

pub fn cached_cover_path(game_id: &str) -> Option<PathBuf> {
    let p = covers_cache_dir().join(format!("{game_id}_cover.jpg"));
    if is_valid_cached_file(&p) {
        Some(p)
    } else {
        None
    }
}

pub fn cached_banner_path(game_id: &str) -> Option<PathBuf> {
    let p = covers_cache_dir().join(format!("{game_id}_banner.jpg"));
    if is_valid_cached_file(&p) {
        Some(p)
    } else {
        None
    }
}

fn is_valid_cached_file(path: &Path) -> bool {
    path.is_file()
        && fs::metadata(path).is_ok_and(|m| m.len() >= MIN_VALID_IMAGE_BYTES as u64)
}

/// Strip trailing storefront edition / localization words to build cleaner store search terms.
fn strip_edition_suffixes(term: &str) -> String {
    static RE_EDITION_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:\s*[:\-–]?\s*\b(?:deluxe|complete|definitive|ultimate|extended|enhanced|gold|platinum|standard|anniversary|remastered|goty|game\s+of\s+the\s+year|director'?s?\s+cut|juggernaut|campaign|viet\s*hoa|việt\s*hóa)\b(?:\s+edition)?)+$",
        )
        .unwrap()
    });
    RE_EDITION_SUFFIX
        .replace(term.trim(), "")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–'))
        .trim()
        .to_string()
}

/// Build ordered search query candidates: `(query_term, is_prefix_fallback)`.
fn build_search_query_variants(term: &str) -> Vec<(String, bool)> {
    let mut variants: Vec<(String, bool)> = Vec::new();
    let trimmed = term.trim();
    if trimmed.len() < 2 {
        return variants;
    }
    variants.push((trimmed.to_string(), false));

    let stripped = strip_edition_suffixes(trimmed);
    if stripped.len() >= 2 && !stripped.eq_ignore_ascii_case(trimmed) {
        variants.push((stripped.clone(), false));
    }

    let base_for_split = if stripped.len() >= 2 {
        stripped.as_str()
    } else {
        trimmed
    };
    let words: Vec<&str> = base_for_split.split_whitespace().collect();
    // For long folder names with DLC/expansion subtitles (e.g. "ENDLESS Space 2 Re Awakening",
    // "Sailing Era Edge of the World"), also try shorter prefixes with strict subset validation.
    if words.len() >= 4 {
        let p3 = words[..3].join(" ");
        if p3.len() >= 4 && !variants.iter().any(|(v, _)| v.eq_ignore_ascii_case(&p3)) {
            variants.push((p3, true));
        }
        let p2 = words[..2].join(" ");
        if p2.len() >= 5 && !variants.iter().any(|(v, _)| v.eq_ignore_ascii_case(&p2)) {
            variants.push((p2, true));
        }
    }
    variants
}

fn candidate_is_subset_of_query(full_query: &str, candidate_name: &str) -> bool {
    let norm = |s: &str| -> Vec<String> {
        s.replace(['\'', '’', '`'], "")
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty() && !matches!(*t, "the" | "of" | "and" | "a" | "an" | "edition"))
            .map(String::from)
            .collect()
    };
    let q_tokens = norm(full_query);
    let c_tokens = norm(candidate_name);
    if c_tokens.is_empty() {
        return false;
    }
    c_tokens.iter().all(|ct| q_tokens.contains(ct))
}

async fn fetch_steam_storesearch_items(client: &Client, term: &str) -> Option<Vec<StoreSearchItem>> {
    if STEAM_STORE_NET_FAILS.load(AtomicOrdering::Relaxed) >= 2 {
        return None;
    }
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        urlencoding::encode(term)
    );
    let resp = match client.get(&url).timeout(Duration::from_secs(4)).send().await {
        Ok(r) => {
            STEAM_STORE_NET_FAILS.store(0, AtomicOrdering::Relaxed);
            r
        }
        Err(_) => {
            STEAM_STORE_NET_FAILS.fetch_add(1, AtomicOrdering::Relaxed);
            return None;
        }
    };
    if !resp.status().is_success() {
        return None;
    }
    let payload: StoreSearchResponse = resp.json().await.ok()?;
    Some(payload.items)
}

async fn fetch_cheapshark_steam_items(client: &Client, term: &str) -> Option<Vec<StoreSearchItem>> {
    let url = format!(
        "https://www.cheapshark.com/api/1.0/games?title={}&limit=15",
        urlencoding::encode(term)
    );
    let mut resp_opt = None;
    for attempt in 0..2 {
        match client.get(&url).timeout(Duration::from_secs(8)).send().await {
            Ok(r) if r.status().is_success() => {
                resp_opt = Some(r);
                break;
            }
            Ok(r) if (r.status().as_u16() == 429 || r.status().is_server_error()) && attempt == 0 => {
                tokio::time::sleep(Duration::from_millis(450)).await;
            }
            Err(_) if attempt == 0 => {
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
            _ => break,
        }
    }
    let resp = resp_opt?;
    let games: Vec<CheapSharkGame> = resp.json().await.ok()?;
    let mut seen = std::collections::HashSet::new();
    let items: Vec<StoreSearchItem> = games
        .into_iter()
        .filter_map(|g| {
            let id: u32 = g.steam_app_id?.trim().parse().ok()?;
            if id == 0 || !seen.insert(id) {
                return None;
            }
            Some(StoreSearchItem {
                id,
                name: g.external,
                tiny_image: g.thumb,
            })
        })
        .collect();
    Some(items)
}

async fn query_steam_items_resilient(client: &Client, term: &str) -> Vec<StoreSearchItem> {
    if STEAM_STORE_NET_FAILS.load(AtomicOrdering::Relaxed) < 2 {
        let (store_res, cs_res) = tokio::join!(
            fetch_steam_storesearch_items(client, term),
            fetch_cheapshark_steam_items(client, term),
        );
        let mut combined = store_res.unwrap_or_default();
        if let Some(cs_items) = cs_res {
            for item in cs_items {
                if !combined.iter().any(|existing| existing.id == item.id) {
                    combined.push(item);
                }
            }
        }
        combined
    } else {
        fetch_cheapshark_steam_items(client, term)
            .await
            .unwrap_or_default()
    }
}

/// Select the best-matching Steam AppID from store search candidates using `title_similarity`.
/// Requires high match (`>= 0.75`) so wrong games are never assigned.
fn pick_best_steam_match(query: &str, items: &[StoreSearchItem]) -> Option<u32> {
    let mut best: Option<(u32, f32)> = None;
    for item in items {
        if item.id == 0 {
            continue;
        }
        let score = title_similarity(query, &item.name);
        if score >= MIN_STEAM_MATCH_SCORE {
            if best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((item.id, score));
            }
        }
    }
    best.map(|(id, _)| id)
}

/// Query Steam Store + unblocked CheapShark fallback to resolve the best matching AppID for a game name.
pub async fn resolve_steam_appid(client: &Client, game_name: &str) -> Option<u32> {
    let clean = clean_game_name(game_name);
    let variants = build_search_query_variants(&clean);
    if variants.is_empty() {
        return None;
    }

    for (variant, is_prefix_fallback) in variants {
        let items = query_steam_items_resilient(client, &variant).await;
        if items.is_empty() {
            continue;
        }
        if !is_prefix_fallback {
            if let Some(id) = pick_best_steam_match(&variant, &items) {
                return Some(id);
            }
        } else {
            // Prefix fallback: require strict similarity against the prefix AND subset match against full title.
            let mut best: Option<(u32, f32)> = None;
            for item in &items {
                if item.id == 0 || !candidate_is_subset_of_query(&clean, &item.name) {
                    continue;
                }
                let score = title_similarity(&variant, &item.name);
                if score >= 0.88 && best.is_none_or(|(_, bs)| score > bs) {
                    best = Some((item.id, score));
                }
            }
            if let Some((id, _)) = best {
                return Some(id);
            }
        }
    }
    None
}

/// Fetch & cache vertical cover (`{id}_cover.jpg`) and hero banner (`{id}_banner.jpg`) for a game.
/// Skips already-cached files on disk.
pub async fn fetch_and_cache_artwork(
    client: &Client,
    game_id: &str,
    game_name: &str,
    existing_appid: Option<u32>,
    existing_cover: Option<&Path>,
    existing_banner: Option<&Path>,
) -> SteamArtworkResult {
    let mut cover_path = existing_cover
        .filter(|p| is_valid_cached_file(p))
        .map(Path::to_path_buf)
        .or_else(|| cached_cover_path(game_id));
    let mut banner_path = existing_banner
        .filter(|p| is_valid_cached_file(p))
        .map(Path::to_path_buf)
        .or_else(|| cached_banner_path(game_id));

    // If both images are already cached on disk and appid is known, skip all network calls!
    if cover_path.is_some() && banner_path.is_some() && existing_appid.is_some() {
        return SteamArtworkResult {
            steam_appid: existing_appid,
            cover_path,
            banner_path,
        };
    }

    let appid = match existing_appid {
        Some(id) if id > 0 => Some(id),
        _ => resolve_steam_appid(client, game_name).await,
    };

    let Some(appid) = appid else {
        return SteamArtworkResult {
            steam_appid: None,
            cover_path,
            banner_path,
        };
    };

    let cache_dir = covers_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);

    let header_url = format!(
        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"
    );

    if cover_path.is_none() {
        let cover_url = format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"
        );
        let bytes = match download_valid_image(client, &cover_url).await {
            Some(b) => Some(b),
            None => download_valid_image(client, &header_url).await,
        };
        if let Some(data) = bytes {
            let target = cache_dir.join(format!("{game_id}_cover.jpg"));
            if fs::write(&target, &data).is_ok() {
                cover_path = Some(target);
            }
        }
    }

    if banner_path.is_none() {
        let hero_url = format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_hero.jpg"
        );
        let bytes = match download_valid_image(client, &hero_url).await {
            Some(b) => Some(b),
            None => download_valid_image(client, &header_url).await,
        };
        if let Some(data) = bytes {
            let target = cache_dir.join(format!("{game_id}_banner.jpg"));
            if fs::write(&target, &data).is_ok() {
                banner_path = Some(target);
            }
        }
    }

    SteamArtworkResult {
        steam_appid: Some(appid),
        cover_path,
        banner_path,
    }
}

/// Interactive Steam Store search returning top matching games so the user can manually fix
/// misidentified artwork/AppID directly inside the Inspector.
pub async fn search_steam_candidates(
    client: &Client,
    query: &str,
) -> Result<Vec<SteamSearchCandidate>> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Ok(Vec::new());
    }
    let items = query_steam_items_resilient(client, trimmed).await;
    if items.is_empty() {
        // Distinguish network failure from genuine empty search only if CheapShark also failed.
        if fetch_cheapshark_steam_items(client, trimmed).await.is_none() {
            return Err(anyhow!("Không kết nối được nguồn tìm kiếm Steam"));
        }
    }

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in items {
        if item.id == 0 || !seen.insert(item.id) {
            continue;
        }
        out.push(SteamSearchCandidate {
            appid: item.id,
            name: item.name,
            tiny_image: item.tiny_image,
        });
        if out.len() >= 10 {
            break;
        }
    }
    Ok(out)
}

/// Force-download fresh Steam cover + banner for a user-picked `appid` using cache-busted filenames
/// so GPUI's GPU image texture cache immediately displays the new artwork without stale frames.
pub async fn force_cache_artwork_for_appid(
    client: &Client,
    game_id: &str,
    appid: u32,
    old_cover: Option<&Path>,
    old_banner: Option<&Path>,
) -> SteamArtworkResult {
    let cache_dir = covers_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    let rev = Utc::now().timestamp_millis();

    let header_url = format!(
        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"
    );
    let cover_url = format!(
        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"
    );
    let hero_url = format!(
        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_hero.jpg"
    );

    let header_bytes = download_valid_image(client, &header_url).await;
    let cover_bytes = match download_valid_image(client, &cover_url).await {
        Some(b) => Some(b),
        None => header_bytes.clone(),
    };
    let banner_bytes = match download_valid_image(client, &hero_url).await {
        Some(b) => Some(b),
        None => header_bytes,
    };

    let mut cover_path = None;
    if let Some(data) = cover_bytes {
        let target = cache_dir.join(format!("{game_id}_cover_{rev}.jpg"));
        if fs::write(&target, &data).is_ok() {
            remove_if_inside_cache_dir(old_cover, &cache_dir);
            cover_path = Some(target);
        }
    }

    let mut banner_path = None;
    if let Some(data) = banner_bytes {
        let target = cache_dir.join(format!("{game_id}_banner_{rev}.jpg"));
        if fs::write(&target, &data).is_ok() {
            remove_if_inside_cache_dir(old_banner, &cache_dir);
            banner_path = Some(target);
        }
    }

    SteamArtworkResult {
        steam_appid: Some(appid),
        cover_path,
        banner_path,
    }
}

/// Import a user-chosen local image file (PNG/JPG/WebP) as custom cover or banner into cache.
pub fn import_local_artwork(
    game_id: &str,
    source_path: &Path,
    is_banner: bool,
    old_path: Option<&Path>,
) -> Result<PathBuf> {
    let bytes = fs::read(source_path).context("Không đọc được file ảnh đã chọn")?;
    if bytes.len() < MIN_VALID_IMAGE_BYTES || !looks_like_image_magic(&bytes) {
        return Err(anyhow!(
            "File không phải định dạng ảnh JPG / PNG / WebP hợp lệ"
        ));
    }

    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(b"RIFF") {
        "webp"
    } else {
        "jpg"
    };

    let cache_dir = covers_cache_dir();
    fs::create_dir_all(&cache_dir).context("Không tạo được thư mục cache ảnh")?;
    let rev = Utc::now().timestamp_millis();
    let kind = if is_banner { "banner" } else { "cover" };
    let target = cache_dir.join(format!("{game_id}_{kind}_{rev}.{ext}"));
    fs::write(&target, &bytes).context("Không lưu được ảnh vào bộ nhớ đệm")?;
    remove_if_inside_cache_dir(old_path, &cache_dir);
    Ok(target)
}

fn remove_if_inside_cache_dir(old_path: Option<&Path>, cache_dir: &Path) {
    if let Some(p) = old_path {
        if p.starts_with(cache_dir) && p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
}

async fn download_valid_image(client: &Client, url: &str) -> Option<Vec<u8>> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type_ok = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("image/"));
    if !content_type_ok {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() < MIN_VALID_IMAGE_BYTES {
        return None;
    }
    if !looks_like_image_magic(&bytes) {
        return None;
    }
    Some(bytes.to_vec())
}

fn looks_like_image_magic(bytes: &[u8]) -> bool {
    // JPEG (FF D8 FF), PNG (89 50 4E 47), WebP (RIFF....WEBP)
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_only_high_confidence_steam_store_match() {
        let items = vec![
            StoreSearchItem {
                id: 1145360,
                name: "Hades".to_string(),
                tiny_image: None,
            },
            StoreSearchItem {
                id: 1145350,
                name: "Hades II".to_string(),
                tiny_image: None,
            },
        ];
        assert_eq!(pick_best_steam_match("Hades II", &items), Some(1145350));
        assert_eq!(pick_best_steam_match("Totally Unrelated Game", &items), None);
    }

    #[test]
    fn rejects_wrong_sequel_below_threshold() {
        let items = vec![StoreSearchItem {
            id: 1145350,
            name: "Hades II".to_string(),
            tiny_image: None,
        }];
        // "Hades" vs "Hades II" gets penalized by sequel mismatch (< 0.75)
        assert_eq!(pick_best_steam_match("Hades", &items), None);
    }
}
