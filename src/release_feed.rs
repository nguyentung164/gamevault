#![allow(dead_code)]

use crate::models::{DownloadLink, GameEntry, SiteMode, SiteSource, WishlistItem};
use crate::scraper_engine::{parse_detail_html, parse_search_results_html};
use crate::version::{
    VersionCompare, clean_game_name, compare_versions, extract_version_with_custom,
    title_similarity,
};
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use reqwest::Client;
use roxmltree::{Document, Node};
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::HashSet;
use url::Url;

/// A single game release / update post pulled directly from a configured web source.
#[derive(Debug, Clone)]
pub struct WebReleaseItem {
    pub site_id: String,
    pub site_name: String,
    pub title: String,
    pub clean_name: String,
    pub page_url: String,
    pub detected_version: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub is_update_post: bool,
    pub download_links: Vec<DownloadLink>,
    /// Pre-computed library cross-reference (computed once off-thread, NEVER inside `render()`).
    pub library_match: LibraryMatch,
}

/// Per-site fetch status so the UI can show healthy counts or Cloudflare/HTTP warnings.
#[derive(Debug, Clone)]
pub struct SiteFeedStatus {
    pub site_id: String,
    pub site_name: String,
    pub count: usize,
    pub error: Option<String>,
}

/// Combined live Release Feed snapshot across all enabled web sources.
#[derive(Debug, Clone)]
pub struct ReleaseFeedReport {
    pub items: Vec<WebReleaseItem>,
    pub site_statuses: Vec<SiteFeedStatus>,
    pub fetched_at: DateTime<Utc>,
}

/// Cross-reference result linking a web release post to the user's installed library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryMatch {
    /// Matches an installed game AND the web post carries a newer version!
    NewerForOwned {
        game_id: String,
        game_name: String,
        drive: String,
        local_version: Option<String>,
    },
    /// Matches an installed game (already up to date or version cannot be compared).
    Owned {
        game_id: String,
        game_name: String,
        drive: String,
        local_version: Option<String>,
    },
    /// Brand-new game discovery not currently in the user's local library.
    NewDiscovery,
}

#[derive(Debug, Deserialize)]
struct WpFeedPost {
    link: String,
    #[serde(default)]
    date_gmt: Option<String>,
    #[serde(default)]
    date: Option<String>,
    title: WpFeedRendered,
    #[serde(default)]
    content: Option<WpFeedRendered>,
    #[serde(default)]
    excerpt: Option<WpFeedRendered>,
}

#[derive(Debug, Deserialize, Default)]
struct WpFeedRendered {
    #[serde(default)]
    rendered: String,
}

/// Fetch the latest game posts concurrently from all enabled `SiteSource`s.
pub async fn fetch_all_site_releases(
    client: &Client,
    sites: &[SiteSource],
    per_site_limit: usize,
) -> ReleaseFeedReport {
    let enabled: Vec<SiteSource> = sites.iter().filter(|s| s.enabled).cloned().collect();
    let mut handles = Vec::with_capacity(enabled.len());

    for site in enabled {
        let c = client.clone();
        handles.push(tokio::spawn(async move {
            let sid = site.id.clone();
            let sname = site.name.clone();
            match fetch_site_latest_posts(&c, &site, per_site_limit).await {
                Ok(items) => {
                    let count = items.len();
                    (
                        items,
                        SiteFeedStatus {
                            site_id: sid,
                            site_name: sname,
                            count,
                            error: None,
                        },
                    )
                }
                Err(err) => (
                    Vec::new(),
                    SiteFeedStatus {
                        site_id: sid,
                        site_name: sname,
                        count: 0,
                        error: Some(err.to_string()),
                    },
                ),
            }
        }));
    }

    let mut all_items = Vec::new();
    let mut site_statuses = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    for h in handles {
        if let Ok((items, status)) = h.await {
            site_statuses.push(status);
            for item in items {
                let key = item.page_url.trim().to_ascii_lowercase();
                if seen_urls.insert(key) {
                    all_items.push(item);
                }
            }
        }
    }

    // Sort newest first; items with timestamps appear ahead of undated items.
    all_items.sort_by(|a, b| match (b.published_at, a.published_at) {
        (Some(tb), Some(ta)) => tb.cmp(&ta),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
    });

    ReleaseFeedReport {
        items: all_items,
        site_statuses,
        fetched_at: Utc::now(),
    }
}

async fn fetch_site_latest_posts(
    client: &Client,
    site: &SiteSource,
    limit: usize,
) -> Result<Vec<WebReleaseItem>> {
    match site.mode {
        SiteMode::WordPressJson => match fetch_wordpress_latest(client, site, limit).await {
            Ok(items) if !items.is_empty() => Ok(items),
            _ => match fetch_rss_latest(client, site, limit).await {
                Ok(items) if !items.is_empty() => Ok(items),
                _ => fetch_html_homepage_latest(client, site, limit).await,
            },
        },
        SiteMode::RssFeed => fetch_rss_latest(client, site, limit).await,
        SiteMode::HtmlScrape => match fetch_html_homepage_latest(client, site, limit).await {
            Ok(items) if !items.is_empty() => Ok(items),
            err_or_empty => match fetch_rss_latest(client, site, limit).await {
                Ok(items) if !items.is_empty() => Ok(items),
                _ => err_or_empty,
            },
        },
    }
}

async fn fetch_wordpress_latest(
    client: &Client,
    site: &SiteSource,
    limit: usize,
) -> Result<Vec<WebReleaseItem>> {
    let base = site.base_url.trim().trim_end_matches('/');
    let api_url = format!(
        "{base}/wp-json/wp/v2/posts?per_page={}&_fields=link,date_gmt,date,title,content,excerpt",
        limit.clamp(5, 40)
    );

    let resp = client
        .get(&api_url)
        .send()
        .await
        .with_context(|| format!("Không kết nối được {}", site.name))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "{} WP API HTTP {}",
            site.name,
            resp.status().as_u16()
        ));
    }

    let posts: Vec<WpFeedPost> = resp
        .json()
        .await
        .with_context(|| format!("{} không trả về JSON WordPress hợp lệ", site.name))?;

    let mut out = Vec::with_capacity(posts.len());
    for post in posts {
        let title = strip_html_entities(&post.title.rendered);
        if title.is_empty() || is_junk_feed_entry(&title, &post.link) {
            continue;
        }
        let html = post
            .content
            .map(|c| c.rendered)
            .filter(|h| !h.trim().is_empty())
            .or_else(|| post.excerpt.map(|e| e.rendered));

        let published_at = post
            .date_gmt
            .as_deref()
            .and_then(parse_wp_date_utc)
            .or_else(|| post.date.as_deref().and_then(parse_wp_date_utc));

        let (detected_version, download_links) = if let Some(body) = html.as_deref() {
            let (_, ver, links) = parse_detail_html(&title, body, &post.link, Some(site));
            (
                ver.or_else(|| extract_version_with_custom(&title, &site.version_regex)),
                links,
            )
        } else {
            (
                extract_version_with_custom(&title, &site.version_regex),
                Vec::new(),
            )
        };

        out.push(build_release_item(
            site,
            title,
            post.link,
            detected_version,
            published_at,
            download_links,
        ));
    }

    Ok(out)
}

fn build_latest_rss_url(site: &SiteSource) -> String {
    let tpl = site.search_url_template.trim();
    if !tpl.is_empty() && !tpl.contains("{query}") {
        let lc = tpl.to_ascii_lowercase();
        if lc.contains("feed") || lc.contains("rss") || lc.ends_with(".xml") {
            return tpl.to_string();
        }
    }
    let base = site.base_url.trim().trim_end_matches('/');
    let lc_base = base.to_ascii_lowercase();
    if lc_base.contains("/feed") || lc_base.ends_with(".xml") || lc_base.ends_with("/rss") {
        base.to_string()
    } else {
        format!("{base}/feed/")
    }
}

async fn fetch_rss_latest(
    client: &Client,
    site: &SiteSource,
    limit: usize,
) -> Result<Vec<WebReleaseItem>> {
    let feed_url = build_latest_rss_url(site);
    let resp = client
        .get(&feed_url)
        .header(
            "Accept",
            "application/rss+xml, application/atom+xml, application/xml, text/xml;q=0.9, */*;q=0.8",
        )
        .send()
        .await
        .with_context(|| format!("Không kết nối được RSS feed của {}", site.name))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!(
            "{} RSS HTTP {}",
            site.name,
            status.as_u16()
        ));
    }

    let xml = resp.text().await.context("read rss xml")?;
    parse_rss_or_atom_releases(&xml, site, limit)
}

/// Pure RSS 2.0 / Atom parser returning chronological `WebReleaseItem`s with dates & inline links.
pub fn parse_rss_or_atom_releases(
    xml: &str,
    site: &SiteSource,
    limit: usize,
) -> Result<Vec<WebReleaseItem>> {
    let cleaned_xml = xml.trim_start_matches('\u{feff}').trim();
    let doc = Document::parse(cleaned_xml).context("Không phân tích được RSS/Atom XML")?;
    let base_parsed = Url::parse(site.base_url.trim()).ok();

    let is_atom = doc.root_element().tag_name().name().eq_ignore_ascii_case("feed");
    let mut items = Vec::new();
    let mut seen = HashSet::new();

    if is_atom {
        for entry in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("entry"))
            .take(limit)
        {
            let title = child_text(entry, "title").unwrap_or_default();
            let raw_link = entry
                .children()
                .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("link"))
                .find_map(|n| n.attribute("href").map(str::trim).filter(|h| !h.is_empty()))
                .map(String::from);
            let date_raw = child_text(entry, "updated").or_else(|| child_text(entry, "published"));
            let published_at = date_raw.as_deref().and_then(parse_feed_date);
            let html = child_text(entry, "content").or_else(|| child_text(entry, "summary"));

            if let Some(item) = finalize_feed_entry(
                site,
                &mut seen,
                title,
                raw_link,
                html,
                published_at,
                base_parsed.as_ref(),
            ) {
                items.push(item);
            }
        }
    } else {
        for entry in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("item"))
            .take(limit)
        {
            let title = child_text(entry, "title").unwrap_or_default();
            let raw_link = child_text(entry, "link");
            let date_raw = child_text(entry, "pubDate")
                .or_else(|| child_text(entry, "date"))
                .or_else(|| child_text(entry, "updated"));
            let published_at = date_raw.as_deref().and_then(parse_feed_date);
            let html = child_text(entry, "encoded").or_else(|| child_text(entry, "description"));

            if let Some(item) = finalize_feed_entry(
                site,
                &mut seen,
                title,
                raw_link,
                html,
                published_at,
                base_parsed.as_ref(),
            ) {
                items.push(item);
            }
        }
    }

    Ok(items)
}

fn finalize_feed_entry(
    site: &SiteSource,
    seen: &mut HashSet<String>,
    raw_title: String,
    raw_link: Option<String>,
    html: Option<String>,
    published_at: Option<DateTime<Utc>>,
    base_url: Option<&Url>,
) -> Option<WebReleaseItem> {
    let title = strip_html_entities(&raw_title);
    if title.is_empty() {
        return None;
    }
    let link = raw_link?;
    let page_url = if link.starts_with("http://") || link.starts_with("https://") {
        link
    } else {
        base_url?.join(&link).ok()?.to_string()
    };
    if is_junk_feed_entry(&title, &page_url) {
        return None;
    }
    if !seen.insert(page_url.to_ascii_lowercase()) {
        return None;
    }

    let (detected_version, download_links) = if let Some(body) = html.as_deref() {
        let (_, ver, links) = parse_detail_html(&title, body, &page_url, Some(site));
        (
            ver.or_else(|| extract_version_with_custom(&title, &site.version_regex)),
            links,
        )
    } else {
        (
            extract_version_with_custom(&title, &site.version_regex),
            Vec::new(),
        )
    };

    Some(build_release_item(
        site,
        title,
        page_url,
        detected_version,
        published_at,
        download_links,
    ))
}

async fn fetch_html_homepage_latest(
    client: &Client,
    site: &SiteSource,
    limit: usize,
) -> Result<Vec<WebReleaseItem>> {
    let url = site.base_url.trim();
    let resp = client
        .get(url)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9,vi;q=0.8")
        .send()
        .await
        .with_context(|| format!("Không kết nối được {}", site.name))?;

    let status = resp.status();
    if status.as_u16() == 403 || status.as_u16() == 503 {
        return Err(anyhow!(
            "{} bật chống bot Cloudflare (HTTP {})",
            site.name,
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(anyhow!("{} HTTP {}", site.name, status.as_u16()));
    }

    let html = resp.text().await.context("read homepage html")?;
    let base_parsed = Url::parse(url).ok();
    Ok(parse_homepage_html_releases(
        &html,
        base_parsed.as_ref(),
        site,
        limit,
    ))
}

/// Smart HTML homepage parser that filters navigation/contact/premium noise and recovers
/// real game titles from URL slugs or `<img alt>` / `title` attributes when buttons say `"DOWNLOAD"`
/// (fixes sites like ElAmigos whose homepage cards use `<h3><a href="data/Game_ElAmigos.html">DOWNLOAD</a></h3>`).
pub fn parse_homepage_html_releases(
    html: &str,
    base_url: Option<&Url>,
    site: &SiteSource,
    limit: usize,
) -> Vec<WebReleaseItem> {
    let mut alt_by_url: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    {
        let doc = Html::parse_document(html);
        if let Ok(a_sel) = Selector::parse("a[href]") {
            let img_sel = Selector::parse("img[alt]").ok();
            for el in doc.select(&a_sel) {
                let Some(href) = el.value().attr("href") else {
                    continue;
                };
                let resolved = if href.starts_with("http://") || href.starts_with("https://") {
                    Some(href.to_string())
                } else {
                    base_url.and_then(|b| b.join(href).ok()).map(|u| u.to_string())
                };
                let Some(url) = resolved else { continue };
                let candidate_alt = el
                    .value()
                    .attr("title")
                    .map(str::trim)
                    .filter(|s| s.len() >= 3 && !is_generic_action_text(s))
                    .map(String::from)
                    .or_else(|| {
                        img_sel.as_ref().and_then(|isel| {
                            el.select(isel)
                                .filter_map(|img| img.value().attr("alt"))
                                .map(str::trim)
                                .find(|s| s.len() >= 3 && !is_generic_action_text(s))
                                .map(String::from)
                        })
                    });
                if let Some(alt) = candidate_alt {
                    alt_by_url.entry(url.to_ascii_lowercase()).or_insert(alt);
                }
            }
        }
    }

    let candidates = parse_search_results_html(html, base_url, site, "");
    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();

    for (c, _) in candidates {
        if out.len() >= limit {
            break;
        }
        let url_key = c.page_url.trim().to_ascii_lowercase();
        if !seen_urls.insert(url_key.clone()) {
            continue;
        }

        let mut resolved_title = strip_html_entities(&c.title);
        if is_junk_feed_entry(&resolved_title, &c.page_url) {
            continue;
        }

        if is_generic_action_text(&resolved_title) || resolved_title.len() < 3 {
            if let Some(alt) = alt_by_url.get(&url_key) {
                resolved_title = strip_html_entities(alt);
            } else if let Some(slug_title) = recover_title_from_url_slug(&c.page_url) {
                resolved_title = slug_title;
            } else {
                continue;
            }
        }

        if resolved_title.len() < 3
            || is_generic_action_text(&resolved_title)
            || is_junk_feed_entry(&resolved_title, &c.page_url)
        {
            continue;
        }

        let detected_version = c
            .detected_version
            .or_else(|| extract_version_with_custom(&resolved_title, &site.version_regex));

        out.push(build_release_item(
            site,
            resolved_title,
            c.page_url,
            detected_version,
            None,
            Vec::new(),
        ));
    }

    out
}

/// Rejects site navigation, contact, DMCA, FAQ, VIP/Premium banners, social links, etc.
pub fn is_junk_feed_entry(title: &str, page_url: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    let u = page_url.trim().to_ascii_lowercase();

    if t.is_empty() {
        return true;
    }

    const JUNK_TITLE_SUBSTRINGS: &[&str] = &[
        "ddl & rg",
        "rg premium",
        "premium / contact",
        "contact us",
        "dmca",
        "privacy policy",
        "terms of service",
        "terms of use",
        "cookie policy",
        "how to download",
        "how to install",
        "frequently asked",
        "request a game",
        "game request",
        "donate",
        "support us",
        "buy premium",
        "report broken",
        "join our discord",
        "join telegram",
        "advertise",
        "copyright",
        "sitemap",
    ];
    if JUNK_TITLE_SUBSTRINGS.iter().any(|k| t.contains(k)) {
        return true;
    }

    const JUNK_EXACT_TITLES: &[&str] = &[
        "home",
        "contact",
        "about",
        "about us",
        "faq",
        "f.a.q",
        "login",
        "log in",
        "register",
        "sign up",
        "sign in",
        "forum",
        "forums",
        "discord",
        "telegram",
        "twitter",
        "facebook",
        "youtube",
        "reddit",
        "rss",
        "feed",
        "requests",
        "request",
        "updates",
        "games",
        "pc games",
        "all games",
        "categories",
        "search",
        "help",
        "rules",
        "staff",
    ];
    if JUNK_EXACT_TITLES.iter().any(|k| t == *k) {
        return true;
    }

    if let Ok(parsed) = Url::parse(&u) {
        let path = parsed.path().trim_end_matches('/');
        if path.is_empty() || path == "/" {
            return true;
        }
        const JUNK_URL_SEGMENTS: &[&str] = &[
            "/contact",
            "/dmca",
            "/privacy",
            "/terms",
            "/faq",
            "/donate",
            "/about",
            "/login",
            "/register",
            "/wp-login",
            "/author/",
            "/category/",
            "/tag/",
            "/page/",
            "/feed",
        ];
        if JUNK_URL_SEGMENTS.iter().any(|seg| path.contains(seg)) {
            return true;
        }
    }

    false
}

/// Detects button/CTA anchor labels like `"DOWNLOAD"`, `"More"`, `"Read More"`, `"Link"`
/// so they are never treated as a game title or fuzzy-matched against local games.
pub fn is_generic_action_text(text: &str) -> bool {
    let norm = text
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_ascii_lowercase();
    if norm.len() < 2 {
        return true;
    }
    matches!(
        norm.as_str(),
        "download"
            | "downloads"
            | "free download"
            | "direct download"
            | "download now"
            | "download here"
            | "descargar"
            | "descarga"
            | "get"
            | "get it"
            | "link"
            | "links"
            | "mirror"
            | "mirrors"
            | "torrent"
            | "magnet"
            | "more"
            | "read more"
            | "view"
            | "view more"
            | "details"
            | "info"
            | "here"
            | "click here"
            | "continue"
            | "continue reading"
            | "open"
            | "go"
            | "play"
            | "update"
            | "patch"
            | "crack"
    )
}

/// Recovers a clean human-readable game title from URL filenames/slugs like
/// `https://elamigos.site/data/Against_the_Storm_ElAmigos_-_a8f2.html` -> `"Against the Storm"`.
pub fn recover_title_from_url_slug(page_url: &str) -> Option<String> {
    let parsed = Url::parse(page_url).ok()?;
    let seg = parsed
        .path_segments()?
        .rev()
        .find(|s| !s.trim().is_empty())?;
    let decoded = urlencoding::decode(seg)
        .map(|cow| cow.into_owned())
        .unwrap_or_else(|_| seg.to_string());

    let mut stem = decoded.trim().to_string();
    for ext in [".html", ".htm", ".php", ".aspx", ".jsp"] {
        if stem.to_ascii_lowercase().ends_with(ext) {
            let new_len = stem.len().saturating_sub(ext.len());
            stem.truncate(new_len);
            break;
        }
    }

    // Strip ElAmigos trailing random token like `_-_a8f2` or `--1234`
    if let Some(pos) = stem.find("_-_") {
        stem.truncate(pos);
    }

    let spaced = stem.replace(['_', '-', '+'], " ");
    let noise_words: &[&str] = &[
        "elamigos",
        "repack",
        "fitgirl",
        "dodi",
        "skidrow",
        "reloaded",
        "codex",
        "rune",
        "tenoke",
        "p2p",
        "gog",
        "free",
        "download",
        "full",
        "pc",
        "game",
        "games",
        "iso",
        "crack",
    ];

    let mut words: Vec<&str> = spaced.split_whitespace().collect();
    while let Some(last) = words.last() {
        let lc = last.to_ascii_lowercase();
        let is_short_hex_id = last.len() >= 4
            && last.len() <= 8
            && last.chars().all(|c| c.is_ascii_hexdigit())
            && last.chars().any(|c| c.is_ascii_alphabetic())
            && last.chars().any(|c| c.is_ascii_digit());
        if noise_words.contains(&lc.as_str()) || is_short_hex_id {
            words.pop();
        } else {
            break;
        }
    }

    let candidate = words.join(" ").trim().to_string();
    if candidate.len() < 3
        || candidate.chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
        || is_generic_action_text(&candidate)
    {
        return None;
    }
    Some(candidate)
}

/// Cross-reference saved Wishlist ("Chờ tải") items against the latest live web feed.
/// Marks `has_new_release = true` when a newer version or new update post appears for a wishlisted game.
/// Returns how many wishlisted items received newly detected releases.
pub fn sync_wishlist_with_feed(wishlist: &mut [WishlistItem], items: &[WebReleaseItem]) -> usize {
    let mut newly_flagged = 0usize;

    for w in wishlist.iter_mut() {
        let mut best: Option<(&WebReleaseItem, f32)> = None;
        for item in items {
            if item.clean_name.trim().len() < 3 || is_generic_action_text(&item.clean_name) {
                continue;
            }
            let exact_url = item
                .page_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case(w.page_url.trim().trim_end_matches('/'));
            let score = if exact_url {
                1.0
            } else {
                title_similarity(&w.clean_name, &item.clean_name)
                    .max(title_similarity(&w.title, &item.title))
            };
            if score >= 0.78 && best.is_none_or(|(_, s)| score > s) {
                best = Some((item, score));
            }
        }

        let Some((matched, _)) = best else {
            continue;
        };

        let baseline_ver = w
            .latest_seen_version
            .as_deref()
            .or(w.version.as_deref());
        let version_is_newer = match (baseline_ver, matched.detected_version.as_deref()) {
            (Some(old), Some(new)) => compare_versions(old, new) == VersionCompare::RemoteNewer,
            (None, Some(_)) => true,
            _ => false,
        };

        let matched_url_norm = matched.page_url.trim().trim_end_matches('/');
        let saved_url_norm = w.page_url.trim().trim_end_matches('/');
        let seen_url_norm = w
            .latest_seen_url
            .as_deref()
            .map(|u| u.trim().trim_end_matches('/'));
        let is_brand_new_post = !matched_url_norm.eq_ignore_ascii_case(saved_url_norm)
            && seen_url_norm.is_none_or(|u| !matched_url_norm.eq_ignore_ascii_case(u))
            && (matched.is_update_post
                || matched.detected_version.as_deref() != w.version.as_deref());

        if version_is_newer || is_brand_new_post {
            if !w.has_new_release {
                newly_flagged += 1;
            }
            w.has_new_release = true;
            if matched.detected_version.is_some() {
                w.latest_seen_version = matched.detected_version.clone();
            }
            w.latest_seen_url = Some(matched.page_url.clone());
            w.latest_seen_site = Some(matched.site_name.clone());
        }
    }

    newly_flagged
}

fn build_release_item(
    site: &SiteSource,
    title: String,
    page_url: String,
    detected_version: Option<String>,
    published_at: Option<DateTime<Utc>>,
    download_links: Vec<DownloadLink>,
) -> WebReleaseItem {
    let lc = title.to_ascii_lowercase();
    let is_update_post = lc.contains("update")
        || lc.contains("hotfix")
        || lc.contains("patch")
        || lc.contains("build ")
        || lc.contains("+ dlc")
        || lc.contains("all dlcs");

    let cleaned = clean_game_name(&title);
    let clean_name = if cleaned.trim().is_empty() {
        title.clone()
    } else {
        cleaned
    };

    WebReleaseItem {
        site_id: site.id.clone(),
        site_name: site.name.clone(),
        title,
        clean_name,
        page_url,
        detected_version,
        published_at,
        is_update_post,
        download_links,
        library_match: LibraryMatch::NewDiscovery,
    }
}

/// Pre-compute library matches for every item in a `ReleaseFeedReport` once (off the UI render loop).
pub fn attach_library_matches(report: &mut ReleaseFeedReport, games: &[GameEntry]) {
    for item in &mut report.items {
        item.library_match = match_release_to_library(item, games);
    }
}

/// Cross-reference a live web release post against the user's installed local games.
pub fn match_release_to_library(item: &WebReleaseItem, games: &[GameEntry]) -> LibraryMatch {
    let item_url_lc = item.page_url.trim().trim_end_matches('/').to_ascii_lowercase();

    // 1. Exact URL match first (pinned_url, remote.page_url, or watched_sources)
    let mut best_game: Option<&GameEntry> = games.iter().find(|g| {
        let matches_pin = g
            .pinned_url
            .as_deref()
            .is_some_and(|u| u.trim().trim_end_matches('/').eq_ignore_ascii_case(&item_url_lc));
        let matches_remote = g.remote.as_ref().is_some_and(|r| {
            r.page_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case(&item_url_lc)
        });
        let matches_watch = g.watched_sources.iter().any(|w| {
            w.page_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case(&item_url_lc)
        });
        matches_pin || matches_remote || matches_watch
    });

    // 2. High-confidence title similarity match (>= 0.72 avoids false sequel collisions)
    // Guard against generic button/short labels ("DOWNLOAD", "More", etc.) so they never falsely match owned games!
    if best_game.is_none()
        && item.clean_name.trim().len() >= 3
        && !is_generic_action_text(&item.clean_name)
        && !is_generic_action_text(&item.title)
    {
        let mut best_score = 0.0f32;
        for g in games {
            let s1 = title_similarity(g.display_name(), &item.title);
            let s2 = title_similarity(g.display_name(), &item.clean_name);
            let score = s1.max(s2);
            if score >= 0.72 && score > best_score {
                best_score = score;
                best_game = Some(g);
            }
        }
    }

    let Some(game) = best_game else {
        return LibraryMatch::NewDiscovery;
    };

    let local_ver = game.effective_version().map(str::to_string);
    let is_newer = match (local_ver.as_deref(), item.detected_version.as_deref()) {
        (Some(loc), Some(rem)) => compare_versions(loc, rem) == VersionCompare::RemoteNewer,
        _ => false,
    };

    if is_newer {
        LibraryMatch::NewerForOwned {
            game_id: game.id.clone(),
            game_name: game.display_name().to_string(),
            drive: game.drive.clone(),
            local_version: local_ver,
        }
    } else {
        LibraryMatch::Owned {
            game_id: game.id.clone(),
            game_name: game.display_name().to_string(),
            drive: game.drive.clone(),
            local_version: local_ver,
        }
    }
}

fn child_text(parent: Node<'_, '_>, local_name: &str) -> Option<String> {
    let node = parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(local_name))?;
    let mut text = String::new();
    for ch in node.children() {
        if let Some(t) = ch.text() {
            text.push_str(t);
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_wp_date_utc(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    // WordPress `date_gmt` is typically `"2026-11-28T07:12:00"` without trailing `Z`.
    let with_z = format!("{trimmed}Z");
    DateTime::parse_from_rfc3339(&with_z)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn parse_feed_date(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    parse_wp_date_utc(trimmed)
}

fn strip_html_entities(input: &str) -> String {
    let mut no_tags = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => no_tags.push(ch),
            _ => {}
        }
    }
    no_tags
        .replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&quot;", "\"")
        .replace("&#8211;", "–")
        .replace("&#8212;", "—")
        .replace("&#8217;", "'")
        .replace("&#039;", "'")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, UpdateStatus, VersionSource};
    use std::path::PathBuf;

    fn sample_site() -> SiteSource {
        SiteSource {
            id: "s1".into(),
            name: "SKIDROW RELOADED".into(),
            base_url: "https://example.com".into(),
            search_url_template: "https://example.com/?s={query}".into(),
            mode: SiteMode::WordPressJson,
            result_selector: String::new(),
            version_selector: String::new(),
            version_regex: String::new(),
            download_selector: String::new(),
            extra_hosts: String::new(),
            enabled: true,
        }
    }

    fn sample_game(id: &str, name: &str, ver: &str) -> GameEntry {
        GameEntry {
            id: id.into(),
            name: name.into(),
            folder_name: name.into(),
            path: PathBuf::from(format!("D:\\Games\\{name}")),
            scan_root: PathBuf::from("D:\\Games"),
            drive: "D:".into(),
            executable: None,
            detected_version: Some(ver.into()),
            version_source: VersionSource::FolderName,
            manual_version: None,
            manual_name: None,
            pinned_url: None,
            pinned_site_id: None,
            remote: None,
            status: UpdateStatus::UpToDate,
            scanned_at: Utc::now(),
            size_bytes: Some(10_000_000_000),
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
            platform: crate::models::GamePlatform::Unknown,
            gog_product_id: None,
            official_update: None,
        }
    }

    #[test]
    fn parses_rss_releases_with_dates_versions_and_inline_links() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/">
          <channel>
            <item>
              <title>Against the Storm v1.11.5-P2P &#8211; SKIDROW</title>
              <link>https://example.com/against-the-storm-v1-11-5/</link>
              <pubDate>Sat, 28 Nov 2026 07:12:00 +0000</pubDate>
              <content:encoded><![CDATA[<p>Download: <a href="https://gofile.io/d/abc123">Gofile</a></p>]]></content:encoded>
            </item>
            <item>
              <title>Brand New Indie RPG v1.0-RUNE</title>
              <link>https://example.com/brand-new-indie-rpg/</link>
              <pubDate>Fri, 27 Nov 2026 18:00:00 +0000</pubDate>
              <description>Clean release</description>
            </item>
          </channel>
        </rss>"#;

        let items = parse_rss_or_atom_releases(xml, &sample_site(), 20).expect("parse rss");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].detected_version.as_deref(), Some("v1.11.5"));
        assert!(items[0].published_at.is_some());
        assert_eq!(items[0].download_links.len(), 1);
        assert_eq!(items[0].download_links[0].host, "Gofile");
        assert!(items[0].title.contains("–"));
    }

    #[test]
    fn cross_references_web_releases_against_library_accurately() {
        let games = vec![
            sample_game("g1", "Against the Storm", "v1.8.11"),
            sample_game("g2", "Hades II", "v1.143476"),
        ];
        let site = sample_site();

        let newer_post = build_release_item(
            &site,
            "Against the Storm v1.11.5-P2P".into(),
            "https://example.com/ats".into(),
            Some("v1.11.5".into()),
            Some(Utc::now()),
            Vec::new(),
        );
        match match_release_to_library(&newer_post, &games) {
            LibraryMatch::NewerForOwned { game_id, .. } => assert_eq!(game_id, "g1"),
            other => panic!("expected NewerForOwned, got {other:?}"),
        }

        let owned_same = build_release_item(
            &site,
            "Hades II v1.143476".into(),
            "https://example.com/hades2".into(),
            Some("v1.143476".into()),
            Some(Utc::now()),
            Vec::new(),
        );
        match match_release_to_library(&owned_same, &games) {
            LibraryMatch::Owned { game_id, .. } => assert_eq!(game_id, "g2"),
            other => panic!("expected Owned, got {other:?}"),
        }

        let new_game = build_release_item(
            &site,
            "Hollow Knight Silksong v1.0-RUNE".into(),
            "https://example.com/silksong".into(),
            Some("v1.0".into()),
            Some(Utc::now()),
            Vec::new(),
        );
        assert_eq!(
            match_release_to_library(&new_game, &games),
            LibraryMatch::NewDiscovery
        );
    }

    #[test]
    fn parses_wordpress_naive_gmt_timestamps() {
        assert!(parse_wp_date_utc("2026-11-28T07:12:00").is_some());
        assert!(parse_wp_date_utc("2026-11-28T07:12:00Z").is_some());
        assert!(parse_wp_date_utc("").is_none());
    }

    #[test]
    fn elamigos_homepage_recovers_titles_and_filters_junk_nav() {
        let mut site = sample_site();
        site.name = "ElAmigos".into();
        site.base_url = "https://elamigos.site".into();
        site.mode = SiteMode::HtmlScrape;

        let html = r#"
        <html><body>
          <h3><a href="https://elamigos.site/contact.html">DDL &amp; RG PREMIUM / Contact</a></h3>
          <h3><a href="https://elamigos.site/data/Against_the_Storm_ElAmigos_-_a8f2.html">DOWNLOAD</a></h3>
          <h3><a href="https://elamigos.site/data/Cyberpunk_2077_v2.2_ElAmigos.html">DOWNLOAD</a></h3>
          <h3><a href="https://elamigos.site/dl/999">DOWNLOAD</a></h3>
        </body></html>
        "#;

        let base = Url::parse(&site.base_url).ok();
        let items = parse_homepage_html_releases(html, base.as_ref(), &site, 20);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].clean_name, "Against the Storm");
        assert_eq!(items[1].clean_name, "Cyberpunk 2077");
        assert_eq!(items[1].detected_version.as_deref(), Some("v2.2"));
    }

    #[test]
    fn generic_download_title_never_falsely_matches_owned_library() {
        let games = vec![sample_game("g1", "Download Manager Sim", "v1.0")];
        let site = sample_site();
        let bad = build_release_item(
            &site,
            "DOWNLOAD".into(),
            "https://elamigos.site/data/xyz.html".into(),
            None,
            None,
            Vec::new(),
        );
        assert_eq!(
            match_release_to_library(&bad, &games),
            LibraryMatch::NewDiscovery
        );
    }

    #[test]
    fn syncs_wishlist_when_newer_release_appears_on_feed() {
        let site = sample_site();
        let mut wishlist = vec![WishlistItem {
            id: "w1".into(),
            title: "Hollow Knight Silksong v1.0-RUNE".into(),
            clean_name: "Hollow Knight Silksong".into(),
            site_name: "SKIDROW RELOADED".into(),
            page_url: "https://example.com/silksong-v1-0".into(),
            version: Some("v1.0".into()),
            saved_at: Utc::now(),
            latest_seen_version: None,
            latest_seen_url: None,
            latest_seen_site: None,
            has_new_release: false,
        }];
        let feed = vec![build_release_item(
            &site,
            "Hollow Knight Silksong v1.2.0 Update-RUNE".into(),
            "https://example.com/silksong-v1-2".into(),
            Some("v1.2.0".into()),
            Some(Utc::now()),
            Vec::new(),
        )];

        let updated = sync_wishlist_with_feed(&mut wishlist, &feed);
        assert_eq!(updated, 1);
        assert!(wishlist[0].has_new_release);
        assert_eq!(wishlist[0].latest_seen_version.as_deref(), Some("v1.2.0"));
        assert_eq!(
            wishlist[0].latest_seen_url.as_deref(),
            Some("https://example.com/silksong-v1-2")
        );
    }
}
