#![allow(dead_code)]

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct PatchNoteItem {
    pub gid: String,
    pub title: String,
    pub url: String,
    pub author: String,
    pub feed_label: String,
    pub summary: String,
    pub published_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsResponse {
    #[serde(default)]
    appnews: Option<SteamAppNews>,
}

#[derive(Debug, Deserialize)]
struct SteamAppNews {
    #[serde(default)]
    newsitems: Vec<SteamNewsItemRaw>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsItemRaw {
    #[serde(default)]
    gid: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    contents: String,
    #[serde(default)]
    feedlabel: String,
    #[serde(default)]
    date: i64,
}

static RE_BBCODE_IMG_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[img(?:\s+[^\]]*|=[^\]]*)?\].*?\[/img\]").unwrap());

static RE_BBCODE_MEDIA_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[(?:previewyoutube|video|audio)(?:=[^\]]*|\s+[^\]]*)?\].*?\[/(?:previewyoutube|video|audio)\]").unwrap()
});

static RE_STEAM_CLAN_IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\{STEAM_CLAN(?:_LOC)?_IMAGE\}[^\s\]"'<>]*"#).unwrap()
});

static RE_BBCODE_BULLET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[\*\]").unwrap());

static RE_BBCODE_BLOCK_BREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[(?:/(?:h[1-6]|p|div|list|olist|quote|table|tr)|hr|br)(?:\s*/)?\]").unwrap()
});

static RE_BBCODE_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\[/?(?:h[1-6]|b|i|u|s|strike|spoiler|noparse|code|quote|list|olist|\*|url|img|table|tr|th|td|hr|br|p|div|span|previewyoutube|dynamiclink|expand|carousel|video|audio|size|color|center|left|right|sub|sup)(?:=[^\]]*|\s+[^\]]*)?\]",
    )
    .unwrap()
});

static RE_HTML_SCRIPT_STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<(?:script|style)[^>]*>.*?</(?:script|style)>").unwrap());

static RE_HTML_LI_OPEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<li(?:\s+[^>]*)?>").unwrap());

static RE_HTML_BLOCK_BREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:<br\s*/?>|<hr\s*/?>|</(?:p|div|li|h[1-6]|tr|ul|ol|blockquote)>)").unwrap()
});

static RE_HTML_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<[a-zA-Z/!][^>]*>").unwrap());

static RE_HTML_NUM_ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&#(?:x([0-9a-fA-F]+)|(\d+));").unwrap());

static RE_INLINE_SPACES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t\u{00a0}]+").unwrap());

/// Fetch latest Steam news / patch notes for a given Steam AppID, newest first.
pub async fn fetch_steam_patch_notes(
    client: &Client,
    appid: u32,
    count: usize,
) -> Result<Vec<PatchNoteItem>> {
    if appid == 0 || count == 0 {
        return Ok(Vec::new());
    }

    let url = format!(
        "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={appid}&count={count}&maxlength=700&format=json"
    );

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .with_context(|| format!("Không kết nối được Steam News cho AppID {appid}"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!(
            "Steam News API trả lỗi HTTP {} cho AppID {}",
            status.as_u16(),
            appid
        ));
    }

    let body = resp.text().await.context("read Steam News response")?;
    parse_steam_news_json(&body)
}

fn parse_steam_news_json(json_str: &str) -> Result<Vec<PatchNoteItem>> {
    let payload: SteamNewsResponse =
        serde_json::from_str(json_str).context("Không phân tích được JSON từ Steam News API")?;

    let Some(appnews) = payload.appnews else {
        return Ok(Vec::new());
    };

    let mut items: Vec<PatchNoteItem> = appnews
        .newsitems
        .into_iter()
        .map(|raw| {
            let published_at =
                DateTime::<Utc>::from_timestamp(raw.date, 0).unwrap_or(DateTime::UNIX_EPOCH);
            PatchNoteItem {
                gid: raw.gid.trim().to_string(),
                title: clean_steam_news_text(&raw.title),
                url: raw.url.trim().to_string(),
                author: raw.author.trim().to_string(),
                feed_label: raw.feedlabel.trim().to_string(),
                summary: clean_steam_news_text(&raw.contents),
                published_at,
            }
        })
        .collect();

    items.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    Ok(items)
}

/// Clean Steam News text from BBCode, Steam image macros, HTML tags, and HTML entities
/// into readable plain text.
pub fn clean_steam_news_text(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }

    let mut s = raw.replace("\r\n", "\n").replace('\r', "\n");

    // 1. Strip image/video BBCode blocks & Steam clan image placeholders completely.
    s = RE_BBCODE_IMG_BLOCK.replace_all(&s, " ").into_owned();
    s = RE_BBCODE_MEDIA_BLOCK.replace_all(&s, " ").into_owned();
    s = RE_STEAM_CLAN_IMAGE.replace_all(&s, " ").into_owned();

    // 2. Preserve readable structure for BBCode lists and block endings, then strip remaining BBCode tags.
    s = RE_BBCODE_BULLET.replace_all(&s, "\n• ").into_owned();
    s = RE_BBCODE_BLOCK_BREAK.replace_all(&s, "\n").into_owned();
    s = RE_BBCODE_TAG.replace_all(&s, "").into_owned();

    // 3. Strip HTML scripts/styles, preserve list/paragraph breaks, and remove HTML tags.
    s = RE_HTML_SCRIPT_STYLE.replace_all(&s, " ").into_owned();
    s = RE_HTML_LI_OPEN.replace_all(&s, "\n• ").into_owned();
    s = RE_HTML_BLOCK_BREAK.replace_all(&s, "\n").into_owned();
    s = RE_HTML_TAG.replace_all(&s, "").into_owned();

    // 4. Decode common named and numeric HTML entities.
    s = decode_html_entities(&s);

    // 5. Collapse whitespace per line and remove blank lines.
    let mut lines = Vec::new();
    for line in s.lines() {
        let collapsed = RE_INLINE_SPACES.replace_all(line, " ");
        let mut trimmed = collapsed.trim().to_string();
        while let Some(rest) = trimmed.strip_prefix("• • ") {
            trimmed = format!("• {rest}");
        }
        if !trimmed.is_empty() && trimmed != "•" {
            lines.push(trimmed);
        }
    }

    lines.join("\n")
}

fn decode_html_entities(input: &str) -> String {
    let mut s = input
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&ndash;", "–")
        .replace("&mdash;", "—")
        .replace("&hellip;", "…")
        .replace("&bull;", "•");

    s = RE_HTML_NUM_ENTITY
        .replace_all(&s, |caps: &regex::Captures| {
            let code = if let Some(hex) = caps.get(1) {
                u32::from_str_radix(hex.as_str(), 16).ok()
            } else if let Some(dec) = caps.get(2) {
                dec.as_str().parse::<u32>().ok()
            } else {
                None
            };
            code.and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned();

    // Decode &amp; last so double-encoded entities like &amp;lt; don't turn into tags unexpectedly.
    s.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_bbcode_steam_images_and_html() {
        let raw = r#"
[h1]Patch v1.4.2 Notes[/h1]
[img]{STEAM_CLAN_IMAGE}/41234567/abcdef123456.png[/img]
{STEAM_CLAN_IMAGE}/41234567/inline_banner.jpg
[b]Highlights:[/b]
[list]
[*]Fixed crash on [Windows 11] when HP < 50%
[*]Read full notes at [url=https://example.com/patch]Official Blog[/url]
[/list]
<p>Extra <strong>HTML &amp; fixes</strong><br/>Ready to play &mdash; enjoy!</p>
<img src="https://cdn.example.com/pic.jpg" />
[previewyoutube=dQw4w9WgXcQ;full][/previewyoutube]
"#;

        let cleaned = clean_steam_news_text(raw);
        assert!(cleaned.contains("Patch v1.4.2 Notes"));
        assert!(cleaned.contains("Highlights:"));
        assert!(cleaned.contains("• Fixed crash on [Windows 11] when HP < 50%"));
        assert!(cleaned.contains("• Read full notes at Official Blog"));
        assert!(cleaned.contains("Extra HTML & fixes"));
        assert!(cleaned.contains("Ready to play — enjoy!"));
        assert!(!cleaned.contains("[h1]"));
        assert!(!cleaned.contains("[/b]"));
        assert!(!cleaned.contains("[url="));
        assert!(!cleaned.contains("[img]"));
        assert!(!cleaned.contains("STEAM_CLAN_IMAGE"));
        assert!(!cleaned.contains("previewyoutube"));
        assert!(!cleaned.contains("<p>"));
        assert!(!cleaned.contains("<img"));
    }

    #[test]
    fn parses_steam_news_json_and_sorts_newest_first() {
        let json = r#"{
            "appnews": {
                "appid": 1145350,
                "newsitems": [
                    {
                        "gid": "100",
                        "title": "Older Hotfix",
                        "url": "https://store.steampowered.com/news/100",
                        "author": "Dev",
                        "contents": "[b]Old fix[/b]",
                        "feedlabel": "Community Announcements",
                        "date": 1700000000
                    },
                    {
                        "gid": "200",
                        "title": "Major Update 2.0",
                        "url": "https://store.steampowered.com/news/200",
                        "author": "Supergiant",
                        "contents": "[h2]New Biome[/h2]<p>Added Olympus &amp; weapons.</p>",
                        "feedlabel": "Community Announcements",
                        "date": 1720000000
                    }
                ]
            }
        }"#;

        let items = parse_steam_news_json(json).expect("steam news json must parse");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].gid, "200");
        assert_eq!(items[0].title, "Major Update 2.0");
        assert_eq!(items[0].summary, "New Biome\nAdded Olympus & weapons.");
        assert_eq!(items[0].published_at.timestamp(), 1720000000);
        assert_eq!(items[1].gid, "100");
        assert_eq!(items[1].summary, "Old fix");
    }
}
