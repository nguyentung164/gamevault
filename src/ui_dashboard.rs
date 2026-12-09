use crate::analytics::{
    self, DriveStorageStat, HistoryTimeBucket, TimelineEventView, classify_history_bucket,
    collect_all_history_events,
};
use crate::cleaner::{DuplicateGroup, JunkItem, JunkKind};
use crate::link_tools::format_copy_all_links;
use crate::models::{GameEntry, PlayStatus, UpdateStatus, format_bytes, format_playtime};
use crate::release_feed::{LibraryMatch, WebReleaseItem};
use crate::themes::card_hairline_border;
use crate::ui::{
    ActiveTab, FeedMatchFilter, FeedSubTab, GameVaultApp, HistoryRangeFilter, HistorySyncFilter,
    InspectorTab, StatusFilter, UpdatesSubTab,
};
use crate::ui_sections::{compact_version_short, render_game_mini_banner};
use chrono::{DateTime, Local, Utc};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::Input,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    tag::Tag,
};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, hsla, img, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px, relative,
};
use std::collections::{BTreeMap, HashMap, HashSet};

const ALL_JUNK_KINDS: [JunkKind; 4] = [
    JunkKind::RedistFolder,
    JunkKind::OriginalBackup,
    JunkKind::LeftoverArchive,
    JunkKind::ForeignLanguagePack,
];

fn disk_usage_color(used_pct: f32, cx: &Context<GameVaultApp>) -> Hsla {
    if used_pct >= 92.0 {
        cx.theme().danger
    } else if used_pct > 85.0 {
        cx.theme().warning
    } else {
        cx.theme().primary
    }
}

fn play_status_color(status: PlayStatus, cx: &Context<GameVaultApp>) -> Hsla {
    match status {
        PlayStatus::Playing => cx.theme().primary,
        PlayStatus::Completed => cx.theme().success,
        PlayStatus::Backlog => cx.theme().info,
        PlayStatus::Paused => cx.theme().warning,
        PlayStatus::None => cx.theme().muted_foreground,
    }
}

fn junk_kind_tag(kind: JunkKind) -> Tag {
    match kind {
        JunkKind::RedistFolder => Tag::info().small().child(kind.label()),
        JunkKind::OriginalBackup => Tag::warning().small().child(kind.label()),
        JunkKind::LeftoverArchive => Tag::danger().small().child(kind.label()),
        JunkKind::ForeignLanguagePack => Tag::secondary().small().child(kind.label()),
    }
}

fn format_relative_time(dt: DateTime<Utc>) -> String {
    let delta = Utc::now().signed_duration_since(dt);
    let secs = delta.num_seconds();
    if secs < 0 {
        return dt.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string();
    }
    if secs < 60 {
        "Vừa xong".to_string()
    } else if secs < 3600 {
        format!("{} phút trước", secs / 60)
    } else if secs < 86_400 {
        format!("{} giờ trước", secs / 3600)
    } else if secs < 7 * 86_400 {
        format!("{} ngày trước", secs / 86_400)
    } else {
        dt.with_timezone(&Local).format("%d/%m/%Y").to_string()
    }
}

fn format_date_full(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string()
}

fn section_card(_dark: bool, cx: &Context<GameVaultApp>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_2xl()
        .bg(cx.theme().group_box)
        .shadow_xs()
}

/// Fill color for a drive usage bar / badge: danger ≥ 90%, warning ≥ 80%, otherwise neutral accent.
fn drive_fill_color(used_pct: f32, cx: &Context<GameVaultApp>) -> Hsla {
    if used_pct >= 90.0 {
        cx.theme().danger
    } else if used_pct >= 80.0 {
        cx.theme().warning
    } else {
        cx.theme().chart_1
    }
}

/// Compact "[94% đầy]" badge for a drive: red ≥ 90%, amber ≥ 80%, neutral below.
fn drive_fill_badge(used_pct: f32, cx: &Context<GameVaultApp>) -> gpui_kit::Div {
    let (bg, fg) = if used_pct >= 90.0 {
        (cx.theme().danger.opacity(0.16), cx.theme().danger)
    } else if used_pct >= 80.0 {
        (cx.theme().warning.opacity(0.16), cx.theme().warning)
    } else {
        (cx.theme().secondary, cx.theme().muted_foreground)
    };
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .bg(bg)
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(format!("{used_pct:.0}% đầy"))
}

/// Unified 56px page header used by Release Radar & Cleaner pages (Linear/Raycast style).
fn page_header(
    icon: IconName,
    accent: Hsla,
    title: &'static str,
    subtitle: String,
    trailing: AnyElement,
    cx: &Context<GameVaultApp>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .w_full()
        .min_h(px(56.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(36.))
                        .flex_shrink_0()
                        .rounded_xl()
                        .bg(accent.opacity(0.14))
                        .text_color(accent)
                        .child(Icon::new(icon).small()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(div().text_lg().font_bold().truncate().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(subtitle),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(trailing),
        )
}

impl GameVaultApp {
    // ── Dashboard & Analytics View ──────────────────────────────────────────

    pub fn render_dashboard_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = analytics::compute_dashboard(&self.data.games, &self.drive_stats);

        let played_games_count = self
            .data
            .games
            .iter()
            .filter(|g| g.playtime_seconds > 0 || g.last_played_at.is_some())
            .count();
        let no_play_history = summary.recently_played.is_empty() && summary.top_played.is_empty();

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("dashboard-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.dashboard_scroll)
                    .px_5()
                    .py_3p5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .w_full()
                            .max_w(px(1280.))
                            .mx_auto()
                            // Row 1: FM27 Studio Compact Editorial Hero (with ambient accent glow + 3 circular telemetry rings)
                            .child(self.render_dashboard_studio_hero(&summary, cx))
                            // Row 2: 4 Compact Studio KPI Cards (recessed 4px accent bars, zero borders)
                            .child(self.render_dashboard_studio_kpis(&summary, played_games_count, cx))
                            // Row 3: Bác sĩ Thư viện — Sức khỏe Kho Game & Cần xử lý (FM27 Studio signature audit card)
                            .child(self.render_dashboard_library_doctor_card(&summary, cx))
                            // Row 4: 2-Column Editorial Split — Phân bổ dung lượng (left) + Gợi ý & 1-Click (right)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_stretch()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w(px(380.))
                                            .child(self.render_macos_storage_bento_card(&summary, cx)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .w(px(350.))
                                            .flex_shrink_0()
                                            .gap_3()
                                            .child(self.render_smart_picker_card(cx))
                                            .child(self.render_dashboard_quick_actions_card(cx)),
                                    ),
                            )
                            // Below the fold: Top Largest, Play Activity, Status & Update Timeline
                            .when(no_play_history, |el| {
                                el.child(self.render_dashboard_play_tip(cx))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_start()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w(px(320.))
                                                    .child(self.render_top_largest_card(
                                                        &summary.top_largest,
                                                        cx,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w(px(320.))
                                                    .child(self.render_play_status_card(
                                                        &summary.status_counts,
                                                        summary.total_games,
                                                        cx,
                                                    )),
                                            ),
                                    )
                                    .child(self.render_update_timeline_card(
                                        &summary.recent_timeline,
                                        cx,
                                    ))
                            })
                            .when(!no_play_history, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_start()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w(px(320.))
                                                .child(self.render_top_largest_card(
                                                    &summary.top_largest,
                                                    cx,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w(px(320.))
                                                .gap_3()
                                                .child(self.render_recently_played_card(
                                                    &summary.recently_played,
                                                    cx,
                                                ))
                                                .child(
                                                    self.render_top_played_card(&summary.top_played, cx),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_start()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w(px(320.))
                                                .child(self.render_play_status_card(
                                                    &summary.status_counts,
                                                    summary.total_games,
                                                    cx,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w(px(320.))
                                                .child(self.render_update_timeline_card(
                                                    &summary.recent_timeline,
                                                    cx,
                                                )),
                                        ),
                                )
                            }),
                    ),
            )
            .vertical_scrollbar(&self.dashboard_scroll)
            .into_any_element()
    }

    /// Compute composite 0..=100 Library Health Score (drives Hero gauge + Bác sĩ Thư viện card).
    fn compute_library_health_score(&self, summary: &analytics::DashboardSummary) -> (u32, &'static str, usize, usize) {
        let total = summary.total_games;
        if total == 0 {
            return (100, "Hạng A", 0, 0);
        }
        let full_drives = summary
            .drive_stats
            .iter()
            .filter(|st| st.disk_info.is_some_and(|d| d.used_percent() >= 90.0))
            .count();
        let warn_drives = summary
            .drive_stats
            .iter()
            .filter(|st| {
                st.disk_info
                    .is_some_and(|d| d.used_percent() >= 80.0 && d.used_percent() < 90.0)
            })
            .count();
        let missing_exe = self
            .data
            .games
            .iter()
            .filter(|g| g.executable.is_none())
            .count();
        let missing_ver_ratio = summary.unknown_version_count as f32 / total as f32;
        let updates_penalty = (summary.updates_available.min(10) as u32) * 2;
        let drive_penalty = (full_drives as u32) * 14 + (warn_drives as u32) * 5;
        let ver_penalty = (missing_ver_ratio * 22.0).round() as u32;
        let exe_penalty = ((missing_exe as f32 / total as f32) * 12.0).round() as u32;
        let score = 100u32.saturating_sub(updates_penalty + drive_penalty + ver_penalty + exe_penalty);
        let grade = if score >= 85 {
            "Hạng A"
        } else if score >= 70 {
            "Hạng B"
        } else if score >= 50 {
            "Hạng C"
        } else {
            "Hạng D"
        };
        (score, grade, full_drives, missing_exe)
    }

    /// FM27 Studio Compact Editorial Hero Banner (`surface-hero` + right ambient accent glow + 3 circular 52px telemetry rings).
    fn render_dashboard_studio_hero(
        &self,
        summary: &analytics::DashboardSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let card = cx.theme().group_box;
        let elevated = cx.theme().secondary;
        let elevated_hover = crate::themes::surface_elevated_hover(dark, cx.theme());
        let well = crate::themes::surface_well(dark, cx.theme());
        let accent = cx.theme().primary;
        let accent_soft = crate::themes::accent_soft(cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = crate::themes::muted_ink(cx.theme());

        let featured = self.dash_featured_games();
        let featured_len = featured.len();
        let active_idx = if featured_len == 0 {
            0
        } else {
            self.hero_featured_index % featured_len
        };
        let hero_game = featured.get(active_idx).map(|g| (*g).clone());

        let total_games = summary.total_games;
        let ready_count = self.data.games.iter().filter(|g| g.executable.is_some()).count();
        let ready_pct = if total_games > 0 {
            ((ready_count as f32 / total_games as f32) * 100.0).round() as u32
        } else {
            0
        };
        let identified_count = total_games.saturating_sub(summary.unknown_version_count);
        let identified_pct = if total_games > 0 {
            ((identified_count as f32 / total_games as f32) * 100.0).round() as u32
        } else {
            0
        };
        let (health_score, _grade, _, _) = self.compute_library_health_score(summary);

        let last_check = self
            .data
            .games
            .iter()
            .filter_map(|g| g.remote.as_ref().map(|r| r.checked_at))
            .chain(self.data.last_auto_check_at)
            .max();
        let last_check_txt = last_check
            .map(format_relative_time)
            .unwrap_or_else(|| "Chưa check".to_string());

        let watch_active = self.data.auto_watch_folders && self.folder_watcher.is_some();

        let (hero_title, hero_meta, hero_art, hero_play_id, hero_nav_id, hero_has_exe, hero_is_running, hero_play_label) =
            if let Some(g) = hero_game {
                let art = g.cover_path.clone().or(g.banner_path.clone()).or(g.icon_path.clone());
                let mut parts = vec![format!("Ổ {}", g.drive)];
                if let Some(sz) = g.size_bytes {
                    parts.push(format_bytes(sz));
                }
                if let Some(v) = g.effective_version() {
                    parts.push(compact_version_short(v));
                }
                if g.playtime_seconds > 0 {
                    parts.push(format!("Đã chơi {}", format_playtime(g.playtime_seconds)));
                }
                let is_run = self.running_game_id.as_deref() == Some(g.id.as_str());
                let play_lbl = if is_run {
                    "Đang chạy"
                } else if g.last_played_at.is_some() {
                    "Chơi tiếp"
                } else {
                    "Chơi ngay"
                };
                (
                    g.display_name().to_string(),
                    parts.join(" · "),
                    art,
                    Some(g.id.clone()),
                    Some(g.id.clone()),
                    g.executable.is_some(),
                    is_run,
                    play_lbl,
                )
            } else {
                (
                    "Thư viện GameVault".to_string(),
                    "Thêm thư mục chứa game để quét version, ảnh bìa và theo dõi bản mới".to_string(),
                    None,
                    None,
                    None,
                    false,
                    false,
                    "Quét ổ đĩa",
                )
            };

        let mono = cx.theme().mono_font_family.clone();
        let gauge = |value_txt: String, label: &'static str, ring_col: Hsla| {
            let mono_f = mono.clone();
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(52.))
                        .rounded_full()
                        .bg(well)
                        .border_3()
                        .border_color(ring_col)
                        .font_family(mono_f)
                        .text_sm()
                        .font_bold()
                        .text_color(fg)
                        .child(value_txt),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .child(label),
                )
        };

        let health_ring_col = if health_score >= 85 {
            cx.theme().success
        } else if health_score >= 70 {
            cx.theme().info
        } else if health_score >= 50 {
            cx.theme().warning
        } else {
            cx.theme().danger
        };

        div()
            .relative()
            .w_full()
            .rounded_2xl()
            .px_4()
            .py_3p5()
            .bg(card)
            .shadow_md()
            .overflow_hidden()
            // Subtle right-side ambient accent glow (FM27 Studio `.surface-hero` radial feel)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(linear_gradient(
                        245.,
                        linear_color_stop(accent.opacity(if dark { 0.13 } else { 0.09 }), 0.0),
                        linear_color_stop(accent.opacity(0.0), 0.52),
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    // Left: Crest/Thumb + Headline + Status Pills + Action Row
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3p5()
                            .flex_1()
                            .min_w(px(340.))
                            .child(
                                // Compact Studio Crest / Featured Art Badge
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(54.))
                                    .rounded_xl()
                                    .overflow_hidden()
                                    .flex_shrink_0()
                                    .bg(elevated)
                                    .shadow_sm()
                                    .child(if let Some(path) = hero_art {
                                        img(path)
                                            .size_full()
                                            .object_fit(ObjectFit::Cover)
                                            .into_any_element()
                                    } else {
                                        div()
                                            .text_base()
                                            .font_bold()
                                            .text_color(accent)
                                            .child("GV")
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    // Row 1: Title + Status Pill + Date Pill + Featured Switcher
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xl()
                                                    .font_bold()
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(hero_title),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(accent_soft)
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(accent)
                                                    .flex_shrink_0()
                                                    .child(div().size(px(6.)).rounded_full().bg(accent))
                                                    .child(if watch_active {
                                                        format!("Live Watch · v{}", env!("CARGO_PKG_VERSION"))
                                                    } else {
                                                        format!("GameVault · v{}", env!("CARGO_PKG_VERSION"))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(elevated)
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(muted)
                                                    .flex_shrink_0()
                                                    .child(Icon::new(IconName::RefreshCw).xsmall())
                                                    .child(last_check_txt),
                                            )
                                            .when(featured_len > 1, |el| {
                                                el.child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(well)
                                                        .children((0..featured_len).map(|i| {
                                                            let is_cur = i == active_idx;
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "dash-hero-dot-{i}"
                                                                )))
                                                                .p_0p5()
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.hero_featured_index = i;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .h(px(5.))
                                                                        .w(px(if is_cur {
                                                                            14.
                                                                        } else {
                                                                            5.
                                                                        }))
                                                                        .rounded_full()
                                                                        .bg(if is_cur {
                                                                            accent
                                                                        } else {
                                                                            muted_ink.opacity(0.45)
                                                                        }),
                                                                )
                                                        })),
                                                )
                                            }),
                                    )
                                    // Row 2: Compact Telemetry Meta Line (exact FM27 Studio Row 2)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(div().truncate().child(hero_meta))
                                            .when(total_games > 0, |el| {
                                                el.child(div().text_color(muted_ink).child("·"))
                                                    .child(
                                                        div()
                                                            .id("hero-meta-games")
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(elevated)
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(elevated_hover).text_color(fg)
                                                            })
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.active_tab = ActiveTab::Library;
                                                                cx.notify();
                                                            }))
                                                            .child(format!(
                                                                "{total_games} game · {}",
                                                                format_bytes(summary.total_size_bytes)
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("hero-meta-drives")
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(elevated)
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(elevated_hover).text_color(fg)
                                                            })
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.active_tab = ActiveTab::Folders;
                                                                cx.notify();
                                                            }))
                                                            .child(format!(
                                                                "{} ổ đĩa",
                                                                summary.drive_stats.len()
                                                            )),
                                                    )
                                            }),
                                    )
                                    // Row 3: Sleek Compact Action Pills (Primary Accent + Tonal pills)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .pt_1p5()
                                            .child(
                                                // Primary Emerald/Accent CTA
                                                if let Some(pid) = hero_play_id.filter(|_| hero_has_exe) {
                                                    div()
                                                        .id("dash-hero-play")
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .h(px(32.))
                                                        .px_3()
                                                        .rounded_lg()
                                                        .bg(accent)
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(cx.theme().primary_foreground)
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().primary_hover))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.launch_game(
                                                                    pid.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(if hero_is_running {
                                                            Spinner::new()
                                                                .xsmall()
                                                                .color(cx.theme().primary_foreground)
                                                                .into_any_element()
                                                        } else {
                                                            Icon::new(IconName::Play)
                                                                .xsmall()
                                                                .into_any_element()
                                                        })
                                                        .child(hero_play_label)
                                                        .into_any_element()
                                                } else {
                                                    div()
                                                        .id("dash-hero-scan-cta")
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .h(px(32.))
                                                        .px_3()
                                                        .rounded_lg()
                                                        .bg(accent)
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(cx.theme().primary_foreground)
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().primary_hover))
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                if this.data.scan_folders.is_empty() {
                                                                    this.active_tab =
                                                                        ActiveTab::Folders;
                                                                    cx.notify();
                                                                } else {
                                                                    this.run_scan(window, cx);
                                                                }
                                                            },
                                                        ))
                                                        .child(Icon::new(IconName::RefreshCw).xsmall())
                                                        .child(if self.data.scan_folders.is_empty() {
                                                            "Thêm thư mục game"
                                                        } else {
                                                            "Quét ổ đĩa"
                                                        })
                                                        .into_any_element()
                                                },
                                            )
                                            .when_some(hero_nav_id, |el, nav_id| {
                                                el.child(
                                                    div()
                                                        .id("dash-hero-detail")
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .h(px(32.))
                                                        .px_3()
                                                        .rounded_lg()
                                                        .bg(elevated)
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(fg)
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(elevated_hover))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.navigate_to_game_and_tab(
                                                                    nav_id.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(
                                                            Icon::new(IconName::Info)
                                                                .xsmall()
                                                                .text_color(muted),
                                                        )
                                                        .child("Chi tiết game"),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id("dash-hero-check")
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .h(px(32.))
                                                    .px_3()
                                                    .rounded_lg()
                                                    .bg(elevated)
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(elevated_hover))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.check_all_games(window, cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Globe)
                                                            .xsmall()
                                                            .text_color(muted),
                                                    )
                                                    .child("Check cập nhật"),
                                            )
                                            .child(
                                                div()
                                                    .id("dash-hero-cleaner")
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .h(px(32.))
                                                    .px_3()
                                                    .rounded_lg()
                                                    .bg(elevated)
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(elevated_hover))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.active_tab = ActiveTab::Cleaner;
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::HardDrive)
                                                            .xsmall()
                                                            .text_color(muted),
                                                    )
                                                    .child("Dọn rác"),
                                            ),
                                    ),
                            ),
                    )
                    // Right: 3 Compact 52px Circular Telemetry Gauges (exact FM27 Studio Hero rings!)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_4()
                            .flex_shrink_0()
                            .child(gauge(format!("{ready_pct}%"), "Sẵn sàng", accent))
                            .child(gauge(
                                format!("{identified_pct}%"),
                                "Nhận diện Ver",
                                cx.theme().info,
                            ))
                            .child(gauge(
                                format!("{health_score}"),
                                "Sức khỏe Kho",
                                health_ring_col,
                            )),
                    ),
            )
            .into_any_element()
    }

    /// 4 Compact Studio KPI Cards (`grid-cols-4` style, recessed 4px progress bar, zero borders).
    fn render_dashboard_studio_kpis(
        &self,
        summary: &analytics::DashboardSummary,
        played_games_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let card = cx.theme().group_box;
        let card_hover = crate::themes::surface_card_hover(dark, cx.theme());
        let well = crate::themes::surface_well(dark, cx.theme());
        let accent = cx.theme().primary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = crate::themes::muted_ink(cx.theme());

        let total_games = summary.total_games;
        let has_updates = summary.updates_available > 0;
        let total_free_bytes: u64 = summary
            .drive_stats
            .iter()
            .filter_map(|s| s.disk_info.map(|d| d.free_bytes))
            .sum();
        let total_cap_bytes: u64 = summary
            .drive_stats
            .iter()
            .filter_map(|s| s.disk_info.map(|d| d.total_bytes))
            .sum();
        let free_pct = if total_cap_bytes > 0 {
            ((total_free_bytes as f64 / total_cap_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        let identified_pct = if total_games > 0 {
            ((total_games.saturating_sub(summary.unknown_version_count) as f32 / total_games as f32)
                * 100.0)
                .clamp(0.0, 100.0)
        } else {
            100.0
        };
        let updates_pct = if total_games > 0 {
            ((summary.updates_available as f32 / total_games as f32) * 100.0).clamp(6.0, 100.0)
        } else {
            0.0
        };

        let kpi_card = |id: &'static str,
                        label: &'static str,
                        value: String,
                        sub: String,
                        val_col: Hsla,
                        bar_col: Hsla,
                        bar_pct: f32| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .justify_between()
                .flex_1()
                .min_w(px(165.))
                .px_3p5()
                .py_2p5()
                .rounded_xl()
                .bg(card)
                .shadow_xs()
                .cursor_pointer()
                .hover(move |s| s.bg(card_hover))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .truncate()
                                .child(label),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_ink)
                                .flex_shrink_0()
                                .child("↗"),
                        ),
                )
                .child(
                    div()
                        .text_lg()
                        .font_bold()
                        .text_color(val_col)
                        .truncate()
                        .pt_1()
                        .child(value),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_ink)
                        .truncate()
                        .pb_2()
                        .child(sub),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(well)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(bar_col)
                                .w(relative((bar_pct / 100.0).clamp(0.03, 1.0))),
                        ),
                )
        };

        let (fourth_label, fourth_val, fourth_sub, fourth_col, fourth_pct, fourth_to_review) =
            if summary.total_playtime_seconds > 0 {
                (
                    "Tổng giờ chơi",
                    format_playtime(summary.total_playtime_seconds),
                    format!("{played_games_count} game đã chơi · ★ {}", summary.favorites_count),
                    fg,
                    ((played_games_count as f32 / total_games.max(1) as f32) * 100.0).clamp(10.0, 100.0),
                    false,
                )
            } else {
                (
                    "Thiếu version",
                    if summary.unknown_version_count > 0 {
                        format!("{}", summary.unknown_version_count)
                    } else {
                        "Đủ 100%".to_string()
                    },
                    format!("{identified_pct:.0}% thư viện đã nhận diện ver"),
                    if summary.unknown_version_count > 0 {
                        cx.theme().warning
                    } else {
                        cx.theme().success
                    },
                    identified_pct,
                    true,
                )
            };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_2p5()
            .w_full()
            .child(
                kpi_card(
                    "studio-kpi-lib",
                    "Tổng thư viện",
                    format!("{total_games} game"),
                    format!(
                        "{} trên {} ổ đĩa",
                        format_bytes(summary.total_size_bytes),
                        summary.drive_stats.len()
                    ),
                    fg,
                    accent,
                    if total_games > 0 { 100.0 } else { 8.0 },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_tab = ActiveTab::Library;
                    this.favorites_only = false;
                    this.status_filter = StatusFilter::All;
                    this.drive_filter = None;
                    cx.notify();
                })),
            )
            .child(
                kpi_card(
                    "studio-kpi-updates",
                    "Bản cập nhật mới",
                    summary.updates_available.to_string(),
                    if has_updates {
                        "Bấm để mở danh sách cập nhật".to_string()
                    } else {
                        "Mọi game đã cập nhật mới nhất".to_string()
                    },
                    if has_updates { cx.theme().warning } else { fg },
                    if has_updates { cx.theme().warning } else { cx.theme().success },
                    if has_updates { updates_pct } else { 100.0 },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                    this.active_tab = ActiveTab::Updates;
                    cx.notify();
                })),
            )
            .child(
                kpi_card(
                    "studio-kpi-space",
                    "Dung lượng trống",
                    if total_cap_bytes > 0 {
                        format_bytes(total_free_bytes)
                    } else {
                        "—".to_string()
                    },
                    if total_cap_bytes > 0 {
                        format!(
                            "Còn {free_pct:.0}% / {} trên {} ổ",
                            format_bytes(total_cap_bytes),
                            summary.drive_stats.len()
                        )
                    } else {
                        "Chưa có thông số ổ đĩa".to_string()
                    },
                    fg,
                    if free_pct < 12.0 && total_cap_bytes > 0 {
                        cx.theme().danger
                    } else {
                        accent
                    },
                    if total_cap_bytes > 0 {
                        (100.0 - free_pct).clamp(5.0, 100.0)
                    } else {
                        10.0
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_tab = ActiveTab::Cleaner;
                    cx.notify();
                })),
            )
            .child(
                kpi_card(
                    "studio-kpi-fourth",
                    fourth_label,
                    fourth_val,
                    fourth_sub,
                    fourth_col,
                    if fourth_to_review && summary.unknown_version_count > 0 {
                        cx.theme().warning
                    } else {
                        accent
                    },
                    fourth_pct,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_tab = ActiveTab::Library;
                    this.favorites_only = false;
                    this.drive_filter = None;
                    if fourth_to_review {
                        this.status_filter = StatusFilter::NeedsReview;
                    } else {
                        this.status_filter = StatusFilter::All;
                    }
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    /// Bác sĩ Thư viện — Sức khỏe Kho Game & Cần xử lý (exact FM27 Studio "Bác sĩ CLB" centerpiece card).
    fn render_dashboard_library_doctor_card(
        &self,
        summary: &analytics::DashboardSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let card = cx.theme().group_box;
        let elevated = cx.theme().secondary;
        let elevated_hover = crate::themes::surface_elevated_hover(dark, cx.theme());
        let well = crate::themes::surface_well(dark, cx.theme());
        let accent = cx.theme().primary;
        let accent_soft = crate::themes::accent_soft(cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = crate::themes::muted_ink(cx.theme());

        let (health_score, grade_label, _, _) = self.compute_library_health_score(summary);
        let (ring_col, grade_bg, grade_fg) = if health_score >= 85 {
            (cx.theme().success, cx.theme().success.opacity(0.16), cx.theme().success)
        } else if health_score >= 70 {
            (cx.theme().info, cx.theme().info.opacity(0.16), cx.theme().info)
        } else if health_score >= 50 {
            (cx.theme().warning, cx.theme().warning.opacity(0.16), cx.theme().warning)
        } else {
            (cx.theme().danger, cx.theme().danger.opacity(0.16), cx.theme().danger)
        };

        #[derive(Clone)]
        enum AuditAction {
            OpenCleaner,
            OpenGame(String),
            QuickVersion(String),
        }
        #[derive(Clone)]
        struct AuditRow {
            filter_group: u8, // 1 = updates, 2 = drives, 3 = missing version
            severity_lbl: &'static str,
            severity_col: Hsla,
            cat_lbl: &'static str,
            target: String,
            badge: String,
            badge_col: Hsla,
            headline: String,
            detail: String,
            action_lbl: &'static str,
            action_col: Hsla,
            action: AuditAction,
        }

        let mut rows: Vec<AuditRow> = Vec::new();

        // 1. Critical / Warning Drives (>= 85% full)
        for st in &summary.drive_stats {
            if let Some(d) = st.disk_info {
                let pct = d.used_percent();
                if pct >= 85.0 {
                    let critical = pct >= 90.0;
                    rows.push(AuditRow {
                        filter_group: 2,
                        severity_lbl: if critical { "Nguy cấp" } else { "Cảnh báo" },
                        severity_col: if critical { cx.theme().danger } else { cx.theme().warning },
                        cat_lbl: "Dung lượng ổ",
                        target: format!("Ổ {}", st.drive.trim_end_matches(':')),
                        badge: format!("{pct:.0}% đầy"),
                        badge_col: if critical { cx.theme().danger } else { cx.theme().warning },
                        headline: if critical {
                            "Ổ đĩa gần cạn dung lượng".to_string()
                        } else {
                            "Ổ đĩa đang đầy nhanh".to_string()
                        },
                        detail: format!(
                            "Chỉ còn trống {} / {} ({} game) — nên dọn rác hoặc chuyển game sang ổ khác.",
                            format_bytes(d.free_bytes),
                            format_bytes(d.total_bytes),
                            st.game_count
                        ),
                        action_lbl: "Dọn ổ ngay",
                        action_col: if critical { cx.theme().danger } else { cx.theme().warning },
                        action: AuditAction::OpenCleaner,
                    });
                }
            }
        }

        // 2. Updates Available
        for (id, name, local_ver, remote_ver) in summary.updates_list.iter().take(12) {
            let lv = compact_version_short(local_ver.as_deref().unwrap_or("Chưa rõ"));
            let rv = compact_version_short(remote_ver.as_deref().unwrap_or("Bản mới"));
            let game_ref = self.data.games.iter().find(|g| g.id == *id);
            let drive_lbl = game_ref
                .map(|g| format!("Ổ {}", g.drive.trim_end_matches(':')))
                .unwrap_or_else(|| "Web".to_string());
            let site = game_ref
                .and_then(|g| g.remote.as_ref())
                .map(|r| r.site_name.clone())
                .unwrap_or_else(|| "Web".to_string());
            rows.push(AuditRow {
                filter_group: 1,
                severity_lbl: "Cập nhật",
                severity_col: cx.theme().warning,
                cat_lbl: "Bản mới",
                target: name.clone(),
                badge: drive_lbl,
                badge_col: accent,
                headline: format!("{lv} → {rv}"),
                detail: format!("Đã có bản mới trên {site} — mở chi tiết để lấy link tải."),
                action_lbl: "Xem & Tải",
                action_col: accent,
                action: AuditAction::OpenGame(id.clone()),
            });
        }

        // 3. Games missing local version (top 8 largest first)
        let mut missing_ver_games: Vec<&GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| g.effective_version().is_none())
            .collect();
        missing_ver_games.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        for g in missing_ver_games.into_iter().take(8) {
            rows.push(AuditRow {
                filter_group: 3,
                severity_lbl: "Lưu ý",
                severity_col: cx.theme().info,
                cat_lbl: "Thiếu version",
                target: g.display_name().to_string(),
                badge: format!("Ổ {}", g.drive),
                badge_col: cx.theme().info,
                headline: "Chưa nhận diện được phiên bản cài đặt".to_string(),
                detail: format!(
                    "{} — điền tay 1 lần để GameVault tự so sánh bản cập nhật chính xác.",
                    g.size_bytes.map(format_bytes).unwrap_or_else(|| "Chưa đo dung lượng".into())
                ),
                action_lbl: "Điền ver",
                action_col: cx.theme().info,
                action: AuditAction::QuickVersion(g.id.clone()),
            });
        }

        let n_all = rows.len();
        let n_upd = rows.iter().filter(|r| r.filter_group == 1).count();
        let n_drv = rows.iter().filter(|r| r.filter_group == 2).count();
        let n_ver = rows.iter().filter(|r| r.filter_group == 3).count();
        let n_crit = rows
            .iter()
            .filter(|r| r.severity_lbl == "Nguy cấp")
            .count();
        let n_warn = rows
            .iter()
            .filter(|r| r.severity_lbl == "Cảnh báo" || r.severity_lbl == "Cập nhật")
            .count();
        let n_info = rows.iter().filter(|r| r.severity_lbl == "Lưu ý").count();

        let active_f = self.dashboard_audit_filter;
        let visible: Vec<AuditRow> = rows
            .into_iter()
            .filter(|r| active_f == 0 || r.filter_group == active_f)
            .take(6)
            .collect();

        let filter_pill = |idx: u8, label: &'static str, count: usize| {
            let active = active_f == idx;
            div()
                .id(SharedString::from(format!("doc-filter-{idx}")))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(26.))
                .px_2p5()
                .rounded_lg()
                .cursor_pointer()
                .text_xs()
                .when(active, |b| {
                    b.bg(elevated).text_color(fg).font_semibold()
                })
                .when(!active, |b| {
                    b.text_color(muted)
                        .hover(move |s| s.text_color(fg))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dashboard_audit_filter = idx;
                    cx.notify();
                }))
                .child(label)
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(if active { accent } else { muted_ink })
                        .child(count.to_string()),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .w_full()
            .rounded_2xl()
            .px_4()
            .py_3()
            .bg(card)
            .shadow_xs()
            // Header row (44px Health Ring + Title + Grade + Action pills)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(42.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(well)
                                    .border_3()
                                    .border_color(ring_col)
                                    .text_sm()
                                    .font_bold()
                                    .text_color(fg)
                                    .child(health_score.to_string()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_bold()
                                                    .text_color(fg)
                                                    .child("Bác sĩ Thư viện — Sức khỏe Kho Game"),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(grade_bg)
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(grade_fg)
                                                    .child(grade_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("{} game", summary.total_games))
                                            .child(div().text_color(muted_ink).child("·"))
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(if n_crit > 0 {
                                                        cx.theme().danger
                                                    } else {
                                                        muted_ink
                                                    })
                                                    .child(format!("{n_crit} nguy cấp")),
                                            )
                                            .child(div().text_color(muted_ink).child("·"))
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(if n_warn > 0 {
                                                        cx.theme().warning
                                                    } else {
                                                        muted_ink
                                                    })
                                                    .child(format!("{n_warn} cần cập nhật / cảnh báo")),
                                            )
                                            .child(div().text_color(muted_ink).child("·"))
                                            .child(
                                                div()
                                                    .text_color(muted_ink)
                                                    .child(format!("{n_info} lưu ý")),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("doc-btn-updates")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .bg(elevated)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(elevated_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                                        this.active_tab = ActiveTab::Updates;
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::ArrowDown)
                                            .xsmall()
                                            .text_color(cx.theme().warning),
                                    )
                                    .child(format!("Bản mới ({})", summary.updates_available)),
                            )
                            .child(
                                div()
                                    .id("doc-btn-rescan")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .bg(elevated)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(elevated_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_scan(window, cx);
                                    }))
                                    .child(Icon::new(IconName::RefreshCw).xsmall().text_color(muted))
                                    .child("Quét lại"),
                            ),
                    ),
            )
            // Filter pills strip (exact FM27 Studio recessed well pill bar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_xl()
                            .bg(well)
                            .child(filter_pill(0, "Tất cả", n_all))
                            .child(filter_pill(1, "Bản mới", n_upd))
                            .child(filter_pill(2, "Ổ sắp đầy", n_drv))
                            .child(filter_pill(3, "Thiếu ver", n_ver)),
                    ),
            )
            // Audit Rows (borderless tonal elevated rows with right-aligned tinted fix CTA)
            .child(if visible.is_empty() {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2p5()
                    .rounded_xl()
                    .bg(accent_soft)
                    .text_xs()
                    .font_semibold()
                    .text_color(accent)
                    .child(Icon::new(IconName::CircleCheck).xsmall())
                    .child("Không có vấn đề nào trong nhóm lọc này — kho game của bạn rất gọn gàng!")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(visible.into_iter().enumerate().map(|(i, r)| {
                        let action = r.action.clone();
                        div()
                            .id(SharedString::from(format!("doc-row-{i}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(elevated)
                            .hover(move |s| s.bg(elevated_hover))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(r.severity_col.opacity(0.16))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(r.severity_col)
                                            .child(r.severity_lbl),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(well)
                                            .text_xs()
                                            .font_medium()
                                            .text_color(muted)
                                            .child(r.cat_lbl),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .max_w(px(210.))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(fg)
                                            .truncate()
                                            .child(r.target),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(r.badge_col.opacity(0.14))
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(r.badge_col)
                                            .child(r.badge),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .when(r.filter_group == 1, |el| {
                                                el.font_family(cx.theme().mono_font_family.clone())
                                            })
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(fg)
                                            .child(r.headline),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(format!("· {}", r.detail)),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("doc-act-{i}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .bg(r.action_col.opacity(0.16))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(r.action_col)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(r.action_col.opacity(0.26)))
                                    .on_click(cx.listener(move |this, _, window, cx| match &action {
                                        AuditAction::OpenCleaner => {
                                            this.active_tab = ActiveTab::Cleaner;
                                            cx.notify();
                                        }
                                        AuditAction::OpenGame(gid) => {
                                            this.navigate_to_game_and_tab(
                                                gid.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                        AuditAction::QuickVersion(gid) => {
                                            this.open_quick_version_edit(
                                                gid.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    }))
                                    .child(r.action_lbl)
                                    .child(Icon::new(IconName::ArrowRight).xsmall()),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    /// Compact 1-Click Quick Actions Card (exact twin of FM27 Studio's bottom-right "Thao tác nhanh 1-Click").
    fn render_dashboard_quick_actions_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let elevated = cx.theme().secondary;
        let elevated_hover = crate::themes::surface_elevated_hover(dark, cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        let tile = |id: &'static str, icon: IconName, icon_col: Hsla, label: &'static str, sub: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .px_2p5()
                .py_2()
                .rounded_xl()
                .bg(elevated)
                .cursor_pointer()
                .hover(move |s| s.bg(elevated_hover))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded_lg()
                        .flex_shrink_0()
                        .bg(icon_col.opacity(0.14))
                        .text_color(icon_col)
                        .child(Icon::new(icon).xsmall()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().text_xs().font_semibold().text_color(fg).truncate().child(label))
                        .child(div().text_xs().text_color(muted).truncate().child(sub)),
                )
        };

        section_card(dark, cx)
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child("Thao tác nhanh 1-Click"))
                    .child(div().text_xs().text_color(muted).child("Lối tắt Studio")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                tile(
                                    "dash-qa-feed",
                                    IconName::Globe,
                                    accent,
                                    "Bảng tin web",
                                    "Bài mới 3 nguồn",
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_feed_tab(this.feed_sub_tab, window, cx);
                                })),
                            )
                            .child(
                                tile(
                                    "dash-qa-viethoa",
                                    IconName::BookOpen,
                                    cx.theme().info,
                                    "Việt hóa",
                                    "5 kho & AI Lab",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = ActiveTab::VietHoa;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                tile(
                                    "dash-qa-cleaner",
                                    IconName::HardDrive,
                                    cx.theme().warning,
                                    "Dọn rác ổ",
                                    "Redist & trùng",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = ActiveTab::Cleaner;
                                    cx.notify();
                                })),
                            )
                            .child(
                                tile(
                                    "dash-qa-folders",
                                    IconName::FolderOpen,
                                    cx.theme().chart_3,
                                    "Thư mục quét",
                                    "Quản lý ổ game",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = ActiveTab::Folders;
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// One slim tip line replacing the two bulky "Chơi gần đây" / "Chơi nhiều nhất" empty states.
    fn render_dashboard_play_tip(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2p5()
            .px_4()
            .py_2p5()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(card_hairline_border(self.data.dark_mode))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .bg(cx.theme().chart_3.opacity(0.16))
                    .text_color(cx.theme().chart_3)
                    .child(Icon::new(IconName::Play).xsmall()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Mẹo: khởi chạy game ngay trong GameVault để tự ghi giờ chơi — mục Chơi gần đây & Chơi nhiều nhất sẽ hiện ra sau phiên đầu tiên."),
            )
            .into_any_element()
    }

    /// Up to 5 featured games for the Hero carousel: recently played → favorites → newest with artwork.
    fn dash_featured_games(&self) -> Vec<&GameEntry> {
        let mut recent: Vec<&GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| g.last_played_at.is_some())
            .collect();
        recent.sort_by(|a, b| b.last_played_at.cmp(&a.last_played_at));
        let favorites = self.data.games.iter().filter(|g| g.favorite);
        let mut with_art: Vec<&GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| g.banner_path.is_some())
            .collect();
        with_art.sort_by(|a, b| b.installed_at.cmp(&a.installed_at));

        let mut out: Vec<&GameEntry> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for g in recent.into_iter().chain(favorites).chain(with_art) {
            if out.len() >= 5 {
                break;
            }
            if seen.insert(g.id.as_str()) {
                out.push(g);
            }
        }
        if out.is_empty() {
            if let Some(g) = self.data.games.first() {
                out.push(g);
            }
        }
        out
    }

    #[allow(dead_code)]
    /// Asymmetric Bento Top Row: WOW Hero banner (left) + 3 smart KPI tiles (right).
    fn render_dashboard_bento_hero(
        &self,
        summary: &analytics::DashboardSummary,
        played_games_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let hairline = card_hairline_border(dark);
        let featured = self.dash_featured_games();
        let featured_len = featured.len();
        let active_idx = if featured_len == 0 {
            0
        } else {
            self.hero_featured_index % featured_len
        };
        let hero_game: Option<GameEntry> = featured.get(active_idx).map(|g| (*g).clone());

        let white = hsla(0., 0., 1.0, 1.0);

        let hero_card = if let Some(g) = hero_game {
            let play_id = g.id.clone();
            let nav_id = g.id.clone();
            let has_exe = g.executable.is_some();
            let is_running = self.running_game_id.as_deref() == Some(g.id.as_str());
            let art_path = g
                .banner_path
                .as_ref()
                .or(g.cover_path.as_ref())
                .cloned();
            let accent = art_path
                .as_deref()
                .and_then(crate::themes::extract_dominant_accent)
                .unwrap_or(cx.theme().primary);
            let kicker = if let Some(lp) = g.last_played_at {
                format!("Tiếp tục chơi • {}", format_relative_time(lp))
            } else if g.favorite {
                "Game yêu thích nổi bật".to_string()
            } else {
                "Nổi bật trong thư viện".to_string()
            };
            let play_label = if is_running {
                "Đang chơi"
            } else if g.last_played_at.is_some() {
                "Chơi tiếp"
            } else {
                "Chơi ngay"
            };
            let mut meta_parts = vec![format!("Ổ {}", g.drive)];
            if let Some(sz) = g.size_bytes {
                meta_parts.push(format_bytes(sz));
            }
            if g.playtime_seconds > 0 {
                meta_parts.push(format!("Đã chơi {}", format_playtime(g.playtime_seconds)));
            }
            if let Some(v) = g.effective_version() {
                meta_parts.push(compact_version_short(v));
            }

            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(360.))
                .h(px(220.))
                .rounded_2xl()
                .overflow_hidden()
                .shadow_md()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(accent.opacity(0.4))
                .child(if let Some(path) = art_path {
                    img(path)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .bg(linear_gradient(
                            135.,
                            linear_color_stop(accent.opacity(0.65), 0.0),
                            linear_color_stop(cx.theme().secondary, 1.0),
                        ))
                        .into_any_element()
                })
                // Scrim 1: vertical (top clear → bottom deep) for title legibility
                .child(div().absolute().inset_0().bg(linear_gradient(
                    180.,
                    linear_color_stop(hsla(0., 0., 0., 0.06), 0.0),
                    linear_color_stop(hsla(0., 0., 0., 0.88), 1.0),
                )))
                // Scrim 2: horizontal (left deep → right clear) so text stays crisp on any artwork
                .child(div().absolute().inset_0().bg(linear_gradient(
                    90.,
                    linear_color_stop(hsla(0., 0., 0., 0.62), 0.0),
                    linear_color_stop(hsla(0., 0., 0., 0.0), 0.72),
                )))
                // Subtle accent glow rising from bottom-left
                .child(div().absolute().inset_0().bg(linear_gradient(
                    45.,
                    linear_color_stop(accent.opacity(0.22), 0.0),
                    linear_color_stop(accent.opacity(0.0), 0.55),
                )))
                .child(
                    div()
                        .absolute()
                        .top_3()
                        .left_3p5()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(hsla(0., 0., 0., 0.48))
                        .border_1()
                        .border_color(hsla(0., 0., 1., 0.12))
                        .text_xs()
                        .font_medium()
                        .text_color(hsla(0., 0., 0.96, 0.95))
                        .child(div().size(px(6.)).rounded_full().bg(accent))
                        .child(kicker),
                )
                // Pagination dots (top-right) to flip between top featured games
                .when(featured_len > 1, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_3()
                            .right_3p5()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_0p5()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(hsla(0., 0., 0., 0.42))
                            .children((0..featured_len).map(|i| {
                                let is_active = i == active_idx;
                                div()
                                    .id(SharedString::from(format!("dash-hero-dot-{i}")))
                                    .p_1()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.hero_featured_index = i;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .h(px(6.))
                                            .w(px(if is_active { 18. } else { 6. }))
                                            .rounded_full()
                                            .bg(if is_active {
                                                hsla(0., 0., 1., 0.96)
                                            } else {
                                                hsla(0., 0., 1., 0.42)
                                            }),
                                    )
                            })),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .p_5()
                        .flex()
                        .flex_row()
                        .items_end()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .text_2xl()
                                        .font_bold()
                                        .text_color(white)
                                        .truncate()
                                        .child(g.display_name().to_string()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(0., 0., 0.92, 0.9))
                                        .truncate()
                                        .child(meta_parts.join(" • ")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                // Glass pill "Chi tiết"
                                .child(
                                    div()
                                        .id("dash-hero-detail")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(32.))
                                        .px_3p5()
                                        .rounded_full()
                                        .bg(hsla(0., 0., 1., 0.14))
                                        .border_1()
                                        .border_color(hsla(0., 0., 1., 0.25))
                                        .text_sm()
                                        .font_medium()
                                        .text_color(white)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hsla(0., 0., 1., 0.22)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                nav_id.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(Icon::new(IconName::Info).xsmall().text_color(white))
                                        .child("Chi tiết"),
                                )
                                .when(has_exe, |el| {
                                    el.child(
                                        Button::new("dash-hero-play")
                                            .primary()
                                            .icon(IconName::Play)
                                            .loading(is_running)
                                            .label(play_label)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.launch_game(play_id.clone(), window, cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .into_any_element()
        } else {
            // Empty library warm onboarding Bento Hero
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .min_w(px(360.))
                .h(px(220.))
                .p_5()
                .gap_3()
                .rounded_2xl()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(hairline)
                .shadow_xs()
                .child(Icon::new(IconName::FolderOpen).large().text_color(cx.theme().primary))
                .child(
                    div()
                        .text_base()
                        .font_bold()
                        .child("Bắt đầu xây dựng thư viện GameVault"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Thêm thư mục chứa game của bạn để tự quét version, ảnh bìa Steam và theo dõi bản cập nhật."),
                )
                .child(
                    Button::new("dash-empty-folders")
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label("Thêm thư mục game")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Folders;
                            cx.notify();
                        })),
                )
                .into_any_element()
        };

        // ── KPI tiles data ──
        let has_updates = summary.updates_available > 0;
        let update_names: Vec<String> = summary
            .updates_list
            .iter()
            .take(2)
            .map(|(_, name, _, _)| name.clone())
            .collect();
        let more_updates = summary.updates_list.len().saturating_sub(update_names.len());
        let updates_caption = if !has_updates {
            "Mọi game đã được cập nhật".to_string()
        } else if update_names.is_empty() {
            "Bấm Xem để mở danh sách".to_string()
        } else if more_updates > 0 {
            format!("{} +{more_updates}", update_names.join(", "))
        } else {
            update_names.join(", ")
        };

        let total_games = summary.total_games;
        let ready_count = self
            .data
            .games
            .iter()
            .filter(|g| g.executable.is_some())
            .count();
        // (label, value, caption, accent, progress %, click target)
        let (smart_label, smart_value, smart_caption, smart_accent, smart_progress, smart_target): (
            &'static str,
            String,
            String,
            Hsla,
            Option<f32>,
            Option<ActiveTab>,
        ) = if summary.total_playtime_seconds > 0 {
            (
                "Giờ chơi",
                format_playtime(summary.total_playtime_seconds),
                format!("{played_games_count} game • ★ {}", summary.favorites_count),
                cx.theme().chart_3,
                None,
                None,
            )
        } else if let Some(rep) = &self.viethoa_tech_report {
            let feasible = rep.direct_count + rep.auto_translate_count;
            let pct = if rep.scanned_games > 0 {
                feasible as f32 / rep.scanned_games as f32 * 100.0
            } else {
                0.0
            };
            (
                "Tự Việt hóa",
                feasible.to_string(),
                format!("/{} game khả thi", rep.scanned_games),
                cx.theme().chart_4,
                Some(pct),
                Some(ActiveTab::VietHoa),
            )
        } else {
            let pct = if total_games > 0 {
                ready_count as f32 / total_games as f32 * 100.0
            } else {
                0.0
            };
            (
                "Sức khỏe thư viện",
                format!("{pct:.0}%"),
                format!("{ready_count}/{total_games} sẵn sàng chơi"),
                cx.theme().chart_4,
                Some(pct),
                Some(ActiveTab::Library),
            )
        };

        let unknown_count = summary.unknown_version_count.min(total_games);
        let has_unknown_ver = unknown_count > 0;
        let identified_pct = if total_games > 0 {
            (total_games - unknown_count) as f32 / total_games as f32 * 100.0
        } else {
            0.0
        };

        let tile_base = |id: &'static str, cx: &Context<Self>| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .justify_between()
                .flex_1()
                .min_w_0()
                .h(px(104.))
                .p_3()
                .rounded_2xl()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(hairline)
                .shadow_xs()
        };

        let side_kpis = div()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(330.))
            .flex_shrink_0()
            // Top tile: Updates available
            .child(
                div()
                    .id("dash-bento-updates")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .h(px(104.))
                    .px_4()
                    .py_3()
                    .rounded_2xl()
                    .bg(if has_updates {
                        cx.theme().group_box.blend(cx.theme().warning.opacity(0.10))
                    } else {
                        cx.theme().group_box
                    })
                    .border_1()
                    .border_color(if has_updates {
                        cx.theme().warning.opacity(0.28)
                    } else {
                        hairline
                    })
                    .shadow_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if has_updates {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .child(
                                        Icon::new(if has_updates {
                                            IconName::ArrowDown
                                        } else {
                                            IconName::CircleCheck
                                        })
                                        .xsmall()
                                        .text_color(if has_updates {
                                            cx.theme().warning
                                        } else {
                                            cx.theme().success
                                        }),
                                    )
                                    .child("Bản cập nhật mới"),
                            )
                            .child(
                                Button::new("dash-kpi-updates-view")
                                    .ghost()
                                    .xsmall()
                                    .label("Xem →")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                                        this.active_tab = ActiveTab::Updates;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_2p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .flex_shrink_0()
                                    .text_color(if has_updates {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .child(summary.updates_available.to_string()),
                            )
                            .child(
                                div()
                                    .pb_1()
                                    .min_w_0()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(updates_caption),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    // Bottom-left smart tile: Playtime OR Library health / Auto Việt hóa
                    .child(
                        tile_base("dash-bento-smart", cx)
                            .when_some(smart_target, |el, target| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if target == ActiveTab::Library {
                                            this.favorites_only = false;
                                            this.play_status_filter = None;
                                            this.drive_filter = None;
                                            this.status_filter = StatusFilter::All;
                                        }
                                        this.active_tab = target;
                                        cx.notify();
                                    }))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(smart_label),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .truncate()
                                    .text_color(smart_accent)
                                    .child(smart_value),
                            )
                            .when_some(smart_progress, |el, pct| {
                                el.child(
                                    Progress::new("dash-bento-smart-prog")
                                        .xsmall()
                                        .color(smart_accent)
                                        .value(pct),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(smart_caption),
                            ),
                    )
                    // Bottom-right tile: Missing version + identified progress
                    .child(
                        tile_base("dash-bento-unknown-mini", cx)
                            .when(has_unknown_ver, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.favorites_only = false;
                                        this.play_status_filter = None;
                                        this.drive_filter = None;
                                        this.status_filter = StatusFilter::NeedsReview;
                                        this.active_tab = ActiveTab::Library;
                                        cx.notify();
                                    }))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(if has_unknown_ver {
                                                "Thiếu ver"
                                            } else {
                                                "Version"
                                            }),
                                    )
                                    .when(has_unknown_ver, |el| {
                                        el.child(
                                            Icon::new(IconName::ChevronRight)
                                                .xsmall()
                                                .text_color(cx.theme().muted_foreground),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .text_color(if has_unknown_ver {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().success
                                    })
                                    .child(if has_unknown_ver {
                                        unknown_count.to_string()
                                    } else {
                                        "Đủ".to_string()
                                    }),
                            )
                            .child(
                                Progress::new("dash-bento-ver-prog")
                                    .xsmall()
                                    .color(if has_unknown_ver {
                                        cx.theme().chart_1
                                    } else {
                                        cx.theme().success
                                    })
                                    .value(identified_pct),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!("{identified_pct:.0}% đã nhận diện")),
                            ),
                    ),
            );

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .child(hero_card)
            .child(side_kpis)
            .into_any_element()
    }

    /// macOS Storage-style horizontal segmented bar + drive space breakdown in one crisp Bento card.
    fn render_macos_storage_bento_card(
        &self,
        summary: &analytics::DashboardSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let top5_ids: std::collections::HashSet<&str> = summary
            .top_largest
            .iter()
            .take(5)
            .map(|(id, _, _, _)| id.as_str())
            .collect();
        let top5_bytes: u64 = summary
            .top_largest
            .iter()
            .take(5)
            .map(|(_, _, _, sz)| *sz)
            .sum();
        let unplayed_bytes: u64 = self
            .data
            .games
            .iter()
            .filter(|g| {
                !top5_ids.contains(g.id.as_str())
                    && g.playtime_seconds == 0
                    && g.last_played_at.is_none()
            })
            .filter_map(|g| g.size_bytes)
            .sum();
        let junk_bytes: u64 = self
            .cleaner_report
            .as_ref()
            .map(|r| r.total_junk_bytes.saturating_add(r.total_duplicate_reclaimable_bytes))
            .unwrap_or(0);
        let other_bytes = summary
            .total_size_bytes
            .saturating_sub(top5_bytes.saturating_add(unplayed_bytes));
        let denom = (summary.total_size_bytes.saturating_add(junk_bytes)).max(1) as f32;

        let segments: Vec<(&'static str, u64, Hsla)> = vec![
            ("Top 5 game nặng", top5_bytes, cx.theme().chart_1),
            ("Game chưa mở", unplayed_bytes, cx.theme().chart_2),
            ("Game khác", other_bytes, cx.theme().chart_3),
            ("File rác (Cleaner)", junk_bytes, cx.theme().chart_5),
        ];

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::HardDrive).small().text_color(cx.theme().chart_1))
                            .child(div().text_sm().font_semibold().child("Phân bổ dung lượng")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{} game • {}",
                                summary.total_games,
                                format_bytes(summary.total_size_bytes)
                            )),
                    ),
            )
            // Segmented bar (chart_1 / chart_2 / chart_3 / chart_5 — clearly separated hues)
            .when(summary.total_size_bytes > 0, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .w_full()
                                .h(px(12.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(cx.theme().secondary)
                                .gap_0p5()
                                .children(segments.iter().filter(|(_, b, _)| *b > 0).map(
                                    |(_, bytes, col)| {
                                        let frac = (*bytes as f32 / denom).clamp(0.025, 1.0);
                                        div().h_full().w(relative(frac)).bg(*col)
                                    },
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .children(segments.iter().filter(|(_, b, _)| *b > 0).map(
                                    |(label, bytes, col)| {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .child(div().size(px(8.)).rounded_full().bg(*col))
                                            .child(
                                                div()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(*label),
                                            )
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .child(format_bytes(*bytes)),
                                            )
                                    },
                                )),
                        ),
                )
            })
            // Per-drive real Windows free space strip with unambiguous "[94% đầy]" badge
            .when(!summary.drive_stats.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_1()
                        .children(summary.drive_stats.iter().enumerate().map(|(idx, stat)| {
                            let pct_value = stat
                                .disk_info
                                .map(|d| d.used_percent())
                                .unwrap_or_else(|| {
                                    if summary.total_size_bytes > 0 {
                                        (stat.games_size_bytes as f32
                                            / summary.total_size_bytes as f32)
                                            * 100.0
                                    } else {
                                        0.0
                                    }
                                });
                            let bar_color = drive_fill_color(pct_value, cx);
                            let has_disk = stat.disk_info.is_some();
                            let free_txt = stat
                                .disk_info
                                .map(|d| {
                                    format!(
                                        "Trống {} / {} ›",
                                        format_bytes(d.free_bytes),
                                        format_bytes(d.total_bytes)
                                    )
                                })
                                .unwrap_or_else(|| format!("{} ›", format_bytes(stat.games_size_bytes)));
                            let drv_click = stat.drive.clone();
                            div()
                                .id(SharedString::from(format!("dash-seg-drv-{idx}")))
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .px_2p5()
                                .py_2()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.55))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.drive_filter = Some(drv_click.clone());
                                    this.active_tab = ActiveTab::Library;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .font_semibold()
                                                .child(format!(
                                                    "Ổ {} • {} game ({})",
                                                    stat.drive.trim_end_matches(':'),
                                                    stat.game_count,
                                                    format_bytes(stat.games_size_bytes)
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .flex_shrink_0()
                                                .when(has_disk, |row| {
                                                    row.child(drive_fill_badge(pct_value, cx))
                                                })
                                                .child(
                                                    div()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(free_txt),
                                                ),
                                        ),
                                )
                                .child(
                                    Progress::new(SharedString::from(format!(
                                        "dash-seg-prog-{idx}"
                                    )))
                                    .xsmall()
                                    .color(bar_color)
                                    .value(pct_value),
                                )
                        })),
                )
            })
            .into_any_element()
    }

    /// Smart Picker "Hôm nay chơi gì?" — full-bleed Spotlight artwork card, zero dead space.
    fn render_smart_picker_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut pool: Vec<&GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| {
                g.executable.is_some()
                    && (matches!(g.play_status, PlayStatus::Backlog | PlayStatus::Playing)
                        || g.playtime_seconds == 0)
            })
            .collect();
        if pool.is_empty() {
            pool = self.data.games.iter().collect();
        }

        let picked = if pool.is_empty() {
            None
        } else {
            let idx = (self.dashboard_pick_seed.wrapping_mul(7).wrapping_add(3)) % pool.len();
            Some(pool[idx].clone())
        };

        section_card(self.data.dark_mode, cx)
            .flex_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::StarFill).small().text_color(cx.theme().warning))
                            .child(div().text_sm().font_semibold().child("Hôm nay chơi gì?")),
                    )
                    .when(pool.len() > 1, |el| {
                        el.child(
                            Button::new("dash-picker-reroll")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .label("Đổi gợi ý")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reroll_dashboard_pick(cx);
                                })),
                        )
                    }),
            )
            .child(if let Some(g) = picked {
                let nav_art = g.id.clone();
                let nav_btn = g.id.clone();
                let play_id = g.id.clone();
                let has_exe = g.executable.is_some();
                let is_running = self.running_game_id.as_deref() == Some(g.id.as_str());
                let art_path = g
                    .banner_path
                    .as_ref()
                    .or(g.cover_path.as_ref())
                    .cloned();
                let accent = cx.theme().primary;
                let reason = if g.play_status == PlayStatus::Playing {
                    "Đang chơi dở — vào tiếp thôi!"
                } else if g.play_status == PlayStatus::Backlog {
                    "Nằm trong danh sách Chờ chơi"
                } else if g.playtime_seconds == 0 {
                    "Chưa từng mở — thử đổi gió ngay!"
                } else {
                    "Gợi ý ngẫu nhiên từ thư viện"
                };
                let drive_badge = format!(
                    "Ổ {}{}",
                    g.drive,
                    g.size_bytes
                        .map(|s| format!(" • {}", format_bytes(s)))
                        .unwrap_or_default()
                );
                let initials: String = g
                    .display_name()
                    .split_whitespace()
                    .filter_map(|w| w.chars().next())
                    .take(2)
                    .collect::<String>()
                    .to_uppercase();

                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap_3()
                    // Full-bleed Spotlight artwork (grows to fill the card height)
                    .child(
                        div()
                            .id("dash-picker-art")
                            .relative()
                            .w_full()
                            .flex_1()
                            .min_h(px(148.))
                            .rounded_xl()
                            .overflow_hidden()
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(card_hairline_border(self.data.dark_mode))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate_to_game_and_tab(nav_art.clone(), window, cx);
                            }))
                            .child(if let Some(path) = art_path {
                                img(path)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element()
                            } else {
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(linear_gradient(
                                        135.,
                                        linear_color_stop(accent.opacity(0.55), 0.0),
                                        linear_color_stop(cx.theme().chart_3.opacity(0.35), 1.0),
                                    ))
                                    .text_2xl()
                                    .font_bold()
                                    .text_color(hsla(0., 0., 1., 0.85))
                                    .child(if initials.is_empty() {
                                        "GV".to_string()
                                    } else {
                                        initials
                                    })
                                    .into_any_element()
                            })
                            .child(div().absolute().inset_0().bg(linear_gradient(
                                180.,
                                linear_color_stop(hsla(0., 0., 0., 0.0), 0.35),
                                linear_color_stop(hsla(0., 0., 0., 0.84), 1.0),
                            )))
                            .child(
                                div()
                                    .absolute()
                                    .top_2()
                                    .right_2()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(hsla(0., 0., 0., 0.55))
                                    .border_1()
                                    .border_color(hsla(0., 0., 1., 0.14))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(hsla(0., 0., 1., 0.95))
                                    .child(drive_badge),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .px_3()
                                    .pb_2p5()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_bold()
                                            .text_color(hsla(0., 0., 1., 1.))
                                            .truncate()
                                            .child(g.display_name().to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(hsla(0., 0., 0.94, 0.86))
                                            .truncate()
                                            .child(reason),
                                    ),
                            ),
                    )
                    // Dual action row: [Chi tiết] outline + [▶ Chơi ngay] soft tonal accent
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("dash-picker-detail")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .flex_1()
                                    .h(px(30.))
                                    .rounded_lg()
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .font_medium()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(crate::themes::surface_elevated_hover(
                                            self.data.dark_mode,
                                            cx.theme(),
                                        ))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.navigate_to_game_and_tab(nav_btn.clone(), window, cx);
                                    }))
                                    .child(Icon::new(IconName::Info).xsmall())
                                    .child("Chi tiết"),
                            )
                            .when(has_exe, |row| {
                                row.child(
                                    div()
                                        .id("dash-picker-play")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap_1p5()
                                        .flex_1()
                                        .h(px(30.))
                                        .rounded_lg()
                                        .bg(accent.opacity(0.16))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(accent)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(accent.opacity(0.26)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.launch_game(play_id.clone(), window, cx);
                                        }))
                                        .child(Icon::new(IconName::Play).xsmall().text_color(accent))
                                        .child(if is_running { "Đang chạy" } else { "Chơi ngay" }),
                                )
                            }),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .min_h(px(148.))
                    .rounded_xl()
                    .bg(cx.theme().secondary.opacity(0.5))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::FolderOpen).text_color(cx.theme().muted_foreground))
                    .child("Quét thư mục game để nhận gợi ý chơi mỗi ngày.")
                    .into_any_element()
            })
            .into_any_element()
    }

    #[allow(dead_code)]
    /// Unified PageHeader: "Tổng quan" + real-data insight line (+ red full-drive alerts) + last check time.
    fn render_dashboard_header(
        &self,
        summary: &analytics::DashboardSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let insight = if summary.total_games == 0 {
            "Chưa có game nào — thêm thư mục chứa game để bắt đầu.".to_string()
        } else {
            let size_part = if summary.total_size_bytes > 0 {
                format!(" · {}", format_bytes(summary.total_size_bytes))
            } else {
                String::new()
            };
            format!(
                "{} game{} trên {} ổ",
                summary.total_games,
                size_part,
                summary.drive_stats.len()
            )
        };
        let full_drive_alerts: Vec<String> = summary
            .drive_stats
            .iter()
            .filter_map(|st| {
                let pct = st.disk_info.map(|d| d.used_percent())?;
                (pct >= 90.0).then(|| format!("• Ổ {} sắp đầy ({pct:.0}%)", st.drive))
            })
            .collect();

        let last_check = self
            .data
            .games
            .iter()
            .filter_map(|g| g.remote.as_ref().map(|r| r.checked_at))
            .chain(self.data.last_auto_check_at)
            .max();
        let check_label = if self.is_checking_all {
            "Đang kiểm tra cập nhật...".to_string()
        } else if let Some(dt) = last_check {
            format!("Kiểm tra lần cuối: {}", format_relative_time(dt))
        } else {
            "Chưa kiểm tra cập nhật".to_string()
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .min_h(px(56.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_xl().font_bold().child("Tổng quan"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(div().child(insight))
                            .children(full_drive_alerts.into_iter().map(|alert| {
                                div()
                                    .font_medium()
                                    .text_color(cx.theme().danger)
                                    .child(alert)
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(cx.theme().secondary.opacity(0.7))
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.is_checking_all {
                        Spinner::new().small().color(cx.theme().primary).into_any_element()
                    } else {
                        Icon::new(IconName::RefreshCw).xsmall().into_any_element()
                    })
                    .child(check_label),
            )
            .into_any_element()
    }

    #[allow(dead_code)]
    fn render_dashboard_kpi_grid(
        &self,
        summary: &analytics::DashboardSummary,
        playing_count: usize,
        completed_count: usize,
        played_games_count: usize,
        first_unknown_ver_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_updates = summary.updates_available > 0;
        let has_unknown_ver = summary.unknown_version_count > 0;
        let total_size_sub = if summary.total_size_bytes > 0 {
            format!("Tổng dung lượng {}", format_bytes(summary.total_size_bytes))
        } else {
            "Chưa đo dung lượng ổ đĩa".to_string()
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_3()
            // 1. Total Games + Total Size
            .child(
                div()
                    .id("dash-kpi-total")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_2()
                    .min_w(px(160.))
                    .flex_1()
                    .p_3p5()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .cursor_pointer()
                    .hover(|s| s.border_color(cx.theme().primary.opacity(0.6)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_tab = ActiveTab::Library;
                        this.favorites_only = false;
                        this.play_status_filter = None;
                        this.drive_filter = None;
                        this.status_filter = StatusFilter::All;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Tổng số game"),
                            )
                            .child(
                                Icon::new(IconName::LayoutDashboard)
                                    .small()
                                    .text_color(cx.theme().primary),
                            ),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(summary.total_games.to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(total_size_sub),
                    ),
            )
            // 2. Updates Available (clickable -> ActiveTab::Updates)
            .child(
                div()
                    .id("dash-kpi-updates")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_2()
                    .min_w(px(160.))
                    .flex_1()
                    .p_3p5()
                    .rounded_xl()
                    .bg(if has_updates {
                        cx.theme().warning.opacity(0.1)
                    } else {
                        cx.theme().group_box
                    })
                    .border_1()
                    .border_color(if has_updates {
                        cx.theme().warning.opacity(0.55)
                    } else {
                        cx.theme().border
                    })
                    .cursor_pointer()
                    .hover(|s| {
                        s.border_color(if has_updates {
                            cx.theme().warning
                        } else {
                            cx.theme().primary.opacity(0.6)
                        })
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_tab = ActiveTab::Updates;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if has_updates {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .child("Bản cập nhật mới"),
                            )
                            .child(
                                Icon::new(if has_updates {
                                    IconName::TriangleAlert
                                } else {
                                    IconName::CircleCheck
                                })
                                .small()
                                .text_color(if has_updates {
                                    cx.theme().warning
                                } else {
                                    cx.theme().success
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .when(has_updates, |d| d.text_color(cx.theme().warning))
                            .child(summary.updates_available.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(if has_updates {
                                "Bấm để mở mục Có bản mới"
                            } else {
                                "Thư viện đang mới nhất"
                            }),
                    ),
            )
            // 3. Total Playtime
            .child(
                div()
                    .id("dash-kpi-playtime")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_2()
                    .min_w(px(160.))
                    .flex_1()
                    .p_3p5()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Tổng giờ chơi"),
                            )
                            .child(
                                Icon::new(IconName::Play)
                                    .small()
                                    .text_color(cx.theme().info),
                            ),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .truncate()
                            .child(format_playtime(summary.total_playtime_seconds)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(if played_games_count > 0 {
                                format!("{played_games_count} game đã ghi nhận giờ chơi")
                            } else {
                                "Khởi chạy từ GameVault để đếm giờ".to_string()
                            }),
                    ),
            )
            // 4. Favorites + Playing / Completed
            .child(
                div()
                    .id("dash-kpi-favorites")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_2()
                    .min_w(px(160.))
                    .flex_1()
                    .p_3p5()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .cursor_pointer()
                    .hover(|s| s.border_color(cx.theme().warning.opacity(0.6)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.favorites_only = true;
                        this.play_status_filter = None;
                        this.active_tab = ActiveTab::Library;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Yêu thích"),
                            )
                            .child(
                                Icon::new(if summary.favorites_count > 0 {
                                    IconName::StarFill
                                } else {
                                    IconName::Star
                                })
                                .small()
                                .text_color(cx.theme().warning),
                            ),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(summary.favorites_count.to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(format!(
                                "Đang chơi: {playing_count} • Hoàn thành: {completed_count}"
                            )),
                    ),
            )
            // 5. Unknown Version count with quick-fill action
            .child(
                div()
                    .id("dash-kpi-unknown-ver")
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_2()
                    .min_w(px(160.))
                    .flex_1()
                    .p_3p5()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .when(has_unknown_ver, |el| {
                        let first_id = first_unknown_ver_id.clone();
                        el.cursor_pointer()
                            .hover(|s| s.border_color(cx.theme().primary.opacity(0.6)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.favorites_only = false;
                                this.play_status_filter = None;
                                this.drive_filter = None;
                                this.status_filter = StatusFilter::All;
                                if let Some(id) = first_id.clone() {
                                    this.navigate_to_game_and_tab(id.clone(), window, cx);
                                    this.open_quick_version_edit(id, window, cx);
                                } else {
                                    this.active_tab = ActiveTab::Library;
                                    cx.notify();
                                }
                            }))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Chưa rõ version"),
                            )
                            .child(
                                Icon::new(IconName::Info)
                                    .small()
                                    .text_color(if has_unknown_ver {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().success
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .child(summary.unknown_version_count.to_string()),
                            )
                            .when(has_unknown_ver, |el| {
                                el.child(Tag::warning().small().child("Điền nhanh"))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(if has_unknown_ver {
                                "Bấm để mở Thư viện & điền version"
                            } else {
                                "Mọi game đã có thông tin phiên bản"
                            }),
                    ),
            )
            .into_any_element()
    }

    #[allow(dead_code)]
    fn render_drive_storage_card(
        &self,
        drive_stats: &[DriveStorageStat],
        total_size_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Phân bổ dung lượng theo ổ đĩa"),
                            ),
                    )
                    .child(Tag::secondary().small().child(format!(
                        "{} ổ đĩa • {}",
                        drive_stats.len(),
                        format_bytes(total_size_bytes)
                    ))),
            )
            .child(if drive_stats.is_empty() {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .p_3()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.5))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa có dữ liệu ổ đĩa. Hãy thêm thư mục game và quét ổ đĩa."),
                    )
                    .child(
                        Button::new("dash-drive-add-folder")
                            .outline()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .label("Thư mục quét")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = ActiveTab::Folders;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .children(drive_stats.iter().enumerate().map(|(idx, stat)| {
                        let drive_filter_val = stat.drive.clone();
                        let game_share = stat.share_percent;

                        let (pct_value, bar_color, disk_summary, is_high_usage) =
                            if let Some(disk) = stat.disk_info {
                                let used_pct = disk.used_percent();
                                let col = disk_usage_color(used_pct, cx);
                                let text = format!(
                                    "Còn trống {} / {} • Đã dùng {:.0}%",
                                    format_bytes(disk.free_bytes),
                                    format_bytes(disk.total_bytes),
                                    used_pct
                                );
                                (used_pct, col, text, used_pct > 85.0)
                            } else {
                                (
                                    game_share,
                                    cx.theme().primary,
                                    format!("Chiếm {:.1}% thư viện game", game_share),
                                    false,
                                )
                            };

                        div()
                            .id(SharedString::from(format!("dash-drive-row-{idx}")))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_xl()
                            .bg(if is_high_usage {
                                bar_color.opacity(0.08)
                            } else {
                                cx.theme().secondary.opacity(0.6)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.drive_filter = Some(drive_filter_val.clone());
                                this.favorites_only = false;
                                this.active_tab = ActiveTab::Library;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .child(
                                                Tag::primary().small().child(stat.drive.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(format!(
                                                        "{} game • {}",
                                                        stat.game_count,
                                                        format_bytes(stat.games_size_bytes)
                                                    )),
                                            )
                                            .when(game_share > 0.0, |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!(
                                                            "({:.1}% thư viện)",
                                                            game_share
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .flex_shrink_0()
                                            .when(is_high_usage, |el| {
                                                el.child(
                                                    if pct_value >= 92.0 {
                                                        Tag::danger().small().child("Ổ sắp đầy")
                                                    } else {
                                                        Tag::warning().small().child(">85% đầy")
                                                    },
                                                )
                                            })
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if is_high_usage {
                                                        bar_color
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    })
                                                    .child(disk_summary),
                                            ),
                                    ),
                            )
                            .child(
                                Progress::new(SharedString::from(format!(
                                    "dash-drive-prog-{idx}"
                                )))
                                .small()
                                .color(bar_color)
                                .value(pct_value),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_top_largest_card(
        &self,
        top_largest: &[(String, String, String, u64)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let max_bytes = top_largest
            .first()
            .map(|(_, _, _, sz)| *sz)
            .unwrap_or(1)
            .max(1);

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(div().text_sm().font_semibold().child("Top 10 Game nặng nhất")),
                    )
                    .child(Tag::secondary().small().child(format!("{} game", top_largest.len()))),
            )
            .child(if top_largest.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .py_6()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Inbox).small())
                    .child("Chưa có dữ liệu dung lượng game. Dung lượng sẽ được tính tự động nền.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(top_largest.iter().enumerate().map(
                        |(idx, (id, name, drive, size_bytes))| {
                            let nav_id = id.clone();
                            let frac = (*size_bytes as f32 / max_bytes as f32).clamp(0.04, 1.0);
                            let rank_label = format!("#{}", idx + 1);
                            let bar_color = if idx == 0 {
                                cx.theme().warning
                            } else {
                                cx.theme().primary
                            };

                            div()
                                .id(SharedString::from(format!("dash-largest-{idx}")))
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .px_2p5()
                                .py_2()
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.navigate_to_game_and_tab(nav_id.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .w(px(24.))
                                                        .flex_shrink_0()
                                                        .text_xs()
                                                        .font_bold()
                                                        .text_color(if idx < 3 {
                                                            cx.theme().primary
                                                        } else {
                                                            cx.theme().muted_foreground
                                                        })
                                                        .child(rank_label),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .truncate()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(name.clone()),
                                                )
                                                .child(
                                                    Tag::secondary()
                                                        .small()
                                                        .child(drive.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .flex_shrink_0()
                                                .child(format_bytes(*size_bytes)),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.))
                                        .rounded_full()
                                        .bg(cx.theme().secondary)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(bar_color)
                                                .w(relative(frac)),
                                        ),
                                )
                        },
                    ))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_recently_played_card(
        &self,
        recently_played: &[(String, String, u64, DateTime<Utc>)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Calendar)
                                    .small()
                                    .text_color(cx.theme().info),
                            )
                            .child(div().text_sm().font_semibold().child("Chơi gần đây")),
                    )
                    .child(
                        Tag::secondary()
                            .small()
                            .child(format!("{} game", recently_played.len())),
                    ),
            )
            .child(if recently_played.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .py_5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Play).small())
                    .child("Chưa có game nào được khởi chạy qua GameVault.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(recently_played.iter().enumerate().map(
                        |(idx, (id, name, playtime_secs, last_played))| {
                            let nav_id = id.clone();
                            let play_id = id.clone();
                            let is_running = self.running_game_id.as_deref() == Some(id.as_str());

                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_2p5()
                                .py_2()
                                .rounded_lg()
                                .bg(cx.theme().background.opacity(0.5))
                                .hover(|s| s.border_color(cx.theme().primary.opacity(0.55)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("dash-recent-{idx}")))
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .min_w_0()
                                        .flex_1()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                nav_id.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .truncate()
                                                .child(name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "{} • Tổng: {}",
                                                    format_relative_time(*last_played),
                                                    format_playtime(*playtime_secs)
                                                )),
                                        ),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "dash-recent-play-{idx}"
                                    )))
                                    .when(is_running, |b| b.success())
                                    .when(!is_running, |b| b.primary())
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label(if is_running { "Đang chạy" } else { "Chơi" })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.launch_game(play_id.clone(), window, cx);
                                    })),
                                )
                        },
                    ))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_top_played_card(
        &self,
        top_played: &[(String, String, u64)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let max_secs = top_played.first().map(|(_, _, s)| *s).unwrap_or(1).max(1);

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::StarFill)
                                    .small()
                                    .text_color(cx.theme().warning),
                            )
                            .child(div().text_sm().font_semibold().child("Chơi nhiều nhất")),
                    )
                    .child(
                        Tag::secondary()
                            .small()
                            .child(format!("{} game", top_played.len())),
                    ),
            )
            .child(if top_played.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .py_5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Inbox).small())
                    .child("Bảng xếp hạng giờ chơi sẽ xuất hiện sau phiên chơi đầu tiên.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(top_played.iter().enumerate().map(
                        |(idx, (id, name, playtime_secs))| {
                            let nav_id = id.clone();
                            let play_id = id.clone();
                            let is_running = self.running_game_id.as_deref() == Some(id.as_str());
                            let frac = (*playtime_secs as f32 / max_secs as f32).clamp(0.05, 1.0);

                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .px_2p5()
                                .py_2()
                                .rounded_lg()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "dash-top-played-{idx}"
                                                )))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .min_w_0()
                                                .flex_1()
                                                .cursor_pointer()
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.navigate_to_game_and_tab(
                                                            nav_id.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .w(px(22.))
                                                        .flex_shrink_0()
                                                        .text_xs()
                                                        .font_bold()
                                                        .text_color(cx.theme().warning)
                                                        .child(format!("#{}", idx + 1)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .truncate()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .flex_shrink_0()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(cx.theme().info)
                                                        .child(format_playtime(*playtime_secs)),
                                                )
                                                .child(
                                                    Button::new(SharedString::from(format!(
                                                        "dash-top-play-btn-{idx}"
                                                    )))
                                                    .outline()
                                                    .xsmall()
                                                    .icon(IconName::Play)
                                                    .tooltip(if is_running {
                                                        "Đang chạy"
                                                    } else {
                                                        "Khởi chạy game"
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.launch_game(
                                                                play_id.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(4.))
                                        .rounded_full()
                                        .bg(cx.theme().secondary)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h(px(4.))
                                                .rounded_full()
                                                .bg(cx.theme().info)
                                                .w(relative(frac)),
                                        ),
                                )
                        },
                    ))
                    .into_any_element()
            })
            .into_any_element()
    }

    #[allow(dead_code)]
    fn render_active_updates_card(
        &self,
        updates_list: &[(String, String, Option<String>, Option<String>)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = updates_list.len();
        let preview_limit = 6usize;
        let preview = &updates_list[..total.min(preview_limit)];
        let remaining = total.saturating_sub(preview_limit);

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::ArrowDown)
                                    .small()
                                    .text_color(cx.theme().warning),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Game đang có bản cập nhật mới"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(cx.theme().warning.opacity(0.16))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().warning)
                                    .child(total.to_string()),
                            ),
                    )
                    .child(
                        Button::new("dash-open-updates-tab")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowRight)
                            .label(format!("Xem tất cả ({total})"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                                this.active_tab = ActiveTab::Updates;
                                cx.notify();
                            })),
                    ),
            )
            // Clean 2-column spacious 2-line Bento rows (zero crushed "..." titles, zero harsh yellow bricks!)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(preview.chunks(2).enumerate().map(|(row_i, pair)| {
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .w_full()
                            .children(pair.iter().enumerate().map(
                                |(col_i, (id, name, local_ver, remote_ver))| {
                                    let idx = row_i * 2 + col_i;
                                    let nav_id = id.clone();
                                    let game_opt = self.data.games.iter().find(|g| g.id == *id);
                                    let local_txt = compact_version_short(
                                        local_ver.as_deref().unwrap_or("Chưa rõ"),
                                    );
                                    let remote_txt = compact_version_short(
                                        remote_ver.as_deref().unwrap_or("Bản mới"),
                                    );
                                    let drive_txt = game_opt.map(|g| format!("Ổ {}", g.drive));
                                    let remote_info = game_opt.and_then(|g| g.remote.as_ref());
                                    let source_name = remote_info
                                        .map(|r| r.site_name.clone())
                                        .filter(|s| !s.trim().is_empty());
                                    let source_date = remote_info.map(|r| match r.effective_web_date() {
                                        Some(dt) => format!(
                                            "Đăng {}",
                                            dt.with_timezone(&Local).format("%d/%m/%Y")
                                        ),
                                        None => format!("Kiểm tra {}", format_relative_time(r.checked_at)),
                                    });

                                    div()
                                        .id(SharedString::from(format!("dash-upd-item-{idx}")))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2p5()
                                        .flex_1()
                                        .min_w_0()
                                        .px_3()
                                        .py_2p5()
                                        .rounded_xl()
                                        .bg(cx.theme().secondary.opacity(0.75))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                nav_id.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .when_some(game_opt, |el, g| {
                                            el.child(render_game_mini_banner(g, 50.0, 28.0, cx))
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .text_xs()
                                                                .font_semibold()
                                                                .truncate()
                                                                .child(name.clone()),
                                                        )
                                                        .when_some(drive_txt, |row, drv| {
                                                            row.child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .px_1p5()
                                                                    .py_0p5()
                                                                    .rounded_md()
                                                                    .bg(cx.theme().chart_1.opacity(0.14))
                                                                    .text_xs()
                                                                    .font_semibold()
                                                                    .text_color(cx.theme().chart_1)
                                                                    .child(drv),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .child(
                                                            div()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .truncate()
                                                                .child(local_txt),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .child("→"),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .bg(cx.theme().warning.opacity(0.15))
                                                                .font_semibold()
                                                                .text_color(cx.theme().warning)
                                                                .child(remote_txt),
                                                        ),
                                                ),
                                        )
                                        // Right half: web source name + post date
                                        .when(source_name.is_some() || source_date.is_some(), |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .items_end()
                                                    .gap_0p5()
                                                    .flex_shrink_0()
                                                    .max_w(px(150.))
                                                    .when_some(source_name.clone(), |col, site| {
                                                        col.child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .max_w(px(150.))
                                                                .text_xs()
                                                                .font_medium()
                                                                .child(
                                                                    Icon::new(IconName::Globe)
                                                                        .xsmall()
                                                                        .text_color(cx.theme().muted_foreground),
                                                                )
                                                                .child(div().truncate().child(site)),
                                                        )
                                                    })
                                                    .when_some(source_date.clone(), |col, date| {
                                                        col.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(cx.theme().muted_foreground)
                                                                .truncate()
                                                                .child(date),
                                                        )
                                                    }),
                                            )
                                        })
                                        .child(
                                            Icon::new(IconName::ChevronRight)
                                                .xsmall()
                                                .text_color(cx.theme().muted_foreground),
                                        )
                                },
                            ))
                            .when(pair.len() == 1, |row| row.child(div().flex_1().min_w_0()))
                    })),
            )
            .when(remaining > 0, |el| {
                el.child(
                    div()
                        .id("dash-upd-more-banner")
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .py_2()
                        .rounded_xl()
                        .bg(cx.theme().secondary.opacity(0.55))
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(cx.theme().list_hover)
                                .text_color(cx.theme().foreground)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                            this.active_tab = ActiveTab::Updates;
                            cx.notify();
                        }))
                        .child(format!("Còn {remaining} game khác đang có bản cập nhật mới"))
                        .child(Icon::new(IconName::ArrowRight).xsmall()),
                )
            })
            .into_any_element()
    }

    fn render_play_status_card(
        &self,
        status_counts: &[(PlayStatus, usize)],
        total_games: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let denom = total_games.max(1) as f32;

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::ChartPie)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(div().text_sm().font_semibold().child("Trạng thái chơi")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Bấm nhãn để lọc trong Thư viện"),
                    ),
            )
            // Clickable PlayStatus pills
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .children(status_counts.iter().enumerate().map(|(idx, &(ps, count))| {
                        let dot_color = play_status_color(ps, cx);
                        div()
                            .id(SharedString::from(format!("dash-status-pill-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(cx.theme().secondary)
                            .cursor_pointer()
                            .hover(|s| s.bg(dot_color.opacity(0.16)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.play_status_filter = Some(ps);
                                this.favorites_only = false;
                                this.active_tab = ActiveTab::Library;
                                cx.notify();
                            }))
                            .child(div().size(px(8.)).rounded_full().bg(dot_color))
                            .child(div().text_xs().font_medium().child(ps.label()))
                            .child(Tag::secondary().small().child(count.to_string()))
                    })),
            )
            // Distribution breakdown bars
            .when(total_games > 0, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .children(status_counts.iter().map(|&(ps, count)| {
                            let pct = (count as f32 / denom) * 100.0;
                            let frac = (count as f32 / denom).clamp(0.0, 1.0);
                            let col = play_status_color(ps, cx);

                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(88.))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(ps.label()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(6.))
                                        .rounded_full()
                                        .bg(cx.theme().secondary)
                                        .overflow_hidden()
                                        .when(count > 0, |bar| {
                                            bar.child(
                                                div()
                                                    .h(px(6.))
                                                    .rounded_full()
                                                    .bg(col)
                                                    .w(relative(frac.max(0.02))),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(56.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("{count} ({:.0}%)", pct)),
                                )
                        })),
                )
            })
            .into_any_element()
    }

    fn render_update_timeline_card(
        &self,
        timeline: &[TimelineEventView],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_history = self.count_history_events();
        let preview_limit = 4usize;
        let preview = &timeline[..timeline.len().min(preview_limit)];
        let remaining = total_history.saturating_sub(preview.len());

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Calendar)
                                    .small()
                                    .text_color(cx.theme().success),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Lịch sử cập nhật gần đây"),
                            )
                            .when(total_history > 0, |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().secondary)
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(total_history.to_string()),
                                )
                            }),
                    )
                    .child(
                        Button::new("dash-open-history-tab")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowRight)
                            .label("Mở Nhật ký")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_feed_tab(FeedSubTab::LocalHistory, window, cx);
                            })),
                    ),
            )
            .child(if preview.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .py_6()
                    .px_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Inbox).small())
                    .child("Chưa có lịch sử cập nhật. Các bản mới được phát hiện hoặc đồng bộ sẽ ghi lại tại đây.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(preview.iter().enumerate().map(|(idx, ev)| {
                        let nav_id = ev.game_id.clone();
                        let game_opt = self.data.games.iter().find(|g| g.id == ev.game_id);
                        let is_pending = game_opt
                            .is_some_and(|g| matches!(g.status, UpdateStatus::UpdateAvailable));
                        let from_txt = compact_version_short(
                            ev.from_version
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("Chưa rõ"),
                        );
                        let to_txt = compact_version_short(&ev.to_version);
                        let site_txt = if ev.site_name.trim().is_empty() {
                            "Nguồn web".to_string()
                        } else {
                            ev.site_name.clone()
                        };

                        div()
                            .id(SharedString::from(format!("dash-timeline-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2p5()
                            .px_2p5()
                            .py_2()
                            .rounded_xl()
                            .bg(cx.theme().secondary.opacity(0.6))
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate_to_game_and_tab(nav_id.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2p5()
                                    .min_w_0()
                                    .flex_1()
                                    .child(if let Some(g) = game_opt {
                                        render_game_mini_banner(g, 42.0, 24.0, cx)
                                    } else {
                                        div()
                                            .size(px(8.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(cx.theme().success)
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(ev.game_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child(from_txt),
                                                    )
                                                    .child(
                                                        Icon::new(IconName::ArrowRight)
                                                            .xsmall()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(if is_pending {
                                                                cx.theme().warning.opacity(0.16)
                                                            } else {
                                                                cx.theme().success.opacity(0.15)
                                                            })
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(if is_pending {
                                                                cx.theme().warning
                                                            } else {
                                                                cx.theme().success
                                                            })
                                                            .child(to_txt),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(cx.theme().group_box)
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child(site_txt),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .flex_shrink_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .child(format_relative_time(ev.recorded_at)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(
                                                ev.recorded_at
                                                    .with_timezone(&Local)
                                                    .format("%H:%M • %d/%m")
                                                    .to_string(),
                                            ),
                                    ),
                            )
                    }))
                    .when(remaining > 0, |el| {
                        el.child(
                            div()
                                .id("dash-history-more")
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap_1p5()
                                .py_2()
                                .rounded_xl()
                                .bg(cx.theme().secondary.opacity(0.55))
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().muted_foreground)
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(cx.theme().list_hover)
                                        .text_color(cx.theme().foreground)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_feed_tab(FeedSubTab::LocalHistory, window, cx);
                                }))
                                .child(format!("Xem thêm {remaining} sự kiện cập nhật khác"))
                                .child(Icon::new(IconName::ArrowRight).xsmall()),
                        )
                    })
                    .into_any_element()
            })
            .into_any_element()
    }

    // ── Dedicated Release Radar (Web Feed) & Local Update History Page ──────

    pub fn render_history_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local_events_count = self.count_history_events();
        let wishlist_count = self.data.wishlist.len();
        let wishlist_new_count = self
            .data
            .wishlist
            .iter()
            .filter(|w| w.has_new_release)
            .count();
        let web_items_count = self
            .release_feed
            .as_ref()
            .map(|r| {
                r.items
                    .iter()
                    .filter(|it| {
                        !self
                            .data
                            .hidden_feed_urls
                            .iter()
                            .any(|u| u.eq_ignore_ascii_case(it.page_url.trim()))
                    })
                    .count()
            })
            .unwrap_or(0);
        let enabled_sites_count = self.data.sites.iter().filter(|s| s.enabled).count();
        let sub_tab = self.feed_sub_tab;

        let header_subtitle = match sub_tab {
            FeedSubTab::WebReleases => {
                if self.is_loading_feed {
                    format!(
                        "Đang kéo bài game mới nhất từ {enabled_sites_count} trang nguồn đang bật..."
                    )
                } else if let Some(report) = &self.release_feed {
                    let ok_sites = report
                        .site_statuses
                        .iter()
                        .filter(|s| s.error.is_none())
                        .count();
                    format!(
                        "{web_items_count} bài mới từ {ok_sites}/{} nguồn · Tải {}",
                        report.site_statuses.len(),
                        format_relative_time(report.fetched_at)
                    )
                } else {
                    format!(
                        "Game mới đăng & bản update trên {enabled_sites_count} trang nguồn, tự đối chiếu với thư viện máy bạn"
                    )
                }
            }
            FeedSubTab::Wishlist => {
                if wishlist_count == 0 {
                    "Ghim game hay từ Bảng tin để tự theo dõi bản Update / DLC mới".to_string()
                } else if wishlist_new_count > 0 {
                    format!(
                        "{wishlist_count} game chờ tải · {wishlist_new_count} game vừa có bài/bản mới trên web!"
                    )
                } else {
                    format!("{wishlist_count} game đang chờ tải — tự báo khi có bản mới")
                }
            }
            FeedSubTab::LocalHistory => format!(
                "{local_events_count} mốc phát hiện & đồng bộ phiên bản của game đã cài trên máy"
            ),
        };

        // The ONE primary action of this page
        let refresh_btn = Button::new("feed-refresh-web")
            .primary()
            .small()
            .icon(IconName::RefreshCw)
            .loading(self.is_loading_feed)
            .disabled(enabled_sites_count == 0)
            .label(if self.is_loading_feed {
                "Đang tải..."
            } else {
                "Tải mới"
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.fetch_release_feed(true, window, cx);
            }))
            .into_any_element();

        let accent = cx.theme().primary;
        let header = page_header(
            IconName::Globe,
            accent,
            "Bảng tin web",
            header_subtitle,
            refresh_btn,
            cx,
        );

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("history-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.feed_scroll)
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .w_full()
                            .max_w(px(1280.))
                            .mx_auto()
                            .child(header)
                            .child(self.render_feed_segmented_tabs(
                                web_items_count,
                                wishlist_count,
                                wishlist_new_count,
                                local_events_count,
                                cx,
                            ))
                            .when(
                                sub_tab == FeedSubTab::WebReleases && enabled_sites_count > 0,
                                |el| el.child(self.render_feed_source_radar(cx)),
                            )
                            .child(match sub_tab {
                                FeedSubTab::WebReleases => self.render_web_release_feed_body(cx),
                                FeedSubTab::Wishlist => self.render_wishlist_body(cx),
                                FeedSubTab::LocalHistory => self.render_local_history_body(cx),
                            }),
                    ),
            )
            .vertical_scrollbar(&self.feed_scroll)
            .into_any_element()
    }

    /// Clear segmented tab bar: Mới trên web · Chờ tải · Nhật ký máy (N).
    fn render_feed_segmented_tabs(
        &self,
        web_items_count: usize,
        wishlist_count: usize,
        wishlist_new_count: usize,
        local_events_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sub_tab = self.feed_sub_tab;
        let web_label = if web_items_count > 0 {
            format!("Mới trên web ({web_items_count})")
        } else {
            "Mới trên web".to_string()
        };
        let wishlist_label = if wishlist_new_count > 0 {
            format!("Chờ tải ({wishlist_count} · {wishlist_new_count} mới)")
        } else if wishlist_count > 0 {
            format!("Chờ tải ({wishlist_count})")
        } else {
            "Chờ tải".to_string()
        };
        let local_label = format!("Nhật ký máy ({local_events_count})");

        let tabs: [(FeedSubTab, IconName, String, &'static str); 3] = [
            (
                FeedSubTab::WebReleases,
                IconName::Globe,
                web_label,
                "feed-subtab-web",
            ),
            (
                FeedSubTab::Wishlist,
                if wishlist_new_count > 0 {
                    IconName::StarFill
                } else {
                    IconName::Star
                },
                wishlist_label,
                "feed-subtab-wishlist",
            ),
            (
                FeedSubTab::LocalHistory,
                IconName::Calendar,
                local_label,
                "feed-subtab-local",
            ),
        ];

        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .p_1()
                    .rounded_xl()
                    .bg(cx.theme().secondary.opacity(0.8))
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .children(tabs.into_iter().map(|(tab, icon, label, id)| {
                        let is_active = sub_tab == tab;
                        let warn_icon = tab == FeedSubTab::Wishlist && wishlist_new_count > 0;
                        div()
                            .id(id)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .text_sm()
                            .cursor_pointer()
                            .when(is_active, |d| {
                                d.bg(cx.theme().background)
                                    .shadow_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                            })
                            .when(!is_active, |d| {
                                d.font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .hover(|s| s.bg(cx.theme().list_hover))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_feed_tab(tab, window, cx);
                            }))
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .when(warn_icon, |ic| ic.text_color(cx.theme().warning))
                                    .when(is_active && !warn_icon, |ic| {
                                        ic.text_color(cx.theme().primary)
                                    }),
                            )
                            .child(label)
                    })),
            )
            .into_any_element()
    }

    /// Source Radar strip: configured web sources + live status + "Chỉ game tôi đang có" switch.
    fn render_feed_source_radar(&self, cx: &mut Context<Self>) -> AnyElement {
        let report = self.release_feed.as_ref();
        let active_site = self.feed_site_filter.clone();
        let owned_only = self.feed_match_filter == FeedMatchFilter::OwnedOnly;
        let is_loading = self.is_loading_feed;

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_2p5()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(card_hairline_border(self.data.dark_mode))
            .shadow_xs()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(IconName::Globe).xsmall().text_color(cx.theme().primary))
                            .child("Radar nguồn"),
                    )
                    .child(div().w(px(1.)).h(px(14.)).bg(cx.theme().border.opacity(0.6)))
                    .children(
                        self.data
                            .sites
                            .iter()
                            .filter(|s| s.enabled)
                            .enumerate()
                            .map(|(i, site)| {
                                let status = report.and_then(|r| {
                                    r.site_statuses.iter().find(|st| {
                                        st.site_id == site.id
                                            || st.site_name.eq_ignore_ascii_case(&site.name)
                                    })
                                });
                                let has_err = status.is_some_and(|st| st.error.is_some());
                                let (dot, tail): (Hsla, String) = match status {
                                    Some(st) if st.error.is_some() => {
                                        (cx.theme().warning, "Bị chặn".to_string())
                                    }
                                    Some(st) => (cx.theme().success, st.count.to_string()),
                                    None => (
                                        cx.theme().muted_foreground,
                                        (if is_loading { "…" } else { "Chưa tải" }).to_string(),
                                    ),
                                };
                                let is_active = active_site
                                    .as_deref()
                                    .is_some_and(|c| c.eq_ignore_ascii_case(&site.name));
                                let name_click = site.name.clone();

                                div()
                                    .id(SharedString::from(format!("feed-radar-site-{i}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .text_xs()
                                    .font_medium()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if is_active {
                                        cx.theme().primary.opacity(0.4)
                                    } else {
                                        hsla(0., 0., 0., 0.)
                                    })
                                    .bg(if is_active {
                                        cx.theme().primary.opacity(0.14)
                                    } else {
                                        cx.theme().secondary.opacity(0.75)
                                    })
                                    .text_color(if is_active {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this
                                            .feed_site_filter
                                            .as_deref()
                                            .is_some_and(|c| c.eq_ignore_ascii_case(&name_click))
                                        {
                                            this.feed_site_filter = None;
                                        } else {
                                            this.feed_site_filter = Some(name_click.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(if has_err {
                                        Icon::new(IconName::TriangleAlert)
                                            .xsmall()
                                            .text_color(dot)
                                            .into_any_element()
                                    } else {
                                        div()
                                            .size(px(6.))
                                            .rounded_full()
                                            .bg(dot)
                                            .into_any_element()
                                    })
                                    .child(site.name.clone())
                                    .child(
                                        div()
                                            .text_color(if has_err {
                                                cx.theme().warning
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .child(tail),
                                    )
                            }),
                    ),
            )
            .child(
                div()
                    .id("feed-radar-owned-only")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.feed_match_filter = if this.feed_match_filter == FeedMatchFilter::OwnedOnly {
                            FeedMatchFilter::All
                        } else {
                            FeedMatchFilter::OwnedOnly
                        };
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(if owned_only {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child("Chỉ game tôi đang có"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .when(owned_only, |d| d.justify_end())
                            .w(px(30.))
                            .h(px(18.))
                            .px_0p5()
                            .rounded_full()
                            .bg(if owned_only {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground.opacity(0.35)
                            })
                            .child(
                                div()
                                    .size(px(14.))
                                    .rounded_full()
                                    .bg(hsla(0., 0., 1., 1.))
                                    .shadow_xs(),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Skeleton preview of the feed card structure shown before the first load.
    fn render_feed_preview_skeleton(&self, cx: &mut Context<Self>) -> AnyElement {
        let samples: [(&'static str, &'static str, Hsla, &'static str); 3] = [
            ("Bản mới cho bạn", "v1.4.2 → v1.5.0", cx.theme().warning, "Game bạn đang cài có bản vượt máy"),
            ("Đã cài • Ổ G:", "v2.0.1", cx.theme().primary, "Khớp thư viện, đang là bản mới nhất"),
            ("Game mới", "Build 15824", cx.theme().info, "Game vừa phát hành, chưa có trên máy"),
        ];
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .max_w(px(640.))
            .children(samples.into_iter().enumerate().map(|(i, (pill, ver, col, hint))| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px_3p5()
                    .py_2p5()
                    .rounded_xl()
                    .bg(cx.theme().background.opacity(0.55))
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .opacity(if i == 0 { 1.0 } else if i == 1 { 0.8 } else { 0.6 })
                    .child(
                        div()
                            .w(px(60.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(col.opacity(0.18)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(140.))
                                            .h(px(10.))
                                            .rounded_full()
                                            .bg(cx.theme().muted_foreground.opacity(0.28)),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(col.opacity(0.16))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(col)
                                            .child(pill),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(cx.theme().secondary)
                                            .text_color(cx.theme().muted_foreground)
                                            .child(ver),
                                    )
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(hint),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .h(px(22.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(cx.theme().secondary),
                    )
            }))
            .into_any_element()
    }

    fn render_web_release_feed_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled_sites_count = self.data.sites.iter().filter(|s| s.enabled).count();

        if enabled_sites_count == 0 {
            return section_card(self.data.dark_mode, cx)
                .items_center()
                .py_12()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(48.))
                        .rounded_2xl()
                        .bg(cx.theme().primary.opacity(0.14))
                        .text_color(cx.theme().primary)
                        .child(Icon::new(IconName::Globe)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Chưa có trang web nguồn nào đang bật"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Hãy thêm hoặc bật ít nhất 1 trang web trong mục Trang nguồn để xem bảng tin game mới đăng."),
                )
                .child(
                    Button::new("feed-go-sites")
                        .primary()
                        .small()
                        .icon(IconName::Globe)
                        .label("Mở Trang nguồn")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.active_tab = ActiveTab::Sites;
                            cx.notify();
                        })),
                )
                .into_any_element();
        }

        if self.is_loading_feed && self.release_feed.is_none() {
            return section_card(self.data.dark_mode, cx)
                .items_center()
                .py_12()
                .gap_3()
                .child(Spinner::new().color(cx.theme().primary))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(format!(
                            "Đang kéo bảng tin mới nhất từ {enabled_sites_count} trang nguồn..."
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Tự động đọc bài đăng, trích xuất phiên bản, link tải và đối chiếu với thư viện máy bạn."),
                )
                .into_any_element();
        }

        let Some(report) = &self.release_feed else {
            // Compact empty state (header already holds the single "Tải mới" action)
            // + a crisp preview of how feed cards will look.
            return section_card(self.data.dark_mode, cx)
                .items_center()
                .py_8()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(44.))
                                .rounded_2xl()
                                .bg(cx.theme().primary.opacity(0.14))
                                .text_color(cx.theme().primary)
                                .child(Icon::new(IconName::Globe)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child("Bảng tin chưa được tải"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .text_center()
                                .child(format!(
                                    "Bấm Tải mới ở góc trên để lấy game vừa đăng/cập nhật từ {enabled_sites_count} trang nguồn — mỗi bài sẽ hiển thị như bên dưới."
                                )),
                        ),
                )
                .child(self.render_feed_preview_skeleton(cx))
                .into_any_element();
        };

        let now = Utc::now();
        let game_by_id: HashMap<&str, &GameEntry> = self
            .data
            .games
            .iter()
            .map(|g| (g.id.as_str(), g))
            .collect();

        // Filter out user-hidden posts (B3) + read pre-computed library cross-references (O(1)!)
        let hidden_set: HashSet<String> = self
            .data
            .hidden_feed_urls
            .iter()
            .map(|u| u.trim().to_ascii_lowercase())
            .collect();
        let hidden_total_count = hidden_set.len();

        let enriched: Vec<(&WebReleaseItem, &LibraryMatch)> = report
            .items
            .iter()
            .filter(|item| !hidden_set.contains(&item.page_url.trim().to_ascii_lowercase()))
            .map(|item| (item, &item.library_match))
            .collect();

        let total_items = enriched.len();
        let mut newer_for_owned_count = 0usize;
        let mut owned_total_count = 0usize;
        let mut new_discovery_count = 0usize;

        for (_, m) in &enriched {
            match m {
                LibraryMatch::NewerForOwned { .. } => {
                    newer_for_owned_count += 1;
                    owned_total_count += 1;
                }
                LibraryMatch::Owned { .. } => {
                    owned_total_count += 1;
                }
                LibraryMatch::NewDiscovery => {
                    new_discovery_count += 1;
                }
            }
        }

        let query_lower = self.history_search_query.trim().to_lowercase();
        let active_site = self.feed_site_filter.as_deref();
        let links_only = self.feed_links_only;
        let has_any_filter = self.feed_match_filter != FeedMatchFilter::All
            || active_site.is_some()
            || links_only
            || !query_lower.is_empty();

        // Bucket key: Some(HistoryTimeBucket) for dated items, None for undated homepage scrapes
        let mut dated_groups: BTreeMap<HistoryTimeBucket, Vec<(&WebReleaseItem, &LibraryMatch)>> =
            BTreeMap::new();
        let mut undated_items: Vec<(&WebReleaseItem, &LibraryMatch)> = Vec::new();
        let mut filtered_count = 0usize;

        for (item, m) in enriched {
            if links_only && item.download_links.is_empty() {
                continue;
            }
            let pass_match = match self.feed_match_filter {
                FeedMatchFilter::All => true,
                FeedMatchFilter::OwnedOnly => matches!(
                    m,
                    LibraryMatch::Owned { .. } | LibraryMatch::NewerForOwned { .. }
                ),
                FeedMatchFilter::NewerForOwned => {
                    matches!(m, LibraryMatch::NewerForOwned { .. })
                }
                FeedMatchFilter::NewDiscovery => matches!(m, LibraryMatch::NewDiscovery),
            };
            if !pass_match {
                continue;
            }

            if let Some(wanted_site) = active_site {
                if !item.site_name.eq_ignore_ascii_case(wanted_site) {
                    continue;
                }
            }

            if !query_lower.is_empty() {
                let hay_title = item.title.to_lowercase();
                let hay_clean = item.clean_name.to_lowercase();
                let hay_ver = item
                    .detected_version
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                let hay_site = item.site_name.to_lowercase();
                if !hay_title.contains(&query_lower)
                    && !hay_clean.contains(&query_lower)
                    && !hay_ver.contains(&query_lower)
                    && !hay_site.contains(&query_lower)
                {
                    continue;
                }
            }

            filtered_count += 1;
            if let Some(dt) = item.published_at {
                let bucket = classify_history_bucket(dt, now);
                dated_groups.entry(bucket).or_default().push((item, m));
            } else {
                undated_items.push((item, m));
            }
        }

        let site_dot_color = |name: &str, cx: &Context<Self>| -> Hsla {
            let hash: usize = name
                .bytes()
                .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
            match hash % 4 {
                0 => cx.theme().primary,
                1 => cx.theme().info,
                2 => cx.theme().success,
                _ => cx.theme().warning,
            }
        };

        let render_release_row = |key_prefix: &str,
                                  idx: usize,
                                  item: &WebReleaseItem,
                                  m: &LibraryMatch,
                                  cx: &mut Context<Self>| {
            let s_dot = site_dot_color(&item.site_name, cx);
            let site_click = item.site_name.clone();
            let post_url_row = item.page_url.clone();
            let post_url_btn = item.page_url.clone();
            let steam_url = format!(
                "https://store.steampowered.com/search/?term={}",
                urlencoding::encode(&item.clean_name)
            );
            let dl_count = item.download_links.len();
            let copy_all_payload = if dl_count > 0 {
                Some(format_copy_all_links(&item.download_links))
            } else {
                None
            };
            let copy_title = item.clean_name.clone();
            let is_saved_wishlist = self.is_wishlisted(&item.clean_name, &item.page_url);
            let wl_title = item.title.clone();
            let wl_clean = item.clean_name.clone();
            let wl_site = item.site_name.clone();
            let wl_url = item.page_url.clone();
            let wl_ver = item.detected_version.clone();
            let hide_url = item.page_url.clone();

            let (owned_game_opt, is_newer_owned, owned_drive, owned_local_ver, owned_gid) =
                match m {
                    LibraryMatch::NewerForOwned {
                        game_id,
                        drive,
                        local_version,
                        ..
                    } => (
                        game_by_id.get(game_id.as_str()).copied(),
                        true,
                        Some(drive.clone()),
                        local_version.clone(),
                        Some(game_id.clone()),
                    ),
                    LibraryMatch::Owned {
                        game_id,
                        drive,
                        local_version,
                        ..
                    } => (
                        game_by_id.get(game_id.as_str()).copied(),
                        false,
                        Some(drive.clone()),
                        local_version.clone(),
                        Some(game_id.clone()),
                    ),
                    LibraryMatch::NewDiscovery => (None, false, None, None, None),
                };

            let monogram_hue = {
                let h: usize = item
                    .clean_name
                    .bytes()
                    .fold(17usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
                ((h % 360) as f32) / 360.0
            };
            let monogram_bg = hsla(monogram_hue, 0.42, 0.46, 0.22);
            let monogram_fg = hsla(monogram_hue, 0.65, 0.62, 1.0);
            let initials: String = item
                .clean_name
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect::<String>()
                .to_uppercase();

            let row_click_gid = owned_gid.clone();

            div()
                .id(SharedString::from(format!("feed-row-{key_prefix}-{idx}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3p5()
                .py_2p5()
                .rounded_xl()
                .bg(if is_newer_owned {
                    cx.theme().warning.opacity(0.06)
                } else {
                    cx.theme().group_box
                })
                .border_1()
                .border_color(if is_newer_owned {
                    cx.theme().warning.opacity(0.22)
                } else {
                    card_hairline_border(self.data.dark_mode)
                })
                .shadow_xs()
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().list_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(gid) = row_click_gid.clone() {
                        this.navigate_to_game_and_tab(gid, window, cx);
                    } else {
                        this.open_target(&post_url_row, window, cx);
                    }
                }))
                // Left: Real Steam mini-banner (if owned) OR crisp monogram tile (if new discovery) + 2-line hierarchy
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .min_w_0()
                        .flex_1()
                        .child(if let Some(g) = owned_game_opt {
                            render_game_mini_banner(g, 60.0, 34.0, cx)
                        } else {
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(60.))
                                .h(px(34.))
                                .flex_shrink_0()
                                .rounded_lg()
                                .bg(monogram_bg)
                                .text_xs()
                                .font_bold()
                                .text_color(monogram_fg)
                                .child(if initials.is_empty() {
                                    "GV".to_string()
                                } else {
                                    initials
                                })
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .min_w_0()
                                .flex_1()
                                // Line 1: Clean Title + Library Relation micro-pill
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .truncate()
                                                .child(item.clean_name.clone()),
                                        )
                                        .child(if is_newer_owned {
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().warning.opacity(0.16))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().warning)
                                                .child("Bản mới cho bạn")
                                                .into_any_element()
                                        } else if let Some(drv) = owned_drive {
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().primary.opacity(0.15))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().primary)
                                                .child(format!("Đã cài • Ổ {drv}"))
                                                .into_any_element()
                                        } else if item.is_update_post {
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().secondary)
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Update / DLC")
                                                .into_any_element()
                                        } else {
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().info.opacity(0.15))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().info)
                                                .child("Game mới")
                                                .into_any_element()
                                        }),
                                )
                                // Line 2: Version diff or version pill + Site chip + inline download links count
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .when(is_newer_owned, |row| {
                                            let loc = compact_version_short(
                                                owned_local_ver.as_deref().unwrap_or("Bản cũ"),
                                            );
                                            let rem = compact_version_short(
                                                item.detected_version
                                                    .as_deref()
                                                    .unwrap_or("Bản mới"),
                                            );
                                            row.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().secondary.opacity(0.75))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(loc),
                                            )
                                            .child(
                                                Icon::new(IconName::ArrowRight)
                                                    .xsmall()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().warning.opacity(0.16))
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().warning)
                                                    .child(rem),
                                            )
                                        })
                                        .when(!is_newer_owned, |row| {
                                            row.when_some(
                                                item.detected_version.clone(),
                                                |r, ver| {
                                                    r.child(
                                                        div()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(cx.theme().success.opacity(0.14))
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(cx.theme().success)
                                                            .child(compact_version_short(&ver)),
                                                    )
                                                },
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "feed-site-chip-{key_prefix}-{idx}"
                                                )))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().secondary.opacity(0.8))
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .hover(|s| {
                                                    s.bg(s_dot.opacity(0.16)).text_color(s_dot)
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.feed_site_filter =
                                                        Some(site_click.clone());
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .size(px(5.))
                                                        .rounded_full()
                                                        .bg(s_dot),
                                                )
                                                .child(item.site_name.clone()),
                                        )
                                        .when(dl_count > 0, |row| {
                                            row.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().primary.opacity(0.12))
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().primary)
                                                    .child(format!("{dl_count} link tải")),
                                            )
                                        }),
                                ),
                        ),
                )
                // Right: Cohesive segmented pill action tray + publish timestamp
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .flex_shrink_0()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_0p5()
                                .p_0p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.85))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .when_some(owned_gid, |tray, gid| {
                                    tray.child(
                                        Button::new(SharedString::from(format!(
                                            "feed-lib-{key_prefix}-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(
                                            Icon::new(IconName::LayoutDashboard)
                                                .text_color(cx.theme().primary),
                                        )
                                        .label("Thư viện")
                                        .tooltip("Mở game này trong Thư viện của bạn")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                gid.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.))
                                            .h(px(14.))
                                            .bg(cx.theme().border.opacity(0.55)),
                                    )
                                })
                                .when_some(copy_all_payload, |tray, payload| {
                                    tray.child(
                                        Button::new(SharedString::from(format!(
                                            "feed-copy-{key_prefix}-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Copy)
                                        .tooltip("Copy toàn bộ link tải trực tiếp từ bài đăng")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_text(
                                                &payload,
                                                &format!("Link tải {copy_title}"),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.))
                                            .h(px(14.))
                                            .bg(cx.theme().border.opacity(0.55)),
                                    )
                                })
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "feed-wishlist-{key_prefix}-{idx}"
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(if is_saved_wishlist {
                                            IconName::StarFill
                                        } else {
                                            IconName::Star
                                        })
                                        .when(is_saved_wishlist, |ic| {
                                            ic.text_color(cx.theme().warning)
                                        }),
                                    )
                                    .tooltip(if is_saved_wishlist {
                                        "Bỏ khỏi danh sách Chờ tải"
                                    } else {
                                        "Lưu vào Chờ tải (tự báo khi có bản mới)"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.toggle_wishlist_item(
                                            wl_title.clone(),
                                            wl_clean.clone(),
                                            wl_site.clone(),
                                            wl_url.clone(),
                                            wl_ver.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(px(14.))
                                        .bg(cx.theme().border.opacity(0.55)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "feed-steam-{key_prefix}-{idx}"
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Search)
                                    .label("Steam")
                                    .tooltip("Xem ảnh, đánh giá & thông tin game trên Steam")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&steam_url, window, cx);
                                    })),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(px(14.))
                                        .bg(cx.theme().border.opacity(0.55)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "feed-post-{key_prefix}-{idx}"
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ExternalLink)
                                    .tooltip("Mở bài viết gốc trên trình duyệt")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&post_url_btn, window, cx);
                                    })),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(px(14.))
                                        .bg(cx.theme().border.opacity(0.55)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "feed-hide-{key_prefix}-{idx}"
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::EyeOff)
                                    .tooltip("Ẩn bài này khỏi Bảng tin web")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.hide_feed_item(hide_url.clone(), window, cx);
                                    })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_end()
                                .gap_0p5()
                                .w(px(108.))
                                .child(div().text_xs().font_semibold().child(
                                    if let Some(dt) = item.published_at {
                                        format_relative_time(dt)
                                    } else {
                                        "Mới đăng".to_string()
                                    },
                                ))
                                .when_some(item.published_at, |col, dt| {
                                    col.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(
                                                dt.with_timezone(&Local)
                                                    .format("%H:%M • %d/%m")
                                                    .to_string(),
                                            ),
                                    )
                                }),
                        ),
                )
        };

        let ok_sites_count = report
            .site_statuses
            .iter()
            .filter(|s| s.error.is_none())
            .count();

        div()
            .flex()
            .flex_col()
            .gap_4()
            // 1. 4 Interactive KPI Bento Cards
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .id("feed-kpi-all")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .p_3p5()
                            .rounded_xl()
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(card_hairline_border(self.data.dark_mode))
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.feed_match_filter = FeedMatchFilter::All;
                                this.feed_site_filter = None;
                                this.history_search_query.clear();
                                this.history_search_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Bài mới trên web"),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .child(total_items.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!(
                                        "Từ {ok_sites_count}/{} trang nguồn",
                                        report.site_statuses.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("feed-kpi-newer")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .p_3p5()
                            .rounded_xl()
                            .bg(if self.feed_match_filter == FeedMatchFilter::NewerForOwned {
                                cx.theme().warning.opacity(0.14)
                            } else {
                                cx.theme().group_box
                            })
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.feed_match_filter =
                                    if this.feed_match_filter == FeedMatchFilter::NewerForOwned {
                                        FeedMatchFilter::All
                                    } else {
                                        FeedMatchFilter::NewerForOwned
                                    };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Bản mới cho game bạn"),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(if newer_for_owned_count > 0 {
                                        cx.theme().warning
                                    } else {
                                        cx.theme().success
                                    })
                                    .child(newer_for_owned_count.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(if newer_for_owned_count > 0 {
                                        "Bấm để lọc bản cần tải"
                                    } else {
                                        "Chưa có bản vượt máy bạn"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("feed-kpi-owned")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .p_3p5()
                            .rounded_xl()
                            .bg(if self.feed_match_filter == FeedMatchFilter::OwnedOnly {
                                cx.theme().primary.opacity(0.14)
                            } else {
                                cx.theme().group_box
                            })
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.feed_match_filter =
                                    if this.feed_match_filter == FeedMatchFilter::OwnedOnly {
                                        FeedMatchFilter::All
                                    } else {
                                        FeedMatchFilter::OwnedOnly
                                    };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Game bạn đang cài"),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(cx.theme().primary)
                                    .child(owned_total_count.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child("Khớp với thư viện máy bạn"),
                            ),
                    )
                    .child(
                        div()
                            .id("feed-kpi-new")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .p_3p5()
                            .rounded_xl()
                            .bg(if self.feed_match_filter == FeedMatchFilter::NewDiscovery {
                                cx.theme().info.opacity(0.14)
                            } else {
                                cx.theme().group_box
                            })
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.feed_match_filter =
                                    if this.feed_match_filter == FeedMatchFilter::NewDiscovery {
                                        FeedMatchFilter::All
                                    } else {
                                        FeedMatchFilter::NewDiscovery
                                    };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Game mới chưa cài"),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(cx.theme().info)
                                    .child(new_discovery_count.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child("Khám phá game mới phát hành"),
                            ),
                    ),
            )
            // 2. Smart Filter, Site Status & Search Toolbar
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .p_3()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_0p5()
                                            .p_0p5()
                                            .rounded_lg()
                                            .bg(cx.theme().secondary.opacity(0.85))
                                            .children(
                                                [
                                                    FeedMatchFilter::All,
                                                    FeedMatchFilter::OwnedOnly,
                                                    FeedMatchFilter::NewerForOwned,
                                                    FeedMatchFilter::NewDiscovery,
                                                ]
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, flt)| {
                                                    let active = self.feed_match_filter == flt;
                                                    Button::new(SharedString::from(format!(
                                                        "feed-flt-{idx}"
                                                    )))
                                                    .xsmall()
                                                    .when(active, |b| b.primary())
                                                    .when(!active, |b| b.ghost())
                                                    .label(flt.label())
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.feed_match_filter = flt;
                                                        cx.notify();
                                                    }))
                                                }),
                                            ),
                                    )
                                    // B3: Toggle pill — only show posts with direct download links
                                    .child(
                                        div()
                                            .id("feed-links-only-pill")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_medium()
                                            .bg(if links_only {
                                                cx.theme().primary.opacity(0.16)
                                            } else {
                                                cx.theme().secondary.opacity(0.85)
                                            })
                                            .text_color(if links_only {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .hover(|s| s.bg(cx.theme().list_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.feed_links_only = !this.feed_links_only;
                                                cx.notify();
                                            }))
                                            .child(Icon::new(IconName::Globe).xsmall())
                                            .child("Có link tải"),
                                    )
                                    .when(hidden_total_count > 0, |row| {
                                        row.child(
                                            Button::new("feed-unhide-all")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Eye)
                                                .label(format!(
                                                    "Hiện lại {hidden_total_count} bài ẩn"
                                                ))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.unhide_all_feed_items(window, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .w(px(260.))
                                            .px_2p5()
                                            .py_0p5()
                                            .rounded_lg()
                                            .bg(cx.theme().secondary.opacity(0.85))
                                            .child(
                                                Icon::new(IconName::Search)
                                                    .xsmall()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Input::new(&self.history_search_input)
                                                        .appearance(false)
                                                        .bordered(false)
                                                        .xsmall()
                                                        .cleanable(true),
                                                ),
                                            ),
                                    )
                                    .when(has_any_filter, |b| {
                                        b.child(
                                            Button::new("feed-clear-filters")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Close)
                                                .label("Xóa lọc")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.feed_match_filter = FeedMatchFilter::All;
                                                    this.feed_site_filter = None;
                                                    this.feed_links_only = false;
                                                    this.history_search_query.clear();
                                                    this.history_search_input.update(cx, |s, cx| {
                                                        s.set_value("", window, cx);
                                                    });
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            ),
                    )
                    // Result count (source chips now live in the Radar strip above)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(match active_site {
                                Some(site) => format!("Đang lọc nguồn: {site}"),
                                None => format!(
                                    "Tất cả nguồn · {} trang",
                                    report.site_statuses.len()
                                ),
                            })
                            .child(format!("Hiển thị {filtered_count} / {total_items} bài")),
                    ),
            )
            // 3. Chronological Web Release Feed (grouped by date bucket)
            .child(if dated_groups.is_empty() && undated_items.is_empty() {
                section_card(self.data.dark_mode, cx)
                    .items_center()
                    .py_10()
                    .gap_2p5()
                    .child(
                        Icon::new(IconName::Search)
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(if total_items == 0 {
                                "Không lấy được bài đăng mới từ các trang nguồn"
                            } else {
                                "Không có bài đăng nào khớp bộ lọc"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(if total_items == 0 {
                                "Một số trang có thể đang bật Cloudflare chặn tự động. Hãy thử bấm Tải mới hoặc kiểm tra cấu hình Trang nguồn."
                            } else {
                                "Thử chọn lại bộ lọc hoặc xóa từ khóa tìm kiếm."
                            }),
                    )
                    .child(if has_any_filter {
                        Button::new("feed-empty-reset")
                            .secondary()
                            .small()
                            .icon(IconName::Close)
                            .label("Xóa bộ lọc")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.feed_match_filter = FeedMatchFilter::All;
                                this.feed_site_filter = None;
                                this.history_search_query.clear();
                                this.history_search_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                cx.notify();
                            }))
                            .into_any_element()
                    } else {
                        // Header already has the single "Tải mới" action — no duplicate retry here.
                        div().into_any_element()
                    })
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .children(dated_groups.into_iter().enumerate().map(
                        |(b_idx, (bucket, list))| {
                            let accent = match bucket {
                                HistoryTimeBucket::Today => cx.theme().success,
                                HistoryTimeBucket::Yesterday | HistoryTimeBucket::ThisWeek => {
                                    cx.theme().primary
                                }
                                _ => cx.theme().muted_foreground,
                            };
                            let prefix = format!("d{b_idx}");
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2p5()
                                        .px_1()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1p5()
                                                .px_2p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(accent.opacity(0.14))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(accent)
                                                .child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(accent),
                                                )
                                                .child(bucket.label()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("{} bài đăng", list.len())),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .h(px(1.))
                                                .bg(cx.theme().border.opacity(0.45)),
                                        ),
                                )
                                .child(
                                    div().flex().flex_col().gap_2().children(
                                        list.into_iter().enumerate().map(|(i, (item, m))| {
                                            render_release_row(&prefix, i, item, m, cx)
                                        }),
                                    ),
                                )
                        },
                    ))
                    .when(!undated_items.is_empty(), |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2p5()
                                        .px_1()
                                        .child(
                                            div()
                                                .px_2p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().secondary)
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Trang chủ các nguồn"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("{} bài đăng", undated_items.len())),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .h(px(1.))
                                                .bg(cx.theme().border.opacity(0.45)),
                                        ),
                                )
                                .child(
                                    div().flex().flex_col().gap_2().children(
                                        undated_items.into_iter().enumerate().map(
                                            |(i, (item, m))| {
                                                render_release_row("u", i, item, m, cx)
                                            },
                                        ),
                                    ),
                                ),
                        )
                    })
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_local_history_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let all_events = collect_all_history_events(&self.data.games);
        let total_events = all_events.len();

        let game_by_id: HashMap<&str, &GameEntry> = self
            .data
            .games
            .iter()
            .map(|g| (g.id.as_str(), g))
            .collect();

        // Smart analytics across the complete local history log
        let mut unique_games: HashSet<&str> = HashSet::new();
        let mut pending_game_ids: HashSet<&str> = HashSet::new();
        let mut site_counts_map: HashMap<String, usize> = HashMap::new();
        let mut events_today = 0usize;
        let mut events_last_7d = 0usize;

        for ev in &all_events {
            unique_games.insert(ev.game_id.as_str());
            if game_by_id
                .get(ev.game_id.as_str())
                .is_some_and(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
            {
                pending_game_ids.insert(ev.game_id.as_str());
            }
            let site_key = if ev.site_name.trim().is_empty() {
                "Nguồn web".to_string()
            } else {
                ev.site_name.trim().to_string()
            };
            *site_counts_map.entry(site_key).or_insert(0) += 1;

            match classify_history_bucket(ev.recorded_at, now) {
                HistoryTimeBucket::Today => {
                    events_today += 1;
                    events_last_7d += 1;
                }
                HistoryTimeBucket::Yesterday | HistoryTimeBucket::ThisWeek => {
                    events_last_7d += 1;
                }
                _ => {}
            }
        }

        let mut site_counts: Vec<(String, usize)> = site_counts_map.into_iter().collect();
        site_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let unique_games_count = unique_games.len();
        let pending_sync_games_count = pending_game_ids.len();
        let top_site = site_counts.first().cloned();

        // Apply active filters (time range, sync state, site source, keyword search)
        let query_lower = self.history_search_query.trim().to_lowercase();
        let active_site = self.history_site_filter.as_deref();
        let has_any_filter = self.history_range != HistoryRangeFilter::All
            || self.history_sync_filter != HistorySyncFilter::All
            || active_site.is_some()
            || !query_lower.is_empty();

        let mut grouped: BTreeMap<HistoryTimeBucket, Vec<&TimelineEventView>> = BTreeMap::new();
        let mut filtered_count = 0usize;

        for ev in &all_events {
            let bucket = classify_history_bucket(ev.recorded_at, now);
            let pass_range = match self.history_range {
                HistoryRangeFilter::All => true,
                HistoryRangeFilter::Today => bucket == HistoryTimeBucket::Today,
                HistoryRangeFilter::Last7Days => matches!(
                    bucket,
                    HistoryTimeBucket::Today
                        | HistoryTimeBucket::Yesterday
                        | HistoryTimeBucket::ThisWeek
                ),
                HistoryRangeFilter::Last30Days => bucket != HistoryTimeBucket::Older,
            };
            if !pass_range {
                continue;
            }

            let game_opt = game_by_id.get(ev.game_id.as_str()).copied();
            let pass_sync = match self.history_sync_filter {
                HistorySyncFilter::All => true,
                HistorySyncFilter::PendingUpdate => {
                    game_opt.is_some_and(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
                }
                HistorySyncFilter::Synced => {
                    game_opt.is_some_and(|g| matches!(g.status, UpdateStatus::UpToDate))
                }
            };
            if !pass_sync {
                continue;
            }

            let site_key = if ev.site_name.trim().is_empty() {
                "Nguồn web"
            } else {
                ev.site_name.trim()
            };
            if let Some(wanted_site) = active_site {
                if !site_key.eq_ignore_ascii_case(wanted_site) {
                    continue;
                }
            }

            if !query_lower.is_empty() {
                let hay_game = ev.game_name.to_lowercase();
                let hay_to = ev.to_version.to_lowercase();
                let hay_from = ev
                    .from_version
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                let hay_site = site_key.to_lowercase();
                if !hay_game.contains(&query_lower)
                    && !hay_to.contains(&query_lower)
                    && !hay_from.contains(&query_lower)
                    && !hay_site.contains(&query_lower)
                {
                    continue;
                }
            }

            filtered_count += 1;
            grouped.entry(bucket).or_default().push(ev);
        }

        let site_dot_color = |name: &str, cx: &Context<Self>| -> Hsla {
            let hash: usize = name
                .bytes()
                .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
            match hash % 4 {
                0 => cx.theme().primary,
                1 => cx.theme().info,
                2 => cx.theme().success,
                _ => cx.theme().warning,
            }
        };

        let top_site_filter = top_site.as_ref().map(|(s, _)| s.clone());

        div()
            .flex()
            .flex_col()
            .gap_4()
            // 2. Smart 4-Column KPI Bento Cards (interactive filters!)
            .when(total_events > 0, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_3()
                                .w_full()
                                // KPI 1: Total events
                                .child(
                                    div()
                                        .id("hist-kpi-all")
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .p_3p5()
                                        .rounded_xl()
                                        .bg(cx.theme().group_box)
                                        .border_1()
                                        .border_color(card_hairline_border(self.data.dark_mode))
                                        .shadow_xs()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.history_range = HistoryRangeFilter::All;
                                            this.history_sync_filter = HistorySyncFilter::All;
                                            this.history_site_filter = None;
                                            this.history_search_query.clear();
                                            this.history_search_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Tổng sự kiện"),
                                        )
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_bold()
                                                .child(total_events.to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "Trên {unique_games_count} game khác nhau"
                                                )),
                                        ),
                                )
                                // KPI 2: Last 7 days
                                .child(
                                    div()
                                        .id("hist-kpi-7d")
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .p_3p5()
                                        .rounded_xl()
                                        .bg(if self.history_range == HistoryRangeFilter::Last7Days {
                                            cx.theme().success.opacity(0.12)
                                        } else {
                                            cx.theme().group_box
                                        })
                                        .shadow_xs()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.history_range = if this.history_range
                                                == HistoryRangeFilter::Last7Days
                                            {
                                                HistoryRangeFilter::All
                                            } else {
                                                HistoryRangeFilter::Last7Days
                                            };
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("7 ngày qua"),
                                        )
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_bold()
                                                .text_color(cx.theme().success)
                                                .child(events_last_7d.to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!("Hôm nay: {events_today} sự kiện")),
                                        ),
                                )
                                // KPI 3: Pending updates (clickable smart filter!)
                                .child(
                                    div()
                                        .id("hist-kpi-pending")
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .p_3p5()
                                        .rounded_xl()
                                        .bg(if self.history_sync_filter
                                            == HistorySyncFilter::PendingUpdate
                                        {
                                            cx.theme().warning.opacity(0.14)
                                        } else {
                                            cx.theme().group_box
                                        })
                                        .shadow_xs()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.history_sync_filter = if this.history_sync_filter
                                                == HistorySyncFilter::PendingUpdate
                                            {
                                                HistorySyncFilter::All
                                            } else {
                                                HistorySyncFilter::PendingUpdate
                                            };
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Chờ bạn cập nhật"),
                                        )
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_bold()
                                                .text_color(if pending_sync_games_count > 0 {
                                                    cx.theme().warning
                                                } else {
                                                    cx.theme().success
                                                })
                                                .child(pending_sync_games_count.to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(if pending_sync_games_count > 0 {
                                                    "Bấm để lọc game chưa cài"
                                                } else {
                                                    "Tất cả đều đã đồng bộ"
                                                }),
                                        ),
                                )
                                // KPI 4: Top active source (clickable filter!)
                                .child(
                                    div()
                                        .id("hist-kpi-top-site")
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .p_3p5()
                                        .rounded_xl()
                                        .bg(if top_site_filter.is_some()
                                            && self.history_site_filter == top_site_filter
                                        {
                                            cx.theme().primary.opacity(0.13)
                                        } else {
                                            cx.theme().group_box
                                        })
                                        .shadow_xs()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(site) = top_site_filter.clone() {
                                                if this.history_site_filter.as_deref()
                                                    == Some(site.as_str())
                                                {
                                                    this.history_site_filter = None;
                                                } else {
                                                    this.history_site_filter = Some(site);
                                                }
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Nguồn tích cực nhất"),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_bold()
                                                .text_color(cx.theme().primary)
                                                .truncate()
                                                .child(
                                                    top_site
                                                        .as_ref()
                                                        .map(|(s, _)| s.clone())
                                                        .unwrap_or_else(|| "—".to_string()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(
                                                    top_site
                                                        .as_ref()
                                                        .map(|(_, c)| {
                                                            format!("{c} lần phát hiện bản mới")
                                                        })
                                                        .unwrap_or_else(|| "Chưa có dữ liệu".into()),
                                                ),
                                        ),
                                ),
                        )
                    })
                    // 3. Smart Filter & Search Bento Toolbar
                    .when(total_events > 0, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .p_3()
                                .rounded_xl()
                                .bg(cx.theme().group_box)
                                .border_1()
                                .border_color(card_hairline_border(self.data.dark_mode))
                                .shadow_xs()
                                // Row 1: Range segmented pill + Sync status segmented pill + Search pill
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2p5()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_2()
                                                // Time range segmented tray
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .p_0p5()
                                                        .rounded_lg()
                                                        .bg(cx.theme().secondary.opacity(0.85))
                                                        .children(
                                                            [
                                                                HistoryRangeFilter::All,
                                                                HistoryRangeFilter::Today,
                                                                HistoryRangeFilter::Last7Days,
                                                                HistoryRangeFilter::Last30Days,
                                                            ]
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(idx, rng)| {
                                                                let active =
                                                                    self.history_range == rng;
                                                                Button::new(SharedString::from(
                                                                    format!("hist-rng-{idx}"),
                                                                ))
                                                                .xsmall()
                                                                .when(active, |b| b.primary())
                                                                .when(!active, |b| b.ghost())
                                                                .label(rng.label())
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.history_range = rng;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                            }),
                                                        ),
                                                )
                                                // Sync status segmented tray
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .p_0p5()
                                                        .rounded_lg()
                                                        .bg(cx.theme().secondary.opacity(0.85))
                                                        .children(
                                                            [
                                                                HistorySyncFilter::All,
                                                                HistorySyncFilter::PendingUpdate,
                                                                HistorySyncFilter::Synced,
                                                            ]
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(idx, st)| {
                                                                let active =
                                                                    self.history_sync_filter == st;
                                                                Button::new(SharedString::from(
                                                                    format!("hist-sync-{idx}"),
                                                                ))
                                                                .xsmall()
                                                                .when(active, |b| b.primary())
                                                                .when(!active, |b| b.ghost())
                                                                .label(st.label())
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.history_sync_filter =
                                                                            st;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                            }),
                                                        ),
                                                ),
                                        )
                                        // Right: borderless search pill + Clear filter button
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .w(px(250.))
                                                        .px_2p5()
                                                        .py_0p5()
                                                        .rounded_lg()
                                                        .bg(cx.theme().secondary.opacity(0.85))
                                                        .child(
                                                            Icon::new(IconName::Search)
                                                                .xsmall()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                        )
                                                        .child(
                                                            div().flex_1().min_w_0().child(
                                                                Input::new(
                                                                    &self.history_search_input,
                                                                )
                                                                .appearance(false)
                                                                .bordered(false)
                                                                .xsmall()
                                                                .cleanable(true),
                                                            ),
                                                        ),
                                                )
                                                .when(has_any_filter, |b| {
                                                    b.child(
                                                        Button::new("hist-clear-filters")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(IconName::Close)
                                                            .label("Xóa lọc")
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.history_range =
                                                                        HistoryRangeFilter::All;
                                                                    this.history_sync_filter =
                                                                        HistorySyncFilter::All;
                                                                    this.history_site_filter = None;
                                                                    this.history_search_query
                                                                        .clear();
                                                                    this.history_search_input
                                                                        .update(cx, |s, cx| {
                                                                            s.set_value(
                                                                                "", window, cx,
                                                                            );
                                                                        });
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                                // Row 2: Site source filter chips (when >= 1 site exists)
                                .when(!site_counts.is_empty(), |box_el| {
                                    box_el.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .id("hist-site-all")
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded_full()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .font_medium()
                                                            .bg(if active_site.is_none() {
                                                                cx.theme().primary.opacity(0.16)
                                                            } else {
                                                                cx.theme().secondary.opacity(0.75)
                                                            })
                                                            .text_color(if active_site.is_none() {
                                                                cx.theme().primary
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.history_site_filter = None;
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(format!(
                                                                "Mọi nguồn ({total_events})"
                                                            )),
                                                    )
                                                    .children(
                                                        site_counts.iter().take(8).enumerate().map(
                                                            |(s_idx, (site_name, cnt))| {
                                                                let active = active_site
                                                                    .is_some_and(|cur| {
                                                                        cur.eq_ignore_ascii_case(
                                                                            site_name,
                                                                        )
                                                                    });
                                                                let dot_col =
                                                                    site_dot_color(site_name, cx);
                                                                let site_clone = site_name.clone();
                                                                div()
                                                                    .id(SharedString::from(
                                                                        format!(
                                                                            "hist-site-{s_idx}"
                                                                        ),
                                                                    ))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .px_2p5()
                                                                    .py_1()
                                                                    .rounded_full()
                                                                    .cursor_pointer()
                                                                    .text_xs()
                                                                    .font_medium()
                                                                    .bg(if active {
                                                                        dot_col.opacity(0.18)
                                                                    } else {
                                                                        cx.theme()
                                                                            .secondary
                                                                            .opacity(0.75)
                                                                    })
                                                                    .text_color(if active {
                                                                        dot_col
                                                                    } else {
                                                                        cx.theme().muted_foreground
                                                                    })
                                                                    .hover(|s| {
                                                                        s.bg(cx.theme().list_hover)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            if this
                                                                                .history_site_filter
                                                                                .as_deref()
                                                                                .is_some_and(|c| {
                                                                                    c.eq_ignore_ascii_case(
                                                                                        &site_clone,
                                                                                    )
                                                                                })
                                                                            {
                                                                                this.history_site_filter = None;
                                                                            } else {
                                                                                this.history_site_filter = Some(site_clone.clone());
                                                                            }
                                                                            cx.notify();
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        div()
                                                                            .size(px(6.))
                                                                            .rounded_full()
                                                                            .bg(dot_col),
                                                                    )
                                                                    .child(site_name.clone())
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                cx.theme()
                                                                                    .muted_foreground,
                                                                            )
                                                                            .child(format!(
                                                                                "{cnt}"
                                                                            )),
                                                                    )
                                                            },
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .flex_shrink_0()
                                                    .child(format!(
                                                        "Hiển thị {filtered_count} / {total_events} sự kiện"
                                                    )),
                                            ),
                                    )
                                }),
                        )
                    })
                    // 4. Date-Grouped Timeline Feed (or clean empty state)
                    .child(if total_events == 0 {
                        section_card(self.data.dark_mode, cx)
                            .items_center()
                            .py_12()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(48.))
                                    .rounded_full()
                                    .bg(cx.theme().secondary)
                                    .text_color(cx.theme().primary)
                                    .child(Icon::new(IconName::Calendar)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Chưa có lịch sử cập nhật nào"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Mỗi khi GameVault phát hiện bản mới hoặc bạn đồng bộ phiên bản mới cho game, dòng thời gian sẽ tự động lưu tại đây."),
                            )
                            .child(
                                Button::new("hist-empty-check")
                                    .primary()
                                    .small()
                                    .icon(IconName::Globe)
                                    .label("Kiểm tra cập nhật ngay")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_all_games(window, cx);
                                    })),
                            )
                            .into_any_element()
                    } else if grouped.is_empty() {
                        section_card(self.data.dark_mode, cx)
                            .items_center()
                            .py_10()
                            .gap_2p5()
                            .child(
                                Icon::new(IconName::Search)
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Không có sự kiện nào khớp bộ lọc"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Thử đổi khoảng thời gian, nguồn web hoặc xóa từ khóa tìm kiếm."),
                            )
                            .child(
                                Button::new("hist-empty-reset")
                                    .secondary()
                                    .small()
                                    .icon(IconName::Close)
                                    .label("Xóa tất cả bộ lọc")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.history_range = HistoryRangeFilter::All;
                                        this.history_sync_filter = HistorySyncFilter::All;
                                        this.history_site_filter = None;
                                        this.history_search_query.clear();
                                        this.history_search_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        cx.notify();
                                    })),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .children(grouped.into_iter().enumerate().map(
                                |(b_idx, (bucket, events))| {
                                    let bucket_accent = match bucket {
                                        HistoryTimeBucket::Today => cx.theme().success,
                                        HistoryTimeBucket::Yesterday
                                        | HistoryTimeBucket::ThisWeek => cx.theme().primary,
                                        _ => cx.theme().muted_foreground,
                                    };

                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        // Date Bucket Section Header with hairline rule
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2p5()
                                                .px_1()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .px_2p5()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(bucket_accent.opacity(0.14))
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(bucket_accent)
                                                        .child(
                                                            div()
                                                                .size(px(6.))
                                                                .rounded_full()
                                                                .bg(bucket_accent),
                                                        )
                                                        .child(bucket.label()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!(
                                                            "{} sự kiện",
                                                            events.len()
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .h(px(1.))
                                                        .bg(cx.theme().border.opacity(0.45)),
                                                ),
                                        )
                                        // Event Bento Row Cards
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .children(events.into_iter().enumerate().map(
                                                    |(e_idx, ev)| {
                                                        let game_opt = game_by_id
                                                            .get(ev.game_id.as_str())
                                                            .copied();
                                                        let is_pending = game_opt.is_some_and(|g| {
                                                            matches!(
                                                                g.status,
                                                                UpdateStatus::UpdateAvailable
                                                            )
                                                        });
                                                        let is_synced = game_opt.is_some_and(|g| {
                                                            matches!(g.status, UpdateStatus::UpToDate)
                                                        });
                                                        let has_exe = game_opt.is_some_and(|g| {
                                                            g.executable.is_some()
                                                        });

                                                        let dot_color = if is_pending {
                                                            cx.theme().warning
                                                        } else if is_synced {
                                                            cx.theme().success
                                                        } else {
                                                            cx.theme().primary
                                                        };

                                                        let from_txt = compact_version_short(
                                                            ev.from_version
                                                                .as_deref()
                                                                .filter(|s| !s.trim().is_empty())
                                                                .unwrap_or("Chưa rõ"),
                                                        );
                                                        let to_txt =
                                                            compact_version_short(&ev.to_version);
                                                        let site_txt =
                                                            if ev.site_name.trim().is_empty() {
                                                                "Nguồn web".to_string()
                                                            } else {
                                                                ev.site_name.trim().to_string()
                                                            };
                                                        let s_dot = site_dot_color(&site_txt, cx);

                                                        let grp = SharedString::from(format!(
                                                            "hist-row-grp-{b_idx}-{e_idx}"
                                                        ));
                                                        let nav_id = ev.game_id.clone();
                                                        let nav_id_btn = ev.game_id.clone();
                                                        let patch_id = ev.game_id.clone();
                                                        let play_id = ev.game_id.clone();
                                                        let site_click = site_txt.clone();

                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "hist-row-{b_idx}-{e_idx}"
                                                            )))
                                                            .group(grp.clone())
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap_3()
                                                            .px_3p5()
                                                            .py_2p5()
                                                            .rounded_xl()
                                                            .bg(cx.theme().group_box)
                                                            .border_1()
                                                            .border_color(card_hairline_border(self.data.dark_mode))
                                                            .shadow_xs()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.navigate_to_game_and_tab(
                                                                        nav_id.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            // Left: status dot + mini-banner + 2-line title & version diff
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_3()
                                                                    .min_w_0()
                                                                    .flex_1()
                                                                    .child(
                                                                        div()
                                                                            .size(px(8.))
                                                                            .rounded_full()
                                                                            .flex_shrink_0()
                                                                            .bg(dot_color),
                                                                    )
                                                                    .child(if let Some(g) =
                                                                        game_opt
                                                                    {
                                                                        render_game_mini_banner(
                                                                            g, 60.0, 34.0, cx,
                                                                        )
                                                                    } else {
                                                                        div()
                                                                            .flex()
                                                                            .items_center()
                                                                            .justify_center()
                                                                            .w(px(60.))
                                                                            .h(px(34.))
                                                                            .flex_shrink_0()
                                                                            .rounded_lg()
                                                                            .bg(cx.theme().secondary)
                                                                            .text_color(
                                                                                cx.theme()
                                                                                    .muted_foreground,
                                                                            )
                                                                            .child(
                                                                                Icon::new(
                                                                                    IconName::File,
                                                                                )
                                                                                .small(),
                                                                            )
                                                                            .into_any_element()
                                                                    })
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_col()
                                                                            .gap_1()
                                                                            .min_w_0()
                                                                            .flex_1()
                                                                            // Line 1: Game title + live sync state micro-pill
                                                                            .child(
                                                                                div()
                                                                                    .flex()
                                                                                    .flex_row()
                                                                                    .items_center()
                                                                                    .gap_2()
                                                                                    .min_w_0()
                                                                                    .child(
                                                                                        div()
                                                                                            .text_sm()
                                                                                            .font_semibold()
                                                                                            .truncate()
                                                                                            .child(
                                                                                                ev.game_name
                                                                                                    .clone(),
                                                                                            ),
                                                                                    )
                                                                                    .when(
                                                                                        is_pending,
                                                                                        |el| {
                                                                                            el.child(
                                                                                                div()
                                                                                                    .flex_shrink_0()
                                                                                                    .px_2()
                                                                                                    .py_0p5()
                                                                                                    .rounded_full()
                                                                                                    .bg(cx.theme().warning.opacity(0.15))
                                                                                                    .text_xs()
                                                                                                    .font_medium()
                                                                                                    .text_color(cx.theme().warning)
                                                                                                    .child("Chờ cập nhật"),
                                                                                            )
                                                                                        },
                                                                                    )
                                                                                    .when(
                                                                                        is_synced,
                                                                                        |el| {
                                                                                            el.child(
                                                                                                div()
                                                                                                    .flex_shrink_0()
                                                                                                    .px_2()
                                                                                                    .py_0p5()
                                                                                                    .rounded_full()
                                                                                                    .bg(cx.theme().success.opacity(0.14))
                                                                                                    .text_xs()
                                                                                                    .font_medium()
                                                                                                    .text_color(cx.theme().success)
                                                                                                    .child("Đã đồng bộ"),
                                                                                            )
                                                                                        },
                                                                                    ),
                                                                            )
                                                                            // Line 2: Clean Version Diff + Clickable Site Source chip
                                                                            .child(
                                                                                div()
                                                                                    .flex()
                                                                                    .flex_row()
                                                                                    .flex_wrap()
                                                                                    .items_center()
                                                                                    .gap_1p5()
                                                                                    .child(
                                                                                        div()
                                                                                            .px_1p5()
                                                                                            .py_0p5()
                                                                                            .rounded_md()
                                                                                            .bg(cx.theme().secondary.opacity(0.75))
                                                                                            .font_family(cx.theme().mono_font_family.clone())
                                                                                            .text_xs()
                                                                                            .text_color(cx.theme().muted_foreground)
                                                                                            .child(from_txt),
                                                                                    )
                                                                                    .child(
                                                                                        Icon::new(IconName::ArrowRight)
                                                                                            .xsmall()
                                                                                            .text_color(cx.theme().muted_foreground),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .px_2()
                                                                                            .py_0p5()
                                                                                            .rounded_md()
                                                                                            .bg(if is_pending {
                                                                                                cx.theme().warning.opacity(0.16)
                                                                                            } else {
                                                                                                cx.theme().success.opacity(0.15)
                                                                                            })
                                                                                            .font_family(cx.theme().mono_font_family.clone())
                                                                                            .text_xs()
                                                                                            .font_semibold()
                                                                                            .text_color(if is_pending {
                                                                                                cx.theme().warning
                                                                                            } else {
                                                                                                cx.theme().success
                                                                                            })
                                                                                            .child(to_txt),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .id(SharedString::from(format!(
                                                                                                "hist-ev-site-{b_idx}-{e_idx}"
                                                                                            )))
                                                                                            .flex()
                                                                                            .flex_row()
                                                                                            .items_center()
                                                                                            .gap_1()
                                                                                            .px_2()
                                                                                            .py_0p5()
                                                                                            .rounded_full()
                                                                                            .bg(cx.theme().secondary.opacity(0.8))
                                                                                            .text_xs()
                                                                                            .text_color(cx.theme().muted_foreground)
                                                                                            .hover(|s| {
                                                                                                s.bg(s_dot.opacity(0.16))
                                                                                                    .text_color(s_dot)
                                                                                            })
                                                                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                                                                cx.stop_propagation();
                                                                                            })
                                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                                this.history_site_filter = Some(site_click.clone());
                                                                                                cx.notify();
                                                                                            }))
                                                                                            .child(
                                                                                                div()
                                                                                                    .size(px(5.))
                                                                                                    .rounded_full()
                                                                                                    .bg(s_dot),
                                                                                            )
                                                                                            .child(site_txt),
                                                                                    ),
                                                                            ),
                                                                    ),
                                                            )
                                                            // Right: Hover-revealed quick action pill tray + Timestamp stack
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_3()
                                                                    .flex_shrink_0()
                                                                    .when(game_opt.is_some(), |el| {
                                                                        el.child(
                                                                            div()
                                                                                .flex()
                                                                                .flex_row()
                                                                                .items_center()
                                                                                .gap_0p5()
                                                                                .p_0p5()
                                                                                .rounded_lg()
                                                                                .bg(cx.theme().secondary.opacity(0.9))
                                                                                .opacity(0.0)
                                                                                .group_hover(grp, |s| s.opacity(1.0))
                                                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                                                    cx.stop_propagation();
                                                                                })
                                                                                .child(
                                                                                    Button::new(SharedString::from(format!(
                                                                                        "hist-open-{b_idx}-{e_idx}"
                                                                                    )))
                                                                                    .ghost()
                                                                                    .xsmall()
                                                                                    .icon(IconName::ExternalLink)
                                                                                    .label(if is_pending { "Cập nhật" } else { "Chi tiết" })
                                                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                                                        this.navigate_to_game_and_tab(
                                                                                            nav_id_btn.clone(),
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    })),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .w(px(1.))
                                                                                        .h(px(14.))
                                                                                        .bg(cx.theme().border.opacity(0.55)),
                                                                                )
                                                                                .child(
                                                                                    Button::new(SharedString::from(format!(
                                                                                        "hist-patch-{b_idx}-{e_idx}"
                                                                                    )))
                                                                                    .ghost()
                                                                                    .xsmall()
                                                                                    .icon(IconName::FileText)
                                                                                    .label("Patch")
                                                                                    .tooltip("Xem Patch Notes & Fix PCGamingWiki")
                                                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                                                        this.navigate_to_game_and_tab(
                                                                                            patch_id.clone(),
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                        this.set_inspector_tab(
                                                                                            InspectorTab::PatchNotes,
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    })),
                                                                                )
                                                                                .when(has_exe, |tray| {
                                                                                    tray.child(
                                                                                        div()
                                                                                            .w(px(1.))
                                                                                            .h(px(14.))
                                                                                            .bg(cx.theme().border.opacity(0.55)),
                                                                                    )
                                                                                    .child(
                                                                                        Button::new(SharedString::from(format!(
                                                                                            "hist-play-{b_idx}-{e_idx}"
                                                                                        )))
                                                                                        .ghost()
                                                                                        .xsmall()
                                                                                        .icon(Icon::new(IconName::Play).text_color(cx.theme().primary))
                                                                                        .tooltip("Chơi ngay")
                                                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                                                            this.launch_game(
                                                                                                play_id.clone(),
                                                                                                window,
                                                                                                cx,
                                                                                            );
                                                                                        })),
                                                                                    )
                                                                                }),
                                                                        )
                                                                    })
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_col()
                                                                            .items_end()
                                                                            .gap_0p5()
                                                                            .w(px(116.))
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .font_semibold()
                                                                                    .child(format_relative_time(
                                                                                        ev.recorded_at,
                                                                                    )),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .text_color(
                                                                                        cx.theme()
                                                                                            .muted_foreground,
                                                                                    )
                                                                                    .child(format_date_full(
                                                                                        ev.recorded_at,
                                                                                    )),
                                                                            ),
                                                                    ),
                                                            )
                                                    },
                                                )),
                                        )
                                },
                            ))
                            .into_any_element()
                    })
                    .into_any_element()
    }

    // ── A2: Wishlist ("Chờ tải") Sub-Tab Body ───────────────────────────────

    fn render_wishlist_body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.data.wishlist.is_empty() {
            return section_card(self.data.dark_mode, cx)
                .items_center()
                .py_12()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(48.))
                        .rounded_full()
                        .bg(cx.theme().warning.opacity(0.14))
                        .text_color(cx.theme().warning)
                        .child(Icon::new(IconName::Star)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Danh sách Chờ tải đang trống"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Khi lướt tab Mới trên web, bấm biểu tượng Ngôi sao (★) ở bất kỳ bài game nào để ghim vào đây — GameVault sẽ tự báo khi có bản Update / DLC / Repack mới!"),
                )
                .child(
                    Button::new("wl-empty-go-web")
                        .primary()
                        .small()
                        .icon(Icon::new(IconName::Globe))
                        .label("Xem Bảng tin web")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_feed_tab(FeedSubTab::WebReleases, window, cx);
                        })),
                )
                .into_any_element();
        }

        let query_lower = self.history_search_query.trim().to_lowercase();
        let items: Vec<_> = self
            .data
            .wishlist
            .iter()
            .filter(|w| {
                if query_lower.is_empty() {
                    return true;
                }
                w.clean_name.to_lowercase().contains(&query_lower)
                    || w.title.to_lowercase().contains(&query_lower)
                    || w.site_name.to_lowercase().contains(&query_lower)
            })
            .cloned()
            .collect();

        let new_count = self
            .data
            .wishlist
            .iter()
            .filter(|w| w.has_new_release)
            .count();

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Compact summary & search bar
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(card_hairline_border(self.data.dark_mode))
                    .shadow_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(format!("{} game chờ tải", self.data.wishlist.len())),
                            )
                            .when(new_count > 0, |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().warning.opacity(0.16))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().warning)
                                        .child(format!("{new_count} game có bản mới trên web!")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .w(px(260.))
                            .px_2p5()
                            .py_0p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.85))
                            .child(
                                Icon::new(IconName::Search)
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.history_search_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .xsmall()
                                        .cleanable(true),
                                ),
                            ),
                    ),
            )
            // Wishlist rows
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(items.into_iter().enumerate().map(|(idx, w)| {
                        // Check if the user has already installed this game locally!
                        let installed_match = self.data.games.iter().find(|g| {
                            crate::version::title_similarity(g.display_name(), &w.clean_name)
                                >= 0.78
                        });
                        let installed_gid = installed_match.map(|g| g.id.clone());
                        let installed_drive = installed_match.map(|g| g.drive.clone());

                        let active_url = w
                            .latest_seen_url
                            .clone()
                            .unwrap_or_else(|| w.page_url.clone());
                        let open_url = active_url.clone();
                        let row_url = active_url.clone();
                        let steam_url = format!(
                            "https://store.steampowered.com/search/?term={}",
                            urlencoding::encode(&w.clean_name)
                        );
                        let wid_open = w.id.clone();
                        let wid_row = w.id.clone();
                        let wid_del = w.id.clone();
                        let has_new = w.has_new_release;

                        let monogram_hue = {
                            let h: usize = w
                                .clean_name
                                .bytes()
                                .fold(17usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
                            ((h % 360) as f32) / 360.0
                        };
                        let monogram_bg = hsla(monogram_hue, 0.42, 0.46, 0.22);
                        let monogram_fg = hsla(monogram_hue, 0.65, 0.62, 1.0);
                        let initials: String = w
                            .clean_name
                            .split_whitespace()
                            .filter_map(|word| word.chars().next())
                            .take(2)
                            .collect::<String>()
                            .to_uppercase();

                        div()
                            .id(SharedString::from(format!("wl-row-{idx}-{}", w.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_2p5()
                            .rounded_xl()
                            .bg(if has_new {
                                cx.theme().warning.opacity(0.08)
                            } else {
                                cx.theme().group_box
                            })
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.clear_wishlist_new_badge(&wid_row, cx);
                                this.open_target(&row_url, window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .flex_1()
                                    .child(if let Some(g) = installed_match {
                                        render_game_mini_banner(g, 60.0, 34.0, cx)
                                    } else {
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(60.))
                                            .h(px(34.))
                                            .flex_shrink_0()
                                            .rounded_lg()
                                            .bg(monogram_bg)
                                            .text_xs()
                                            .font_bold()
                                            .text_color(monogram_fg)
                                            .child(if initials.is_empty() {
                                                "GV".to_string()
                                            } else {
                                                initials
                                            })
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .truncate()
                                                            .child(w.clean_name.clone()),
                                                    )
                                                    .when(has_new, |r| {
                                                        r.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(cx.theme().warning.opacity(0.18))
                                                                .text_xs()
                                                                .font_semibold()
                                                                .text_color(cx.theme().warning)
                                                                .child("Có bản mới trên web!"),
                                                        )
                                                    })
                                                    .when_some(installed_drive, |r, drv| {
                                                        r.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(cx.theme().success.opacity(0.16))
                                                                .text_xs()
                                                                .font_semibold()
                                                                .text_color(cx.theme().success)
                                                                .child(format!("Đã cài • Ổ {drv}")),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .when_some(w.version.clone(), |r, ver| {
                                                        r.child(
                                                            div()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .bg(cx.theme().secondary.opacity(0.8))
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .child(compact_version_short(&ver)),
                                                        )
                                                    })
                                                    .when(has_new, |r| {
                                                        r.when_some(
                                                            w.latest_seen_version.clone(),
                                                            |rr, new_ver| {
                                                                rr.child(
                                                                    Icon::new(IconName::ArrowRight)
                                                                        .xsmall()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .muted_foreground,
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_md()
                                                                        .bg(cx
                                                                            .theme()
                                                                            .warning
                                                                            .opacity(0.16))
                                                                        .text_xs()
                                                                        .font_semibold()
                                                                        .text_color(
                                                                            cx.theme().warning,
                                                                        )
                                                                        .child(
                                                                            compact_version_short(
                                                                                &new_ver,
                                                                            ),
                                                                        ),
                                                                )
                                                            },
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(cx.theme().secondary.opacity(0.75))
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(
                                                                w.latest_seen_site
                                                                    .clone()
                                                                    .unwrap_or_else(|| {
                                                                        w.site_name.clone()
                                                                    }),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(format!(
                                                                "Lưu {}",
                                                                format_relative_time(w.saved_at)
                                                            )),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_0p5()
                                    .p_0p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.85))
                                    .flex_shrink_0()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .when_some(installed_gid, |tray, gid| {
                                        tray.child(
                                            Button::new(SharedString::from(format!(
                                                "wl-lib-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(
                                                Icon::new(IconName::LayoutDashboard)
                                                    .text_color(cx.theme().primary),
                                            )
                                            .label("Thư viện")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.navigate_to_game_and_tab(
                                                    gid.clone(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            div()
                                                .w(px(1.))
                                                .h(px(14.))
                                                .bg(cx.theme().border.opacity(0.55)),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!("wl-open-{idx}")))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ExternalLink)
                                            .label("Mở bài")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.clear_wishlist_new_badge(&wid_open, cx);
                                                this.open_target(&open_url, window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.))
                                            .h(px(14.))
                                            .bg(cx.theme().border.opacity(0.55)),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("wl-steam-{idx}")))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Search)
                                            .label("Steam")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_target(&steam_url, window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.))
                                            .h(px(14.))
                                            .bg(cx.theme().border.opacity(0.55)),
                                    )
                                    .child(
                                        div()
                                            .rounded_md()
                                            .hover(|s| s.bg(cx.theme().danger.opacity(0.14)))
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "wl-del-{idx}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .icon(Icon::new(IconName::CircleX))
                                                .tooltip("Xóa khỏi danh sách Chờ tải")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.remove_wishlist_item(
                                                            &wid_del, window, cx,
                                                        );
                                                    },
                                                )),
                                            ),
                                    ),
                            )
                    })),
            )
            .into_any_element()
    }

    // ── Storage Cleaner & Duplicate Detector View ───────────────────────────

    pub fn render_cleaner_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtitle = if self.is_cleaning_junk {
            "Đang chuyển các mục đã chọn vào Thùng rác Windows...".to_string()
        } else if let Some(report) = &self.cleaner_report {
            format!(
                "{} mục rác · {} nhóm game trùng · quét trong {} ms",
                report.junk_items.len(),
                report.duplicates.len(),
                report.scanned_ms
            )
        } else {
            "Giải phóng dung lượng an toàn: rác cài đặt, bản sao cũ, file nén thừa & game cài trùng".to_string()
        };
        let trailing = if self.is_scanning_junk || self.is_cleaning_junk {
            Spinner::new().small().color(cx.theme().primary).into_any_element()
        } else {
            div().into_any_element()
        };
        let accent = cx.theme().primary;
        let header = page_header(
            IconName::HardDrive,
            accent,
            "Dọn rác & Trùng lặp",
            subtitle,
            trailing,
            cx,
        );

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("cleaner-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.cleaner_scroll)
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .w_full()
                            .max_w(px(1280.))
                            .mx_auto()
                            .child(header)
                            // Action bar on top: summary + safety badge | drive filter + primary scan
                            .child(self.render_cleaner_action_bar(cx))
                            // 4 compact junk-group toggle cards
                            .child(self.render_cleaner_kind_toggles(cx))
                            // Body: Report / Scanning / Initial
                            .child(if let Some(report) = &self.cleaner_report {
                                self.render_cleaner_report(report, cx)
                            } else if self.is_scanning_junk {
                                self.render_cleaner_scanning_state(cx)
                            } else {
                                self.render_cleaner_initial_state(cx)
                            }),
                    ),
            )
            .vertical_scrollbar(&self.cleaner_scroll)
            .into_any_element()
    }

    fn dash_game_drive_map(&self) -> HashMap<&str, &str> {
        self.data
            .games
            .iter()
            .map(|g| (g.id.as_str(), g.drive.as_str()))
            .collect()
    }

    /// Whether a junk item is inside the current cleaner scope (enabled groups + drive filter).
    fn dash_cleaner_in_scope(&self, item: &JunkItem, drive_by_game: &HashMap<&str, &str>) -> bool {
        if !self.cleaner_enabled_kinds.contains(&item.kind) {
            return false;
        }
        match self.cleaner_drive_filter.as_deref() {
            None => true,
            Some(drv) => drive_by_game
                .get(item.game_id.as_str())
                .is_some_and(|d| d.eq_ignore_ascii_case(drv)),
        }
    }

    /// Drop selected junk ids outside the current scope so hidden items are never sent to the Recycle Bin.
    fn dash_prune_cleaner_selection(&mut self) {
        let Some(report) = &self.cleaner_report else {
            return;
        };
        let drive_map: HashMap<String, String> = self
            .data
            .games
            .iter()
            .map(|g| (g.id.clone(), g.drive.clone()))
            .collect();
        let out_of_scope: Vec<String> = report
            .junk_items
            .iter()
            .filter(|it| {
                !self.cleaner_enabled_kinds.contains(&it.kind)
                    || self.cleaner_drive_filter.as_deref().is_some_and(|drv| {
                        !drive_map
                            .get(&it.game_id)
                            .is_some_and(|d| d.eq_ignore_ascii_case(drv))
                    })
            })
            .map(|it| it.id.clone())
            .collect();
        for id in out_of_scope {
            self.cleaner_selected_ids.remove(&id);
        }
    }

    /// (icon, accent, title, tag, short hint) for each junk group.
    fn dash_junk_kind_meta(
        kind: JunkKind,
        cx: &Context<Self>,
    ) -> (IconName, Hsla, &'static str, &'static str, &'static str) {
        match kind {
            JunkKind::RedistFolder => (
                IconName::FolderOpen,
                cx.theme().chart_1,
                "Bộ cài phụ",
                "_CommonRedist",
                "Redist, DirectX, VCRedist",
            ),
            JunkKind::OriginalBackup => (
                IconName::Copy,
                cx.theme().chart_2,
                "Bản dự phòng cũ",
                "_original",
                "Backup gốc / crack cũ",
            ),
            JunkKind::LeftoverArchive => (
                IconName::Inbox,
                cx.theme().chart_5,
                "File nén / ISO",
                "≥ 50 MB",
                ".rar .zip .7z .iso quên xóa",
            ),
            JunkKind::ForeignLanguagePack => (
                IconName::Globe,
                cx.theme().chart_3,
                "Gói ngôn ngữ phụ",
                "≥ 20 MB",
                "Luôn giữ EN & VI",
            ),
        }
    }

    fn render_cleaner_action_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let drives: std::collections::BTreeSet<String> =
            self.data.games.iter().map(|g| g.drive.clone()).collect();
        let summary_txt = match self.cleaner_drive_filter.as_deref() {
            Some(drv) => {
                let (count, bytes) = self
                    .data
                    .games
                    .iter()
                    .filter(|g| g.drive.eq_ignore_ascii_case(drv))
                    .fold((0usize, 0u64), |(c, b), g| {
                        (c + 1, b.saturating_add(g.size_bytes.unwrap_or(0)))
                    });
                format!("Ổ {drv} • {count} game • {}", format_bytes(bytes))
            }
            None => {
                let total: u64 = self.data.games.iter().filter_map(|g| g.size_bytes).sum();
                format!("{} ổ đĩa • {}", drives.len(), format_bytes(total))
            }
        };
        let none_enabled = self.cleaner_enabled_kinds.is_empty();
        let busy = self.is_scanning_junk || self.is_cleaning_junk;
        let active_drive = self.cleaner_drive_filter.clone();

        let drive_chip = |id: SharedString,
                          label: String,
                          is_active: bool,
                          value: Option<String>,
                          cx: &mut Context<Self>| {
            div()
                .id(id)
                .px_2p5()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(is_active, |d| {
                    d.bg(cx.theme().background)
                        .shadow_xs()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                })
                .when(!is_active, |d| {
                    d.font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .hover(|s| s.bg(cx.theme().list_hover))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.cleaner_drive_filter = value.clone();
                    this.dash_prune_cleaner_selection();
                    cx.notify();
                }))
                .child(label)
        };

        let mut chips: Vec<AnyElement> = Vec::new();
        chips.push(
            drive_chip(
                SharedString::from("cleaner-drv-all"),
                "Tất cả ổ".to_string(),
                active_drive.is_none(),
                None,
                &mut *cx,
            )
            .into_any_element(),
        );
        for (i, drv) in drives.iter().enumerate() {
            let is_active = active_drive
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(drv));
            chips.push(
                drive_chip(
                    SharedString::from(format!("cleaner-drv-{i}")),
                    drv.clone(),
                    is_active,
                    Some(drv.clone()),
                    &mut *cx,
                )
                .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(card_hairline_border(self.data.dark_mode))
            .shadow_xs()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .child(div().text_sm().font_semibold().truncate().child(summary_txt))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(cx.theme().success.opacity(0.12))
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().success)
                            .child(Icon::new(IconName::CircleCheck).xsmall().text_color(cx.theme().success))
                            .child("Giữ EN/VI · Qua Thùng rác Windows"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(drives.len() > 1, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_0p5()
                                .p_0p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.85))
                                .children(chips),
                        )
                    })
                    .child(
                        Button::new("cleaner-btn-scan")
                            .primary()
                            .icon(IconName::Search)
                            .loading(self.is_scanning_junk)
                            .disabled(busy || none_enabled || self.data.games.is_empty())
                            .label(if self.is_scanning_junk {
                                "Đang quét..."
                            } else {
                                "Quét dọn rác ngay"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_cleaner_scan(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// 4 compact toggle cards (click to enable/disable a junk group in `cleaner_enabled_kinds`).
    fn render_cleaner_kind_toggles(&self, cx: &mut Context<Self>) -> AnyElement {
        let drive_map = self.dash_game_drive_map();
        let stats: Option<HashMap<JunkKind, (usize, u64)>> = self.cleaner_report.as_ref().map(|r| {
            let mut m: HashMap<JunkKind, (usize, u64)> = HashMap::new();
            for it in &r.junk_items {
                let drive_ok = self.cleaner_drive_filter.as_deref().is_none_or(|drv| {
                    drive_map
                        .get(it.game_id.as_str())
                        .is_some_and(|d| d.eq_ignore_ascii_case(drv))
                });
                if drive_ok {
                    let e = m.entry(it.kind).or_insert((0, 0));
                    e.0 += 1;
                    e.1 = e.1.saturating_add(it.size_bytes);
                }
            }
            m
        });

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_3()
            .children(ALL_JUNK_KINDS.iter().enumerate().map(|(k_idx, &kind)| {
                let (icon, accent, title, tag, hint) = Self::dash_junk_kind_meta(kind, cx);
                let is_on = self.cleaner_enabled_kinds.contains(&kind);
                let detail = match &stats {
                    Some(m) => {
                        let (count, bytes) = m.get(&kind).copied().unwrap_or((0, 0));
                        if count > 0 {
                            format!("{count} mục · {}", format_bytes(bytes))
                        } else {
                            "Sạch".to_string()
                        }
                    }
                    None => hint.to_string(),
                };

                div()
                    .id(SharedString::from(format!("cleaner-kind-toggle-{k_idx}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2p5()
                    .flex_1()
                    .min_w(px(220.))
                    .px_3()
                    .py_2p5()
                    .rounded_2xl()
                    .bg(if is_on {
                        cx.theme().group_box
                    } else {
                        crate::themes::surface_well(self.data.dark_mode, cx.theme())
                    })
                    .when(is_on, |d| d.shadow_xs())
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(crate::themes::surface_card_hover(
                            self.data.dark_mode,
                            cx.theme(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.cleaner_enabled_kinds.remove(&kind) {
                            this.cleaner_enabled_kinds.insert(kind);
                        } else if this.cleaner_kind_filter == Some(kind) {
                            this.cleaner_kind_filter = None;
                        }
                        this.dash_prune_cleaner_selection();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(30.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(if is_on {
                                accent.opacity(0.16)
                            } else {
                                cx.theme().secondary
                            })
                            .text_color(if is_on {
                                accent
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(Icon::new(icon).xsmall()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_xs()
                                            .font_semibold()
                                            .truncate()
                                            .text_color(if is_on {
                                                cx.theme().foreground
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(cx.theme().secondary)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(tag),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(18.))
                            .flex_shrink_0()
                            .rounded_full()
                            .when(is_on, |d| {
                                d.bg(cx.theme().success).child(
                                    Icon::new(IconName::Check)
                                        .xsmall()
                                        .text_color(hsla(0., 0., 1., 1.)),
                                )
                            })
                            .when(!is_on, |d| {
                                d.border_1().border_color(cx.theme().muted_foreground.opacity(0.5))
                            }),
                    )
            }))
            .into_any_element()
    }

    fn render_cleaner_scanning_state(&self, cx: &mut Context<Self>) -> AnyElement {
        section_card(self.data.dark_mode, cx)
            .items_center()
            .justify_center()
            .py_10()
            .gap_3()
            .child(Spinner::new().large().color(cx.theme().primary))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child("Đang quét song song các thư mục game trên ổ đĩa..."),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "Đang kiểm tra {} game cho Redist, _original, file nén thừa, gói ngôn ngữ phụ và bản cài trùng.",
                        self.data.games.len()
                    )),
            )
            .into_any_element()
    }

    fn render_cleaner_initial_state(&self, cx: &mut Context<Self>) -> AnyElement {
        section_card(self.data.dark_mode, cx)
            .flex_row()
            .items_center()
            .gap_4()
            .px_5()
            .py_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(44.))
                    .flex_shrink_0()
                    .rounded_2xl()
                    .bg(cx.theme().primary.opacity(0.14))
                    .text_color(cx.theme().primary)
                    .child(Icon::new(IconName::HardDrive)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(if self.data.games.is_empty() {
                                "Chưa có game nào để quét — thêm thư mục game trước nhé."
                            } else {
                                "Chọn nhóm rác ở trên rồi bấm “Quét dọn rác ngay”"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Quét đa luồng toàn bộ thư viện. Cộng thêm: tự phát hiện game cài trùng giữa các ổ đĩa (so khớp Steam AppID & tên chuẩn hóa). Không có gì bị xóa cho tới khi bạn xác nhận."),
                    ),
            )
            .into_any_element()
    }

    fn render_cleaner_report(
        &self,
        report: &crate::cleaner::CleanerReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let drive_map = self.dash_game_drive_map();
        let scoped: Vec<&JunkItem> = report
            .junk_items
            .iter()
            .filter(|it| self.dash_cleaner_in_scope(it, &drive_map))
            .collect();
        let scoped_junk_bytes: u64 = scoped.iter().map(|it| it.size_bytes).sum();
        let total_reclaimable =
            scoped_junk_bytes.saturating_add(report.total_duplicate_reclaimable_bytes);

        let mut selected_count = 0usize;
        let mut selected_bytes = 0u64;
        for item in &scoped {
            if self.cleaner_selected_ids.contains(&item.id) {
                selected_count += 1;
                selected_bytes = selected_bytes.saturating_add(item.size_bytes);
            }
        }

        let filtered_items: Vec<&JunkItem> = scoped
            .iter()
            .copied()
            .filter(|item| {
                self.cleaner_kind_filter
                    .map_or(true, |kind| item.kind == kind)
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_4()
            // Reclaimable share bar by junk group
            .child(self.render_cleaner_reclaim_breakdown(
                &scoped,
                report.total_duplicate_reclaimable_bytes,
                cx,
            ))
            // Summary KPI Strip
            .child(self.render_cleaner_kpi_strip(
                total_reclaimable,
                scoped_junk_bytes,
                report.total_duplicate_reclaimable_bytes,
                scoped.len(),
                report.duplicates.len(),
                report.scanned_ms,
                selected_count,
                selected_bytes,
                cx,
            ))
            // Duplicate Games Section (when non-empty)
            .when(!report.duplicates.is_empty(), |el| {
                el.child(self.render_duplicate_games_section(
                    &report.duplicates,
                    report.total_duplicate_reclaimable_bytes,
                    cx,
                ))
            })
            // Junk Items Section
            .child(self.render_junk_items_section(
                &scoped,
                &filtered_items,
                selected_count,
                selected_bytes,
                cx,
            ))
            .into_any_element()
    }

    /// Segmented share bar of reclaimable space per junk group (+ duplicates).
    fn render_cleaner_reclaim_breakdown(
        &self,
        scoped: &[&JunkItem],
        dup_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut segments: Vec<(&'static str, u64, usize, Hsla)> = ALL_JUNK_KINDS
            .iter()
            .map(|&kind| {
                let (_, accent, title, _, _) = Self::dash_junk_kind_meta(kind, cx);
                let (count, bytes) = scoped
                    .iter()
                    .filter(|it| it.kind == kind)
                    .fold((0usize, 0u64), |(c, b), it| (c + 1, b.saturating_add(it.size_bytes)));
                (title, bytes, count, accent)
            })
            .collect();
        if dup_bytes > 0 {
            segments.push(("Game cài trùng", dup_bytes, 0, cx.theme().chart_4));
        }
        let total: u64 = segments.iter().map(|(_, b, _, _)| *b).sum();
        let denom = total.max(1) as f32;

        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::ChartPie).small().text_color(cx.theme().chart_1))
                            .child(div().text_sm().font_semibold().child("Tỷ trọng dung lượng thu hồi")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(if total > 0 {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(format_bytes(total)),
                    ),
            )
            .child(if total == 0 {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::CircleCheck).xsmall().text_color(cx.theme().success))
                    .child("Không có dung lượng nào cần thu hồi trong phạm vi đang chọn.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .h(px(12.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(cx.theme().secondary)
                            .gap_0p5()
                            .children(segments.iter().filter(|(_, b, _, _)| *b > 0).map(
                                |(_, bytes, _, col)| {
                                    let frac = (*bytes as f32 / denom).clamp(0.02, 1.0);
                                    div().h_full().w(relative(frac)).bg(*col)
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_4()
                            .children(segments.iter().filter(|(_, b, _, _)| *b > 0).map(
                                |(label, bytes, count, col)| {
                                    let pct = *bytes as f32 / denom * 100.0;
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .child(div().size(px(8.)).rounded_full().bg(*col))
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(*label),
                                        )
                                        .child(div().font_semibold().child(format_bytes(*bytes)))
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(if *count > 0 {
                                                    format!("· {count} mục · {pct:.0}%")
                                                } else {
                                                    format!("· {pct:.0}%")
                                                }),
                                        )
                                },
                            )),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cleaner_kpi_strip(
        &self,
        total_reclaimable: u64,
        total_junk_bytes: u64,
        total_dup_bytes: u64,
        junk_count: usize,
        dup_groups: usize,
        scanned_ms: u64,
        selected_count: usize,
        selected_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kpi_box = |label: &'static str,
                       value: String,
                       sub: String,
                       accent: Option<Hsla>,
                       cx: &Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w(px(155.))
                .flex_1()
                .p_3p5()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(card_hairline_border(self.data.dark_mode))
                .shadow_xs()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .text_xl()
                        .font_bold()
                        .when_some(accent, |d, c| d.text_color(c))
                        .truncate()
                        .child(value),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(sub),
                )
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_3()
            .child(kpi_box(
                "Có thể giải phóng",
                format_bytes(total_reclaimable),
                format!(
                    "Rác: {} • Trùng: {}",
                    format_bytes(total_junk_bytes),
                    format_bytes(total_dup_bytes)
                ),
                (total_reclaimable > 0).then_some(cx.theme().success),
                cx,
            ))
            .child(kpi_box(
                "Mục rác tìm thấy",
                junk_count.to_string(),
                format!("Tổng {}", format_bytes(total_junk_bytes)),
                (junk_count > 0).then_some(cx.theme().primary),
                cx,
            ))
            .child(kpi_box(
                "Nhóm game trùng",
                dup_groups.to_string(),
                if dup_groups > 0 {
                    format!("Tiết kiệm ~{}", format_bytes(total_dup_bytes))
                } else {
                    "Không có game cài trùng".to_string()
                },
                (dup_groups > 0).then_some(cx.theme().warning),
                cx,
            ))
            .child(kpi_box(
                "Đang chọn để dọn",
                format_bytes(selected_bytes),
                format!("{selected_count} mục đã đánh dấu"),
                (selected_count > 0).then_some(cx.theme().danger),
                cx,
            ))
            .child(kpi_box(
                "Thời gian quét",
                format!("{scanned_ms} ms"),
                format!("{} game trong thư viện", self.data.games.len()),
                None,
                cx,
            ))
            .into_any_element()
    }

    fn render_duplicate_games_section(
        &self,
        duplicates: &[DuplicateGroup],
        total_dup_reclaimable: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        section_card(self.data.dark_mode, cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .small()
                                    .text_color(cx.theme().warning),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(format!("Game trùng lặp ({} nhóm)", duplicates.len())),
                            ),
                    )
                    .child(
                        div()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(cx.theme().warning.opacity(0.15))
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().warning)
                            .child(format!(
                                "Có thể tiết kiệm {}",
                                format_bytes(total_dup_reclaimable)
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(duplicates.iter().enumerate().map(|(g_idx, group)| {
                        let copy_count = group.game_ids.len().min(group.paths.len());
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_xl()
                            .bg(cx.theme().secondary.opacity(0.5))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(group.display_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(cx.theme().warning.opacity(0.15))
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().warning)
                                                    .child(format!("{copy_count} bản cài")),
                                            ),
                                    )
                                    .when(group.reclaimable_bytes > 0, |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().warning)
                                                .child(format!(
                                                    "Dư thừa ~{}",
                                                    format_bytes(group.reclaimable_bytes)
                                                )),
                                        )
                                    }),
                            )
                            .child({
                                // Pre-resolve on-disk dates across copies to highlight the newest install!
                                let copy_dates: Vec<Option<DateTime<Utc>>> = group
                                    .game_ids
                                    .iter()
                                    .enumerate()
                                    .map(|(i, gid)| {
                                        self.data
                                            .games
                                            .iter()
                                            .find(|g| g.id == *gid)
                                            .and_then(|g| g.installed_at)
                                            .or_else(|| {
                                                group.installed_dates.get(i).copied().flatten()
                                            })
                                    })
                                    .collect();
                                let min_dt = copy_dates.iter().flatten().min().copied();
                                let max_dt = copy_dates.iter().flatten().max().copied();
                                let has_distinct_dates = min_dt.is_some() && min_dt != max_dt;

                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .children(
                                        group
                                            .game_ids
                                            .iter()
                                            .zip(group.paths.iter())
                                            .enumerate()
                                            .map(|(c_idx, (gid, (drive, path, size_opt)))| {
                                                let game_entry = self
                                                    .data
                                                    .games
                                                    .iter()
                                                    .find(|g| g.id == *gid);
                                                let still_in_library = game_entry.is_some();
                                                let game_name = game_entry
                                                    .map(|g| g.display_name().to_string())
                                                    .unwrap_or_else(|| {
                                                        path.file_name()
                                                            .and_then(|n| n.to_str())
                                                            .map(String::from)
                                                            .unwrap_or_else(|| {
                                                                group.display_name.clone()
                                                            })
                                                    });
                                                let copy_ver = game_entry
                                                    .and_then(|g| g.effective_version())
                                                    .map(compact_version_short);
                                                let copy_dt =
                                                    copy_dates.get(c_idx).copied().flatten();
                                                let is_newest_copy = has_distinct_dates
                                                    && copy_dt.is_some()
                                                    && copy_dt == max_dt;
                                                let date_txt = copy_dt
                                                    .map(|dt| {
                                                        dt.with_timezone(&Local)
                                                            .format("%d/%m/%Y")
                                                            .to_string()
                                                    })
                                                    .unwrap_or_else(|| "Chưa rõ ngày".to_string());
                                                let path_str = path.to_string_lossy().to_string();
                                                let path_open = path_str.clone();
                                                let nav_gid = gid.clone();
                                                let del_gid = gid.clone();
                                                let size_txt = size_opt
                                                    .map(format_bytes)
                                                    .unwrap_or_else(|| "Chưa đo".to_string());

                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2p5()
                                                    .px_3()
                                                    .py_2()
                                                    .rounded_xl()
                                                    .bg(cx.theme().group_box)
                                                    .border_1()
                                                    .border_color(card_hairline_border(self.data.dark_mode))
                                                    .shadow_xs()
                                                    .hover(|s| s.bg(cx.theme().list_hover))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_2p5()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .px_2()
                                                                    .py_0p5()
                                                                    .rounded_md()
                                                                    .bg(cx
                                                                        .theme()
                                                                        .primary
                                                                        .opacity(0.15))
                                                                    .text_xs()
                                                                    .font_bold()
                                                                    .text_color(cx.theme().primary)
                                                                    .child(drive.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_col()
                                                                    .gap_0p5()
                                                                    .min_w_0()
                                                                    .flex_1()
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_1p5()
                                                                            .min_w_0()
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .font_semibold()
                                                                                    .truncate()
                                                                                    .child(
                                                                                        game_name,
                                                                                    ),
                                                                            )
                                                                            .when(c_idx == 0, |el| {
                                                                                el.child(
                                                                                    div()
                                                                                        .flex_shrink_0()
                                                                                        .px_1p5()
                                                                                        .py_0p5()
                                                                                        .rounded_full()
                                                                                        .bg(cx.theme().info.opacity(0.15))
                                                                                        .text_xs()
                                                                                        .font_medium()
                                                                                        .text_color(cx.theme().info)
                                                                                        .child("Bản lớn nhất"),
                                                                                )
                                                                            })
                                                                            .when(is_newest_copy, |el| {
                                                                                el.child(
                                                                                    div()
                                                                                        .flex_shrink_0()
                                                                                        .px_1p5()
                                                                                        .py_0p5()
                                                                                        .rounded_full()
                                                                                        .bg(cx.theme().success.opacity(0.16))
                                                                                        .text_xs()
                                                                                        .font_medium()
                                                                                        .text_color(cx.theme().success)
                                                                                        .child("Mới nhất"),
                                                                                )
                                                                            })
                                                                            .when_some(copy_ver, |el, ver| {
                                                                                el.child(
                                                                                    div()
                                                                                        .flex_shrink_0()
                                                                                        .px_1p5()
                                                                                        .py_0p5()
                                                                                        .rounded_md()
                                                                                        .bg(cx.theme().secondary.opacity(0.85))
                                                                                        .text_xs()
                                                                                        .text_color(cx.theme().muted_foreground)
                                                                                        .child(ver),
                                                                                )
                                                                            }),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                cx.theme()
                                                                                    .muted_foreground,
                                                                            )
                                                                            .truncate()
                                                                            .child(path_str),
                                                                    ),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_2()
                                                            .flex_shrink_0()
                                                            .child(
                                                                // On-disk date pill aligned across rows for instant comparison
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .bg(if is_newest_copy {
                                                                        cx.theme()
                                                                            .success
                                                                            .opacity(0.12)
                                                                    } else {
                                                                        cx.theme()
                                                                            .secondary
                                                                            .opacity(0.6)
                                                                    })
                                                                    .text_xs()
                                                                    .font_medium()
                                                                    .text_color(if is_newest_copy {
                                                                        cx.theme().success
                                                                    } else {
                                                                        cx.theme().muted_foreground
                                                                    })
                                                                    .child(
                                                                        Icon::new(
                                                                            IconName::Calendar,
                                                                        )
                                                                        .xsmall(),
                                                                    )
                                                                    .child(date_txt),
                                                            )
                                                            .child(
                                                                div()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .bg(cx
                                                                        .theme()
                                                                        .secondary
                                                                        .opacity(0.7))
                                                                    .text_xs()
                                                                    .font_semibold()
                                                                    .child(size_txt),
                                                            )
                                                            .child(if still_in_library {
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .child(
                                                                        // Unified segmented tonal pill tray for Open + View
                                                                        div()
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_0p5()
                                                                            .p_0p5()
                                                                            .rounded_lg()
                                                                            .bg(cx
                                                                                .theme()
                                                                                .secondary
                                                                                .opacity(0.85))
                                                                            .child(
                                                                                Button::new(SharedString::from(format!(
                                                                                    "dup-open-{g_idx}-{c_idx}"
                                                                                )))
                                                                                .ghost()
                                                                                .xsmall()
                                                                                .icon(IconName::FolderOpen)
                                                                                .label("Mở thư mục")
                                                                                .on_click(cx.listener(
                                                                                    move |this, _, window, cx| {
                                                                                        this.open_target(
                                                                                            &path_open,
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                )),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .w(px(1.))
                                                                                    .h(px(14.))
                                                                                    .bg(cx
                                                                                        .theme()
                                                                                        .border
                                                                                        .opacity(0.55)),
                                                                            )
                                                                            .child(
                                                                                Button::new(SharedString::from(format!(
                                                                                    "dup-view-{g_idx}-{c_idx}"
                                                                                )))
                                                                                .ghost()
                                                                                .xsmall()
                                                                                .icon(IconName::ExternalLink)
                                                                                .label("Xem game")
                                                                                .on_click(cx.listener(
                                                                                    move |this, _, window, cx| {
                                                                                        this.navigate_to_game_and_tab(
                                                                                            nav_gid.clone(),
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                )),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        // Sleek soft crimson tonal pill with real Trash icon
                                                                        div()
                                                                            .id(SharedString::from(format!(
                                                                                "dup-trash-{g_idx}-{c_idx}"
                                                                            )))
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_1p5()
                                                                            .px_2p5()
                                                                            .py_1()
                                                                            .rounded_lg()
                                                                            .bg(cx
                                                                                .theme()
                                                                                .danger
                                                                                .opacity(0.14))
                                                                            .text_xs()
                                                                            .font_medium()
                                                                            .text_color(cx.theme().danger)
                                                                            .cursor_pointer()
                                                                            .hover(|s| {
                                                                                s.bg(cx.theme().danger)
                                                                                    .text_color(
                                                                                        cx.theme()
                                                                                            .danger_foreground,
                                                                                    )
                                                                            })
                                                                            .on_click(cx.listener(
                                                                                move |this, _, window, cx| {
                                                                                    this.recycle_game_to_trash(
                                                                                        del_gid.clone(),
                                                                                        window,
                                                                                        cx,
                                                                                    );
                                                                                },
                                                                            ))
                                                                            .child(
                                                                                Icon::new(
                                                                                    IconName::CircleX,
                                                                                )
                                                                                .xsmall(),
                                                                            )
                                                                            .child("Thùng rác"),
                                                                    )
                                                                    .into_any_element()
                                                            } else {
                                                                div()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_full()
                                                                    .bg(cx
                                                                        .theme()
                                                                        .success
                                                                        .opacity(0.15))
                                                                    .text_xs()
                                                                    .font_medium()
                                                                    .text_color(cx.theme().success)
                                                                    .child("Đã chuyển Thùng rác")
                                                                    .into_any_element()
                                                            }),
                                                    )
                                            }),
                                    )
                            })
                    })),
            )
            .into_any_element()
    }

    fn render_junk_items_section(
        &self,
        scoped: &[&JunkItem],
        filtered_items: &[&JunkItem],
        selected_count: usize,
        selected_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current_filter = self.cleaner_kind_filter;
        let visible_ids: Vec<String> = filtered_items.iter().map(|it| it.id.clone()).collect();
        let clean_btn_label = if self.is_cleaning_junk {
            "Đang chuyển vào Thùng rác...".to_string()
        } else if selected_count == 0 {
            "Chọn mục rác để dọn".to_string()
        } else {
            format!(
                "Chuyển {selected_count} mục ({}) vào Thùng rác",
                format_bytes(selected_bytes)
            )
        };

        section_card(self.data.dark_mode, cx)
            // Header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::File)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(format!(
                                        "Danh sách file & thư mục rác ({})",
                                        scoped.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Hiển thị {} / {} mục",
                                filtered_items.len(),
                                scoped.len()
                            )),
                    ),
            )
            // Category filter pills (borderless Arc tonal pills)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id("cleaner-filter-all")
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_medium()
                            .bg(if current_filter.is_none() {
                                cx.theme().primary.opacity(0.16)
                            } else {
                                cx.theme().secondary.opacity(0.75)
                            })
                            .text_color(if current_filter.is_none() {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cleaner_kind_filter = None;
                                cx.notify();
                            }))
                            .child(format!("Tất cả ({})", scoped.len())),
                    )
                    .children(ALL_JUNK_KINDS.iter().filter(|k| self.cleaner_enabled_kinds.contains(*k)).enumerate().map(|(k_idx, &kind)| {
                        let count = scoped.iter().filter(|item| item.kind == kind).count();
                        let active = current_filter == Some(kind);
                        div()
                            .id(SharedString::from(format!("cleaner-filter-{k_idx}")))
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_medium()
                            .bg(if active {
                                cx.theme().primary.opacity(0.16)
                            } else {
                                cx.theme().secondary.opacity(0.75)
                            })
                            .text_color(if active {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cleaner_kind_filter = Some(kind);
                                cx.notify();
                            }))
                            .child(format!("{} ({count})", kind.label()))
                    })),
            )
            // Selection action bar (borderless layered Bento strip)
            .when(!scoped.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .p_2p5()
                        .rounded_xl()
                        .bg(cx.theme().secondary.opacity(0.65))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_0p5()
                                .p_0p5()
                                .rounded_lg()
                                .bg(cx.theme().group_box)
                                .child(
                                    Button::new("cleaner-btn-select-all")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Check)
                                        .label("Chọn tất cả")
                                        .disabled(filtered_items.is_empty() || self.is_cleaning_junk)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            // Only select what is visible in the current scope.
                                            for id in &visible_ids {
                                                this.cleaner_selected_ids.insert(id.clone());
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(px(14.))
                                        .bg(cx.theme().border.opacity(0.55)),
                                )
                                .child(
                                    Button::new("cleaner-btn-clear-sel")
                                        .ghost()
                                        .xsmall()
                                        .label("Bỏ chọn")
                                        .disabled(selected_count == 0 || self.is_cleaning_junk)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select_cleaner_by_kind(None, false, cx);
                                        })),
                                ),
                        )
                        .child(
                            Button::new("cleaner-btn-clean-selected")
                                .danger()
                                .small()
                                .icon(Icon::new(IconName::CircleX))
                                .loading(self.is_cleaning_junk)
                                .disabled(selected_count == 0 || self.is_cleaning_junk)
                                .label(clean_btn_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.dash_prune_cleaner_selection();
                                    this.clean_selected_junk(window, cx);
                                })),
                        ),
                )
            })
            // Filtered list or clean empty state
            .child(if scoped.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .py_8()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .text_color(cx.theme().success),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child("Thư viện game rất sạch sẽ!"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Không phát hiện thư mục Redist, _original, file nén lớn hay gói ngôn ngữ phụ nào."),
                    )
                    .into_any_element()
            } else if filtered_items.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .py_6()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Inbox).small())
                    .child("Không có mục rác nào trong danh mục đang chọn.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(filtered_items.iter().enumerate().map(|(idx, item)| {
                        let is_selected = self.cleaner_selected_ids.contains(&item.id);
                        let toggle_id = item.id.clone();
                        let nav_game_id = item.game_id.clone();
                        let open_parent = item
                            .path
                            .parent()
                            .unwrap_or(&item.path)
                            .to_string_lossy()
                            .to_string();
                        let display_path = item.path.to_string_lossy().to_string();

                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3()
                            .py_2p5()
                            .rounded_xl()
                            .bg(if is_selected {
                                cx.theme().primary.opacity(0.11)
                            } else {
                                cx.theme().secondary.opacity(0.55)
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        Checkbox::new(SharedString::from(format!(
                                            "cleaner-chk-{idx}-{}",
                                            item.id
                                        )))
                                        .checked(is_selected)
                                        .on_change(cx.listener(move |this, _, _, cx| {
                                            this.toggle_cleaner_item(&toggle_id, cx);
                                        })),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .min_w_0()
                                                    .child(junk_kind_tag(item.kind))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .truncate()
                                                            .child(item.game_name.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .truncate()
                                                    .child(display_path),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground.opacity(0.85))
                                                    .truncate()
                                                    .child(item.reason.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(cx.theme().group_box)
                                            .text_xs()
                                            .font_bold()
                                            .child(format_bytes(item.size_bytes)),
                                    )
                                    .child(
                                        // Cohesive Arc segmented tonal pill tray for Open + View Game
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_0p5()
                                            .p_0p5()
                                            .rounded_lg()
                                            .bg(cx.theme().group_box)
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "cleaner-open-loc-{idx}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::FolderOpen)
                                                .label("Mở vị trí")
                                                .tooltip("Mở thư mục chứa mục rác này")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.open_target(&open_parent, window, cx);
                                                })),
                                            )
                                            .child(
                                                div()
                                                    .w(px(1.))
                                                    .h(px(14.))
                                                    .bg(cx.theme().border.opacity(0.55)),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "cleaner-go-game-{idx}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::ExternalLink)
                                                .tooltip("Xem game trong Thư viện")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.navigate_to_game_and_tab(
                                                        nav_game_id.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                            ),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }
}
