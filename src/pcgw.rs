#![allow(dead_code)]

use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const PCGW_API_URL: &str = "https://www.pcgamingwiki.com/w/api.php";
const PCGW_WIKI_BASE: &str = "https://www.pcgamingwiki.com/wiki/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PcgwSupportStatus {
    Supported,
    Limited,
    Workaround,
    Issue,
    Info,
}

impl PcgwSupportStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Supported => "Hỗ trợ tốt",
            Self::Limited => "Hạn chế",
            Self::Workaround => "Cần tinh chỉnh",
            Self::Issue => "Lỗi thường gặp",
            Self::Info => "Ghi chú",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcgwFixItem {
    pub category: String,
    pub title: String,
    pub status: PcgwSupportStatus,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcgwGameInfo {
    pub page_name: String,
    pub page_url: String,
    pub engine: Option<String>,
    pub fps_info: Option<String>,
    pub ultrawide_info: Option<String>,
    pub hdr_info: Option<String>,
    pub controller_info: Option<String>,
    pub fixes: Vec<PcgwFixItem>,
    pub found: bool,
}

/// Build a direct fallback PCGamingWiki URL when API lookup fails or has no match yet.
pub fn fallback_pcgw_url(steam_appid: Option<u32>, game_name: &str) -> String {
    if let Some(appid) = steam_appid {
        format!("https://www.pcgamingwiki.com/api/appid.php?appid={appid}")
    } else {
        let q: String = url::form_urlencoded::byte_serialize(game_name.trim().as_bytes()).collect();
        format!("https://www.pcgamingwiki.com/w/index.php?search={q}")
    }
}

pub fn wiki_page_url(page_name: &str) -> String {
    let slug = page_name.trim().replace(' ', "_");
    let encoded: String = url::form_urlencoded::byte_serialize(slug.as_bytes())
        .collect::<String>()
        .replace("%2F", "/")
        .replace("%3A", ":");
    format!("{PCGW_WIKI_BASE}{encoded}")
}

/// Query PCGamingWiki Cargo + Parse API to fetch structured technical traits
/// (Ultrawide, High FPS, HDR, Controller, Engine) and community Fixes & Tweaks.
pub async fn fetch_pcgw_info(
    client: &Client,
    steam_appid: Option<u32>,
    game_name: &str,
) -> Result<PcgwGameInfo, String> {
    let fallback_url = fallback_pcgw_url(steam_appid, game_name);

    // 1. Resolve exact PCGamingWiki page name via Cargo (Steam AppID) or OpenSearch fallback
    let mut resolved_page: Option<(String, Option<String>)> = None;

    if let Some(appid) = steam_appid {
        if let Ok(found) = cargo_lookup_by_appid(client, appid).await {
            resolved_page = found;
        }
    }

    if resolved_page.is_none() && !game_name.trim().is_empty() {
        if let Ok(Some(page)) = opensearch_page_name(client, game_name).await {
            let engine = cargo_lookup_engine_by_page(client, &page)
                .await
                .ok()
                .flatten();
            resolved_page = Some((page, engine));
        }
    }

    let Some((page_name, engine)) = resolved_page else {
        return Ok(PcgwGameInfo {
            page_name: game_name.to_string(),
            page_url: fallback_url,
            engine: None,
            fps_info: None,
            ultrawide_info: None,
            hdr_info: None,
            controller_info: None,
            fixes: Vec::new(),
            found: false,
        });
    };

    let page_url = wiki_page_url(&page_name);

    // 2. Fetch Video & Input Cargo traits (best effort)
    let traits = cargo_fetch_video_input_traits(client, &page_name)
        .await
        .unwrap_or_default();

    // 3. Fetch parsed sections list & pull actionable Fixes/Tweaks from relevant sections
    let section_fixes = fetch_page_fix_sections(client, &page_name)
        .await
        .unwrap_or_default();

    let mut fixes = build_trait_fixes(&traits);
    for item in section_fixes {
        if !fixes
            .iter()
            .any(|existing| existing.title.eq_ignore_ascii_case(&item.title))
        {
            fixes.push(item);
        }
        if fixes.len() >= 10 {
            break;
        }
    }

    Ok(PcgwGameInfo {
        page_name,
        page_url,
        engine,
        fps_info: traits.fps_label(),
        ultrawide_info: traits.ultrawide_label(),
        hdr_info: traits.hdr_label(),
        controller_info: traits.controller_label(),
        fixes,
        found: true,
    })
}

#[derive(Debug, Default, Clone)]
struct PcgwTraits {
    high_frame_rate: Option<String>,
    ultrawide: Option<String>,
    hdr: Option<String>,
    fov: Option<String>,
    borderless: Option<String>,
    controller: Option<String>,
}

impl PcgwTraits {
    fn fps_label(&self) -> Option<String> {
        normalize_support_badge(self.high_frame_rate.as_deref())
            .map(|(s, _)| format!("FPS cao: {s}"))
    }

    fn ultrawide_label(&self) -> Option<String> {
        normalize_support_badge(self.ultrawide.as_deref())
            .map(|(s, _)| format!("Ultrawide: {s}"))
    }

    fn hdr_label(&self) -> Option<String> {
        normalize_support_badge(self.hdr.as_deref()).map(|(s, _)| format!("HDR: {s}"))
    }

    fn controller_label(&self) -> Option<String> {
        normalize_support_badge(self.controller.as_deref())
            .map(|(s, _)| format!("Tay cầm: {s}"))
    }
}

fn normalize_support_badge(raw: Option<&str>) -> Option<(&'static str, PcgwSupportStatus)> {
    let v = raw?.trim().to_ascii_lowercase();
    if v.is_empty() || v == "unknown" || v == "n/a" {
        return None;
    }
    match v.as_str() {
        "true" | "yes" | "native" => Some(("Chuẩn gốc", PcgwSupportStatus::Supported)),
        "hackable" | "limited" | "partial" => {
            Some(("Cần mod/fix", PcgwSupportStatus::Workaround))
        }
        "false" | "no" => Some(("Không hỗ trợ", PcgwSupportStatus::Limited)),
        _ if v.contains("60") => Some(("Khóa 60 FPS", PcgwSupportStatus::Limited)),
        _ if v.contains("hack") || v.contains("fix") || v.contains("mod") => {
            Some(("Cần tinh chỉnh", PcgwSupportStatus::Workaround))
        }
        _ => Some(("Có thông tin", PcgwSupportStatus::Info)),
    }
}

fn build_trait_fixes(traits: &PcgwTraits) -> Vec<PcgwFixItem> {
    let mut out = Vec::new();

    if let Some((label, status)) = normalize_support_badge(traits.high_frame_rate.as_deref()) {
        if !matches!(status, PcgwSupportStatus::Supported) {
            out.push(PcgwFixItem {
                category: "FPS".into(),
                title: format!("Khung hình cao / mở khóa 60 FPS ({label})"),
                status,
                detail: "Game có giới hạn khung hình mặc định hoặc cần chỉnh file config / mod mở khóa FPS trên PCGamingWiki.".into(),
            });
        }
    }

    if let Some((label, status)) = normalize_support_badge(traits.ultrawide.as_deref()) {
        if !matches!(status, PcgwSupportStatus::Supported) {
            out.push(PcgwFixItem {
                category: "Ultrawide".into(),
                title: format!("Màn hình Ultrawide 21:9 / 32:9 ({label})"),
                status,
                detail: "Có thể bị viền đen hoặc méo tỷ lệ; xem bản vá Flawless Widescreen / hex edit trên bài PCGamingWiki.".into(),
            });
        }
    }

    if let Some((label, status)) = normalize_support_badge(traits.fov.as_deref()) {
        if matches!(status, PcgwSupportStatus::Workaround | PcgwSupportStatus::Limited) {
            out.push(PcgwFixItem {
                category: "Đồ họa".into(),
                title: format!("Chỉnh góc nhìn FOV ({label})"),
                status,
                detail: "Không có thanh trượt FOV trực tiếp hoặc cần sửa file `.ini` để tránh chóng mặt.".into(),
            });
        }
    }

    if let Some((label, status)) = normalize_support_badge(traits.borderless.as_deref()) {
        if matches!(status, PcgwSupportStatus::Limited | PcgwSupportStatus::Workaround) {
            out.push(PcgwFixItem {
                category: "Hiển thị".into(),
                title: format!("Chế độ Borderless Windowed ({label})"),
                status,
                detail: "Nếu cần dùng Lossless Scaling hoặc Alt+Tab mượt, có thể bật Borderless Gaming hoặc tham số `-popupwindow`.".into(),
            });
        }
    }

    out
}

async fn cargo_lookup_by_appid(
    client: &Client,
    appid: u32,
) -> Result<Option<(String, Option<String>)>, String> {
    let where_clause = format!("Infobox_game.Steam_AppID HOLDS \"{appid}\"");
    let resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "cargoquery"),
            ("format", "json"),
            ("tables", "Infobox_game"),
            ("fields", "Infobox_game._pageName=Page,Infobox_game.Engines=Engines"),
            ("where", where_clause.as_str()),
            ("limit", "1"),
        ])
        .send()
        .await
        .map_err(|e| format!("PCGW request error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("PCGW HTTP {}", resp.status()));
    }
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("PCGW JSON error: {e}"))?;
    Ok(parse_cargo_page_and_engine(&json))
}

async fn cargo_lookup_engine_by_page(
    client: &Client,
    page_name: &str,
) -> Result<Option<String>, String> {
    let escaped = page_name.replace('"', "\\\"");
    let where_clause = format!("Infobox_game._pageName=\"{escaped}\"");
    let resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "cargoquery"),
            ("format", "json"),
            ("tables", "Infobox_game"),
            ("fields", "Infobox_game._pageName=Page,Infobox_game.Engines=Engines"),
            ("where", where_clause.as_str()),
            ("limit", "1"),
        ])
        .send()
        .await
        .map_err(|e| format!("PCGW engine error: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(parse_cargo_page_and_engine(&json).and_then(|(_, eng)| eng))
}

async fn opensearch_page_name(client: &Client, query: &str) -> Result<Option<String>, String> {
    let resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "opensearch"),
            ("format", "json"),
            ("limit", "3"),
            ("search", query.trim()),
        ])
        .send()
        .await
        .map_err(|e| format!("PCGW opensearch error: {e}"))?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let first = json
        .get(1)
        .and_then(|arr| arr.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Ok(first)
}

async fn cargo_fetch_video_input_traits(
    client: &Client,
    page_name: &str,
) -> Result<PcgwTraits, String> {
    let escaped = page_name.replace('"', "\\\"");
    let where_clause = format!("Video._pageName=\"{escaped}\"");

    let video_resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "cargoquery"),
            ("format", "json"),
            ("tables", "Video"),
            (
                "fields",
                "Video.Ultrawide=Ultrawide,Video.High_frame_rate=HighFPS,Video.HDR=HDR,Video.FOV=FOV,Video.Borderless_fullscreen_windowed=Borderless",
            ),
            ("where", where_clause.as_str()),
            ("limit", "1"),
        ])
        .send()
        .await;

    let mut traits = PcgwTraits::default();
    if let Ok(resp) = video_resp {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                parse_video_traits_into(&json, &mut traits);
            }
        }
    }

    let input_where = format!("Input._pageName=\"{escaped}\"");
    let input_resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "cargoquery"),
            ("format", "json"),
            ("tables", "Input"),
            ("fields", "Input.Controller_support=Controller"),
            ("where", input_where.as_str()),
            ("limit", "1"),
        ])
        .send()
        .await;

    if let Ok(resp) = input_resp {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(ctrl) = extract_cargo_field(&json, "Controller") {
                    traits.controller = Some(ctrl);
                }
            }
        }
    }

    Ok(traits)
}

async fn fetch_page_fix_sections(
    client: &Client,
    page_name: &str,
) -> Result<Vec<PcgwFixItem>, String> {
    let sec_resp = client
        .get(PCGW_API_URL)
        .query(&[
            ("action", "parse"),
            ("format", "json"),
            ("page", page_name),
            ("prop", "sections"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !sec_resp.status().is_success() {
        return Ok(Vec::new());
    }
    let sec_json: serde_json::Value = sec_resp.json().await.map_err(|e| e.to_string())?;
    let targets = pick_fix_section_indices(&sec_json);
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    for (index_str, section_name) in targets.into_iter().take(3) {
        let wt_resp = client
            .get(PCGW_API_URL)
            .query(&[
                ("action", "parse"),
                ("format", "json"),
                ("page", page_name),
                ("prop", "wikitext"),
                ("section", index_str.as_str()),
            ])
            .send()
            .await;

        let Ok(resp) = wt_resp else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(wt_json) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        let Some(wikitext) = wt_json
            .pointer("/parse/wikitext/*")
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let parsed = parse_wikitext_fixes(&section_name, wikitext);
        items.extend(parsed);
        if items.len() >= 8 {
            break;
        }
    }
    Ok(items)
}

pub fn parse_cargo_page_and_engine(json: &serde_json::Value) -> Option<(String, Option<String>)> {
    let title = json
        .get("cargoquery")?
        .as_array()?
        .first()?
        .get("title")?;
    let page = title
        .get("Page")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let engine = title
        .get("Engines")
        .and_then(|v| v.as_str())
        .map(clean_wikitext_inline)
        .filter(|s| !s.is_empty());
    Some((page, engine))
}

fn extract_cargo_field(json: &serde_json::Value, key: &str) -> Option<String> {
    json.get("cargoquery")?
        .as_array()?
        .first()?
        .get("title")?
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn parse_video_traits_into(json: &serde_json::Value, out: &mut PcgwTraits) {
    out.ultrawide = extract_cargo_field(json, "Ultrawide");
    out.high_frame_rate = extract_cargo_field(json, "HighFPS");
    out.hdr = extract_cargo_field(json, "HDR");
    out.fov = extract_cargo_field(json, "FOV");
    out.borderless = extract_cargo_field(json, "Borderless");
}

pub fn pick_fix_section_indices(sec_json: &serde_json::Value) -> Vec<(String, String)> {
    let Some(sections) = sec_json.pointer("/parse/sections").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut picked = Vec::new();
    let priority_keywords = [
        "essential improvements",
        "issues fixed",
        "issues unresolved",
        "crash",
        "windows 11",
    ];
    for kw in priority_keywords {
        for sec in sections {
            let line = sec.get("line").and_then(|v| v.as_str()).unwrap_or("");
            let index = sec.get("index").and_then(|v| v.as_str()).unwrap_or("");
            if index.is_empty() {
                continue;
            }
            let lc = line.to_ascii_lowercase();
            if lc.contains(kw) && !picked.iter().any(|(i, _): &(String, String)| i == index) {
                picked.push((index.to_string(), line.to_string()));
            }
        }
    }
    picked
}

/// Extract clean, concise Fix & Tweak items from PCGamingWiki section wikitext.
pub fn parse_wikitext_fixes(section_name: &str, wikitext: &str) -> Vec<PcgwFixItem> {
    static RE_SUBHEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^={3,4}\s*([^=]+?)\s*={3,4}\s*$").unwrap());

    let section_lc = section_name.to_ascii_lowercase();
    let default_status = if section_lc.contains("unresolved") {
        PcgwSupportStatus::Issue
    } else if section_lc.contains("fixed") {
        PcgwSupportStatus::Workaround
    } else {
        PcgwSupportStatus::Info
    };
    let default_cat = if section_lc.contains("essential") {
        "Cải thiện"
    } else if section_lc.contains("unresolved") {
        "Lỗi cần lưu ý"
    } else {
        "Sửa lỗi"
    };

    let mut out: Vec<PcgwFixItem> = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |title_opt: &mut Option<String>,
                 lines: &mut Vec<String>,
                 out: &mut Vec<PcgwFixItem>| {
        let Some(raw_title) = title_opt.take() else {
            lines.clear();
            return;
        };
        let title = clean_wikitext_inline(&raw_title);
        if title.is_empty() {
            lines.clear();
            return;
        }
        let detail = lines
            .drain(..)
            .map(|l| clean_wikitext_inline(&l))
            .filter(|l| !l.is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .join(" ");
        let detail = truncate_chars(&detail, 220);
        let category = classify_fix_category(&title, &detail, default_cat);
        out.push(PcgwFixItem {
            category: category.to_string(),
            title: truncate_chars(&title, 90),
            status: default_status,
            detail: if detail.is_empty() {
                "Xem hướng dẫn chi tiết trên trang PCGamingWiki.".to_string()
            } else {
                detail
            },
        });
    };

    for raw_line in wikitext.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("==") && !RE_SUBHEADING.is_match(trimmed) {
            continue;
        }
        if let Some(cap) = RE_SUBHEADING.captures(trimmed) {
            flush(&mut current_title, &mut current_lines, &mut out);
            if out.len() >= 6 {
                break;
            }
            current_title = Some(cap[1].to_string());
            continue;
        }
        if current_title.is_some() {
            let cleaned = trimmed
                .trim_start_matches(['*', '#', ':'])
                .trim();
            if !cleaned.is_empty()
                && !cleaned.starts_with("{{Fixbox")
                && !cleaned.starts_with("{{Note")
                && !cleaned.starts_with("[[File:")
                && !cleaned.starts_with("[[Image:")
                && !cleaned.starts_with("|")
                && !cleaned.starts_with("}}")
            {
                current_lines.push(cleaned.to_string());
            }
        }
    }
    flush(&mut current_title, &mut current_lines, &mut out);

    // If the section had no === subheadings (e.g. direct bullets under Essential improvements),
    // extract top bullet points cleanly.
    if out.is_empty() {
        for raw_line in wikitext.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with('*') && !trimmed.starts_with("**") {
                let cleaned = clean_wikitext_inline(trimmed.trim_start_matches('*').trim());
                if cleaned.len() >= 10 {
                    let (t, d) = if let Some((left, right)) = cleaned.split_once(':') {
                        (left.trim().to_string(), right.trim().to_string())
                    } else {
                        (truncate_chars(&cleaned, 72), cleaned.clone())
                    };
                    let cat = classify_fix_category(&t, &d, default_cat);
                    out.push(PcgwFixItem {
                        category: cat.to_string(),
                        title: truncate_chars(&t, 84),
                        status: default_status,
                        detail: truncate_chars(&d, 200),
                    });
                    if out.len() >= 4 {
                        break;
                    }
                }
            }
        }
    }

    out
}

fn classify_fix_category<'a>(title: &str, detail: &str, fallback: &'a str) -> &'a str {
    let combined = format!("{title} {detail}").to_ascii_lowercase();
    if combined.contains("fps")
        || combined.contains("frame rate")
        || combined.contains("framerate")
        || combined.contains("60hz")
        || combined.contains("stutter")
    {
        "FPS / Stutter"
    } else if combined.contains("ultrawide")
        || combined.contains("widescreen")
        || combined.contains("21:9")
        || combined.contains("aspect ratio")
        || combined.contains("fov")
    {
        "Ultrawide / FOV"
    } else if combined.contains("windows 11")
        || combined.contains("windows 10")
        || combined.contains("crash")
        || combined.contains("startup")
        || combined.contains("launch")
        || combined.contains("black screen")
    {
        "Crash / Win 11"
    } else if combined.contains("controller")
        || combined.contains("gamepad")
        || combined.contains("mouse")
        || combined.contains("input")
    {
        "Điều khiển"
    } else if combined.contains("audio") || combined.contains("sound") {
        "Âm thanh"
    } else {
        fallback
    }
}

pub fn clean_wikitext_inline(input: &str) -> String {
    static RE_REF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<ref[^>]*>.*?</ref>|<ref[^>]*/>").unwrap());
    static RE_HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
    static RE_LINK_PIPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\[[^\]|]+\|([^\]]+)\]\]").unwrap());
    static RE_LINK_PLAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\[([^\]]+)\]\]").unwrap());
    static RE_EXT_LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[https?://[^\s\]]+\s+([^\]]+)\]").unwrap());
    static RE_EXT_BARE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[https?://[^\]]+\]").unwrap());
    static RE_TEMPLATE_CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\{\{(?:code|key|path|p|file)\|([^}|]+)(?:\|[^}]*)?\}\}").unwrap());
    static RE_TEMPLATE_ANY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{\{[^{}]*\}\}").unwrap());
    static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

    let mut s = RE_REF.replace_all(input, "").to_string();
    s = RE_TEMPLATE_CODE.replace_all(&s, "$1").to_string();
    // Strip remaining simple templates (run twice for shallow nesting)
    for _ in 0..2 {
        s = RE_TEMPLATE_ANY.replace_all(&s, "").to_string();
    }
    s = RE_LINK_PIPE.replace_all(&s, "$1").to_string();
    s = RE_LINK_PLAIN.replace_all(&s, "$1").to_string();
    s = RE_EXT_LINK.replace_all(&s, "$1").to_string();
    s = RE_EXT_BARE.replace_all(&s, "").to_string();
    s = RE_HTML.replace_all(&s, "").to_string();
    s = s.replace("'''", "").replace("''", "");
    RE_WS.replace_all(s.trim(), " ").trim().to_string()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_wiki_and_fallback_urls_cleanly() {
        assert_eq!(
            fallback_pcgw_url(Some(1245620), "Elden Ring"),
            "https://www.pcgamingwiki.com/api/appid.php?appid=1245620"
        );
        assert!(fallback_pcgw_url(None, "Hades II").contains("Hades+II"));
        assert_eq!(
            wiki_page_url("Elden Ring"),
            "https://www.pcgamingwiki.com/wiki/Elden_Ring"
        );
    }

    #[test]
    fn parses_cargo_page_and_engine() {
        let json = serde_json::json!({
            "cargoquery": [{
                "title": {
                    "Page": "Elden Ring",
                    "Engines": "FromSoftware Engine"
                }
            }]
        });
        let (page, eng) = parse_cargo_page_and_engine(&json).expect("page parsed");
        assert_eq!(page, "Elden Ring");
        assert_eq!(eng.as_deref(), Some("FromSoftware Engine"));
    }

    #[test]
    fn parses_wikitext_fixes_and_classifies_categories() {
        let wt = r#"
== Issues fixed ==
=== Crash on Windows 11 startup ===
* Disable [[Overlay|overlays]] and run with {{code|-dx12}} launch argument.<ref>https://example.com</ref>
* Delete shader cache if black screen happens.

=== Unlock 60 FPS cap & Ultrawide ===
* Install [https://example.com/fps Elden Ring FPS Unlocker] to play above 60 FPS on 21:9 monitors.
"#;
        let items = parse_wikitext_fixes("Issues fixed", wt);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].category, "Crash / Win 11");
        assert!(items[0].detail.contains("-dx12"));
        assert!(!items[0].detail.contains("<ref>"));
        assert_eq!(items[1].category, "FPS / Stutter");
        assert!(items[1].detail.contains("Elden Ring FPS Unlocker"));
    }

    #[test]
    fn picks_priority_fix_sections() {
        let sec = serde_json::json!({
            "parse": {
                "sections": [
                    { "index": "1", "line": "Availability" },
                    { "index": "2", "line": "Essential improvements" },
                    { "index": "7", "line": "Issues unresolved" },
                    { "index": "8", "line": "Issues fixed" }
                ]
            }
        });
        let picked = pick_fix_section_indices(&sec);
        assert_eq!(picked.len(), 3);
        assert_eq!(picked[0].0, "2");
        assert_eq!(picked[1].0, "8");
        assert_eq!(picked[2].0, "7");
    }
}
