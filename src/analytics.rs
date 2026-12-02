#![allow(dead_code)]

use crate::disk::DriveDiskInfo;
use crate::models::{GameEntry, PlayStatus, UpdateStatus};
use chrono::{DateTime, Local, Utc};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HistoryTimeBucket {
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    Older,
}

impl HistoryTimeBucket {
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Hôm nay",
            Self::Yesterday => "Hôm qua",
            Self::ThisWeek => "7 ngày qua",
            Self::ThisMonth => "30 ngày qua",
            Self::Older => "Trước đó",
        }
    }
}

/// Classify a timestamp into a human-friendly local-calendar timeline bucket.
pub fn classify_history_bucket(recorded_at: DateTime<Utc>, now: DateTime<Utc>) -> HistoryTimeBucket {
    let local_now = now.with_timezone(&Local).date_naive();
    let local_ev = recorded_at.with_timezone(&Local).date_naive();
    let days = local_now.signed_duration_since(local_ev).num_days();
    if days <= 0 {
        HistoryTimeBucket::Today
    } else if days == 1 {
        HistoryTimeBucket::Yesterday
    } else if days <= 7 {
        HistoryTimeBucket::ThisWeek
    } else if days <= 30 {
        HistoryTimeBucket::ThisMonth
    } else {
        HistoryTimeBucket::Older
    }
}

/// Collect ALL recorded update history events across the entire library, sorted newest-first.
pub fn collect_all_history_events(games: &[GameEntry]) -> Vec<TimelineEventView> {
    let mut events = Vec::new();
    for game in games {
        let display_name = game.display_name().to_string();
        for ev in &game.update_history {
            events.push(TimelineEventView {
                game_id: game.id.clone(),
                game_name: display_name.clone(),
                from_version: ev.from_version.clone(),
                to_version: ev.to_version.clone(),
                site_name: ev.site_name.clone(),
                recorded_at: ev.recorded_at,
            });
        }
    }
    events.sort_by(|a, b| {
        b.recorded_at
            .cmp(&a.recorded_at)
            .then_with(|| a.game_name.to_lowercase().cmp(&b.game_name.to_lowercase()))
    });
    events
}

#[derive(Debug, Clone)]
pub struct DriveStorageStat {
    pub drive: String,
    pub game_count: usize,
    pub games_size_bytes: u64,
    pub share_percent: f32,
    pub disk_info: Option<DriveDiskInfo>,
}

#[derive(Debug, Clone)]
pub struct TimelineEventView {
    pub game_id: String,
    pub game_name: String,
    pub from_version: Option<String>,
    pub to_version: String,
    pub site_name: String,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct DashboardSummary {
    pub total_games: usize,
    pub total_size_bytes: u64,
    pub total_playtime_seconds: u64,
    pub updates_available: usize,
    pub favorites_count: usize,
    pub unknown_version_count: usize,
    pub drive_stats: Vec<DriveStorageStat>,
    /// `(id, name, drive, size_bytes)` — up to 10 largest games.
    pub top_largest: Vec<(String, String, String, u64)>,
    /// `(id, name, playtime_seconds, last_played_at)` — up to 6 most recently played games.
    pub recently_played: Vec<(String, String, u64, DateTime<Utc>)>,
    /// `(id, name, playtime_seconds)` — up to 6 most played games.
    pub top_played: Vec<(String, String, u64)>,
    /// `(id, name, local_ver, remote_ver)` — games with an available update.
    pub updates_list: Vec<(String, String, Option<String>, Option<String>)>,
    pub status_counts: Vec<(PlayStatus, usize)>,
    /// Up to 12 newest update timeline events across all games.
    pub recent_timeline: Vec<TimelineEventView>,
}

/// Compute aggregate dashboard metrics, per-drive storage breakdown, leaderboards,
/// play-status distribution, and unified update timeline across the game library.
pub fn compute_dashboard(
    games: &[GameEntry],
    drive_disk_map: &HashMap<String, DriveDiskInfo>,
) -> DashboardSummary {
    let total_games = games.len();
    let mut total_size_bytes: u64 = 0;
    let mut total_playtime_seconds: u64 = 0;
    let mut updates_available: usize = 0;
    let mut favorites_count: usize = 0;
    let mut unknown_version_count: usize = 0;

    let mut per_drive: HashMap<String, (usize, u64)> = HashMap::new();
    let mut top_largest: Vec<(String, String, String, u64)> = Vec::new();
    let mut recently_played: Vec<(String, String, u64, DateTime<Utc>)> = Vec::new();
    let mut top_played: Vec<(String, String, u64)> = Vec::new();
    let mut updates_list: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
    let mut recent_timeline: Vec<TimelineEventView> = Vec::new();

    let mut status_buckets = [0usize; 5];

    for game in games {
        let display_name = game.display_name().to_string();
        let size = game.size_bytes.unwrap_or(0);
        total_size_bytes = total_size_bytes.saturating_add(size);
        total_playtime_seconds = total_playtime_seconds.saturating_add(game.playtime_seconds);

        if game.favorite {
            favorites_count += 1;
        }

        let effective_ver = game
            .effective_version()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if effective_ver.is_none() {
            unknown_version_count += 1;
        }

        if game.status == UpdateStatus::UpdateAvailable {
            updates_available += 1;
            let remote_ver = game
                .remote
                .as_ref()
                .and_then(|r| r.latest_version.clone())
                .filter(|v| !v.trim().is_empty());
            updates_list.push((
                game.id.clone(),
                display_name.clone(),
                effective_ver.map(str::to_string),
                remote_ver,
            ));
        }

        let drive_key = if game.drive.trim().is_empty() {
            "Local".to_string()
        } else {
            game.drive.trim().to_string()
        };
        let entry = per_drive.entry(drive_key.clone()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(size);

        if size > 0 {
            top_largest.push((game.id.clone(), display_name.clone(), drive_key, size));
        }

        if let Some(last_played) = game.last_played_at {
            recently_played.push((
                game.id.clone(),
                display_name.clone(),
                game.playtime_seconds,
                last_played,
            ));
        }

        if game.playtime_seconds > 0 {
            top_played.push((game.id.clone(), display_name.clone(), game.playtime_seconds));
        }

        let status_idx = match game.play_status {
            PlayStatus::Playing => 0,
            PlayStatus::Backlog => 1,
            PlayStatus::Completed => 2,
            PlayStatus::Paused => 3,
            PlayStatus::None => 4,
        };
        status_buckets[status_idx] += 1;

        for ev in &game.update_history {
            recent_timeline.push(TimelineEventView {
                game_id: game.id.clone(),
                game_name: display_name.clone(),
                from_version: ev.from_version.clone(),
                to_version: ev.to_version.clone(),
                site_name: ev.site_name.clone(),
                recorded_at: ev.recorded_at,
            });
        }
    }

    let mut drive_stats: Vec<DriveStorageStat> = per_drive
        .into_iter()
        .map(|(drive, (game_count, games_size_bytes))| {
            let share_percent = if total_size_bytes == 0 {
                0.0
            } else {
                ((games_size_bytes as f64 / total_size_bytes as f64) * 100.0).clamp(0.0, 100.0)
                    as f32
            };
            let disk_info = drive_disk_map
                .get(&drive)
                .copied()
                .or_else(|| drive_disk_map.get(&drive.to_ascii_uppercase()).copied())
                .or_else(|| {
                    drive_disk_map
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&drive))
                        .map(|(_, v)| *v)
                });
            DriveStorageStat {
                drive,
                game_count,
                games_size_bytes,
                share_percent,
                disk_info,
            }
        })
        .collect();
    drive_stats.sort_by(|a, b| {
        b.games_size_bytes
            .cmp(&a.games_size_bytes)
            .then_with(|| b.game_count.cmp(&a.game_count))
            .then_with(|| a.drive.to_ascii_uppercase().cmp(&b.drive.to_ascii_uppercase()))
    });

    top_largest.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    top_largest.truncate(10);

    recently_played.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    recently_played.truncate(6);

    top_played.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    top_played.truncate(6);

    updates_list.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

    let status_counts: Vec<(PlayStatus, usize)> = PlayStatus::ALL
        .iter()
        .enumerate()
        .map(|(idx, &status)| (status, status_buckets[idx]))
        .collect();

    recent_timeline.sort_by(|a, b| {
        b.recorded_at
            .cmp(&a.recorded_at)
            .then_with(|| a.game_name.to_lowercase().cmp(&b.game_name.to_lowercase()))
    });
    recent_timeline.truncate(12);

    DashboardSummary {
        total_games,
        total_size_bytes,
        total_playtime_seconds,
        updates_available,
        favorites_count,
        unknown_version_count,
        drive_stats,
        top_largest,
        recently_played,
        top_played,
        updates_list,
        status_counts,
        recent_timeline,
    }
}

/// Collect a sorted, case-insensitively deduplicated, case-preserving list of tags
/// from user custom collections and all game entries.
pub fn collect_all_tags(games: &[GameEntry], custom_collections: &[String]) -> Vec<String> {
    let mut seen: HashMap<String, String> = HashMap::new();

    for raw in custom_collections {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        seen.entry(trimmed.to_lowercase())
            .or_insert_with(|| trimmed.to_string());
    }

    for game in games {
        for raw in &game.tags {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            seen.entry(trimmed.to_lowercase())
                .or_insert_with(|| trimmed.to_string());
        }
    }

    let mut tags: Vec<String> = seen.into_values().collect();
    tags.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    tags
}

/// Returns `true` if `game` satisfies both the optional tag filter (case-insensitive)
/// and optional play status filter.
pub fn matches_tag_and_play_status(
    game: &GameEntry,
    tag_filter: Option<&str>,
    play_status_filter: Option<PlayStatus>,
) -> bool {
    if let Some(expected_status) = play_status_filter {
        if game.play_status != expected_status {
            return false;
        }
    }

    if let Some(raw_tag) = tag_filter {
        let needle = raw_tag.trim().to_lowercase();
        if !needle.is_empty()
            && !game
                .tags
                .iter()
                .any(|existing| existing.trim().to_lowercase() == needle)
        {
            return false;
        }
    }

    true
}

/// Add a tag to `game` if non-empty and not already present (case-insensitive).
/// Returns `true` if the tag was added.
pub fn add_tag_to_game(game: &mut GameEntry, tag: &str) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return false;
    }
    let needle = trimmed.to_lowercase();
    if game
        .tags
        .iter()
        .any(|existing| existing.trim().to_lowercase() == needle)
    {
        return false;
    }
    game.tags.push(trimmed.to_string());
    true
}

/// Remove a tag from `game` (case-insensitive).
/// Returns `true` if at least one matching tag was removed.
pub fn remove_tag_from_game(game: &mut GameEntry, tag: &str) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return false;
    }
    let needle = trimmed.to_lowercase();
    let before = game.tags.len();
    game.tags
        .retain(|existing| existing.trim().to_lowercase() != needle);
    game.tags.len() != before
}

/// Set `play_status` for all games whose `id` is in `ids`.
/// Returns the number of games whose status actually changed.
pub fn bulk_set_play_status(
    games: &mut [GameEntry],
    ids: &HashSet<String>,
    status: PlayStatus,
) -> usize {
    let mut updated = 0;
    for game in games {
        if ids.contains(&game.id) && game.play_status != status {
            game.play_status = status;
            updated += 1;
        }
    }
    updated
}

/// Set `track_updates` for all games whose `id` is in `ids`.
/// Returns the number of games whose tracking flag actually changed.
pub fn bulk_set_track_updates(
    games: &mut [GameEntry],
    ids: &HashSet<String>,
    track: bool,
) -> usize {
    let mut updated = 0;
    for game in games {
        if ids.contains(&game.id) && game.track_updates != track {
            game.track_updates = track;
            updated += 1;
        }
    }
    updated
}

/// Add `tag` to all games whose `id` is in `ids`.
/// Returns the number of games that received the tag.
pub fn bulk_add_tag(games: &mut [GameEntry], ids: &HashSet<String>, tag: &str) -> usize {
    if tag.trim().is_empty() {
        return 0;
    }
    let mut updated = 0;
    for game in games {
        if ids.contains(&game.id) && add_tag_to_game(game, tag) {
            updated += 1;
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{RemoteInfo, UpdateHistoryEntry, VersionSource};
    use chrono::Duration;
    use std::path::PathBuf;

    fn make_game(id: &str, name: &str, drive: &str, size_bytes: Option<u64>) -> GameEntry {
        GameEntry {
            id: id.to_string(),
            name: name.to_string(),
            folder_name: name.to_string(),
            path: PathBuf::from(format!("{drive}\\Games\\{name}")),
            scan_root: PathBuf::from(format!("{drive}\\Games")),
            drive: drive.to_string(),
            executable: None,
            detected_version: Some("v1.0".to_string()),
            version_source: VersionSource::FolderName,
            manual_version: None,
            manual_name: None,
            pinned_url: None,
            pinned_site_id: None,
            remote: None,
            status: UpdateStatus::UpToDate,
            scanned_at: Utc::now(),
            size_bytes,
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
    fn empty_library_produces_zeroed_dashboard() {
        let summary = compute_dashboard(&[], &HashMap::new());
        assert_eq!(summary.total_games, 0);
        assert_eq!(summary.total_size_bytes, 0);
        assert_eq!(summary.total_playtime_seconds, 0);
        assert_eq!(summary.updates_available, 0);
        assert_eq!(summary.favorites_count, 0);
        assert_eq!(summary.unknown_version_count, 0);
        assert!(summary.drive_stats.is_empty());
        assert!(summary.top_largest.is_empty());
        assert!(summary.recently_played.is_empty());
        assert!(summary.top_played.is_empty());
        assert!(summary.updates_list.is_empty());
        assert!(summary.recent_timeline.is_empty());
        assert_eq!(summary.status_counts.len(), PlayStatus::ALL.len());
        assert!(summary.status_counts.iter().all(|(_, count)| *count == 0));
    }

    #[test]
    fn computes_dashboard_summary_drive_shares_rankings_and_timeline() {
        let base_time = Utc::now();
        let mut games = Vec::new();

        // Create 12 games across D: and E: to test truncation limits (10 largest, 6 played, 12 timeline).
        for idx in 1..=12usize {
            let drive = if idx <= 8 { "D:" } else { "E:" };
            let size = (idx as u64) * 1_000_000_000; // 1GB .. 12GB
            let mut g = make_game(
                &format!("g{idx}"),
                &format!("Game {idx:02}"),
                drive,
                Some(size),
            );
            if idx % 3 == 0 {
                g.favorite = true;
            }
            if idx == 1 || idx == 2 {
                g.detected_version = None;
            }
            if idx == 2 {
                // Manual version resolves unknown status.
                g.manual_version = Some("v2.0".to_string());
            }
            if idx <= 8 {
                g.playtime_seconds = (idx as u64) * 600;
                g.last_played_at = Some(base_time - Duration::hours((12 - idx) as i64));
            }
            g.play_status = match idx % 4 {
                0 => PlayStatus::Completed,
                1 => PlayStatus::Playing,
                2 => PlayStatus::Backlog,
                _ => PlayStatus::Paused,
            };
            if idx == 5 || idx == 10 {
                g.status = UpdateStatus::UpdateAvailable;
                g.remote = Some(RemoteInfo {
                    site_id: "s1".to_string(),
                    site_name: "SiteA".to_string(),
                    page_url: "https://example.com".to_string(),
                    post_title: g.name.clone(),
                    latest_version: Some(format!("v{idx}.5")),
                    download_links: Vec::new(),
                    checked_at: base_time,
                    candidates: Vec::new(),
                    web_updated_at: None,
                    web_published_at: None,
                    detected_steam_appid: None,
                });
            }
            // Add 2 history entries to first 7 games => 14 total events, capped at 12 newest.
            if idx <= 7 {
                g.update_history.push(UpdateHistoryEntry {
                    from_version: Some("v1.0".to_string()),
                    to_version: format!("v1.{idx}"),
                    site_name: "SiteA".to_string(),
                    recorded_at: base_time - Duration::minutes((idx * 2) as i64),
                });
                g.update_history.push(UpdateHistoryEntry {
                    from_version: Some(format!("v1.{idx}")),
                    to_version: format!("v2.{idx}"),
                    site_name: "SiteB".to_string(),
                    recorded_at: base_time - Duration::minutes((idx * 2 - 1) as i64),
                });
            }
            games.push(g);
        }

        // Add one game with no measured size to confirm it's excluded from top_largest.
        let mut unmeasured = make_game("g13", "Unmeasured", "E:", None);
        unmeasured.detected_version = Some("   ".to_string());
        games.push(unmeasured);

        let mut disk_map = HashMap::new();
        disk_map.insert(
            "D:".to_string(),
            DriveDiskInfo {
                free_bytes: 500_000_000_000,
                total_bytes: 1_000_000_000_000,
            },
        );
        disk_map.insert(
            "e:".to_string(),
            DriveDiskInfo {
                free_bytes: 250_000_000_000,
                total_bytes: 500_000_000_000,
            },
        );

        let summary = compute_dashboard(&games, &disk_map);

        // Sum(1..=12) = 78 GB
        let expected_total_bytes = 78_000_000_000u64;
        assert_eq!(summary.total_games, 13);
        assert_eq!(summary.total_size_bytes, expected_total_bytes);
        // Sum(1..=8) * 600 = 36 * 600 = 21600
        assert_eq!(summary.total_playtime_seconds, 21_600);
        assert_eq!(summary.updates_available, 2);
        assert_eq!(summary.favorites_count, 4); // 3, 6, 9, 12
        assert_eq!(summary.unknown_version_count, 2); // g1 (None) and g13 (whitespace)

        // Drive stats: E: has 9+10+11+12 = 42 GB (5 games), D: has 1..=8 = 36 GB (8 games)
        assert_eq!(summary.drive_stats.len(), 2);
        assert_eq!(summary.drive_stats[0].drive, "E:");
        assert_eq!(summary.drive_stats[0].game_count, 5);
        assert_eq!(summary.drive_stats[0].games_size_bytes, 42_000_000_000);
        assert!(summary.drive_stats[0].disk_info.is_some());
        assert_eq!(summary.drive_stats[1].drive, "D:");
        assert_eq!(summary.drive_stats[1].game_count, 8);
        assert_eq!(summary.drive_stats[1].games_size_bytes, 36_000_000_000);
        let share_sum = summary.drive_stats[0].share_percent + summary.drive_stats[1].share_percent;
        assert!((share_sum - 100.0).abs() < 0.05);

        // Top largest: up to 10, strictly descending from g12 (12GB) down to g3 (3GB)
        assert_eq!(summary.top_largest.len(), 10);
        assert_eq!(summary.top_largest[0].0, "g12");
        assert_eq!(summary.top_largest[0].3, 12_000_000_000);
        assert_eq!(summary.top_largest[9].0, "g3");
        assert_eq!(summary.top_largest[9].3, 3_000_000_000);

        // Recently played & top played: capped at 6, g8 first down to g3
        assert_eq!(summary.recently_played.len(), 6);
        assert_eq!(summary.recently_played[0].0, "g8");
        assert_eq!(summary.recently_played[5].0, "g3");
        assert_eq!(summary.top_played.len(), 6);
        assert_eq!(summary.top_played[0].0, "g8");
        assert_eq!(summary.top_played[0].2, 4800);

        // Updates list
        assert_eq!(summary.updates_list.len(), 2);
        assert_eq!(summary.updates_list[0].0, "g5");
        assert_eq!(summary.updates_list[0].2.as_deref(), Some("v1.0"));
        assert_eq!(summary.updates_list[0].3.as_deref(), Some("v5.5"));
        assert_eq!(summary.updates_list[1].0, "g10");
        assert_eq!(summary.updates_list[1].3.as_deref(), Some("v10.5"));

        // Status counts sum to total_games
        let status_sum: usize = summary.status_counts.iter().map(|(_, c)| *c).sum();
        assert_eq!(status_sum, 13);

        // Recent timeline capped at 12 and strictly descending by recorded_at
        assert_eq!(summary.recent_timeline.len(), 12);
        assert_eq!(summary.recent_timeline[0].game_id, "g1");
        assert_eq!(summary.recent_timeline[0].to_version, "v2.1");
        for pair in summary.recent_timeline.windows(2) {
            assert!(pair[0].recorded_at >= pair[1].recorded_at);
        }
    }

    #[test]
    fn tag_collection_and_multi_filter_helpers_work_case_insensitively() {
        let mut g1 = make_game("1", "Hades II", "D:", Some(100));
        g1.play_status = PlayStatus::Playing;
        assert!(add_tag_to_game(&mut g1, "  Việt hóa  "));
        assert!(!add_tag_to_game(&mut g1, "việt hóa")); // duplicate
        assert!(!add_tag_to_game(&mut g1, "   ")); // empty
        assert!(add_tag_to_game(&mut g1, "Roguelike"));

        let mut g2 = make_game("2", "Factorio", "E:", Some(200));
        g2.play_status = PlayStatus::Backlog;
        g2.tags = vec!["chiến thuật".to_string(), "Co-op".to_string()];

        let custom = vec![
            "Chiến thuật".to_string(),
            "  ".to_string(),
            "RPG".to_string(),
        ];
        let all_tags = collect_all_tags(&[g1.clone(), g2.clone()], &custom);
        // Preserves custom collection casing ("Chiến thuật") over duplicate game tag casing ("chiến thuật").
        assert_eq!(
            all_tags,
            vec!["Chiến thuật", "Co-op", "Roguelike", "RPG", "Việt hóa"]
        );

        assert!(matches_tag_and_play_status(
            &g1,
            Some("việt hóa"),
            Some(PlayStatus::Playing)
        ));
        assert!(!matches_tag_and_play_status(
            &g1,
            Some("việt hóa"),
            Some(PlayStatus::Completed)
        ));
        assert!(!matches_tag_and_play_status(&g1, Some("Co-op"), None));
        assert!(matches_tag_and_play_status(&g1, Some("   "), None));

        assert!(remove_tag_from_game(&mut g1, "VIỆT HÓA"));
        assert!(!remove_tag_from_game(&mut g1, "Việt hóa"));
        assert_eq!(g1.tags, vec!["Roguelike"]);
    }

    #[test]
    fn bulk_operations_modify_only_selected_ids_and_report_change_counts() {
        let mut games = vec![
            make_game("1", "Alpha", "D:", Some(10)),
            make_game("2", "Beta", "D:", Some(20)),
            make_game("3", "Gamma", "E:", Some(30)),
        ];
        games[0].play_status = PlayStatus::Playing;
        games[1].track_updates = false;

        let ids: HashSet<String> = ["1".to_string(), "2".to_string()].into_iter().collect();

        // Only g2 changes to Playing (g1 is already Playing; g3 is not in ids).
        assert_eq!(bulk_set_play_status(&mut games, &ids, PlayStatus::Playing), 1);
        assert_eq!(games[0].play_status, PlayStatus::Playing);
        assert_eq!(games[1].play_status, PlayStatus::Playing);
        assert_eq!(games[2].play_status, PlayStatus::None);

        // Disabling update tracking only changes g1 (g2 already false; g3 not in ids).
        assert_eq!(bulk_set_track_updates(&mut games, &ids, false), 1);
        assert!(!games[0].track_updates);
        assert!(!games[1].track_updates);
        assert!(games[2].track_updates);

        // Bulk add tag applies to both g1 and g2, then 0 on repeat.
        assert_eq!(bulk_add_tag(&mut games, &ids, "Co-op"), 2);
        assert_eq!(bulk_add_tag(&mut games, &ids, "co-op"), 0);
        assert_eq!(bulk_add_tag(&mut games, &ids, "   "), 0);
        assert_eq!(games[0].tags, vec!["Co-op"]);
        assert_eq!(games[1].tags, vec!["Co-op"]);
        assert!(games[2].tags.is_empty());
    }

    #[test]
    fn collects_uncapped_history_events_and_classifies_time_buckets() {
        let now = Utc::now();
        let mut g1 = make_game("1", "Hades II", "D:", Some(100));
        g1.update_history.push(UpdateHistoryEntry {
            from_version: Some("v1.0".into()),
            to_version: "v1.1".into(),
            site_name: "OVAgames".into(),
            recorded_at: now - Duration::hours(2),
        });
        g1.update_history.push(UpdateHistoryEntry {
            from_version: Some("v0.9".into()),
            to_version: "v1.0".into(),
            site_name: "SKIDROW".into(),
            recorded_at: now - Duration::days(45),
        });

        let mut g2 = make_game("2", "Stellaris", "E:", Some(200));
        g2.update_history.push(UpdateHistoryEntry {
            from_version: None,
            to_version: "v4.5".into(),
            site_name: "SKIDROW".into(),
            recorded_at: now - Duration::days(3),
        });

        let events = collect_all_history_events(&[g1, g2]);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].game_id, "1");
        assert_eq!(events[0].to_version, "v1.1");
        assert_eq!(events[1].game_id, "2");
        assert_eq!(events[2].to_version, "v1.0");

        assert_eq!(
            classify_history_bucket(now, now),
            HistoryTimeBucket::Today
        );
        assert_eq!(
            classify_history_bucket(now - Duration::days(1), now),
            HistoryTimeBucket::Yesterday
        );
        assert_eq!(
            classify_history_bucket(now - Duration::days(5), now),
            HistoryTimeBucket::ThisWeek
        );
        assert_eq!(
            classify_history_bucket(now - Duration::days(20), now),
            HistoryTimeBucket::ThisMonth
        );
        assert_eq!(
            classify_history_bucket(now - Duration::days(45), now),
            HistoryTimeBucket::Older
        );
    }
}
