#![allow(dead_code)]

use crate::models::{DownloadLink, HostPreferences, RemoteCandidate, SiteSource};
use crate::scraper_engine::parse_detail_html;
use crate::version::{extract_version_with_custom, title_similarity};
use anyhow::{Context, Result, anyhow};
use reqwest::header::RANGE;
use reqwest::{Client, StatusCode};
use roxmltree::{Document, Node};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use url::Url;

/// All major download hosts shown as toggle chips in the Host Rules UI.
pub const COMMON_ALL_HOSTS: &[&str] = &[
    "Gofile",
    "Buzzheavier",
    "FuckingFast",
    "Pixeldrain",
    "DataNodes",
    "MEGA",
    "Google Drive",
    "1Fichier",
    "MediaFire",
    "VikingFile",
    "MultiUp",
    "NitroFlare",
    "Rapidgator",
    "Turbobit",
    "Hitfile",
    "KatFile",
    "Filecrypt",
    "Magnet / Torrent",
    "Torrent",
    "Direct Link",
];

/// Filter out hidden hosts (case-insensitive) and sort remaining links by `prefs.preferred_order`,
/// keeping unlisted hosts afterwards while preserving relative order on ties.
pub fn apply_host_preferences(
    links: &[DownloadLink],
    prefs: &HostPreferences,
) -> Vec<DownloadLink> {
    let mut filtered: Vec<(usize, DownloadLink)> = links
        .iter()
        .enumerate()
        .filter(|(_, link)| {
            let host = link.host.trim();
            !prefs.hidden_hosts.iter().any(|hidden| {
                let h = hidden.trim();
                !h.is_empty() && h.eq_ignore_ascii_case(host)
            })
        })
        .map(|(idx, link)| (idx, link.clone()))
        .collect();

    filtered.sort_by(|(idx_a, a), (idx_b, b)| {
        let rank_a = preferred_host_rank(&a.host, &prefs.preferred_order);
        let rank_b = preferred_host_rank(&b.host, &prefs.preferred_order);
        rank_a.cmp(&rank_b).then_with(|| idx_a.cmp(idx_b))
    });

    filtered.into_iter().map(|(_, link)| link).collect()
}

fn preferred_host_rank(host: &str, preferred_order: &[String]) -> usize {
    let target = host.trim();
    preferred_order
        .iter()
        .position(|item| {
            let candidate = item.trim();
            !candidate.is_empty() && candidate.eq_ignore_ascii_case(target)
        })
        .unwrap_or(usize::MAX)
}

/// Join download link URLs with `\n` for batch pasting into JDownloader / IDM.
pub fn format_copy_all_links(links: &[DownloadLink]) -> String {
    links
        .iter()
        .map(|l| l.url.trim())
        .filter(|u| !u.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Open a download URL using the configured external downloader command (if non-empty),
/// or fall back to the OS default handler via `open::that`.
pub fn open_with_downloader(url: &str, prefs: &HostPreferences) -> Result<()> {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        return Err(anyhow!("URL tải xuống trống"));
    }

    let cmd_template = prefs.external_downloader_cmd.trim();
    if cmd_template.is_empty() {
        open::that(trimmed_url)
            .with_context(|| format!("Không mở được liên kết trên trình duyệt: {trimmed_url}"))?;
        return Ok(());
    }

    let (exe, args) = parse_downloader_command(cmd_template, trimmed_url)?;
    Command::new(&exe)
        .args(&args)
        .spawn()
        .with_context(|| format!("Không chạy được trình tải ngoài: {exe}"))?;
    Ok(())
}

/// Parse an external downloader command template into `(executable, args)`,
/// preserving Windows backslashes in quoted paths and substituting `{url}`.
fn parse_downloader_command(template: &str, url: &str) -> Result<(String, Vec<String>)> {
    let raw_tokens = split_command_tokens(template);
    if raw_tokens.is_empty() {
        return Err(anyhow!("Lệnh trình tải ngoài không hợp lệ"));
    }

    let mut substituted_any = false;
    let tokens: Vec<String> = raw_tokens
        .into_iter()
        .map(|tok| {
            if tok.contains("{url}") {
                substituted_any = true;
                tok.replace("{url}", url)
            } else {
                tok
            }
        })
        .collect();

    let exe = tokens[0].clone();
    let mut args = tokens[1..].to_vec();
    if !substituted_any {
        args.push(url.to_string());
    }
    Ok((exe, args))
}

fn split_command_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_double_quotes = false;
    let mut in_single_quotes = false;
    let mut token_started = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_double_quotes {
            match ch {
                '\\' if chars.peek() == Some(&'"') => {
                    chars.next();
                    current.push('"');
                }
                '"' => {
                    in_double_quotes = false;
                }
                _ => current.push(ch),
            }
        } else if in_single_quotes {
            if ch == '\'' {
                in_single_quotes = false;
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '"' => {
                    in_double_quotes = true;
                    token_started = true;
                }
                '\'' if !token_started => {
                    in_single_quotes = true;
                    token_started = true;
                }
                c if c.is_whitespace() => {
                    if token_started {
                        tokens.push(std::mem::take(&mut current));
                        token_started = false;
                    }
                }
                _ => {
                    current.push(ch);
                    token_started = true;
                }
            }
        }
    }

    if token_started {
        tokens.push(current);
    }

    tokens
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkHealth {
    Checking,
    Alive,
    Dead(String),
    Unknown,
}

fn classify_health_status(status: StatusCode) -> LinkHealth {
    let code = status.as_u16();
    if status.is_success() || status.is_redirection() {
        LinkHealth::Alive
    } else if code == 404 || code == 410 {
        LinkHealth::Dead("404/410 Không tồn tại".to_string())
    } else if code == 403 || code == 503 {
        // Never attempt CAPTCHA / Cloudflare bypass; treat 403/503 as Unknown.
        LinkHealth::Unknown
    } else if status.is_server_error() {
        LinkHealth::Dead("Lỗi server 5xx".to_string())
    } else {
        LinkHealth::Unknown
    }
}

/// Check HTTP reachability of a single download link.
/// Magnet / non-HTTP links return `LinkHealth::Unknown`.
pub async fn check_single_link_health(client: &Client, url: &str) -> LinkHealth {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || lower.starts_with("magnet:")
        || (!lower.starts_with("http://") && !lower.starts_with("https://"))
    {
        return LinkHealth::Unknown;
    }

    let timeout = Duration::from_secs(6);
    let head_resp = match client.head(trimmed).timeout(timeout).send().await {
        Ok(resp) => resp,
        Err(_) => return LinkHealth::Unknown,
    };

    let head_status = head_resp.status();
    let is_cf_mitigated = head_resp.headers().contains_key("cf-mitigated");
    if is_cf_mitigated && (head_status.as_u16() == 403 || head_status.as_u16() == 503) {
        return LinkHealth::Unknown;
    }

    if head_status == StatusCode::METHOD_NOT_ALLOWED || head_status == StatusCode::FORBIDDEN {
        // Some file hosts disallow HEAD; probe with a lightweight 1-byte Range GET.
        match client
            .get(trimmed)
            .header(RANGE, "bytes=0-0")
            .timeout(timeout)
            .send()
            .await
        {
            Ok(get_resp) => classify_health_status(get_resp.status()),
            Err(_) => LinkHealth::Unknown,
        }
    } else {
        classify_health_status(head_status)
    }
}

/// Check health of multiple links concurrently (bounded to 6 simultaneous requests).
pub async fn check_links_health_batch(
    client: &Client,
    urls: Vec<String>,
) -> HashMap<String, LinkHealth> {
    let mut unique_urls = Vec::new();
    let mut seen = HashSet::new();
    for u in urls {
        if seen.insert(u.clone()) {
            unique_urls.push(u);
        }
    }

    let semaphore = Arc::new(Semaphore::new(6));
    let mut handles = Vec::with_capacity(unique_urls.len());

    for url in unique_urls {
        let client_cloned = client.clone();
        let sem = Arc::clone(&semaphore);
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            let health = check_single_link_health(&client_cloned, &url).await;
            (url, health)
        }));
    }

    let mut results = HashMap::with_capacity(handles.len());
    for handle in handles {
        if let Ok((url, health)) = handle.await {
            results.insert(url, health);
        }
    }
    results
}

fn looks_like_feed_url(url: &str) -> bool {
    let lc = url.trim().to_ascii_lowercase();
    lc.ends_with(".xml")
        || lc.ends_with(".rss")
        || lc.ends_with(".atom")
        || lc.ends_with("/feed")
        || lc.ends_with("/feed/")
        || lc.contains("/feed?")
        || lc.ends_with("/rss")
        || lc.ends_with("/rss/")
}

fn build_rss_feed_url(site: &SiteSource, query: &str) -> String {
    let encoded_query = urlencoding::encode(query);
    let template = site.search_url_template.trim();
    if template.contains("{query}") {
        return template.replace("{query}", &encoded_query);
    }
    if !template.is_empty() && looks_like_feed_url(template) {
        return template.to_string();
    }

    let base = site.base_url.trim();
    if looks_like_feed_url(base) {
        return base.to_string();
    }

    format!("{}/feed/?s={}", base.trim_end_matches('/'), encoded_query)
}

/// Fetch and parse an RSS 2.0 or Atom XML feed for a given site and game query.
pub async fn search_rss_feed(
    client: &Client,
    site: &SiteSource,
    query: &str,
) -> Result<Vec<(RemoteCandidate, Option<String>)>> {
    let feed_url = build_rss_feed_url(site, query);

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
    if status.as_u16() == 403 || status.as_u16() == 503 {
        return Err(anyhow!(
            "{} chặn truy cập RSS feed (HTTP {})",
            site.name,
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(anyhow!(
            "{} trả lỗi RSS HTTP {}",
            site.name,
            status.as_u16()
        ));
    }

    let xml = resp.text().await.context("read rss/atom xml")?;
    parse_rss_or_atom_xml(&xml, site, query)
}

/// Parse RSS 2.0 (`<item>`) or Atom (`<entry>`) XML into ranked `RemoteCandidate`s
/// with optional inline HTML content/description.
pub fn parse_rss_or_atom_xml(
    xml: &str,
    site: &SiteSource,
    query: &str,
) -> Result<Vec<(RemoteCandidate, Option<String>)>> {
    let cleaned_xml = xml.trim_start_matches('\u{feff}').trim();
    let doc = Document::parse(cleaned_xml)
        .context("Không phân tích được XML của RSS / Atom feed")?;

    let base_parsed = Url::parse(site.base_url.trim())
        .or_else(|_| Url::parse(site.search_url_template.trim()))
        .ok();

    let mut seen_urls = HashSet::new();
    let mut results = Vec::new();

    let is_atom = doc.root_element().tag_name().name().eq_ignore_ascii_case("feed");

    if is_atom {
        for entry in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("entry"))
        {
            let title = first_child_by_name(entry, "title")
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .unwrap_or_default();
            let raw_link = extract_atom_link(entry);
            let inline_html = first_child_by_name(entry, "content")
                .and_then(|n| extract_html_payload(n, cleaned_xml))
                .or_else(|| {
                    first_child_by_name(entry, "summary")
                        .and_then(|n| extract_html_payload(n, cleaned_xml))
                });

            let published_at = first_child_by_name(entry, "published")
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .and_then(|s| crate::scraper_engine::parse_web_date(&s));
            let modified_at = first_child_by_name(entry, "updated")
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .and_then(|s| crate::scraper_engine::parse_web_date(&s))
                .or(published_at);

            push_feed_candidate(
                &mut results,
                &mut seen_urls,
                title,
                raw_link,
                inline_html,
                published_at,
                modified_at,
                base_parsed.as_ref(),
                site,
                query,
            );
        }
    } else {
        for item in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("item"))
        {
            let title = first_child_by_name(item, "title")
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .unwrap_or_default();
            let raw_link = extract_rss_link(item);
            let inline_html = first_child_by_name(item, "encoded")
                .and_then(|n| extract_html_payload(n, cleaned_xml))
                .or_else(|| {
                    first_child_by_name(item, "description")
                        .and_then(|n| extract_html_payload(n, cleaned_xml))
                });

            let published_at = first_child_by_name(item, "pubDate")
                .or_else(|| first_child_by_name(item, "date"))
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .and_then(|s| crate::scraper_engine::parse_web_date(&s));
            let modified_at = first_child_by_name(item, "updated")
                .map(|n| normalize_whitespace(&collect_text_content(n)))
                .and_then(|s| crate::scraper_engine::parse_web_date(&s))
                .or(published_at);

            push_feed_candidate(
                &mut results,
                &mut seen_urls,
                title,
                raw_link,
                inline_html,
                published_at,
                modified_at,
                base_parsed.as_ref(),
                site,
                query,
            );
        }
    }

    results.sort_by(|a, b| {
        b.0.score
            .partial_cmp(&a.0.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(results)
}

#[allow(clippy::too_many_arguments)]
fn push_feed_candidate(
    results: &mut Vec<(RemoteCandidate, Option<String>)>,
    seen_urls: &mut HashSet<String>,
    title: String,
    raw_link: Option<String>,
    inline_html: Option<String>,
    published_at: Option<chrono::DateTime<chrono::Utc>>,
    modified_at: Option<chrono::DateTime<chrono::Utc>>,
    base_url: Option<&Url>,
    site: &SiteSource,
    query: &str,
) {
    if title.is_empty() {
        return;
    }
    let Some(link_str) = raw_link else {
        return;
    };
    let Some(page_url) = resolve_feed_url(&link_str, base_url) else {
        return;
    };
    if !seen_urls.insert(page_url.clone()) {
        return;
    }

    let score = title_similarity(query, &title);
    let mut detected_version = extract_version_with_custom(&title, &site.version_regex);
    if detected_version.is_none() {
        if let Some(html) = inline_html.as_deref() {
            let (_, parsed_ver, _) = parse_detail_html(&title, html, &page_url, Some(site));
            detected_version = parsed_ver;
        }
    }

    results.push((
        RemoteCandidate {
            site_id: site.id.clone(),
            site_name: site.name.clone(),
            title,
            page_url,
            score,
            detected_version,
            published_at,
            modified_at,
        },
        inline_html,
    ));
}

fn first_child_by_name<'a, 'input>(
    parent: Node<'a, 'input>,
    local_name: &str,
) -> Option<Node<'a, 'input>> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(local_name))
}

fn collect_text_content(node: Node<'_, '_>) -> String {
    let mut direct = String::new();
    for child in node.children() {
        if child.is_text() {
            if let Some(t) = child.text() {
                direct.push_str(t);
            }
        }
    }
    if !direct.trim().is_empty() {
        return direct;
    }

    let mut nested = String::new();
    for desc in node.descendants() {
        if desc.is_text() {
            if let Some(t) = desc.text() {
                nested.push_str(t);
            }
        }
    }
    nested
}

fn extract_html_payload(node: Node<'_, '_>, raw_xml: &str) -> Option<String> {
    let has_child_elements = node.children().any(|c| c.is_element());
    if has_child_elements {
        let first = node.children().find(|c| c.is_element())?;
        let last = node.children().filter(|c| c.is_element()).last()?;
        let start = first.range().start;
        let end = last.range().end;
        if start < end && end <= raw_xml.len() {
            let slice = raw_xml[start..end].trim();
            if !slice.is_empty() {
                return Some(slice.to_string());
            }
        }
    }

    let mut text = String::new();
    for child in node.children() {
        if child.is_text() {
            if let Some(t) = child.text() {
                text.push_str(t);
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_rss_link(item: Node<'_, '_>) -> Option<String> {
    for child in item.children().filter(|n| n.is_element()) {
        if child.tag_name().name().eq_ignore_ascii_case("link") {
            let text = collect_text_content(child);
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
            if let Some(href) = child.attribute("href").map(str::trim).filter(|s| !s.is_empty()) {
                return Some(href.to_string());
            }
        }
    }
    if let Some(guid) = first_child_by_name(item, "guid") {
        let text = collect_text_content(guid);
        let trimmed = text.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_atom_link(entry: Node<'_, '_>) -> Option<String> {
    let mut fallback: Option<String> = None;
    for child in entry.children().filter(|n| n.is_element()) {
        if child.tag_name().name().eq_ignore_ascii_case("link") {
            let href = child
                .attribute("href")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    let t = collect_text_content(child);
                    let trimmed = t.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                });
            let Some(href_val) = href else {
                continue;
            };
            let rel = child.attribute("rel").map(str::trim);
            if rel.is_none() || rel.is_some_and(|r| r.eq_ignore_ascii_case("alternate")) {
                return Some(href_val);
            }
            if fallback.is_none() {
                fallback = Some(href_val);
            }
        }
    }
    fallback.or_else(|| {
        first_child_by_name(entry, "id").and_then(|id| {
            let t = collect_text_content(id);
            let trimmed = t.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
    })
}

fn resolve_feed_url(href: &str, base: Option<&Url>) -> Option<String> {
    let trimmed = href.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    base?.join(trimmed).ok().map(|u| u.to_string())
}

fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Deserialize)]
struct SitesEnvelope {
    sites: Vec<SiteSource>,
}

/// Export site profiles to a pretty-printed JSON file; returns the number of exported sites.
pub fn export_sites_to_file(sites: &[SiteSource], path: &Path) -> Result<usize> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
        }
    }

    let json = serde_json::to_string_pretty(sites).context("serialize site profiles")?;
    fs::write(path, json).with_context(|| format!("Không ghi được file {}", path.display()))?;
    Ok(sites.len())
}

/// Import site profiles from a JSON file (supports either a raw JSON array or `{ "sites": [...] }`).
pub fn import_sites_from_file(path: &Path) -> Result<Vec<SiteSource>> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("Không đọc được file {}", path.display()))?;

    let mut sites: Vec<SiteSource> = match serde_json::from_str::<Vec<SiteSource>>(&raw) {
        Ok(list) => list,
        Err(array_err) => serde_json::from_str::<SitesEnvelope>(&raw)
            .map(|env| env.sites)
            .map_err(|_| {
                anyhow!("File JSON không đúng định dạng danh sách trang web nguồn: {array_err}")
            })?,
    };

    for (idx, site) in sites.iter_mut().enumerate() {
        site.name = site.name.trim().to_string();
        site.base_url = site.base_url.trim().to_string();
        site.search_url_template = site.search_url_template.trim().to_string();
        if site.id.trim().is_empty() {
            site.id = format!("site_import_{}", idx + 1);
        }
    }

    Ok(sites)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SiteMode;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_link(host: &str, label: &str, url: &str) -> DownloadLink {
        DownloadLink {
            host: host.to_string(),
            label: label.to_string(),
            url: url.to_string(),
            is_torrent: host.contains("Torrent"),
        }
    }

    fn sample_site() -> SiteSource {
        SiteSource {
            id: "site_rss".to_string(),
            name: "GameFeed".to_string(),
            base_url: "https://example-games.test".to_string(),
            mode: SiteMode::RssFeed,
            search_url_template: "https://example-games.test/feed/?s={query}".to_string(),
            result_selector: String::new(),
            version_selector: String::new(),
            version_regex: String::new(),
            download_selector: String::new(),
            extra_hosts: String::new(),
            enabled: true,
        }
    }

    #[test]
    fn filters_hidden_hosts_and_sorts_by_preferred_order() {
        let links = vec![
            sample_link("Rapidgator", "Rapidgator", "https://rapidgator.net/file/1"),
            sample_link("MEGA", "MEGA Part 1", "https://mega.nz/file/1"),
            sample_link("CustomMirror", "Custom 1", "https://custom.example/1"),
            sample_link("Gofile", "Gofile Part 1", "https://gofile.io/d/1"),
            sample_link("Gofile", "Gofile Part 2", "https://gofile.io/d/2"),
            sample_link("Pixeldrain", "Pixeldrain", "https://pixeldrain.com/u/1"),
            sample_link("Turbobit", "Turbobit", "https://turbobit.net/1"),
        ];

        let prefs = HostPreferences {
            preferred_order: vec!["pixeldrain".into(), "Gofile".into(), "MEGA".into()],
            hidden_hosts: vec!["rapidgator".into(), "TURBOBIT".into()],
            external_downloader_cmd: String::new(),
        };

        let result = apply_host_preferences(&links, &prefs);
        let hosts: Vec<&str> = result.iter().map(|l| l.host.as_str()).collect();
        let labels: Vec<&str> = result.iter().map(|l| l.label.as_str()).collect();

        assert_eq!(
            hosts,
            vec!["Pixeldrain", "Gofile", "Gofile", "MEGA", "CustomMirror"]
        );
        assert_eq!(
            labels,
            vec![
                "Pixeldrain",
                "Gofile Part 1",
                "Gofile Part 2",
                "MEGA Part 1",
                "Custom 1",
            ]
        );
    }

    #[test]
    fn formats_copy_all_links_cleanly() {
        let links = vec![
            sample_link("Gofile", "Part 1", "  https://gofile.io/d/aaa  "),
            sample_link("Empty", "Blank", "   "),
            sample_link("Buzzheavier", "Mirror", "https://buzzheavier.com/bbb"),
        ];

        assert_eq!(
            format_copy_all_links(&links),
            "https://gofile.io/d/aaa\nhttps://buzzheavier.com/bbb"
        );
    }

    #[test]
    fn parses_windows_quoted_external_downloader_command() {
        let (exe, args) = parse_downloader_command(
            r#""C:\Program Files (x86)\Internet Download Manager\IDMan.exe" /d {url} /n"#,
            "https://gofile.io/d/xyz",
        )
        .expect("command must parse");

        assert_eq!(
            exe,
            r"C:\Program Files (x86)\Internet Download Manager\IDMan.exe"
        );
        assert_eq!(args, vec!["/d", "https://gofile.io/d/xyz", "/n"]);

        // When {url} placeholder is omitted, URL is appended as final argument.
        let (exe2, args2) = parse_downloader_command(
            r#""C:\Tools\aria2c.exe" --continue=true"#,
            "https://pixeldrain.com/u/123",
        )
        .expect("command without placeholder must parse");
        assert_eq!(exe2, r"C:\Tools\aria2c.exe");
        assert_eq!(
            args2,
            vec!["--continue=true", "https://pixeldrain.com/u/123"]
        );
    }

    #[test]
    fn classifies_health_statuses_and_skips_magnet() {
        assert_eq!(classify_health_status(StatusCode::OK), LinkHealth::Alive);
        assert_eq!(
            classify_health_status(StatusCode::PARTIAL_CONTENT),
            LinkHealth::Alive
        );
        assert_eq!(
            classify_health_status(StatusCode::FOUND),
            LinkHealth::Alive
        );
        assert_eq!(
            classify_health_status(StatusCode::NOT_FOUND),
            LinkHealth::Dead("404/410 Không tồn tại".to_string())
        );
        assert_eq!(
            classify_health_status(StatusCode::GONE),
            LinkHealth::Dead("404/410 Không tồn tại".to_string())
        );
        assert_eq!(
            classify_health_status(StatusCode::INTERNAL_SERVER_ERROR),
            LinkHealth::Dead("Lỗi server 5xx".to_string())
        );
        assert_eq!(
            classify_health_status(StatusCode::FORBIDDEN),
            LinkHealth::Unknown
        );
        assert_eq!(
            classify_health_status(StatusCode::SERVICE_UNAVAILABLE),
            LinkHealth::Unknown
        );
    }

    #[tokio::test]
    async fn magnet_link_health_is_unknown() {
        let client = Client::new();
        let health =
            check_single_link_health(&client, "magnet:?xt=urn:btih:abcdef1234567890").await;
        assert_eq!(health, LinkHealth::Unknown);
    }

    #[test]
    fn parses_rss_2_0_feed_with_content_encoded_and_description() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/">
            <channel>
                <title>Example Games</title>
                <item>
                    <title>Hades II v0.92500 Free Download</title>
                    <link>https://example-games.test/hades-ii/</link>
                    <description><![CDATA[<p>Short summary</p>]]></description>
                    <content:encoded><![CDATA[
                        <p>Updated to v0.92500</p>
                        <a href="https://gofile.io/d/hades2">Gofile Fast</a>
                        <a href="https://pixeldrain.com/u/hades2">Pixeldrain</a>
                    ]]></content:encoded>
                </item>
                <item>
                    <title>Hollow Knight v1.5.78</title>
                    <link>https://example-games.test/hollow-knight/</link>
                    <description>&lt;a href="https://buzzheavier.com/hk"&gt;Buzzheavier&lt;/a&gt;</description>
                </item>
            </channel>
        </rss>"#;

        let site = sample_site();
        let items = parse_rss_or_atom_xml(xml, &site, "Hades II").expect("RSS 2.0 must parse");
        assert_eq!(items.len(), 2);

        let (best, html) = &items[0];
        assert_eq!(best.title, "Hades II v0.92500 Free Download");
        assert_eq!(best.page_url, "https://example-games.test/hades-ii/");
        assert_eq!(best.detected_version.as_deref(), Some("v0.92500"));
        assert!(best.score > 0.9);
        let html_str = html.as_deref().expect("content:encoded must be inline html");
        assert!(html_str.contains("gofile.io/d/hades2"));

        // Verify inline HTML works directly with scraper_engine::parse_detail_html
        let (_, ver, dl_links) =
            parse_detail_html(&best.title, html_str, &best.page_url, Some(&site));
        assert_eq!(ver.as_deref(), Some("v0.92500"));
        assert_eq!(dl_links.len(), 2);
        assert_eq!(dl_links[0].host, "Gofile");

        // Second item fell back to <description>
        let (second, second_html) = &items[1];
        assert_eq!(second.title, "Hollow Knight v1.5.78");
        assert!(
            second_html
                .as_deref()
                .is_some_and(|h| h.contains("buzzheavier.com/hk"))
        );
    }

    #[test]
    fn parses_atom_feed_with_href_and_content() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
            <title>Repack Atom Feed</title>
            <entry>
                <title>Cyberpunk 2077 v2.21 Build 16890123</title>
                <link rel="self" href="https://example-games.test/atom/cp2077" />
                <link rel="alternate" href="https://example-games.test/cyberpunk-2077/" />
                <summary>Summary text</summary>
                <content type="html">&lt;p&gt;Mirrors:&lt;/p&gt;&lt;a href="https://fuckingfast.co/cp2077"&gt;FuckingFast&lt;/a&gt;</content>
            </entry>
            <entry>
                <title>Balatro Build 15432100</title>
                <link href="/balatro/" />
                <summary type="html">&lt;a href="https://gofile.io/d/balatro"&gt;Gofile&lt;/a&gt;</summary>
            </entry>
        </feed>"#;

        let site = sample_site();
        let items =
            parse_rss_or_atom_xml(xml, &site, "Cyberpunk 2077").expect("Atom feed must parse");
        assert_eq!(items.len(), 2);

        let (best, html) = &items[0];
        assert_eq!(best.title, "Cyberpunk 2077 v2.21 Build 16890123");
        assert_eq!(best.page_url, "https://example-games.test/cyberpunk-2077/");
        assert_eq!(
            best.detected_version.as_deref(),
            Some("v2.21 (Build 16890123)")
        );
        assert!(best.score > 0.9);
        assert!(
            html.as_deref()
                .is_some_and(|h| h.contains("fuckingfast.co/cp2077"))
        );

        let (second, second_html) = &items[1];
        assert_eq!(second.page_url, "https://example-games.test/balatro/");
        assert_eq!(second.detected_version.as_deref(), Some("Build 15432100"));
        assert!(
            second_html
                .as_deref()
                .is_some_and(|h| h.contains("gofile.io/d/balatro"))
        );
    }

    #[test]
    fn builds_rss_feed_urls_correctly() {
        let mut s = sample_site();
        assert_eq!(
            build_rss_feed_url(&s, "Hades II"),
            "https://example-games.test/feed/?s=Hades%20II"
        );

        s.search_url_template.clear();
        assert_eq!(
            build_rss_feed_url(&s, "Hades II"),
            "https://example-games.test/feed/?s=Hades%20II"
        );

        s.base_url = "https://example-games.test/rss.xml".to_string();
        assert_eq!(
            build_rss_feed_url(&s, "Hades II"),
            "https://example-games.test/rss.xml"
        );

        s.base_url = "https://example-games.test/feed/".to_string();
        assert_eq!(
            build_rss_feed_url(&s, "Hades II"),
            "https://example-games.test/feed/"
        );
    }

    #[test]
    fn exports_and_imports_sites_json_round_trip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_path =
            std::env::temp_dir().join(format!("gamevault_sites_test_{nanos}.json"));

        let sites = vec![
            sample_site(),
            SiteSource {
                id: "site_wp".to_string(),
                name: "WP Repacks".to_string(),
                base_url: "https://wp-repacks.test".to_string(),
                mode: SiteMode::WordPressJson,
                search_url_template: "https://wp-repacks.test/?s={query}".to_string(),
                result_selector: "article h2 a".to_string(),
                version_selector: ".version".to_string(),
                version_regex: r"v(\d+\.\d+)".to_string(),
                download_selector: ".downloads a".to_string(),
                extra_hosts: "customhost.io".to_string(),
                enabled: false,
            },
        ];

        let count = export_sites_to_file(&sites, &temp_path).expect("export must succeed");
        assert_eq!(count, 2);

        let imported = import_sites_from_file(&temp_path).expect("import must succeed");
        let _ = fs::remove_file(&temp_path);

        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].id, "site_rss");
        assert_eq!(imported[0].mode, SiteMode::RssFeed);
        assert!(imported[0].enabled);

        assert_eq!(imported[1].id, "site_wp");
        assert_eq!(imported[1].name, "WP Repacks");
        assert_eq!(imported[1].mode, SiteMode::WordPressJson);
        assert_eq!(imported[1].version_regex, r"v(\d+\.\d+)");
        assert_eq!(imported[1].extra_hosts, "customhost.io");
        assert!(!imported[1].enabled);
    }
}
