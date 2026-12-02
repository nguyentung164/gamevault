#![allow(dead_code)]

use crate::models::{
    DownloadLink, GameEntry, RemoteCandidate, RemoteInfo, ScanFolder, UpdateHistoryEntry,
    UpdateStatus, WatchedSource,
};
use crate::scraper_engine::compute_update_status;
use crate::version::{VersionCompare, compare_versions};
use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const MAX_UPDATE_HISTORY_ENTRIES: usize = 30;
const WATCHER_DEBOUNCE_WINDOW: Duration = Duration::from_millis(450);

/// Holds the active non-recursive OS folder watcher.
/// Dropping `FolderWatcher` stops watching all registered folders cleanly.
#[derive(Debug)]
pub struct FolderWatcher {
    _watcher: RecommendedWatcher,
    watched_paths: Vec<PathBuf>,
}

impl FolderWatcher {
    /// Returns the scan folder paths currently registered with the OS watcher.
    pub fn watched_paths(&self) -> &[PathBuf] {
        &self.watched_paths
    }
}

/// Pure helper returning `true` only for directory-level creation, removal, or rename events.
/// Noisy file-content writes (`Modify(Data(_))`, `Access(_)`, metadata updates) return `false`.
pub fn is_top_level_change(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Name(_))
    )
}

fn event_kind_bucket(kind: &EventKind) -> u8 {
    match kind {
        EventKind::Create(_) => 1,
        EventKind::Remove(_) => 2,
        EventKind::Modify(ModifyKind::Name(_)) => 3,
        _ => 0,
    }
}

/// Starts a non-recursive, debounced filesystem watcher across all enabled, existing `ScanFolder`s.
///
/// Only directory-level `Create`, `Remove`, and `Modify(Name(_))` events are forwarded onto the
/// returned `Receiver<PathBuf>`. Rapid duplicate OS bursts for the same `(path, change_kind)`
/// within the debounce window are collapsed while the first event is delivered immediately.
pub fn start_folder_watcher(folders: &[ScanFolder]) -> Result<(FolderWatcher, Receiver<PathBuf>)> {
    let (tx, rx) = mpsc::channel::<PathBuf>();
    let mut recent_events: HashMap<(PathBuf, u8), Instant> = HashMap::new();

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else {
            return;
        };
        if !is_top_level_change(&event.kind) || event.paths.is_empty() {
            return;
        }

        let bucket = event_kind_bucket(&event.kind);
        let now = Instant::now();

        if recent_events.len() > 256 {
            recent_events.retain(|_, seen_at| now.duration_since(*seen_at) < WATCHER_DEBOUNCE_WINDOW);
        }

        for path in event.paths {
            let key = (path.clone(), bucket);
            if let Some(prev) = recent_events.get(&key) {
                if now.duration_since(*prev) < WATCHER_DEBOUNCE_WINDOW {
                    continue;
                }
            }
            recent_events.insert(key, now);
            if tx.send(path).is_err() {
                break;
            }
        }
    })
    .context("initialize filesystem folder watcher")?;

    let mut watched_paths = Vec::new();
    let mut seen_roots = HashSet::new();

    for folder in folders {
        if !folder.enabled || !folder.path.is_dir() {
            continue;
        }

        let dedup_key = folder
            .path
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();
        if !seen_roots.insert(dedup_key) {
            continue;
        }

        if watcher
            .watch(&folder.path, RecursiveMode::NonRecursive)
            .is_ok()
        {
            watched_paths.push(folder.path.clone());
        }
    }

    Ok((
        FolderWatcher {
            _watcher: watcher,
            watched_paths,
        },
        rx,
    ))
}

/// Escapes special XML entities (`&`, `<`, `>`, `"`, `'`) and strips NUL characters.
pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\0' => {}
            other => out.push(other),
        }
    }
    out
}

fn build_toast_xml(title: &str, body: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape_xml(title),
        escape_xml(body)
    )
}

/// Fires a best-effort, non-blocking native Windows Toast notification in a background thread.
///
/// The XML payload is passed through an environment variable so arbitrary game titles and
/// Vietnamese UTF-8 characters can never cause PowerShell injection or codepage corruption.
/// Silently no-ops if unavailable or on non-Windows platforms.
pub fn send_windows_toast(title: &str, body: &str) {
    if title.trim().is_empty() && body.trim().is_empty() {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const TOAST_PS_SCRIPT: &str = r#"$ErrorActionPreference='SilentlyContinue';[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]|Out-Null;[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom.XmlDocument,ContentType=WindowsRuntime]|Out-Null;$xml=New-Object Windows.Data.Xml.Dom.XmlDocument;$xml.LoadXml($env:GV_TOAST_XML);$toast=[Windows.UI.Notifications.ToastNotification]::new($xml);$appId='{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe';[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast)"#;

        let xml_payload = build_toast_xml(title, body);
        let _ = std::thread::Builder::new()
            .name("gamevault-win-toast".to_string())
            .spawn(move || {
                let mut cmd = Command::new("powershell.exe");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    TOAST_PS_SCRIPT,
                ])
                .env("GV_TOAST_XML", xml_payload)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW);

                let _ = cmd.spawn();
            });
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
    }
}

/// Resolves a game's `UpdateStatus`, suppressing updates whose remote version matches the
/// user's `ignored_version` (case-insensitive, trimmed).
pub fn resolve_status_with_ignore(
    local: Option<&str>,
    remote: Option<&str>,
    ignored_version: Option<&str>,
) -> UpdateStatus {
    let remote_trimmed = remote.map(str::trim).filter(|s| !s.is_empty());
    let ignored_trimmed = ignored_version.map(str::trim).filter(|s| !s.is_empty());

    if let (Some(r), Some(ign)) = (remote_trimmed, ignored_trimmed) {
        if r.eq_ignore_ascii_case(ign) {
            return UpdateStatus::UpToDate;
        }
    }

    compute_update_status(local, remote)
}

/// Prepends a new entry onto `game.update_history` (keeping the newest 30 entries).
///
/// Captures `from_version` from `game.effective_version()` and skips duplicate consecutive
/// entries when the newest timeline item already targets the same `new_version`.
pub fn record_update_history(game: &mut GameEntry, new_version: &str, site_name: &str) {
    let to_version = new_version.trim();
    if to_version.is_empty() {
        return;
    }

    if let Some(latest) = game.update_history.first() {
        if latest.to_version.trim().eq_ignore_ascii_case(to_version) {
            return;
        }
    }

    let from_version = game
        .effective_version()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    game.update_history.insert(
        0,
        UpdateHistoryEntry {
            from_version,
            to_version: to_version.to_string(),
            site_name: site_name.trim().to_string(),
            recorded_at: Utc::now(),
        },
    );

    if game.update_history.len() > MAX_UPDATE_HISTORY_ENTRIES {
        game.update_history.truncate(MAX_UPDATE_HISTORY_ENTRIES);
    }
}

fn normalize_url_key(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        lower.trim_end_matches('/').to_string()
    } else {
        lower
    }
}

/// Adds a watched source page to `game.watched_sources`, trimming whitespace and deduplicating by URL.
pub fn add_watched_source(
    game: &mut GameEntry,
    site_id: String,
    site_name: String,
    page_url: String,
) {
    let page_url = page_url.trim().to_string();
    let target_key = normalize_url_key(&page_url);
    if target_key.is_empty() {
        return;
    }

    if game
        .watched_sources
        .iter()
        .any(|ws| normalize_url_key(&ws.page_url) == target_key)
    {
        return;
    }

    game.watched_sources.push(WatchedSource {
        site_id: site_id.trim().to_string(),
        site_name: site_name.trim().to_string(),
        page_url,
        latest_version: None,
        checked_at: None,
    });
}

/// Removes any watched source matching `page_url` (normalized, trimmed, case-insensitive).
pub fn remove_watched_source(game: &mut GameEntry, page_url: &str) {
    let target_key = normalize_url_key(page_url);
    if target_key.is_empty() {
        return;
    }
    game.watched_sources
        .retain(|ws| normalize_url_key(&ws.page_url) != target_key);
}

fn is_better_remote(candidate: &RemoteInfo, current_best: &RemoteInfo) -> bool {
    let cur_ver = current_best
        .latest_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cand_ver = candidate
        .latest_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match (cur_ver, cand_ver) {
        (None, Some(_)) => return true,
        (Some(_), None) => return false,
        (Some(cur), Some(cand)) => {
            if compare_versions(cur, cand) == VersionCompare::RemoteNewer {
                return true;
            }
            if compare_versions(cand, cur) == VersionCompare::RemoteNewer {
                return false;
            }
        }
        (None, None) => {}
    }

    // Tie-breaker 1: prefer results that have download links, then more download links.
    let cur_has_links = !current_best.download_links.is_empty();
    let cand_has_links = !candidate.download_links.is_empty();
    if cur_has_links != cand_has_links {
        return cand_has_links;
    }
    if candidate.download_links.len() != current_best.download_links.len() {
        return candidate.download_links.len() > current_best.download_links.len();
    }

    // Tie-breaker 2: prefer fresher check timestamp.
    candidate.checked_at > current_best.checked_at
}

fn push_unique_links(
    target: &mut Vec<DownloadLink>,
    seen: &mut HashSet<String>,
    links: Vec<DownloadLink>,
) {
    for link in links {
        let key = normalize_url_key(&link.url);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        target.push(link);
    }
}

fn push_unique_candidates(
    target: &mut Vec<RemoteCandidate>,
    seen_index: &mut HashMap<String, usize>,
    candidates: Vec<RemoteCandidate>,
) {
    for cand in candidates {
        let key = normalize_url_key(&cand.page_url);
        if key.is_empty() {
            continue;
        }
        if let Some(&idx) = seen_index.get(&key) {
            let existing = &mut target[idx];
            if cand.score > existing.score {
                existing.score = cand.score;
            }
            if existing.detected_version.is_none() && cand.detected_version.is_some() {
                existing.detected_version = cand.detected_version;
            }
        } else {
            let idx = target.len();
            seen_index.insert(key, idx);
            target.push(cand);
        }
    }
}

/// Selects the best `RemoteInfo` across multiple sites/watched sources for the same game.
///
/// Chooses the result with the highest version via `version::compare_versions` (preferring a
/// result with download links on version ties), and cleanly merges & deduplicates
/// `download_links` and `candidates` across all supplied results with the winner's entries first.
pub fn pick_best_remote(mut results: Vec<RemoteInfo>) -> Option<RemoteInfo> {
    if results.is_empty() {
        return None;
    }

    let mut best_idx = 0usize;
    for i in 1..results.len() {
        if is_better_remote(&results[i], &results[best_idx]) {
            best_idx = i;
        }
    }

    let mut best = results.remove(best_idx);

    let mut merged_links = Vec::new();
    let mut seen_links = HashSet::new();
    push_unique_links(&mut merged_links, &mut seen_links, best.download_links);

    let mut merged_candidates = Vec::new();
    let mut seen_candidates = HashMap::new();
    push_unique_candidates(
        &mut merged_candidates,
        &mut seen_candidates,
        best.candidates,
    );

    for other in results {
        push_unique_links(&mut merged_links, &mut seen_links, other.download_links);
        push_unique_candidates(
            &mut merged_candidates,
            &mut seen_candidates,
            other.candidates,
        );
    }

    best.download_links = merged_links;
    best.candidates = merged_candidates;
    Some(best)
}

/// Returns whether a periodic background update check is due.
///
/// Returns `false` when `interval_hours == 0` (auto-check disabled), `true` when
/// `last_checked` is `None`, or `true` when `now - last_checked >= interval_hours`.
pub fn is_auto_check_due(
    interval_hours: u32,
    last_checked: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    if interval_hours == 0 {
        return false;
    }
    let Some(last) = last_checked else {
        return true;
    };
    let Some(threshold) = TimeDelta::try_hours(i64::from(interval_hours)) else {
        return false;
    };
    now.signed_duration_since(last) >= threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, VersionSource};
    use notify::event::{
        AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode,
    };

    fn sample_game(detected: Option<&str>, manual: Option<&str>) -> GameEntry {
        GameEntry {
            id: "game_1".to_string(),
            name: "Hades II".to_string(),
            folder_name: "Hades II".to_string(),
            path: PathBuf::from(r"D:\Games\Hades II"),
            scan_root: PathBuf::from(r"D:\Games"),
            drive: "D:".to_string(),
            executable: None,
            detected_version: detected.map(String::from),
            version_source: VersionSource::FolderName,
            manual_version: manual.map(String::from),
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

    fn sample_remote(
        site_id: &str,
        site_name: &str,
        url: &str,
        version: Option<&str>,
        links: Vec<DownloadLink>,
        candidates: Vec<RemoteCandidate>,
    ) -> RemoteInfo {
        RemoteInfo {
            site_id: site_id.to_string(),
            site_name: site_name.to_string(),
            page_url: url.to_string(),
            post_title: format!("Hades II {}", version.unwrap_or("")),
            latest_version: version.map(String::from),
            download_links: links,
            checked_at: Utc::now(),
            candidates,
            web_updated_at: None,
            web_published_at: None,
            detected_steam_appid: None,
        }
    }

    fn sample_link(host: &str, url: &str) -> DownloadLink {
        DownloadLink {
            host: host.to_string(),
            label: format!("Download via {host}"),
            url: url.to_string(),
            is_torrent: false,
        }
    }

    fn sample_candidate(site_id: &str, url: &str, score: f32, ver: Option<&str>) -> RemoteCandidate {
        RemoteCandidate {
            site_id: site_id.to_string(),
            site_name: site_id.to_string(),
            title: "Hades II".to_string(),
            page_url: url.to_string(),
            score,
            detected_version: ver.map(String::from),
            published_at: None,
            modified_at: None,
        }
    }

    #[test]
    fn classifies_top_level_watcher_events() {
        assert!(is_top_level_change(&EventKind::Create(CreateKind::Folder)));
        assert!(is_top_level_change(&EventKind::Create(CreateKind::Any)));
        assert!(is_top_level_change(&EventKind::Remove(RemoveKind::Folder)));
        assert!(is_top_level_change(&EventKind::Modify(ModifyKind::Name(
            RenameMode::Both
        ))));
        assert!(is_top_level_change(&EventKind::Modify(ModifyKind::Name(
            RenameMode::To
        ))));

        assert!(!is_top_level_change(&EventKind::Modify(ModifyKind::Data(
            DataChange::Content
        ))));
        assert!(!is_top_level_change(&EventKind::Modify(
            ModifyKind::Metadata(MetadataKind::WriteTime)
        )));
        assert!(!is_top_level_change(&EventKind::Access(AccessKind::Read)));
        assert!(!is_top_level_change(&EventKind::Other));
    }

    #[test]
    fn folder_watcher_detects_new_top_level_folder_and_stops_on_drop() {
        let unique = format!(
            "gv_watcher_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&root).expect("create temp test dir");

        let folders = vec![
            ScanFolder {
                id: "f1".to_string(),
                path: root.clone(),
                label: "Temp".to_string(),
                enabled: true,
            },
            ScanFolder {
                id: "f2".to_string(),
                path: root.join("nonexistent_dir"),
                label: "Missing".to_string(),
                enabled: true,
            },
            ScanFolder {
                id: "f3".to_string(),
                path: root.clone(),
                label: "Disabled".to_string(),
                enabled: false,
            },
        ];

        let (watcher, rx) = start_folder_watcher(&folders).expect("start folder watcher");
        assert_eq!(watcher.watched_paths().len(), 1);

        let game_dir = root.join("TestGame v1.0");
        std::fs::create_dir(&game_dir).expect("create child game dir");

        let received = rx.recv_timeout(Duration::from_secs(3));
        drop(watcher);
        let _ = std::fs::remove_dir_all(&root);

        let event_path = received.expect("expected watcher event for new child folder");
        assert!(
            event_path.ends_with("TestGame v1.0") || event_path == root,
            "unexpected event path: {event_path:?}"
        );
    }

    #[test]
    fn escapes_xml_entities_and_builds_valid_toast_xml() {
        assert_eq!(
            escape_xml(r#"Hades & "II" <v1.0> 'Hotfix'"#),
            "Hades &amp; &quot;II&quot; &lt;v1.0&gt; &apos;Hotfix&apos;"
        );
        assert_eq!(escape_xml("Có bản mới\0 v2.1"), "Có bản mới v2.1");

        let xml = build_toast_xml("GameVault & Updates", "Đã có <v2.0> 'Chính thức'");
        let doc = roxmltree::Document::parse(&xml).expect("toast XML must be well-formed");
        let texts: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name("text"))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(
            texts,
            vec!["GameVault & Updates", "Đã có <v2.0> 'Chính thức'"]
        );
    }

    #[test]
    fn suppresses_ignored_remote_version_case_insensitively() {
        // Ignored remote version stays quiet as UpToDate
        assert_eq!(
            resolve_status_with_ignore(Some("v1.0.0"), Some("v1.2.0"), Some("  V1.2.0 ")),
            UpdateStatus::UpToDate
        );

        // Newer version beyond the ignored one triggers UpdateAvailable again
        assert_eq!(
            resolve_status_with_ignore(Some("v1.0.0"), Some("v1.3.0"), Some("v1.2.0")),
            UpdateStatus::UpdateAvailable
        );

        // Blank ignored version does not suppress updates
        assert_eq!(
            resolve_status_with_ignore(Some("v1.0.0"), Some("v1.2.0"), Some("   ")),
            UpdateStatus::UpdateAvailable
        );

        // No ignored version delegates directly to compute_update_status
        assert_eq!(
            resolve_status_with_ignore(Some("v1.2.0"), Some("v1.2.0"), None),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            resolve_status_with_ignore(None, Some("v1.2.0"), None),
            UpdateStatus::NeedsReview
        );
    }

    #[test]
    fn records_update_history_deduplicating_consecutive_and_capping_at_30() {
        let mut game = sample_game(Some("v1.0.0"), None);

        record_update_history(&mut game, "v1.1.0", "Site A");
        assert_eq!(game.update_history.len(), 1);
        assert_eq!(game.update_history[0].from_version.as_deref(), Some("v1.0.0"));
        assert_eq!(game.update_history[0].to_version, "v1.1.0");
        assert_eq!(game.update_history[0].site_name, "Site A");

        // Consecutive duplicate (case/whitespace variant) is skipped
        record_update_history(&mut game, "  V1.1.0 ", "Site B");
        assert_eq!(game.update_history.len(), 1);

        // Blank version is ignored
        record_update_history(&mut game, "   ", "Site B");
        assert_eq!(game.update_history.len(), 1);

        // Manual version override is used as from_version when set
        game.manual_version = Some("v1.1.0-manual".to_string());
        record_update_history(&mut game, "v1.2.0", "Site B");
        assert_eq!(game.update_history.len(), 2);
        assert_eq!(
            game.update_history[0].from_version.as_deref(),
            Some("v1.1.0-manual")
        );
        assert_eq!(game.update_history[0].to_version, "v1.2.0");

        // Cap at 30 newest entries
        for i in 3..=40 {
            record_update_history(&mut game, &format!("v1.{i}.0"), "Site C");
        }
        assert_eq!(game.update_history.len(), 30);
        assert_eq!(game.update_history[0].to_version, "v1.40.0");
        assert_eq!(game.update_history[29].to_version, "v1.11.0");
    }

    #[test]
    fn adds_and_removes_watched_sources_with_url_deduplication() {
        let mut game = sample_game(Some("v1.0"), None);

        add_watched_source(
            &mut game,
            " s1 ".to_string(),
            " FitGirl ".to_string(),
            "  https://fitgirl.example/hades-ii/  ".to_string(),
        );
        // Same URL with different case & without trailing slash must be deduplicated
        add_watched_source(
            &mut game,
            "s1".to_string(),
            "FitGirl".to_string(),
            "HTTPS://FITGIRL.EXAMPLE/hades-ii".to_string(),
        );
        // Blank URL is ignored
        add_watched_source(
            &mut game,
            "s2".to_string(),
            "Empty".to_string(),
            "   ".to_string(),
        );
        // Distinct URL is added
        add_watched_source(
            &mut game,
            "s2".to_string(),
            "DODI".to_string(),
            "https://dodi.example/hades-ii".to_string(),
        );

        assert_eq!(game.watched_sources.len(), 2);
        assert_eq!(game.watched_sources[0].site_id, "s1");
        assert_eq!(game.watched_sources[0].site_name, "FitGirl");
        assert_eq!(
            game.watched_sources[0].page_url,
            "https://fitgirl.example/hades-ii/"
        );

        remove_watched_source(&mut game, "https://fitgirl.example/hades-ii");
        assert_eq!(game.watched_sources.len(), 1);
        assert_eq!(game.watched_sources[0].site_name, "DODI");
    }

    #[test]
    fn pick_best_remote_selects_highest_version_and_merges_links_and_candidates() {
        assert!(pick_best_remote(Vec::new()).is_none());

        let older = sample_remote(
            "site_a",
            "Site A",
            "https://site-a.example/hades-ii",
            Some("v1.2.9"),
            vec![
                sample_link("Gofile", "https://gofile.io/d/shared"),
                sample_link("Pixeldrain", "https://pixeldrain.com/u/older"),
            ],
            vec![
                sample_candidate("site_a", "https://site-a.example/hades-ii", 0.90, Some("v1.2.9")),
                sample_candidate("site_shared", "https://shared.example/post/", 0.70, None),
            ],
        );

        let newer = sample_remote(
            "site_b",
            "Site B",
            "https://site-b.example/hades-ii",
            Some("v1.2.10"),
            vec![
                sample_link("Buzzheavier", "https://buzzheavier.com/new1"),
                sample_link("Gofile", "HTTPS://GOFILE.IO/d/shared/"),
            ],
            vec![
                sample_candidate("site_b", "https://site-b.example/hades-ii", 0.95, Some("v1.2.10")),
                sample_candidate("site_shared", "https://shared.example/post", 0.85, Some("v1.2.10")),
            ],
        );

        let best = pick_best_remote(vec![older, newer]).expect("must pick a winner");
        assert_eq!(best.site_id, "site_b");
        assert_eq!(best.latest_version.as_deref(), Some("v1.2.10"));

        // Winner's links come first, duplicate Gofile URL is collapsed, Pixeldrain is merged in
        assert_eq!(best.download_links.len(), 3);
        assert_eq!(best.download_links[0].host, "Buzzheavier");
        assert_eq!(best.download_links[1].host, "Gofile");
        assert_eq!(best.download_links[2].host, "Pixeldrain");

        // Candidates merged and deduplicated by URL (keeping higher score & version)
        assert_eq!(best.candidates.len(), 3);
        let shared = best
            .candidates
            .iter()
            .find(|c| c.site_id == "site_shared")
            .expect("merged shared candidate");
        assert!((shared.score - 0.85).abs() < 0.001);
        assert_eq!(shared.detected_version.as_deref(), Some("v1.2.10"));
    }

    #[test]
    fn pick_best_remote_prefers_result_with_download_links_on_version_tie() {
        let no_links = sample_remote(
            "tracker",
            "Tracker",
            "https://tracker.example/hades-ii",
            Some("v2.0.0"),
            vec![],
            vec![],
        );
        let with_links = sample_remote(
            "mirror",
            "Mirror",
            "https://mirror.example/hades-ii",
            Some("v2.0.0"),
            vec![sample_link("Gofile", "https://gofile.io/d/abc")],
            vec![],
        );

        let best = pick_best_remote(vec![no_links, with_links]).expect("must pick winner");
        assert_eq!(best.site_id, "mirror");
        assert_eq!(best.download_links.len(), 1);
    }

    #[test]
    fn evaluates_auto_check_due_accurately() {
        let now = Utc::now();

        // Disabled when interval_hours == 0
        assert!(!is_auto_check_due(0, None, now));
        assert!(!is_auto_check_due(0, Some(now - TimeDelta::hours(48)), now));

        // Due immediately when never checked
        assert!(is_auto_check_due(6, None, now));

        // Not due before interval elapses
        assert!(!is_auto_check_due(
            6,
            Some(now - TimeDelta::hours(5) - TimeDelta::minutes(59)),
            now
        ));

        // Due at exact boundary and beyond
        assert!(is_auto_check_due(6, Some(now - TimeDelta::hours(6)), now));
        assert!(is_auto_check_due(6, Some(now - TimeDelta::hours(12)), now));

        // Future timestamp (clock skew) is not due
        assert!(!is_auto_check_due(6, Some(now + TimeDelta::hours(1)), now));
    }
}
