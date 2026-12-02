use crate::models::{
    DownloadLink, GameEntry, RemoteCandidate, RemoteInfo, SiteMode, SiteSource, SiteTestResult,
    UpdateStatus,
};
use crate::version::{
    VersionCompare, compare_versions, extract_version_with_custom, title_similarity,
};
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;
use url::Url;

/// Known popular file-hosting & download domains across game sites.
const KNOWN_DOWNLOAD_HOSTS: &[(&str, &str)] = &[
    ("gofile.io", "Gofile"),
    ("buzzheavier.com", "Buzzheavier"),
    ("bzzhr.co", "Buzzheavier"),
    ("fuckingfast.co", "FuckingFast"),
    ("pixeldrain.com", "Pixeldrain"),
    ("datanodes.to", "DataNodes"),
    ("1fichier.com", "1Fichier"),
    ("mega.nz", "MEGA"),
    ("mega.co.nz", "MEGA"),
    ("mediafire.com", "MediaFire"),
    ("drive.google.com", "Google Drive"),
    ("qiwi.gg", "Qiwi"),
    ("vikingfile.com", "VikingFile"),
    ("akirabox.com", "AkiraBox"),
    ("rapidgator.net", "Rapidgator"),
    ("katfile.com", "KatFile"),
    ("send.cm", "SendCM"),
    ("send.now", "SendCM"),
    ("krakenfiles.com", "KrakenFiles"),
    ("multiup.io", "MultiUp"),
    ("multiup.org", "MultiUp"),
    ("filecrypt.cc", "Filecrypt"),
    ("filecrypt.co", "Filecrypt"),
    ("paste.fitgirl-repacks.site", "Paste Mirror"),
    ("pastefg.hermietkreeft.site", "Paste Mirror"),
    ("rootz.so", "Rootz"),
    ("workupload.com", "Workupload"),
    ("uploadhaven.com", "UploadHaven"),
    ("mixdrop.co", "MixDrop"),
    ("terabox.com", "TeraBox"),
    ("1024terabox.com", "TeraBox"),
    ("dropbox.com", "Dropbox"),
    ("anonfiles.com", "AnonFiles"),
    ("bowfile.com", "BowFile"),
    ("ranoz.gg", "Ranoz"),
    ("fileq.net", "FileQ"),
    ("hxfile.co", "HxFile"),
    ("ddownload.com", "DDownload"),
    ("nitroflare.com", "NitroFlare"),
    ("turbobit.net", "Turbobit"),
    ("hitfile.net", "Hitfile"),
    ("fshare.vn", "Fshare"),
    ("4share.vn", "4Share"),
    ("github.com", "GitHub"),
    ("itch.io", "itch.io"),
];

const DOWNLOAD_TEXT_HINTS: &[&str] = &[
    "download",
    "tải",
    "tai game",
    "mirror",
    "direct link",
    "torrent",
    "magnet",
    "part 1",
    "part1",
    "gofile",
    "buzzheavier",
    "pixeldrain",
    "1fichier",
    "mega",
    "mediafire",
    "datanodes",
    "fuckingfast",
    "qiwi",
    "fshare",
    "google drive",
];

pub fn build_http_client() -> Result<Client> {
    Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(6))
        .build()
        .context("build reqwest client")
}

#[derive(Debug, Deserialize)]
struct WpPost {
    link: String,
    #[serde(default)]
    date_gmt: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    modified_gmt: Option<String>,
    #[serde(default)]
    modified: Option<String>,
    title: WpRendered,
    #[serde(default)]
    content: Option<WpRendered>,
    #[serde(default)]
    excerpt: Option<WpRendered>,
}

#[derive(Debug, Clone)]
pub struct ParsedDetailPage {
    pub post_title: String,
    pub latest_version: Option<String>,
    pub download_links: Vec<DownloadLink>,
    pub web_updated_at: Option<DateTime<Utc>>,
    pub web_published_at: Option<DateTime<Utc>>,
    pub detected_steam_appid: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
struct WpRendered {
    #[serde(default)]
    rendered: String,
}

pub fn build_site_search_url(site: &SiteSource, query: &str) -> String {
    let template = if site.search_url_template.trim().is_empty() {
        format!("{}/?s={{query}}", site.base_url.trim().trim_end_matches('/'))
    } else {
        site.search_url_template.clone()
    };
    template.replace("{query}", &urlencoding::encode(query))
}

/// Check a single game against its pinned/watched URLs (multi-source) or all enabled SiteSources concurrently.
pub async fn check_game_update(
    client: &Client,
    game: &GameEntry,
    sites: &[SiteSource],
) -> (UpdateStatus, Option<RemoteInfo>) {
    let enabled_sites: Vec<&SiteSource> = sites.iter().filter(|s| s.enabled).collect();
    let ignored = game.ignored_version.as_deref();

    // 1. Collect all explicit URLs to watch (primary pinned_url + multi-source watched_sources)
    let mut direct_urls: Vec<(Option<String>, String)> = Vec::new();
    if let Some(pinned_url) = game
        .pinned_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        direct_urls.push((game.pinned_site_id.clone(), pinned_url.to_string()));
    }
    for ws in &game.watched_sources {
        let u = ws.page_url.trim();
        if !u.is_empty()
            && !direct_urls
                .iter()
                .any(|(_, existing)| existing.eq_ignore_ascii_case(u))
        {
            let sid = if ws.site_id.is_empty() {
                None
            } else {
                Some(ws.site_id.clone())
            };
            direct_urls.push((sid, u.to_string()));
        }
    }

    if !direct_urls.is_empty() {
        let prev_candidates = game
            .remote
            .as_ref()
            .map(|r| r.candidates.clone())
            .unwrap_or_default();
        let mut handles = Vec::with_capacity(direct_urls.len());
        for (site_id_opt, url) in direct_urls {
            let matched_site = site_id_opt
                .as_deref()
                .and_then(|id| sites.iter().find(|s| s.id == id))
                .or_else(|| {
                    sites.iter().find(|s| {
                        !s.base_url.is_empty()
                            && url
                                .to_ascii_lowercase()
                                .starts_with(&s.base_url.to_ascii_lowercase())
                    })
                })
                .cloned();
            let c = client.clone();
            let prev_cands = prev_candidates.clone();
            handles.push(tokio::spawn(async move {
                match fetch_detail_page(&c, &url, matched_site.as_ref()).await {
                    Ok(detail) => Ok(RemoteInfo {
                        site_id: matched_site
                            .as_ref()
                            .map(|s| s.id.clone())
                            .unwrap_or_default(),
                        site_name: matched_site
                            .as_ref()
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| host_from_url(&url)),
                        page_url: url,
                        post_title: detail.post_title,
                        latest_version: detail.latest_version,
                        download_links: detail.download_links,
                        checked_at: Utc::now(),
                        candidates: prev_cands,
                        web_updated_at: detail.web_updated_at,
                        web_published_at: detail.web_published_at,
                        detected_steam_appid: detail.detected_steam_appid,
                    }),
                    Err(e) => Err(e.to_string()),
                }
            }));
        }

        let mut fetched = Vec::new();
        let mut errs = Vec::new();
        for h in handles {
            match h.await {
                Ok(Ok(info)) => fetched.push(info),
                Ok(Err(e)) => errs.push(e),
                Err(e) => errs.push(e.to_string()),
            }
        }

        if let Some(best_info) = crate::automation::pick_best_remote(fetched) {
            let status = crate::automation::resolve_status_with_ignore(
                game.effective_version(),
                best_info.latest_version.as_deref(),
                ignored,
            );
            return (status, Some(best_info));
        }
        return (
            UpdateStatus::Error(errs.join(" | ")),
            game.remote.clone(),
        );
    }

    if enabled_sites.is_empty() {
        return (
            UpdateStatus::Error("Chưa có trang web nguồn nào được bật".to_string()),
            game.remote.clone(),
        );
    }

    // 2. Search across all enabled sites concurrently
    let query = game.display_name().to_string();
    let mut handles = Vec::with_capacity(enabled_sites.len());
    for site in enabled_sites {
        let client = client.clone();
        let site_cloned = site.clone();
        let q = query.clone();
        handles.push(tokio::spawn(async move {
            search_site(&client, &site_cloned, &q).await
        }));
    }

    let mut all_candidates: Vec<(RemoteCandidate, Option<String>)> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut succeeded_sites = 0usize;

    for h in handles {
        match h.await {
            Ok(Ok(items)) => {
                succeeded_sites += 1;
                all_candidates.extend(items);
            }
            Ok(Err(e)) => errors.push(e.to_string()),
            Err(e) => errors.push(e.to_string()),
        }
    }

    all_candidates.sort_by(|a, b| {
        b.0.score
            .partial_cmp(&a.0.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Keep only genuinely relevant candidates (score >= 0.55 prevents wrong sub-series matches)
    let filtered: Vec<(RemoteCandidate, Option<String>)> = all_candidates
        .into_iter()
        .filter(|(c, _)| c.score >= 0.55)
        .take(10)
        .collect();

    let Some((best, inline_html)) = filtered.first().cloned() else {
        if !errors.is_empty() {
            let msg = if succeeded_sites > 0 {
                format!(
                    "Không tìm thấy trên các trang khả dụng; lỗi ở nguồn khác: {}",
                    errors.join(" | ")
                )
            } else {
                errors.join(" | ")
            };
            return (UpdateStatus::Error(msg), game.remote.clone());
        }
        return (UpdateStatus::NotFound, game.remote.clone());
    };

    let site_ref = sites.iter().find(|s| s.id == best.site_id);
    let candidates_list: Vec<RemoteCandidate> = filtered.into_iter().map(|(c, _)| c).collect();

    // If WordPress API already gave us full post HTML, parse directly without a 2nd HTTP request!
    let detail_result = if let Some(html) = inline_html {
        Ok(parse_detail_html_full(
            &best.title,
            &html,
            &best.page_url,
            site_ref,
            None,
        ))
    } else {
        fetch_detail_page(client, &best.page_url, site_ref).await
    };

    match detail_result {
        Ok(detail) => {
            let final_ver = detail.latest_version.or(best.detected_version);
            let status = crate::automation::resolve_status_with_ignore(
                game.effective_version(),
                final_ver.as_deref(),
                ignored,
            );
            let web_published_at = best.published_at.or(detail.web_published_at);
            let web_updated_at = pick_freshest_web_date(
                best.modified_at,
                detail.web_updated_at,
                web_published_at,
            );
            let info = RemoteInfo {
                site_id: best.site_id,
                site_name: best.site_name,
                page_url: best.page_url,
                post_title: if detail.post_title.is_empty() {
                    best.title
                } else {
                    detail.post_title
                },
                latest_version: final_ver,
                download_links: detail.download_links,
                checked_at: Utc::now(),
                candidates: candidates_list,
                web_updated_at,
                web_published_at,
                detected_steam_appid: detail.detected_steam_appid,
            };
            (status, Some(info))
        }
        Err(err) => (UpdateStatus::Error(err.to_string()), game.remote.clone()),
    }
}

/// Test a SiteSource with a sample game query (used in the "Trang web nguồn" tab).
pub async fn test_site_source(
    client: &Client,
    site: &SiteSource,
    query: &str,
) -> SiteTestResult {
    match search_site(client, site, query).await {
        Ok(mut items) => {
            items.sort_by(|a, b| {
                b.0.score
                    .partial_cmp(&a.0.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let candidates: Vec<RemoteCandidate> = items.iter().take(6).map(|(c, _)| c.clone()).collect();
            let (sample_version, sample_links) = if let Some((best, inline_html)) = items.first() {
                if let Some(html) = inline_html {
                    let (_, v, links) = parse_detail_html(&best.title, html, &best.page_url, Some(site));
                    (v.or_else(|| best.detected_version.clone()), links)
                } else if let Ok(detail) =
                    fetch_detail_page(client, &best.page_url, Some(site)).await
                {
                    (
                        detail
                            .latest_version
                            .or_else(|| best.detected_version.clone()),
                        detail.download_links,
                    )
                } else {
                    (best.detected_version.clone(), Vec::new())
                }
            } else {
                (None, Vec::new())
            };

            SiteTestResult {
                site_name: site.name.clone(),
                query: query.to_string(),
                candidates,
                sample_version,
                sample_links,
                error: None,
            }
        }
        Err(err) => SiteTestResult {
            site_name: site.name.clone(),
            query: query.to_string(),
            candidates: Vec::new(),
            sample_version: None,
            sample_links: Vec::new(),
            error: Some(err.to_string()),
        },
    }
}

/// Search one SiteSource; returns `(RemoteCandidate, Option<rendered_post_html>)`.
async fn search_site(
    client: &Client,
    site: &SiteSource,
    query: &str,
) -> Result<Vec<(RemoteCandidate, Option<String>)>> {
    match site.mode {
        SiteMode::WordPressJson => search_wordpress_json(client, site, query).await,
        SiteMode::HtmlScrape => search_html_site(client, site, query).await,
        SiteMode::RssFeed => crate::link_tools::search_rss_feed(client, site, query).await,
    }
}

async fn search_wordpress_json(
    client: &Client,
    site: &SiteSource,
    query: &str,
) -> Result<Vec<(RemoteCandidate, Option<String>)>> {
    let base = site.base_url.trim().trim_end_matches('/');
    let api_url = format!(
        "{base}/wp-json/wp/v2/posts?search={}&per_page=8&_fields=link,date_gmt,date,modified_gmt,modified,title,content,excerpt",
        urlencoding::encode(query)
    );

    let resp = client
        .get(&api_url)
        .send()
        .await
        .with_context(|| format!("Không kết nối được {}", site.name))?;

    let status = resp.status();
    if !status.is_success() {
        // Many WordPress sites disable `/wp-json/` with 401/403/404 while normal HTML search works.
        // Always fall back to standard HTML search before reporting a site block.
        return search_html_site(client, site, query).await;
    }

    let posts: Vec<WpPost> = match resp.json().await {
        Ok(p) => p,
        Err(_) => {
            // If endpoint returned HTML instead of JSON, fall back to HTML search.
            return search_html_site(client, site, query).await;
        }
    };

    let mut out = Vec::new();
    for post in posts {
        let title = strip_html_tags(&post.title.rendered);
        let score = title_similarity(query, &title);
        let version = extract_version_with_custom(&title, &site.version_regex);
        let published_at = post
            .date_gmt
            .as_deref()
            .and_then(parse_web_date)
            .or_else(|| post.date.as_deref().and_then(parse_web_date));
        let modified_at = post
            .modified_gmt
            .as_deref()
            .and_then(parse_web_date)
            .or_else(|| post.modified.as_deref().and_then(parse_web_date))
            .or(published_at);
        let html = post
            .content
            .map(|c| c.rendered)
            .filter(|h| !h.trim().is_empty())
            .or_else(|| post.excerpt.map(|e| e.rendered));

        out.push((
            RemoteCandidate {
                site_id: site.id.clone(),
                site_name: site.name.clone(),
                title,
                page_url: post.link,
                score,
                detected_version: version,
                published_at,
                modified_at,
            },
            html,
        ));
    }
    Ok(out)
}

async fn search_html_site(
    client: &Client,
    site: &SiteSource,
    query: &str,
) -> Result<Vec<(RemoteCandidate, Option<String>)>> {
    let search_url = build_site_search_url(site, query);

    let resp = client
        .get(&search_url)
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "en-US,en;q=0.9,vi;q=0.8")
        .send()
        .await
        .with_context(|| format!("Không kết nối được {}", site.name))?;

    let status = resp.status();
    let is_cf = resp.headers().contains_key("cf-mitigated")
        || resp
            .headers()
            .get("server")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.to_ascii_lowercase().contains("cloudflare"));
    if status.as_u16() == 403 || status.as_u16() == 503 {
        let reason = if is_cf {
            format!(
                "{} bật chống bot Cloudflare (HTTP {}) — bấm \"Mở tìm trên trình duyệt\" để xem trực tiếp",
                site.name,
                status.as_u16()
            )
        } else {
            format!(
                "{} từ chối truy cập tự động (HTTP {}) — bấm \"Mở tìm trên trình duyệt\" để xem trực tiếp",
                site.name,
                status.as_u16()
            )
        };
        return Err(anyhow!(reason));
    }
    if !status.is_success() {
        return Err(anyhow!("{} trả lỗi HTTP {}", site.name, status.as_u16()));
    }

    let html_body = resp.text().await.context("read search html")?;
    let base_parsed = Url::parse(&search_url)
        .or_else(|_| Url::parse(&site.base_url))
        .ok();

    Ok(parse_search_results_html(
        &html_body,
        base_parsed.as_ref(),
        site,
        query,
    ))
}

pub fn parse_search_results_html(
    html_body: &str,
    base_url: Option<&Url>,
    site: &SiteSource,
    query: &str,
) -> Vec<(RemoteCandidate, Option<String>)> {
    let doc = Html::parse_document(html_body);
    let selector_str = if site.result_selector.trim().is_empty() {
        "article h2 a, article h3 a, .post-title a, .entry-title a, h2 a, h3 a"
    } else {
        site.result_selector.trim()
    };

    let selector = Selector::parse(selector_str)
        .or_else(|_| Selector::parse("a[href]"))
        .unwrap();

    let mut seen_urls = HashSet::new();
    let mut results = Vec::new();

    for el in doc.select(&selector) {
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        let resolved = resolve_url(href, base_url);
        let Some(page_url) = resolved else {
            continue;
        };
        if !page_url.starts_with("http://") && !page_url.starts_with("https://") {
            continue;
        }
        if !seen_urls.insert(page_url.clone()) {
            continue;
        }
        let title = el
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.len() < 2 {
            continue;
        }
        let score = title_similarity(query, &title);
        let version = extract_version_with_custom(&title, &site.version_regex);

        let title_date = extract_inline_date_from_title(&title);

        results.push((
            RemoteCandidate {
                site_id: site.id.clone(),
                site_name: site.name.clone(),
                title,
                page_url,
                score,
                detected_version: version,
                published_at: title_date,
                modified_at: title_date,
            },
            None,
        ));
    }

    results
}

async fn fetch_detail_page(
    client: &Client,
    page_url: &str,
    site: Option<&SiteSource>,
) -> Result<ParsedDetailPage> {
    let resp = client
        .get(page_url)
        .send()
        .await
        .with_context(|| format!("Không mở được trang {page_url}"))?;

    let status = resp.status();
    if status.as_u16() == 403 || status.as_u16() == 503 {
        return Err(anyhow!(
            "Trang chặn truy cập (HTTP {} - có thể bật Cloudflare)",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(anyhow!("Lỗi HTTP {}", status.as_u16()));
    }

    let http_last_modified = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_web_date);

    let html_body = resp.text().await.context("read detail html")?;
    Ok(parse_detail_html_full(
        "",
        &html_body,
        page_url,
        site,
        http_last_modified,
    ))
}

pub fn parse_detail_html(
    known_title: &str,
    html_body: &str,
    page_url: &str,
    site: Option<&SiteSource>,
) -> (String, Option<String>, Vec<DownloadLink>) {
    let parsed = parse_detail_html_full(known_title, html_body, page_url, site, None);
    (
        parsed.post_title,
        parsed.latest_version,
        parsed.download_links,
    )
}

pub fn parse_detail_html_full(
    known_title: &str,
    html_body: &str,
    page_url: &str,
    site: Option<&SiteSource>,
    http_last_modified: Option<DateTime<Utc>>,
) -> ParsedDetailPage {
    let doc = Html::parse_document(html_body);
    let base_parsed = Url::parse(page_url).ok();
    let custom_regex = site.map(|s| s.version_regex.as_str()).unwrap_or("");

    // 1. Determine post title
    let mut post_title = known_title.trim().to_string();
    if post_title.is_empty() {
        for sel_str in ["h1", ".entry-title", ".post-title", "title"] {
            if let Ok(sel) = Selector::parse(sel_str) {
                if let Some(el) = doc.select(&sel).next() {
                    let t = el
                        .text()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !t.is_empty() {
                        post_title = t;
                        break;
                    }
                }
            }
        }
    }

    // 2. Extract version: configured selector -> post title -> headings/body hints
    let mut latest_version: Option<String> = None;

    if let Some(sel_str) = site
        .map(|s| s.version_selector.trim())
        .filter(|s| !s.is_empty())
    {
        if let Ok(sel) = Selector::parse(sel_str) {
            for el in doc.select(&sel) {
                let text = el.text().collect::<Vec<_>>().join(" ");
                if let Some(v) = extract_version_with_custom(&text, custom_regex) {
                    latest_version = Some(v);
                    break;
                }
            }
        }
    }

    if latest_version.is_none() && !post_title.is_empty() {
        latest_version = extract_version_with_custom(&post_title, custom_regex);
    }

    if latest_version.is_none() {
        // Scan prominent content text (first 4000 chars of article/body)
        let body_sel = Selector::parse("article, .entry-content, .post-content, main, body").unwrap();
        if let Some(el) = doc.select(&body_sel).next() {
            let text: String = el.text().collect::<Vec<_>>().join(" ");
            let snippet: String = text.chars().take(4000).collect();
            latest_version = extract_version_with_custom(&snippet, custom_regex);
        }
    }

    // 3. Extract multi-host download links
    let extra_hosts: Vec<String> = site
        .map(|s| {
            s.extra_hosts
                .split(',')
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| !h.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let download_selector_str = site
        .map(|s| s.download_selector.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("a[href]");

    let link_selector = Selector::parse(download_selector_str)
        .or_else(|_| Selector::parse("a[href]"))
        .unwrap();

    let page_host = base_parsed
        .as_ref()
        .and_then(|u| u.host_str())
        .map(|h| h.to_ascii_lowercase());

    let mut seen_links = HashSet::new();
    let mut links = Vec::new();

    for el in doc.select(&link_selector) {
        let Some(raw_href) = el.value().attr("href") else {
            continue;
        };
        let href = raw_href.trim();
        if href.is_empty()
            || href.starts_with('#')
            || href.starts_with("javascript:")
            || href.starts_with("mailto:")
        {
            continue;
        }

        let label = el
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");

        // Magnet links
        if href.starts_with("magnet:?") {
            if seen_links.insert(href.to_string()) {
                links.push(DownloadLink {
                    host: "Magnet / Torrent".to_string(),
                    label: if label.is_empty() {
                        "Magnet Link".to_string()
                    } else {
                        label
                    },
                    url: href.to_string(),
                    is_torrent: true,
                });
            }
            continue;
        }

        let Some(resolved) = resolve_url(href, base_parsed.as_ref()) else {
            continue;
        };
        let Ok(parsed) = Url::parse(&resolved) else {
            continue;
        };
        let Some(host_raw) = parsed.host_str() else {
            continue;
        };
        let host_lc = host_raw.to_ascii_lowercase();
        let path_lc = parsed.path().to_ascii_lowercase();

        // Check torrent file
        if path_lc.ends_with(".torrent") {
            if seen_links.insert(resolved.clone()) {
                links.push(DownloadLink {
                    host: "Torrent".to_string(),
                    label: if label.is_empty() {
                        "File .torrent".to_string()
                    } else {
                        label
                    },
                    url: resolved,
                    is_torrent: true,
                });
            }
            continue;
        }

        // Check direct archive/installer links
        let is_direct_file = [
            ".zip", ".rar", ".7z", ".iso", ".exe", ".msi", ".nsp", ".xci", ".tar.gz",
        ]
        .iter()
        .any(|ext| path_lc.ends_with(ext));

        // Classify known download host
        let known_host = classify_host(&host_lc, &extra_hosts);

        // If user specified a custom download_selector, accept external links or hinted links more generously
        let has_custom_dl_selector = site.is_some_and(|s| !s.download_selector.trim().is_empty());
        let is_same_site = page_host.as_deref() == Some(host_lc.as_str());
        let label_lc = label.to_ascii_lowercase();
        let text_suggests_download = DOWNLOAD_TEXT_HINTS.iter().any(|h| label_lc.contains(h));

        let should_keep = if known_host.is_some() || is_direct_file {
            true
        } else if !is_same_site && !is_social_or_noise_host(&host_lc) {
            text_suggests_download || (has_custom_dl_selector && !label.is_empty())
        } else {
            false
        };

        if !should_keep {
            continue;
        }

        if !seen_links.insert(resolved.clone()) {
            continue;
        }

        let cleaned_raw_label = label
            .trim_start_matches(|c: char| matches!(c, '•' | '·' | '-' | '–' | '»' | '>' | ' '))
            .trim()
            .to_string();

        // If the link goes through a shortlink/container (e.g. filecrypt, srnky, clksz)
        // but the button text names the real mirror host ("GOFILE", "MEDIAFIRE", "GOOGLE DRIVE"),
        // surface that host name clearly on the badge!
        let label_host = classify_host_from_label(&cleaned_raw_label);
        let host_name = match (known_host, label_host) {
            (Some(kh), Some(lh)) if kh == "Filecrypt" => lh,
            (Some(kh), _) => kh,
            (None, Some(lh)) => lh,
            (None, None) => {
                if is_direct_file {
                    "Direct Link".to_string()
                } else {
                    prettify_host(&host_lc)
                }
            }
        };

        let clean_label = if cleaned_raw_label.is_empty() || cleaned_raw_label.len() > 80 {
            format!("Tải qua {host_name}")
        } else {
            cleaned_raw_label
        };

        links.push(DownloadLink {
            host: host_name,
            label: clean_label,
            url: resolved,
            is_torrent: false,
        });
    }

    // Sort links nicely: fast/direct hosts first, then alphabetically by host
    links.sort_by(|a, b| {
        host_priority(&a.host)
            .cmp(&host_priority(&b.host))
            .then_with(|| a.host.cmp(&b.host))
            .then_with(|| a.label.cmp(&b.label))
    });

    // 4. Extract web upload / modified dates from meta tags, JSON-LD, <time>, post-meta, title/body, or Last-Modified
    let (mut web_updated_at, web_published_at) = extract_html_dates(&doc, &post_title);
    if web_updated_at.is_none() {
        web_updated_at = web_published_at.or(http_last_modified);
    }

    // 5. Extract embedded Steam AppID link (e.g. store.steampowered.com/app/<id>) from the post
    let detected_steam_appid = extract_steam_appid_from_html(&doc, html_body);

    ParsedDetailPage {
        post_title,
        latest_version,
        download_links: links,
        web_updated_at,
        web_published_at,
        detected_steam_appid,
    }
}

fn extract_steam_appid_from_html(doc: &Html, raw_html: &str) -> Option<u32> {
    static RE_STEAM_APP_URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:store\.steampowered\.com|steamdb\.info|steamcommunity\.com)/app/(\d{2,9})\b")
            .unwrap()
    });

    // Prefer links inside the main post container to avoid sidebar/related-post links.
    if let Ok(sel) = Selector::parse(
        ".post a[href], article a[href], .entry-content a[href], .post-content a[href], main a[href]",
    ) {
        for el in doc.select(&sel) {
            if let Some(href) = el.value().attr("href") {
                if let Some(cap) = RE_STEAM_APP_URL.captures(href) {
                    if let Ok(id) = cap[1].parse::<u32>() {
                        if id > 0 {
                            return Some(id);
                        }
                    }
                }
            }
        }
    }

    // Fallback: any anchor href or raw HTML text referencing store.steampowered.com/app/<id>
    if let Ok(sel) = Selector::parse("a[href]") {
        for el in doc.select(&sel) {
            if let Some(href) = el.value().attr("href") {
                if let Some(cap) = RE_STEAM_APP_URL.captures(href) {
                    if let Ok(id) = cap[1].parse::<u32>() {
                        if id > 0 {
                            return Some(id);
                        }
                    }
                }
            }
        }
    }

    RE_STEAM_APP_URL
        .captures(raw_html)
        .and_then(|c| c[1].parse::<u32>().ok())
        .filter(|&id| id > 0)
}

fn pick_freshest_web_date(
    api_modified: Option<DateTime<Utc>>,
    html_updated: Option<DateTime<Utc>>,
    published: Option<DateTime<Utc>>,
) -> Option<DateTime<Utc>> {
    match (api_modified, html_updated) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => published,
    }
}

/// Parse web/feed/HTML date strings into UTC `DateTime`.
/// Supports RFC 3339, WordPress GMT timestamps, RFC 2822 / HTTP Last-Modified,
/// ISO `YYYY-MM-DD`, European `DD.MM.YYYY` / `DD/MM/YYYY`, and English month names.
pub fn parse_web_date(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return sanity_checked_utc(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return sanity_checked_utc(dt.with_timezone(&Utc));
    }
    // WordPress `date_gmt` / `modified_gmt` often omits trailing `Z` (e.g. `2026-11-28T07:12:00`).
    if trimmed.contains('T') && !trimmed.ends_with('Z') && !trimmed.contains('+') {
        let with_z = format!("{trimmed}Z");
        if let Ok(dt) = DateTime::parse_from_rfc3339(&with_z) {
            return sanity_checked_utc(dt.with_timezone(&Utc));
        }
    }
    // Normalize internal whitespace & English ordinal suffixes (e.g. "Nov  21st, 2026" -> "Nov 21, 2026")
    static RE_ORDINAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(\d{1,2})(?:st|nd|rd|th)\b").unwrap());
    let collapsed: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let norm = RE_ORDINAL.replace_all(&collapsed, "$1");
    let norm_ref = norm.as_ref();

    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(norm_ref, fmt) {
            return sanity_checked_utc(Utc.from_utc_datetime(&ndt));
        }
    }
    for fmt in [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%d.%m.%Y",
        "%d/%m/%Y",
        "%d-%m-%Y",
        "%B %d, %Y",
        "%b %d, %Y",
        "%B %e, %Y",
        "%b %e, %Y",
        "%B %d %Y",
        "%b %d %Y",
        "%d %B %Y",
        "%d %b %Y",
        "%d %B, %Y",
        "%d %b, %Y",
        "%e %B %Y",
        "%e %b %Y",
        "%e %B, %Y",
        "%e %b, %Y",
    ] {
        if let Ok(nd) = NaiveDate::parse_from_str(norm_ref, fmt) {
            let ndt = nd.and_hms_opt(12, 0, 0)?;
            return sanity_checked_utc(Utc.from_utc_datetime(&ndt));
        }
    }
    None
}

fn sanity_checked_utc(dt: DateTime<Utc>) -> Option<DateTime<Utc>> {
    use chrono::Datelike as _;
    let year = dt.year();
    if (2000..=2100).contains(&year) {
        Some(dt)
    } else {
        None
    }
}

fn extract_inline_date_from_title(title: &str) -> Option<DateTime<Utc>> {
    static RE_PAREN_DMY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\((\d{1,2}[./-]\d{1,2}[./-](?:20\d{2}))\)").unwrap());
    static RE_PAREN_YMD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\(((?:20\d{2})[./-]\d{1,2}[./-]\d{1,2})\)").unwrap());
    static RE_TRAIL_DMY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[\s\-–|])(\d{2}[./]\d{2}[./](?:20\d{2}))(?:\s|$|\))").unwrap());

    if let Some(cap) = RE_PAREN_YMD.captures(title) {
        if let Some(dt) = parse_web_date(&cap[1].replace('.', "-")) {
            return Some(dt);
        }
    }
    if let Some(cap) = RE_PAREN_DMY.captures(title) {
        if let Some(dt) = parse_web_date(&cap[1]) {
            return Some(dt);
        }
    }
    if let Some(cap) = RE_TRAIL_DMY.captures(title) {
        if let Some(dt) = parse_web_date(&cap[1]) {
            return Some(dt);
        }
    }
    None
}

fn extract_labeled_update_date(text: &str) -> Option<DateTime<Utc>> {
    // Matches upload / update / post timestamps like:
    // "Posted November 21, 2026", "Posted on Jan 22, 2026",
    // "Updated to version 18.4 (05.12.2024)", "Updated to v0.8.109 on 15/11/2026",
    // "Last updated: 2026-11-20", "Uploaded 20 Nov 2026".
    // Intentionally excludes "Release Date:" (which is the game's original launch date, not web upload date).
    static RE_LABELED_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:updated(?:\s+to)?|last\s+updated|re-?uploaded|uploaded(?:\s+on)?|update\s+date|date\s+updated|posted(?:\s+on)?|published(?:\s+on)?|added(?:\s+on)?)\s*[:\-–]?\s*(?:(?:v|ver\.?|version|build|update|patch)\s*[\d.a-z-]+\s*)?(?:on\s+|[\(\[\-–:]\s*)?((?:20\d{2})[-./]\d{1,2}[-./]\d{1,2}|\d{1,2}[./-]\d{1,2}[./-](?:20\d{2})|(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\s+\d{1,2}(?:st|nd|rd|th)?,?\s+20\d{2}|\d{1,2}(?:st|nd|rd|th)?\s+(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?),?\s+20\d{2})",
        )
        .unwrap()
    });

    let mut latest: Option<DateTime<Utc>> = None;
    for cap in RE_LABELED_DATE.captures_iter(text) {
        if let Some(dt) = parse_web_date(&cap[1]) {
            if latest.is_none_or(|prev| dt > prev) {
                latest = Some(dt);
            }
        }
    }
    latest
}

fn extract_any_date_in_snippet(text: &str) -> Option<DateTime<Utc>> {
    static RE_ANY_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)((?:20\d{2})[-./]\d{1,2}[-./]\d{1,2}|\d{1,2}[./-]\d{1,2}[./-](?:20\d{2})|(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\s+\d{1,2}(?:st|nd|rd|th)?,?\s+20\d{2}|\d{1,2}(?:st|nd|rd|th)?\s+(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|Jun(?:e)?|Jul(?:y)?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?),?\s+20\d{2})",
        )
        .unwrap()
    });

    RE_ANY_DATE
        .captures(text)
        .and_then(|cap| parse_web_date(&cap[1]))
}

fn collect_jsonld_dates(
    val: &serde_json::Value,
    modified: &mut Option<DateTime<Utc>>,
    published: &mut Option<DateTime<Utc>>,
) {
    match val {
        serde_json::Value::Object(map) => {
            if modified.is_none() {
                if let Some(s) = map.get("dateModified").and_then(|v| v.as_str()) {
                    *modified = parse_web_date(s);
                }
            }
            if published.is_none() {
                if let Some(s) = map.get("datePublished").and_then(|v| v.as_str()) {
                    *published = parse_web_date(s);
                }
            }
            for child in map.values() {
                if child.is_object() || child.is_array() {
                    collect_jsonld_dates(child, modified, published);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for child in arr {
                collect_jsonld_dates(child, modified, published);
            }
        }
        _ => {}
    }
}

fn extract_html_dates(
    doc: &Html,
    post_title: &str,
) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
    let mut modified: Option<DateTime<Utc>> = None;
    let mut published: Option<DateTime<Utc>> = None;

    // 1. OpenGraph / Article meta tags
    for sel_str in [
        r#"meta[property="article:modified_time"]"#,
        r#"meta[property="og:updated_time"]"#,
        r#"meta[name="last-modified"]"#,
    ] {
        if modified.is_some() {
            break;
        }
        if let Ok(sel) = Selector::parse(sel_str) {
            for el in doc.select(&sel) {
                if let Some(dt) = el.value().attr("content").and_then(parse_web_date) {
                    modified = Some(dt);
                    break;
                }
            }
        }
    }

    for sel_str in [
        r#"meta[property="article:published_time"]"#,
        r#"meta[name="pubdate"]"#,
        r#"meta[name="date"]"#,
    ] {
        if published.is_some() {
            break;
        }
        if let Ok(sel) = Selector::parse(sel_str) {
            for el in doc.select(&sel) {
                if let Some(dt) = el.value().attr("content").and_then(parse_web_date) {
                    published = Some(dt);
                    break;
                }
            }
        }
    }

    // 2. JSON-LD structured data (Yoast SEO, RankMath, Schema.org)
    if modified.is_none() || published.is_none() {
        if let Ok(sel) = Selector::parse(r#"script[type="application/ld+json"]"#) {
            for el in doc.select(&sel) {
                let raw: String = el.text().collect();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) {
                    collect_jsonld_dates(&val, &mut modified, &mut published);
                }
            }
        }
    }

    // 3. Semantic <time> & common post-date / post-meta selectors
    if modified.is_none() {
        for sel_str in ["time.updated[datetime]", "time[itemprop='dateModified'][datetime]"] {
            if let Ok(sel) = Selector::parse(sel_str) {
                if let Some(el) = doc.select(&sel).next() {
                    if let Some(dt) = el.value().attr("datetime").and_then(parse_web_date) {
                        modified = Some(dt);
                        break;
                    }
                }
            }
        }
    }
    if published.is_none() {
        for sel_str in [
            "time.published[datetime]",
            "time.entry-date[datetime]",
            "time[itemprop='datePublished'][datetime]",
            "time[datetime]",
            "time",
        ] {
            if let Ok(sel) = Selector::parse(sel_str) {
                if let Some(el) = doc.select(&sel).next() {
                    let dt = el
                        .value()
                        .attr("datetime")
                        .and_then(parse_web_date)
                        .or_else(|| {
                            let txt: String = el.text().collect::<Vec<_>>().join(" ");
                            parse_web_date(&txt).or_else(|| extract_any_date_in_snippet(&txt))
                        });
                    if let Some(dt) = dt {
                        published = Some(dt);
                        break;
                    }
                }
            }
        }
    }

    // 3b. Classic WordPress / custom theme post-meta blocks (e.g. SkidrowReloaded `<div class="meta">Posted November 21, 2026 in ...</div>`)
    if published.is_none() || modified.is_none() {
        for sel_str in [
            ".post .meta",
            ".meta",
            ".post-meta",
            ".entry-meta",
            ".post-date",
            ".entry-date",
            ".posted-on",
            ".meta-date",
            ".post-info",
            ".article-meta",
        ] {
            if let Ok(sel) = Selector::parse(sel_str) {
                for el in doc.select(&sel).take(4) {
                    let txt: String = el.text().collect::<Vec<_>>().join(" ");
                    let snippet: String = txt.chars().take(240).collect();
                    if let Some(dt) = extract_labeled_update_date(&snippet)
                        .or_else(|| extract_any_date_in_snippet(&snippet))
                    {
                        if published.is_none() {
                            published = Some(dt);
                        }
                        if modified.is_none_or(|m| dt > m) {
                            modified = Some(dt);
                        }
                        break;
                    }
                }
            }
            if published.is_some() {
                break;
            }
        }
    }

    // 4. Inline date inside title (ElAmigos `(18.11.2026)`) or explicit "Posted / Updated: ..." line in article text
    let title_date = extract_inline_date_from_title(post_title);
    let body_update_date = if let Ok(body_sel) =
        Selector::parse(".post, article, .entry-content, .post-content, .entry, main, body")
    {
        doc.select(&body_sel).next().and_then(|el| {
            let text: String = el.text().collect::<Vec<_>>().join(" ");
            let snippet: String = text.chars().take(5000).collect();
            extract_labeled_update_date(&snippet)
        })
    } else {
        None
    };

    if let Some(td) = title_date {
        if modified.is_none_or(|m| td > m) {
            modified = Some(td);
        }
        if published.is_none() {
            published = Some(td);
        }
    }
    if let Some(bd) = body_update_date {
        if modified.is_none_or(|m| bd > m) {
            modified = Some(bd);
        }
    }

    (modified.or(published), published.or(modified))
}

pub fn compute_update_status(local: Option<&str>, remote: Option<&str>) -> UpdateStatus {
    match (local, remote) {
        (Some(l), Some(r)) => match compare_versions(l, r) {
            VersionCompare::RemoteNewer => UpdateStatus::UpdateAvailable,
            VersionCompare::SameOrLocalNewer => UpdateStatus::UpToDate,
            VersionCompare::Incomparable => UpdateStatus::NeedsReview,
        },
        (None, Some(_)) => UpdateStatus::NeedsReview,
        (_, None) => UpdateStatus::NeedsReview,
    }
}

fn classify_host_from_label(label: &str) -> Option<String> {
    let lc = label.to_ascii_lowercase();
    const LABEL_HOSTS: &[(&str, &str)] = &[
        ("gofile", "Gofile"),
        ("buzzheavier", "Buzzheavier"),
        ("fuckingfast", "FuckingFast"),
        ("pixeldrain", "Pixeldrain"),
        ("datanodes", "DataNodes"),
        ("google drive", "Google Drive"),
        ("gdrive", "Google Drive"),
        ("mediafire", "MediaFire"),
        ("1fichier", "1Fichier"),
        ("mega.nz", "MEGA"),
        ("megaup", "MegaUp"),
        ("mega", "MEGA"),
        ("qiwi", "Qiwi"),
        ("vikingfile", "VikingFile"),
        ("rapidgator", "Rapidgator"),
        ("katfile", "KatFile"),
        ("fshare", "Fshare"),
        ("torrent", "Torrent"),
        ("magnet", "Magnet / Torrent"),
    ];
    for (needle, display) in LABEL_HOSTS {
        if lc.contains(needle) {
            return Some((*display).to_string());
        }
    }
    None
}

fn classify_host(host_lc: &str, extra_hosts: &[String]) -> Option<String> {
    for (domain, display) in KNOWN_DOWNLOAD_HOSTS {
        if host_lc == *domain || host_lc.ends_with(&format!(".{domain}")) {
            return Some((*display).to_string());
        }
    }
    for extra in extra_hosts {
        if host_lc == extra.as_str() || host_lc.ends_with(&format!(".{extra}")) {
            return Some(prettify_host(extra));
        }
    }
    None
}

fn is_social_or_noise_host(host: &str) -> bool {
    const NOISE: &[&str] = &[
        "facebook.com",
        "twitter.com",
        "x.com",
        "instagram.com",
        "youtube.com",
        "youtu.be",
        "discord.gg",
        "discord.com",
        "reddit.com",
        "t.me",
        "telegram.me",
        "steampowered.com",
        "store.steampowered.com",
        "epicgames.com",
        "gog.com",
        "patreon.com",
        "ko-fi.com",
        "paypal.com",
        "wikipedia.org",
        "wordpress.org",
        "gravatar.com",
        "w3.org",
        "fonts.googleapis.com",
    ];
    NOISE
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn host_priority(host: &str) -> u8 {
    match host {
        "Gofile" => 1,
        "Buzzheavier" => 2,
        "FuckingFast" => 3,
        "Pixeldrain" => 4,
        "DataNodes" => 5,
        "MEGA" => 6,
        "Google Drive" => 7,
        "1Fichier" => 8,
        "MediaFire" => 9,
        "Direct Link" => 10,
        "Magnet / Torrent" | "Torrent" => 11,
        _ => 20,
    }
}

fn prettify_host(host: &str) -> String {
    let trimmed = host.strip_prefix("www.").unwrap_or(host);
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
        None => "Mirror".to_string(),
    }
}

fn host_from_url(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(prettify_host))
        .unwrap_or_else(|| "Trang web".to_string())
}

fn resolve_url(href: &str, base: Option<&Url>) -> Option<String> {
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    base?.join(href).ok().map(|u| u.to_string())
}

fn strip_html_tags(input: &str) -> String {
    let frag = Html::parse_fragment(input);
    frag.root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_version_and_multi_host_links_from_html() {
        let html = r#"
            <html><body>
            <article>
                <h1 class="entry-title">Hades II v0.92500 Free Download</h1>
                <div class="entry-content">
                    <p>Updated to version 0.92500 (Build 16999111).</p>
                    <a href="https://gofile.io/d/abc123">Gofile (Fast)</a>
                    <a href="https://buzzheavier.com/xyz789">Buzzheavier Mirror</a>
                    <a href="https://pixeldrain.com/u/99999">Pixeldrain</a>
                    <a href="magnet:?xt=urn:btih:1234567890abcdef">Magnet Torrent</a>
                    <a href="https://twitter.com/someaccount">Follow us</a>
                </div>
            </article>
            </body></html>
        "#;

        let (title, ver, links) = parse_detail_html(
            "",
            html,
            "https://example-games.com/hades-ii/",
            None,
        );

        assert!(title.contains("Hades II"));
        assert_eq!(ver.as_deref(), Some("v0.92500"));
        assert_eq!(links.len(), 4);
        assert_eq!(links[0].host, "Gofile");
        assert_eq!(links[1].host, "Buzzheavier");
        assert_eq!(links[2].host, "Pixeldrain");
        assert_eq!(links[3].host, "Magnet / Torrent");
        assert!(links[3].is_torrent);
    }

    #[test]
    fn extracts_web_upload_dates_from_meta_jsonld_and_inline_text() {
        let html_meta = r#"
            <html><head>
                <meta property="article:published_time" content="2025-05-10T10:00:00+00:00" />
                <meta property="article:modified_time" content="2026-11-18T14:30:00+00:00" />
            </head><body><h1>Stellaris v4.5.2</h1></body></html>
        "#;
        let parsed = parse_detail_html_full("", html_meta, "https://example.com/stellaris/", None, None);
        assert_eq!(
            parsed.web_updated_at.unwrap().format("%Y-%m-%d").to_string(),
            "2026-11-18"
        );
        assert_eq!(
            parsed.web_published_at.unwrap().format("%Y-%m-%d").to_string(),
            "2025-05-10"
        );

        let html_elamigos = r#"
            <html><body>
                <h1>Manor Lords v0.8.109 (14.11.2026) ElAmigos</h1>
                <article><p>Updated to v0.8.109 on 15/11/2026.</p></article>
            </body></html>
        "#;
        let parsed2 = parse_detail_html_full("", html_elamigos, "https://elamigos.site/data/Manor_Lords.html", None, None);
        assert_eq!(
            parsed2.web_updated_at.unwrap().format("%Y-%m-%d").to_string(),
            "2026-11-15"
        );
        assert_eq!(
            parsed2.web_published_at.unwrap().format("%Y-%m-%d").to_string(),
            "2026-11-14"
        );

        // SkidrowReloaded classic WordPress theme: no meta/time tags, only `<div class="meta">Posted ...</div>`
        // + embedded Steam Store link and a Release Date in body that should NOT overwrite upload date.
        let html_skidrow = r#"
            <html><body>
            <div class="post">
                <h2>Against the Storm v1.11.5-P2P</h2>
                <div class="meta">
                    Posted November 21, 2026 in <a href="https://www.skidrowreloaded.com/category/pc-games/">PC GAMES</a>
                </div>
                <p>Release Date: 8 Dec, 2023</p>
                <p><a href="https://store.steampowered.com/app/1336490/Against_the_Storm/">Steam</a></p>
            </div>
            </body></html>
        "#;
        let parsed3 = parse_detail_html_full(
            "",
            html_skidrow,
            "https://www.skidrowreloaded.com/against-the-storm-v1-11-5-p2p/",
            None,
            None,
        );
        assert_eq!(
            parsed3.web_updated_at.unwrap().format("%Y-%m-%d").to_string(),
            "2026-11-21"
        );
        assert_eq!(parsed3.detected_steam_appid, Some(1336490));
    }
}
