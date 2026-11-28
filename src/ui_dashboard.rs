use crate::analytics::{
    self, DriveStorageStat, HistoryTimeBucket, TimelineEventView, classify_history_bucket,
    collect_all_history_events,
};
use crate::cleaner::{DuplicateGroup, JunkItem, JunkKind};
use crate::link_tools::format_copy_all_links;
use crate::models::{GameEntry, PlayStatus, UpdateStatus, format_bytes, format_playtime};
use crate::release_feed::{LibraryMatch, WebReleaseItem};
use crate::ui::{
    ActiveTab, FeedMatchFilter, FeedSubTab, GameVaultApp, HistoryRangeFilter, HistorySyncFilter,
    InspectorTab, StatusFilter,
};
use crate::ui_sections::{compact_version_short, render_game_mini_banner};
use chrono::{DateTime, Local, Utc};
use gpui_kit::assets::IconName as LucideIcon;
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

fn section_card(cx: &Context<GameVaultApp>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(cx.theme().group_box)
        .shadow_xs()
}

impl GameVaultApp {
    // ── Dashboard & Analytics View ──────────────────────────────────────────

    pub fn render_dashboard_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = analytics::compute_dashboard(&self.data.games, &self.drive_stats);

        let playing_count = summary
            .status_counts
            .iter()
            .find(|(s, _)| *s == PlayStatus::Playing)
            .map(|(_, c)| *c)
            .unwrap_or(0);
        let completed_count = summary
            .status_counts
            .iter()
            .find(|(s, _)| *s == PlayStatus::Completed)
            .map(|(_, c)| *c)
            .unwrap_or(0);
        let played_games_count = self
            .data
            .games
            .iter()
            .filter(|g| g.playtime_seconds > 0 || g.last_played_at.is_some())
            .count();
        let first_unknown_ver_id = self
            .data
            .games
            .iter()
            .find(|g| {
                g.effective_version()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .is_none()
            })
            .map(|g| g.id.clone());

        let subtitle = if summary.total_games == 0 {
            "Chưa có game nào — thêm thư mục chứa game hoặc bấm Quét ổ đĩa để bắt đầu.".to_string()
        } else {
            let size_label = if summary.total_size_bytes > 0 {
                format!(" • Tổng {}", format_bytes(summary.total_size_bytes))
            } else {
                String::new()
            };
            format!(
                "{} game trên {} ổ đĩa{}",
                summary.total_games,
                summary.drive_stats.len(),
                size_label
            )
        };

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
                    .p_5()
                    .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w_full()
                    .max_w(px(1360.))
                    .mx_auto()
                    // Header row
                    .child(self.render_dashboard_header(subtitle, cx))
                    // Row 1: Asymmetric Bento Hero (2/3 Continue Playing + 1/3 Stacked KPIs)
                    .child(self.render_dashboard_bento_hero(
                        &summary,
                        playing_count,
                        completed_count,
                        played_games_count,
                        first_unknown_ver_id,
                        cx,
                    ))
                    // Row 2: macOS-style Segmented Storage Bar + Smart Picker "Hôm nay chơi gì?"
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_stretch()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(360.))
                                    .child(self.render_macos_storage_bento_card(&summary, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .w(px(330.))
                                    .flex_shrink_0()
                                    .child(self.render_smart_picker_card(cx)),
                            ),
                    )
                    // Row 3: Redesigned Clean Active Updates Card (2-col spacious preview, zero crushed titles!)
                    .when(!summary.updates_list.is_empty(), |el| {
                        el.child(self.render_active_updates_card(&summary.updates_list, cx))
                    })
                    // Row 4: 2-Column Analytics Section: Top 10 Largest + Recently/Top Played
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_start()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(320.))
                                    .child(self.render_top_largest_card(&summary.top_largest, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(320.))
                                    .gap_4()
                                    .child(
                                        self.render_recently_played_card(
                                            &summary.recently_played,
                                            cx,
                                        ),
                                    )
                                    .child(self.render_top_played_card(&summary.top_played, cx)),
                            ),
                    )
                    // Row 5: Bottom 2-Column Row: PlayStatus Breakdown + Recent Update Timeline
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_start()
                            .gap_4()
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
                    ),
                ),
            )
            .vertical_scrollbar(&self.dashboard_scroll)
            .into_any_element()
    }

    /// Asymmetric Bento Top Row: Left 2/3 Hero "Tiếp tục chơi" banner card + Right 1/3 stacked KPI Bento cards.
    fn render_dashboard_bento_hero(
        &self,
        summary: &analytics::DashboardSummary,
        playing_count: usize,
        completed_count: usize,
        played_games_count: usize,
        first_unknown_ver_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero_game: Option<GameEntry> = self
            .data
            .games
            .iter()
            .filter(|g| g.last_played_at.is_some())
            .max_by_key(|g| g.last_played_at)
            .or_else(|| self.data.games.iter().find(|g| g.favorite))
            .or_else(|| {
                self.data
                    .games
                    .iter()
                    .filter(|g| g.banner_path.is_some())
                    .max_by_key(|g| g.installed_at)
            })
            .or_else(|| self.data.games.first())
            .cloned();

        let has_updates = summary.updates_available > 0;
        let has_unknown_ver = summary.unknown_version_count > 0;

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
            let kicker = if let Some(lp) = g.last_played_at {
                format!("Tiếp tục chơi • {}", format_relative_time(lp))
            } else if g.favorite {
                "Game yêu thích nổi bật".to_string()
            } else {
                "Nổi bật trong thư viện".to_string()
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
                .h(px(212.))
                .rounded_2xl()
                .overflow_hidden()
                .shadow_sm()
                .bg(cx.theme().group_box)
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
                            linear_color_stop(cx.theme().primary.opacity(0.65), 0.0),
                            linear_color_stop(cx.theme().secondary, 1.0),
                        ))
                        .into_any_element()
                })
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(hsla(0., 0., 0., 0.18), 0.0),
                        linear_color_stop(hsla(0., 0., 0., 0.86), 1.0),
                    )),
                )
                .child(
                    div()
                        .absolute()
                        .top_3()
                        .left_3p5()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(hsla(0., 0., 0., 0.52))
                        .text_xs()
                        .font_medium()
                        .text_color(hsla(0., 0., 0.96, 0.95))
                        .child(kicker),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .p_4()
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
                                        .text_xl()
                                        .font_bold()
                                        .text_color(hsla(0., 0., 1.0, 1.0))
                                        .truncate()
                                        .child(g.display_name().to_string()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(0., 0., 0.9, 0.88))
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
                                .child(
                                    Button::new("dash-hero-detail")
                                        .outline()
                                        .small()
                                        .label("Chi tiết")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                nav_id.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .when(has_exe, |el| {
                                    el.child(
                                        Button::new("dash-hero-play")
                                            .primary()
                                            .small()
                                            .icon(IconName::Play)
                                            .loading(is_running)
                                            .label(if is_running {
                                                "Đang chơi"
                                            } else {
                                                "Chơi tiếp"
                                            })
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
                .h(px(212.))
                .p_5()
                .gap_3()
                .rounded_2xl()
                .bg(cx.theme().group_box)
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

        // Right 1/3 column: 2 crisp stacked Bento stat tiles
        let side_kpis = div()
            .flex()
            .flex_col()
            .justify_between()
            .gap_3()
            .w(px(330.))
            .flex_shrink_0()
            .child(
                // Top Tile: Updates Available
                div()
                    .id("dash-bento-updates")
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .h(px(100.))
                    .px_4()
                    .py_3()
                    .rounded_2xl()
                    .bg(if has_updates {
                        cx.theme().group_box.blend(cx.theme().warning.opacity(0.11))
                    } else {
                        cx.theme().group_box
                    })
                    .shadow_xs()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_tab = ActiveTab::Updates;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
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
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .when(has_updates, |d| d.text_color(cx.theme().warning))
                                    .child(summary.updates_available.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(if has_updates {
                                        "Bấm để xem danh sách cập nhật"
                                    } else {
                                        "Mọi game đã được cập nhật"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(40.))
                            .rounded_xl()
                            .bg(if has_updates {
                                cx.theme().warning.opacity(0.16)
                            } else {
                                cx.theme().success.opacity(0.14)
                            })
                            .child(
                                Icon::new(if has_updates {
                                    IconName::ArrowDown
                                } else {
                                    IconName::CircleCheck
                                })
                                .text_color(if has_updates {
                                    cx.theme().warning
                                } else {
                                    cx.theme().success
                                }),
                            ),
                    ),
            )
            .child(
                // Bottom Tile: Compact Library + Playtime + Unknown Version Pill
                div()
                    .flex()
                    .flex_row()
                    .gap_2p5()
                    .h(px(100.))
                    .child(
                        div()
                            .id("dash-bento-playtime")
                            .flex()
                            .flex_col()
                            .justify_between()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .rounded_2xl()
                            .bg(cx.theme().group_box)
                            .shadow_xs()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Giờ chơi"),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .truncate()
                                    .child(format_playtime(summary.total_playtime_seconds)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!(
                                        "{played_games_count} game • ★ {}",
                                        summary.favorites_count
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("dash-bento-unknown-mini")
                            .flex()
                            .flex_col()
                            .justify_between()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .rounded_2xl()
                            .bg(cx.theme().group_box)
                            .shadow_xs()
                            .when(has_unknown_ver, |el| {
                                let first_id = first_unknown_ver_id.clone();
                                el.cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(id) = first_id.clone() {
                                            this.navigate_to_game_and_tab(id.clone(), window, cx);
                                            this.open_quick_version_edit(id, window, cx);
                                        }
                                    }))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(if has_unknown_ver {
                                        "Thiếu ver"
                                    } else {
                                        "Đang chơi"
                                    }),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .child(if has_unknown_ver {
                                        summary.unknown_version_count.to_string()
                                    } else {
                                        playing_count.to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if has_unknown_ver {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .truncate()
                                    .child(if has_unknown_ver {
                                        "Bấm điền nhanh →".to_string()
                                    } else {
                                        format!("Xong: {completed_count}")
                                    }),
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
            ("Top 5 game nặng", top5_bytes, cx.theme().primary),
            ("Game chưa mở", unplayed_bytes, cx.theme().info),
            ("Game khác", other_bytes, cx.theme().success),
            ("File rác (Cleaner)", junk_bytes, cx.theme().warning),
        ];

        section_card(cx)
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
                            .child(Icon::new(IconName::HardDrive).small().text_color(cx.theme().primary))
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
            // macOS Storage horizontal segmented bar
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
            // Per-drive real Windows free space strip
            .when(!summary.drive_stats.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_2()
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
                            let bar_color = disk_usage_color(pct_value, cx);
                            let free_txt = stat
                                .disk_info
                                .map(|d| {
                                    format!(
                                        "Trống {} / {} ({:.0}%)",
                                        format_bytes(d.free_bytes),
                                        format_bytes(d.total_bytes),
                                        pct_value
                                    )
                                })
                                .unwrap_or_else(|| format_bytes(stat.games_size_bytes));
                            let drv_click = stat.drive.clone();
                            div()
                                .id(SharedString::from(format!("dash-seg-drv-{idx}")))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.65))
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
                                                .font_semibold()
                                                .child(format!(
                                                    "Ổ {} • {} game ({})",
                                                    stat.drive,
                                                    stat.game_count,
                                                    format_bytes(stat.games_size_bytes)
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(free_txt),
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

    /// Smart Picker Bento Card: "Hôm nay chơi gì?" — picks a game from backlog/unplayed pool.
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

        section_card(cx)
            .flex_1()
            .justify_between()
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
                let nav_id = g.id.clone();
                let play_id = g.id.clone();
                let has_exe = g.executable.is_some();
                let reason = if g.play_status == PlayStatus::Playing {
                    "Đang chơi dở — vào tiếp thôi!"
                } else if g.play_status == PlayStatus::Backlog {
                    "Nằm trong danh sách Chờ chơi"
                } else if g.playtime_seconds == 0 {
                    "Chưa từng mở — thử đổi gió ngay!"
                } else {
                    "Gợi ý ngẫu nhiên từ thư viện"
                };

                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .id("dash-picker-game")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2p5()
                            .p_2p5()
                            .rounded_xl()
                            .bg(cx.theme().secondary)
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate_to_game_and_tab(nav_id.clone(), window, cx);
                            }))
                            .child(render_game_mini_banner(&g, 72.0, 42.0, cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(g.display_name().to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(reason),
                                    ),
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
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "Ổ {}{}",
                                        g.drive,
                                        g.size_bytes
                                            .map(|s| format!(" • {}", format_bytes(s)))
                                            .unwrap_or_default()
                                    )),
                            )
                            .when(has_exe, |el| {
                                el.child(
                                    Button::new("dash-picker-play")
                                        .primary()
                                        .xsmall()
                                        .icon(IconName::Play)
                                        .label("Chơi ngay")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.launch_game(play_id.clone(), window, cx);
                                        })),
                                )
                            }),
                    )
                    .into_any_element()
            } else {
                div()
                    .py_5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Quét thư mục game để nhận gợi ý chơi mỗi ngày.")
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_dashboard_header(&self, subtitle: String, cx: &mut Context<Self>) -> AnyElement {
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(38.))
                            .rounded_xl()
                            .bg(cx.theme().primary.opacity(0.14))
                            .text_color(cx.theme().primary)
                            .flex_shrink_0()
                            .child(Icon::new(IconName::ChartPie).small()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .truncate()
                                    .child("Tổng quan & Thống kê"),
                            )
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
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new("dash-action-scan")
                            .outline()
                            .small()
                            .icon(IconName::RefreshCw)
                            .loading(self.is_scanning)
                            .label(if self.is_scanning {
                                "Đang quét..."
                            } else {
                                "Quét ổ đĩa"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_scan(window, cx);
                            })),
                    )
                    .child(
                        Button::new("dash-action-check")
                            .primary()
                            .small()
                            .icon(IconName::Search)
                            .loading(self.is_checking_all)
                            .label(if self.is_checking_all {
                                "Đang kiểm tra..."
                            } else {
                                "Kiểm tra cập nhật"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.check_all_games(window, cx);
                            })),
                    )
                    .child(
                        Button::new("dash-action-cleaner")
                            .outline()
                            .small()
                            .icon(IconName::Delete)
                            .label("Dọn rác dung lượng")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = ActiveTab::Cleaner;
                                cx.notify();
                            })),
                    ),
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
        section_card(cx)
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

        section_card(cx)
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
        section_card(cx)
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

        section_card(cx)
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

    fn render_active_updates_card(
        &self,
        updates_list: &[(String, String, Option<String>, Option<String>)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = updates_list.len();
        let preview_limit = 6usize;
        let preview = &updates_list[..total.min(preview_limit)];
        let remaining = total.saturating_sub(preview_limit);

        section_card(cx)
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
                                                        .text_xs()
                                                        .font_semibold()
                                                        .truncate()
                                                        .child(name.clone()),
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

        section_card(cx)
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

        section_card(cx)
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
                                Icon::new(LucideIcon::CalendarClock)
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
                        "Đang kéo danh sách bài game mới nhất từ {enabled_sites_count} trang nguồn đang bật..."
                    )
                } else if let Some(report) = &self.release_feed {
                    let ok_sites = report
                        .site_statuses
                        .iter()
                        .filter(|s| s.error.is_none())
                        .count();
                    format!(
                        "{web_items_count} bài game mới từ {ok_sites}/{} nguồn • Tải lúc {}",
                        report.site_statuses.len(),
                        format_relative_time(report.fetched_at)
                    )
                } else {
                    format!(
                        "Theo dõi toàn bộ game mới đăng & bản update trên {enabled_sites_count} trang web nguồn, tự đối chiếu với thư viện máy bạn"
                    )
                }
            }
            FeedSubTab::Wishlist => {
                if wishlist_count == 0 {
                    "Ghim game hay từ Bảng tin web để theo dõi bản Update / DLC mới tự động"
                        .to_string()
                } else if wishlist_new_count > 0 {
                    format!(
                        "{wishlist_count} game chờ tải • {wishlist_new_count} game vừa có bài/bản mới trên web!"
                    )
                } else {
                    format!(
                        "{wishlist_count} game đang theo dõi chờ tải — tự báo khi có bản mới trên các trang nguồn"
                    )
                }
            }
            FeedSubTab::LocalHistory => format!(
                "{local_events_count} mốc phát hiện & đồng bộ phiên bản của các game đã cài trên máy bạn"
            ),
        };

        let (hero_accent, hero_title) = match sub_tab {
            FeedSubTab::WebReleases => (cx.theme().primary, "Bảng tin trang nguồn"),
            FeedSubTab::Wishlist => (cx.theme().warning, "Danh sách Chờ tải (Wishlist)"),
            FeedSubTab::LocalHistory => (cx.theme().success, "Nhật ký cập nhật máy"),
        };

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
                            .gap_4()
                            .w_full()
                            .max_w(px(1360.))
                            .mx_auto()
                            // Shared Hero Header Card with 3-mode Segmented Switcher
                            .child(
                                section_card(cx).child(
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
                                                        .size(px(40.))
                                                        .flex_shrink_0()
                                                        .rounded_xl()
                                                        .bg(hero_accent.opacity(0.14))
                                                        .text_color(hero_accent)
                                                        .child(match sub_tab {
                                                            FeedSubTab::WebReleases => {
                                                                Icon::new(LucideIcon::Rss)
                                                                    .into_any_element()
                                                            }
                                                            FeedSubTab::Wishlist => {
                                                                Icon::new(IconName::StarFill)
                                                                    .into_any_element()
                                                            }
                                                            FeedSubTab::LocalHistory => {
                                                                Icon::new(LucideIcon::CalendarClock)
                                                                    .into_any_element()
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_base()
                                                                .font_bold()
                                                                .child(hero_title),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .truncate()
                                                                .child(header_subtitle),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_2()
                                                .flex_shrink_0()
                                                // 3-Mode Segmented Switcher: [Mới trên web | Chờ tải | Nhật ký máy]
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .p_0p5()
                                                        .rounded_xl()
                                                        .bg(cx.theme().secondary.opacity(0.85))
                                                        .child(
                                                            Button::new("feed-subtab-web")
                                                                .xsmall()
                                                                .when(
                                                                    sub_tab
                                                                        == FeedSubTab::WebReleases,
                                                                    |b| b.primary(),
                                                                )
                                                                .when(
                                                                    sub_tab
                                                                        != FeedSubTab::WebReleases,
                                                                    |b| b.ghost(),
                                                                )
                                                                .icon(Icon::new(LucideIcon::Rss))
                                                                .label(if web_items_count > 0 {
                                                                    format!(
                                                                        "Mới trên web ({web_items_count})"
                                                                    )
                                                                } else {
                                                                    "Mới trên web".to_string()
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.open_feed_tab(
                                                                            FeedSubTab::WebReleases,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            Button::new("feed-subtab-wishlist")
                                                                .xsmall()
                                                                .when(
                                                                    sub_tab == FeedSubTab::Wishlist,
                                                                    |b| b.primary(),
                                                                )
                                                                .when(
                                                                    sub_tab != FeedSubTab::Wishlist,
                                                                    |b| b.ghost(),
                                                                )
                                                                .icon(
                                                                    Icon::new(
                                                                        if wishlist_new_count > 0 {
                                                                            IconName::StarFill
                                                                        } else {
                                                                            IconName::Star
                                                                        },
                                                                    )
                                                                    .when(
                                                                        sub_tab
                                                                            != FeedSubTab::Wishlist
                                                                            && wishlist_new_count
                                                                                > 0,
                                                                        |ic| {
                                                                            ic.text_color(
                                                                                cx.theme().warning,
                                                                            )
                                                                        },
                                                                    ),
                                                                )
                                                                .label(if wishlist_new_count > 0 {
                                                                    format!(
                                                                        "Chờ tải ({wishlist_count} • {wishlist_new_count} mới)"
                                                                    )
                                                                } else if wishlist_count > 0 {
                                                                    format!(
                                                                        "Chờ tải ({wishlist_count})"
                                                                    )
                                                                } else {
                                                                    "Chờ tải".to_string()
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.open_feed_tab(
                                                                            FeedSubTab::Wishlist,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            Button::new("feed-subtab-local")
                                                                .xsmall()
                                                                .when(
                                                                    sub_tab
                                                                        == FeedSubTab::LocalHistory,
                                                                    |b| b.primary(),
                                                                )
                                                                .when(
                                                                    sub_tab
                                                                        != FeedSubTab::LocalHistory,
                                                                    |b| b.ghost(),
                                                                )
                                                                .icon(Icon::new(
                                                                    LucideIcon::CalendarClock,
                                                                ))
                                                                .label(if local_events_count > 0 {
                                                                    format!(
                                                                        "Nhật ký máy ({local_events_count})"
                                                                    )
                                                                } else {
                                                                    "Nhật ký máy".to_string()
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.open_feed_tab(
                                                                            FeedSubTab::LocalHistory,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                )),
                                                        ),
                                                )
                                                // Contextual Primary Action
                                                .child(match sub_tab {
                                                    FeedSubTab::WebReleases
                                                    | FeedSubTab::Wishlist => {
                                                        Button::new("feed-refresh-web")
                                                            .primary()
                                                            .small()
                                                            .icon(IconName::RefreshCw)
                                                            .loading(self.is_loading_feed)
                                                            .label(if self.is_loading_feed {
                                                                "Đang tải..."
                                                            } else {
                                                                "Tải mới"
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.fetch_release_feed(
                                                                        true, window, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .into_any_element()
                                                    }
                                                    FeedSubTab::LocalHistory => {
                                                        Button::new("hist-check-now")
                                                            .primary()
                                                            .small()
                                                            .icon(IconName::Globe)
                                                            .loading(self.is_checking_all)
                                                            .label(if self.is_checking_all {
                                                                "Đang kiểm tra..."
                                                            } else {
                                                                "Kiểm tra cập nhật"
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.check_all_games(
                                                                        window, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .into_any_element()
                                                    }
                                                }),
                                        ),
                                ),
                            )
                            // Sub-tab body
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

    fn render_web_release_feed_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled_sites_count = self.data.sites.iter().filter(|s| s.enabled).count();

        if enabled_sites_count == 0 {
            return section_card(cx)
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
            return section_card(cx)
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
            return section_card(cx)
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
                        .child(Icon::new(LucideIcon::Rss)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Sẵn sàng tải bảng tin game mới nhất từ các trang nguồn"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Bấm Tải mới để lấy toàn bộ game vừa đăng/cập nhật trên các trang web bạn đang theo dõi."),
                )
                .child(
                    Button::new("feed-first-load")
                        .primary()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Tải bảng tin ngay")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.fetch_release_feed(true, window, cx);
                        })),
                )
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
                    // Site status chips row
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
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .id("feed-site-all")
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
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.feed_site_filter = None;
                                                cx.notify();
                                            }))
                                            .child(format!("Tất cả nguồn ({total_items})")),
                                    )
                                    .children(report.site_statuses.iter().enumerate().map(
                                        |(s_idx, st)| {
                                            let active = active_site.is_some_and(|c| {
                                                c.eq_ignore_ascii_case(&st.site_name)
                                            });
                                            let has_err = st.error.is_some();
                                            let dot_col = if has_err {
                                                cx.theme().warning
                                            } else {
                                                site_dot_color(&st.site_name, cx)
                                            };
                                            let s_click = st.site_name.clone();

                                            div()
                                                .id(SharedString::from(format!(
                                                    "feed-site-st-{s_idx}"
                                                )))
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
                                                } else if has_err {
                                                    cx.theme().warning.opacity(0.10)
                                                } else {
                                                    cx.theme().secondary.opacity(0.75)
                                                })
                                                .text_color(if active || has_err {
                                                    dot_col
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .hover(|s| s.bg(cx.theme().list_hover))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if this
                                                        .feed_site_filter
                                                        .as_deref()
                                                        .is_some_and(|c| {
                                                            c.eq_ignore_ascii_case(&s_click)
                                                        })
                                                    {
                                                        this.feed_site_filter = None;
                                                    } else {
                                                        this.feed_site_filter =
                                                            Some(s_click.clone());
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(if has_err {
                                                    Icon::new(IconName::TriangleAlert)
                                                        .xsmall()
                                                        .into_any_element()
                                                } else {
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(dot_col)
                                                        .into_any_element()
                                                })
                                                .child(st.site_name.clone())
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(if has_err {
                                                            "Bị chặn".to_string()
                                                        } else {
                                                            st.count.to_string()
                                                        }),
                                                )
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .flex_shrink_0()
                                    .child(format!("Hiển thị {filtered_count} / {total_items} bài")),
                            ),
                    ),
            )
            // 3. Chronological Web Release Feed (grouped by date bucket)
            .child(if dated_groups.is_empty() && undated_items.is_empty() {
                section_card(cx)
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
                        Button::new("feed-empty-retry")
                            .primary()
                            .small()
                            .icon(IconName::RefreshCw)
                            .label("Thử tải lại")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fetch_release_feed(true, window, cx);
                            }))
                            .into_any_element()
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
                        section_card(cx)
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
                                    .child(Icon::new(LucideIcon::CalendarClock)),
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
                        section_card(cx)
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
            return section_card(cx)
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
                        .icon(Icon::new(LucideIcon::Rss))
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
                                                .icon(Icon::new(LucideIcon::Trash))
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
                            .gap_5()
                            .w_full()
                            .max_w(px(1360.))
                            .mx_auto()
                            // Header Card explaining safe Recycle Bin deletion
                            .child(self.render_cleaner_header_card(cx))
                            // Body: Scanning / Initial Empty / Report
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

    fn render_cleaner_header_card(&self, cx: &mut Context<Self>) -> AnyElement {
        section_card(cx)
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
                                    .size(px(40.))
                                    .rounded_xl()
                                    .bg(cx.theme().primary.opacity(0.14))
                                    .text_color(cx.theme().primary)
                                    .flex_shrink_0()
                                    .child(Icon::new(IconName::Delete).small()),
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
                                            .text_base()
                                            .font_bold()
                                            .truncate()
                                            .child("Dọn rác dung lượng & Phát hiện Game trùng"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("An toàn qua Thùng rác Windows (Recycle Bin): mọi file và thư mục xóa đều có thể khôi phục lại bất cứ lúc nào."),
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
                            .when(self.is_scanning_junk, |el| {
                                el.child(Spinner::new().small().color(cx.theme().primary))
                            })
                            .child(
                                Button::new("cleaner-btn-scan")
                                    .primary()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.is_scanning_junk)
                                    .disabled(self.is_scanning_junk || self.is_cleaning_junk)
                                    .label(if self.is_scanning_junk {
                                        "Đang quét..."
                                    } else {
                                        "Quét rác & Game trùng"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_cleaner_scan(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3p5()
                    .py_2p5()
                    .rounded_xl()
                    .bg(cx.theme().info.opacity(0.11))
                    .child(
                        Icon::new(IconName::Info)
                            .small()
                            .text_color(cx.theme().info),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().foreground)
                            .child("Bảo vệ ngôn ngữ: Bộ quét tự động bỏ qua mọi tệp tiếng Anh (English) và tiếng Việt (Việt hóa). Không bao giờ xóa vĩnh viễn ngoài Thùng rác."),
                    ),
            )
            .into_any_element()
    }

    fn render_cleaner_scanning_state(&self, cx: &mut Context<Self>) -> AnyElement {
        section_card(cx)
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
        let info_tile = |icon: IconName,
                         accent: Hsla,
                         title: &'static str,
                         tag: &'static str,
                         desc: &'static str,
                         cx: &Context<Self>| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap_2()
                .p_4()
                .rounded_xl()
                .bg(cx.theme().secondary.opacity(0.75))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .min_w_0()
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
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(28.))
                                        .flex_shrink_0()
                                        .rounded_lg()
                                        .bg(accent.opacity(0.16))
                                        .text_color(accent)
                                        .child(Icon::new(icon).xsmall()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_semibold()
                                        .truncate()
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(cx.theme().group_box)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tag),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(desc),
                )
        };

        section_card(cx)
            .items_center()
            .p_6()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .max_w(px(620.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(48.))
                            .rounded_2xl()
                            .bg(cx.theme().primary.opacity(0.14))
                            .text_color(cx.theme().primary)
                            .child(Icon::new(IconName::HardDrive)),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_bold()
                            .child("Sẵn sàng giải phóng hàng chục GB dung lượng ổ đĩa"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .text_center()
                            .child("Quét song song đa luồng toàn bộ thư viện để dọn an toàn 4 nhóm tệp thừa và phát hiện bản cài trùng giữa các ổ đĩa."),
                    ),
            )
            // Spacious 2x2 Bento Grid (zero text overflow across cards!)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .w_full()
                            .child(info_tile(
                                IconName::FolderOpen,
                                cx.theme().primary,
                                "Thư mục cài đặt thừa",
                                "_CommonRedist",
                                "Quét _CommonRedist, Redist, DirectX, VCRedist, DotNet và Prerequisites không còn cần sau khi đã cài game.",
                                cx,
                            ))
                            .child(info_tile(
                                IconName::File,
                                cx.theme().warning,
                                "Bản sao dự phòng cũ",
                                "_original",
                                "Tìm thư mục _original, _original files, backup_crack có thể dọn gọn nếu game đang chạy ổn định.",
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .w_full()
                            .child(info_tile(
                                IconName::Inbox,
                                cx.theme().danger,
                                "File nén / ISO quên xóa",
                                "≥ 50 MB",
                                "Phát hiện tệp .rar, .zip, .7z, .iso dung lượng lớn bị bỏ quên ngay bên trong thư mục game sau khi giải nén.",
                                cx,
                            ))
                            .child(info_tile(
                                IconName::Globe,
                                cx.theme().info,
                                "Gói ngôn ngữ phụ",
                                "≥ 20 MB",
                                "Tìm gói âm thanh/ngôn ngữ nước ngoài dư thừa (Đức, Pháp, Nhật, Nga...). Luôn giữ nguyên tiếng Anh & tiếng Việt.",
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2p5()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .rounded_xl()
                    .bg(cx.theme().warning.opacity(0.11))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .text_color(cx.theme().warning),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .child("Cộng thêm: Tự động phát hiện Game cài trùng lặp giữa các ổ đĩa (so khớp Steam AppID và tên game chuẩn hóa)."),
                    ),
            )
            .child(
                Button::new("cleaner-btn-start-now")
                    .primary()
                    .icon(IconName::Search)
                    .disabled(self.data.games.is_empty())
                    .label(if self.data.games.is_empty() {
                        "Chưa có game nào để quét"
                    } else {
                        "Bắt đầu quét ngay"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_cleaner_scan(window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_cleaner_report(
        &self,
        report: &crate::cleaner::CleanerReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_reclaimable = report
            .total_junk_bytes
            .saturating_add(report.total_duplicate_reclaimable_bytes);

        let mut selected_count = 0usize;
        let mut selected_bytes = 0u64;
        for item in &report.junk_items {
            if self.cleaner_selected_ids.contains(&item.id) {
                selected_count += 1;
                selected_bytes = selected_bytes.saturating_add(item.size_bytes);
            }
        }

        let filtered_items: Vec<&JunkItem> = report
            .junk_items
            .iter()
            .filter(|item| {
                self.cleaner_kind_filter
                    .map_or(true, |kind| item.kind == kind)
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_5()
            // Summary KPI Strip
            .child(self.render_cleaner_kpi_strip(
                total_reclaimable,
                report.total_junk_bytes,
                report.total_duplicate_reclaimable_bytes,
                report.junk_items.len(),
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
                report,
                &filtered_items,
                selected_count,
                selected_bytes,
                cx,
            ))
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
        section_card(cx)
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
                                                                            LucideIcon::CalendarClock,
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
                                                                                    LucideIcon::Trash,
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
        report: &crate::cleaner::CleanerReport,
        filtered_items: &[&JunkItem],
        selected_count: usize,
        selected_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current_filter = self.cleaner_kind_filter;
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

        section_card(cx)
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
                                        report.junk_items.len()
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
                                report.junk_items.len()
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
                            .child(format!("Tất cả ({})", report.junk_items.len())),
                    )
                    .children(ALL_JUNK_KINDS.iter().enumerate().map(|(k_idx, &kind)| {
                        let count = report
                            .junk_items
                            .iter()
                            .filter(|item| item.kind == kind)
                            .count();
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
            .when(!report.junk_items.is_empty(), |el| {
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
                                            this.select_cleaner_by_kind(current_filter, true, cx);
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
                                .icon(Icon::new(LucideIcon::Trash))
                                .loading(self.is_cleaning_junk)
                                .disabled(selected_count == 0 || self.is_cleaning_junk)
                                .label(clean_btn_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clean_selected_junk(window, cx);
                                })),
                        ),
                )
            })
            // Filtered list or clean empty state
            .child(if report.junk_items.is_empty() {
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
