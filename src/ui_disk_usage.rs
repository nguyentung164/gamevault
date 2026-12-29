use crate::disk::DriveDiskInfo;
use crate::models::{GameEntry, format_bytes};
use crate::scanner::extract_drive_label;
use crate::themes;
use crate::ui::GameVaultApp;
use crate::ui_dashboard::{disk_usage_color, page_header};
use crate::ui_sections::render_game_mini_banner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, StyledExt as _,
    animation::ease_out_cubic,
    button::{Button, ButtonVariants as _},
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, Pixels, Point, ScrollHandle, ScrollStrategy,
    SharedString, SpringAnimation, SpringConfig, StatefulInteractiveElement as _, Styled as _,
    UniformListScrollHandle, Window, canvas, div, linear_color_stop, linear_gradient, point,
    prelude::FluentBuilder as _, px, relative, uniform_list,
};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const TOP_GAMES: usize = 5;
const ROW_HEIGHT: f32 = 62.;
const SELECTION_SPRING: SpringConfig = SpringConfig::new(280., 32., 1.);

#[derive(Clone, Copy, Debug, PartialEq)]
struct DiskLayout {
    side_by_side: bool,
    compact_padding: bool,
    horizontal_chart_card: bool,
    show_drive_free_hint: bool,
    chart_panel_width: f32,
    chart_size: f32,
    ring_radius: f32,
    ring_width: f32,
    selected_width: f32,
    center_font: f32,
    center_label_max_w: f32,
}

impl DiskLayout {
    fn compute(
        viewport_w: f32,
        viewport_h: f32,
        sidebar_compact: bool,
        drive_count: usize,
    ) -> Self {
        let sidebar_w = if sidebar_compact { 56. } else { 204. };
        let content_w = (viewport_w - sidebar_w).max(320.);
        let vh = viewport_h.max(360.);
        let side_by_side = content_w >= 720. && vh >= 520.;
        let compact_padding = content_w < 860. || vh < 680.;
        let chrome_h = if compact_padding { 206. } else { 222. };
        let workspace_h = (vh - chrome_h).max(240.);
        let chart_panel_width = (content_w * 0.35).clamp(312., 460.);
        let horizontal_chart_card = !side_by_side && content_w >= 540.;
        let chart_size = if side_by_side {
            (chart_panel_width - 52.)
                .min(workspace_h - 196.)
                .clamp(200., 356.)
        } else if horizontal_chart_card {
            (content_w * 0.40).clamp(200., 268.)
        } else {
            (content_w - 84.).clamp(200., 272.)
        };
        let ring_radius = chart_size * 0.375;
        let ring_width = (chart_size * 0.105).clamp(21., 38.);
        let selected_width = ring_width + (chart_size * 0.042).clamp(8., 14.);
        let center_font = (chart_size * 0.105).clamp(22., 36.);
        let center_label_max_w = (ring_radius * 1.32).max(108.);
        let per_drive_w = content_w / drive_count.max(1) as f32;
        Self {
            side_by_side,
            compact_padding,
            horizontal_chart_card,
            show_drive_free_hint: per_drive_w >= 210.,
            chart_panel_width,
            chart_size,
            ring_radius,
            ring_width,
            selected_width,
            center_font,
            center_label_max_w,
        }
    }

    fn ring_width_for(self, emphasis: f32) -> f32 {
        self.ring_width + (self.selected_width - self.ring_width) * emphasis.clamp(0., 1.)
    }
}

#[derive(Default)]
pub(crate) struct DiskUsageState {
    drive: Option<String>,
    selected_game: Option<String>,
    scroll: ScrollHandle,
    games_scroll: UniformListScrollHandle,
}

struct DiskGameRow {
    library_index: usize,
    id: String,
    name: SharedString,
    path: PathBuf,
    bytes: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
struct DiskBreakdown {
    other_games: u64,
    other_data: u64,
    free: u64,
}

impl DiskBreakdown {
    /// Sizes are sorted largest first. An inconsistent scan cannot partition the actual drive.
    fn from_sizes(disk: DriveDiskInfo, sizes: impl Iterator<Item = u64>) -> Option<Self> {
        let mut games = 0u64;
        let mut other_games = 0u64;
        for (index, bytes) in sizes.enumerate() {
            games = games.checked_add(bytes)?;
            if index >= TOP_GAMES {
                other_games += bytes;
            }
        }
        let used = disk.total_bytes.checked_sub(disk.free_bytes)?;
        Some(Self {
            other_games,
            other_data: used.checked_sub(games)?,
            free: disk.free_bytes,
        })
    }
}

#[derive(Clone, Copy)]
struct DiskSlice {
    end: f32,
    color: Hsla,
    game_index: Option<usize>,
}

struct DiskChart {
    total: u64,
    breakdown: DiskBreakdown,
    colors: [Hsla; TOP_GAMES],
}

#[derive(Clone, Copy, Default)]
struct RingFrame {
    center: Point<Pixels>,
    sweep: f32,
    emphasis: [f32; TOP_GAMES],
}

fn slice_edges(start: f32, end: f32) -> (f32, f32) {
    let span = end - start;
    let gap = if span == TAU {
        0.
    } else {
        (span * 0.18).min(0.015)
    };
    (start + gap, end - gap)
}

fn paint_ring_arc(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    width: f32,
    start: f32,
    end: f32,
    color: Hsla,
) {
    let span = end - start;
    if span <= 0. {
        return;
    }
    let at = |angle: f32| {
        point(
            center.x + px(radius * angle.sin()),
            center.y - px(radius * angle.cos()),
        )
    };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(at(start));
    let steps = (span / FRAC_PI_2).ceil() as u32;
    for step in 1..=steps {
        let angle = start + span * step as f32 / steps as f32;
        path.arc_to(
            point(px(radius), px(radius)),
            px(0.),
            false,
            true,
            at(angle),
        );
    }
    if span == TAU {
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn percent_of_drive(bytes: u64, total: u64) -> String {
    let percent = 100. * bytes as f64 / total as f64;
    if bytes > 0 && percent < 0.1 {
        "<0.1%".into()
    } else {
        format!("{percent:.1}%")
    }
}

fn game_slice_at(
    slices: &[DiskSlice],
    frame: RingFrame,
    layout: DiskLayout,
    position: Point<Pixels>,
) -> Option<usize> {
    let x = f32::from(position.x - frame.center.x);
    let y = f32::from(position.y - frame.center.y);
    let angle = (y.atan2(x) + FRAC_PI_2).rem_euclid(TAU);
    if angle >= frame.sweep {
        return None;
    }
    let mut start = 0.;
    for slice in slices {
        if angle < slice.end {
            let index = slice.game_index?;
            let (from, to) = slice_edges(start, slice.end);
            let in_ring = (x.hypot(y) - layout.ring_radius).abs()
                <= layout.ring_width_for(frame.emphasis[index]) / 2.;
            return (angle >= from && angle <= to && in_ring).then_some(index);
        }
        start = slice.end;
    }
    None
}

fn is_ring_center(frame: RingFrame, layout: DiskLayout, position: Point<Pixels>) -> bool {
    let x = f32::from(position.x - frame.center.x);
    let y = f32::from(position.y - frame.center.y);
    x.hypot(y) < layout.ring_radius - layout.selected_width / 2.
}

fn game_drive(game: &GameEntry) -> String {
    let drive = game.drive.trim();
    if drive.is_empty() {
        extract_drive_label(&game.path).to_ascii_uppercase()
    } else {
        drive.to_ascii_uppercase()
    }
}

impl GameVaultApp {
    pub(crate) fn render_disk_usage_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut drives = BTreeSet::new();
        drives.extend(self.data.games.iter().map(game_drive));
        drives.extend(
            self.data
                .scan_folders
                .iter()
                .map(|folder| extract_drive_label(&folder.path).to_ascii_uppercase()),
        );
        let selected_drive = self
            .disk_usage
            .drive
            .as_ref()
            .filter(|drive| drives.contains(*drive))
            .or_else(|| drives.first());
        let viewport = window.viewport_size();
        let layout = DiskLayout::compute(
            f32::from(viewport.width),
            f32::from(viewport.height),
            self.is_sidebar_compact(window),
            drives.len(),
        );
        let single_drive = drives.len() == 1;
        let dark = self.data.dark_mode;
        let elevated = cx.theme().secondary;
        let elevated_hover = themes::surface_elevated_hover(dark, cx.theme());
        let accent = cx.theme().primary;
        let fg = cx.theme().foreground;
        let header = page_header(
            IconName::ChartPie,
            accent,
            "Dung lượng ổ đĩa",
            "Xem game nào chiếm nhiều chỗ và mỗi ổ còn trống bao nhiêu".into(),
            if drives.is_empty() {
                div().into_any_element()
            } else {
                div()
                    .id("disk-usage-refresh")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .h(px(30.))
                    .px_3()
                    .rounded_lg()
                    .bg(elevated)
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(elevated_hover))
                    .tooltip(|window, cx| {
                        Tooltip::new("Đọc lại dung lượng các ổ đĩa").build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_drive_stats();
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::RefreshCw).xsmall().text_color(accent))
                    .child("Làm mới")
                    .into_any_element()
            },
            cx,
        );

        let body = if let Some(drive) = selected_drive {
            let selector = div()
                .flex()
                .flex_wrap()
                .gap_2()
                .w_full()
                .children(drives.iter().map(|label| {
                    self.render_disk_tile(label, label == drive, single_drive, layout, cx)
                }));
            div()
                .flex()
                .flex_col()
                .w_full()
                .when(layout.side_by_side, |el| el.flex_1().min_h_0())
                .gap(if layout.compact_padding {
                    px(12.)
                } else {
                    px(16.)
                })
                .child(selector)
                .child(self.render_disk_usage_details(drive, layout, cx))
        } else {
            div()
                .rounded_2xl()
                .bg(cx.theme().group_box)
                .p_5()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Thêm thư mục trong mục Thư mục quét để xem dung lượng ổ đĩa.")
        };

        let pad = if layout.compact_padding {
            px(16.)
        } else {
            px(20.)
        };
        let gap = if layout.compact_padding {
            px(12.)
        } else {
            px(16.)
        };

        if layout.side_by_side {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .h_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .p(pad)
                .gap(gap)
                .child(header)
                .child(body)
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    div()
                        .id("disk-usage-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.disk_usage.scroll)
                        .p(pad)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(gap)
                                .w_full()
                                .child(header)
                                .child(body),
                        ),
                )
                .vertical_scrollbar(&self.disk_usage.scroll)
                .into_any_element()
        }
    }

    fn disk_info_for(&self, drive: &str) -> Option<DriveDiskInfo> {
        self.drive_stats
            .iter()
            .find(|(label, info)| label.trim().eq_ignore_ascii_case(drive) && info.total_bytes > 0)
            .map(|(_, info)| *info)
    }

    fn render_disk_tile(
        &self,
        drive: &str,
        selected: bool,
        single_drive: bool,
        layout: DiskLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let info = self.disk_info_for(drive);
        let used = info.map(|info| info.used_percent());
        let free = info.map(|info| info.free_bytes);
        let dark = self.data.dark_mode;
        let theme = cx.theme();
        let accent = theme.primary;
        let card = theme.group_box;
        let card_hover = themes::surface_card_hover(dark, theme);
        let well = themes::surface_well(dark, theme);
        let selected_bg = card.blend(accent.opacity(if dark { 0.16 } else { 0.12 }));
        let selected_hover = card.blend(accent.opacity(if dark { 0.22 } else { 0.17 }));
        let color = used.map_or(theme.muted_foreground, |percent| {
            disk_usage_color(percent, cx)
        });
        let tooltip_text = used.map_or_else(
            || "Chưa đọc được dung lượng ổ".to_string(),
            |percent| format!("Ổ {drive} · {percent:.1}% dung lượng đã dùng"),
        );
        let drive_label = format!("Ổ {drive}");
        let drive_id = SharedString::from(format!("disk-usage-drive-{drive}"));
        let drive = drive.to_owned();
        div()
            .id(drive_id)
            .flex()
            .flex_col()
            .justify_center()
            .gap_2()
            .h(if layout.compact_padding {
                px(56.)
            } else {
                px(60.)
            })
            .flex_1()
            .min_w(px(110.))
            .when(single_drive, |el| el.max_w(px(340.)))
            .px_3p5()
            .rounded_xl()
            .cursor_pointer()
            .bg(if selected { selected_bg } else { card })
            .when(selected, |el| el.shadow_xs())
            .hover(move |s| s.bg(if selected { selected_hover } else { card_hover }))
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.disk_usage.drive.as_ref() != Some(&drive) && !selected {
                    this.disk_usage.drive = Some(drive.clone());
                    this.disk_usage.selected_game = None;
                    this.disk_usage
                        .games_scroll
                        .scroll_to_item_strict(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_sm()
                            .font_semibold()
                            .text_color(if selected { accent } else { theme.foreground })
                            .child(Icon::new(IconName::HardDrive).xsmall().text_color(
                                if selected {
                                    accent
                                } else {
                                    theme.muted_foreground
                                },
                            ))
                            .child(drive_label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .when(layout.show_drive_free_hint, |el| {
                                el.when_some(free, |el, bytes| {
                                    el.child(
                                        div()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("Còn {}", format_bytes(bytes))),
                                    )
                                })
                            })
                            .child(div().font_semibold().text_color(color).child(
                                used.map_or_else(|| "—".into(), |percent| format!("{percent:.0}%")),
                            )),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(well)
                    .when_some(used, |el, percent| {
                        el.child(
                            div()
                                .h_full()
                                .w(relative(percent / 100.))
                                .rounded_full()
                                .bg(color),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_disk_usage_details(
        &self,
        drive: &str,
        layout: DiskLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut games = self
            .data
            .games
            .iter()
            .enumerate()
            .filter(|(_, game)| game_drive(game) == drive)
            .map(|(library_index, game)| DiskGameRow {
                library_index,
                id: game.id.clone(),
                name: game.display_name().to_owned().into(),
                path: game.path.clone(),
                bytes: game.size_bytes,
            })
            .collect::<Vec<_>>();
        games.sort_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        let disk = self.disk_info_for(drive);
        let total = disk.map(|info| info.total_bytes);
        let colors = [
            cx.theme().chart_4,
            cx.theme().chart_2,
            cx.theme().chart_3,
            cx.theme().info,
            cx.theme().chart_5,
        ];
        let breakdown = disk.and_then(|info| {
            DiskBreakdown::from_sizes(info, games.iter().filter_map(|game| game.bytes))
        });
        let row_colors = breakdown.as_ref().map(|_| colors);
        let chart = match (total, breakdown) {
            (Some(total), Some(breakdown)) => self.render_disk_usage_chart(
                drive,
                &games,
                DiskChart {
                    total,
                    breakdown,
                    colors,
                },
                layout,
                cx,
            ),
            (Some(_), None) => div()
                .flex_1()
                .flex()
                .items_center()
                .text_sm()
                .text_color(cx.theme().warning)
                .child("Dung lượng game đã đo vượt phần ổ đang dùng. Hãy quét lại thư viện rồi làm mới số liệu ổ.")
                .into_any_element(),
            _ => div()
                .flex_1()
                .flex()
                .items_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Chưa đọc được dung lượng ổ đĩa. Các game đã đo vẫn hiển thị dung lượng đã lưu.")
                .into_any_element(),
        };

        let count = games.len();
        let unmeasured = games.iter().filter(|game| game.bytes.is_none()).count();
        let measured_bytes = games
            .iter()
            .filter_map(|game| game.bytes)
            .fold(0, u64::saturating_add);
        let max_bytes = games.first().and_then(|game| game.bytes).unwrap_or(0);
        let dark = self.data.dark_mode;
        let tint = cx.theme().primary;
        let card = cx.theme().group_box;
        let card_pad = if layout.compact_padding {
            px(16.)
        } else {
            px(20.)
        };

        let chart_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .when(layout.side_by_side, |el| {
                el.w(px(layout.chart_panel_width))
                    .flex_shrink_0()
                    .h_full()
                    .min_h_0()
            })
            .when(!layout.side_by_side, |el| el.w_full())
            .rounded_2xl()
            .bg(linear_gradient(
                155.,
                linear_color_stop(
                    card.blend(tint.opacity(if dark { 0.09 } else { 0.06 })),
                    0.0,
                ),
                linear_color_stop(card, 0.56),
            ))
            .p(card_pad)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(format!("Phân bổ ổ {drive}")),
                    )
                    .when_some(total, |el, bytes| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Tổng {}", format_bytes(bytes))),
                        )
                    }),
            )
            .child(chart);

        let games_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .min_w_0()
            .when(layout.side_by_side, |el| el.flex_1().h_full().min_h_0())
            .when(!layout.side_by_side, |el| el.w_full())
            .rounded_2xl()
            .bg(card)
            .p(card_pad)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(format!("Game trên ổ {drive}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{count} game · {}", format_bytes(measured_bytes))),
                    ),
            )
            .when(unmeasured > 0, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{unmeasured} game chưa đo dung lượng")),
                )
            })
            .when(count == 0, |el| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Chưa có game trong thư viện trên ổ này."),
                )
            })
            .when(count > 0, |el| {
                let list = uniform_list(
                    "disk-usage-games",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| {
                                this.render_disk_usage_row(
                                    &games[index],
                                    index,
                                    total,
                                    max_bytes,
                                    row_colors,
                                    cx,
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .pr_2()
                .track_scroll(&self.disk_usage.games_scroll);

                el.child(
                    div()
                        .relative()
                        .w_full()
                        .when(layout.side_by_side, |el| el.flex_1().min_h_0())
                        .when(!layout.side_by_side, |el| {
                            el.h(px(ROW_HEIGHT * count.clamp(3, 8) as f32))
                        })
                        .child(div().absolute().inset_0().child(list).with_animation(
                            SharedString::from(format!("disk-game-list-{drive}")),
                            Animation::new(Duration::from_millis(300)).with_easing(ease_out_cubic),
                            |el, progress| el.opacity(0.35 + 0.65 * progress),
                        ))
                        .vertical_scrollbar(&self.disk_usage.games_scroll),
                )
            });

        div()
            .flex()
            .w_full()
            .gap(if layout.compact_padding {
                px(12.)
            } else {
                px(16.)
            })
            .when(layout.side_by_side, |el| {
                el.flex_row().flex_1().min_h_0().items_stretch()
            })
            .when(!layout.side_by_side, |el| el.flex_col())
            .child(chart_card)
            .child(games_card)
            .into_any_element()
    }

    fn render_disk_usage_row(
        &self,
        game: &DiskGameRow,
        index: usize,
        total: Option<u64>,
        max_bytes: u64,
        colors: Option<[Hsla; TOP_GAMES]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = colors
            .and_then(|colors| colors.get(index).copied())
            .filter(|_| game.bytes.is_some_and(|bytes| bytes > 0));
        let selected =
            color.is_some() && self.disk_usage.selected_game.as_deref() == Some(&game.id);
        let path = game.path.clone();
        let dark = self.data.dark_mode;
        let muted = cx.theme().muted_foreground;
        let well = themes::surface_well(dark, cx.theme());
        let row_hover = themes::surface_row_hover(dark);
        let accent = color.unwrap_or(muted.opacity(0.50));
        let title = div().min_w_0().truncate().child(game.name.clone());
        let name = if color.is_some() {
            let id = game.id.clone();
            Button::new(("disk-usage-game", index))
                .text()
                .small()
                .compact()
                .min_w_0()
                .max_w_full()
                .text_color(cx.theme().foreground)
                .tooltip(game.name.clone())
                .accessibility_label(game.name.clone())
                .selected(selected)
                .child(title)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.disk_usage.selected_game.as_deref() == Some(&id) {
                        this.disk_usage.selected_game = None;
                    } else {
                        this.disk_usage.selected_game = Some(id.clone());
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            title.into_any_element()
        };
        let share = game
            .bytes
            .zip(total)
            .map(|(bytes, total)| percent_of_drive(bytes, total));
        let meter = game
            .bytes
            .filter(|&bytes| bytes > 0 && max_bytes > 0)
            .map(|bytes| (bytes as f64 / max_bytes as f64).clamp(0., 1.) as f32);
        let game_id = game.id.clone();
        div()
            .id(("disk-usage-row", index))
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap_3()
            .px_2p5()
            .rounded_lg()
            .text_sm()
            .hover(move |style| style.bg(row_hover))
            .when(color.is_some(), |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.disk_usage.selected_game.as_deref() == Some(&game_id) {
                            this.disk_usage.selected_game = None;
                        } else {
                            this.disk_usage.selected_game = Some(game_id.clone());
                        }
                        cx.notify();
                    }))
            })
            .when_some(self.data.games.get(game.library_index), |el, entry| {
                el.child(render_game_mini_banner(entry, 54., 36., cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .child(name)
                    .when_some(meter, |el, portion| {
                        el.child(
                            div()
                                .w_full()
                                .max_w(px(300.))
                                .h(px(3.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(well)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(portion))
                                        .rounded_full()
                                        .bg(accent),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(game.bytes.map_or_else(|| "Chưa đo".into(), format_bytes)),
                    )
                    .when_some(share, |el, percent| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{percent} ổ")),
                        )
                    }),
            )
            .child(
                Button::new(("disk-usage-folder", index))
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .accessibility_label(format!("Mở thư mục cài đặt của {}", game.name))
                    .tooltip("Mở thư mục cài đặt")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_target(&path.to_string_lossy(), window, cx);
                    })),
            )
            .with_spring(
                SharedString::from(format!("disk-game-highlight-{}", game.id)),
                SpringAnimation::new(SELECTION_SPRING).to(if selected { 1.0_f32 } else { 0.0 }),
                move |row, amount| row.bg(accent.opacity(0.17 * amount.clamp(0., 1.))),
            )
            .into_any_element()
    }

    fn render_disk_usage_chart(
        &self,
        drive: &str,
        games: &[DiskGameRow],
        chart: DiskChart,
        layout: DiskLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let DiskChart {
            total,
            breakdown,
            colors,
        } = chart;
        let dark = self.data.dark_mode;
        let neutral = cx.theme().muted_foreground;
        let well = themes::surface_well(dark, cx.theme());
        let track_color = if dark { well.opacity(0.85) } else { well };
        let groups = [
            ("Game khác", breakdown.other_games, neutral.opacity(0.78)),
            ("Dữ liệu khác", breakdown.other_data, neutral.opacity(0.48)),
            ("Còn trống", breakdown.free, neutral.opacity(0.25)),
        ];
        let mut accounted = 0u64;
        let slices: Rc<[DiskSlice]> = games
            .iter()
            .take(TOP_GAMES)
            .enumerate()
            .filter_map(|(index, game)| game.bytes.map(|bytes| (bytes, colors[index], Some(index))))
            .chain(groups.iter().map(|&(_, bytes, color)| (bytes, color, None)))
            .filter(|(bytes, _, _)| *bytes > 0)
            .map(|(bytes, color, game_index)| {
                accounted += bytes;
                DiskSlice {
                    end: (accounted as f64 / total as f64 * f64::from(TAU)) as f32,
                    color,
                    game_index,
                }
            })
            .collect();
        let selected = games
            .iter()
            .take(TOP_GAMES)
            .position(|game| self.disk_usage.selected_game.as_deref() == Some(&game.id));
        let game_ids = games
            .iter()
            .take(TOP_GAMES)
            .map(|game| game.id.clone())
            .collect::<Vec<_>>();
        let frame = Rc::new(Cell::new(RingFrame::default()));
        let layout_frame = Rc::clone(&frame);
        let paint_frame = Rc::clone(&frame);
        let sweep_frame = Rc::clone(&frame);
        let paint_slices = Rc::clone(&slices);
        let mut ring = canvas(
            move |bounds, _, _| {
                let mut frame = layout_frame.get();
                frame.center = bounds.center();
                layout_frame.set(frame);
            },
            move |_, (), window, _| {
                let frame = paint_frame.get();
                paint_ring_arc(
                    window,
                    frame.center,
                    layout.ring_radius,
                    layout.ring_width,
                    0.,
                    TAU,
                    track_color,
                );
                let mut start = 0.;
                for slice in paint_slices.iter() {
                    let (from, to) = slice_edges(start, slice.end);
                    let visible_end = to.min(frame.sweep);
                    let amount = slice
                        .game_index
                        .map_or(0., |index| frame.emphasis[index])
                        .clamp(0., 1.);
                    let width = layout.ring_width_for(amount);
                    if amount > 0. {
                        paint_ring_arc(
                            window,
                            frame.center,
                            layout.ring_radius,
                            width + 8.,
                            from,
                            visible_end,
                            slice.color.opacity(amount * 0.17),
                        );
                    }
                    paint_ring_arc(
                        window,
                        frame.center,
                        layout.ring_radius,
                        width,
                        from,
                        visible_end,
                        slice.color,
                    );
                    start = slice.end;
                }
            },
        )
        .size_full()
        .with_animation(
            SharedString::from(format!("disk-ring-sweep-{drive}")),
            Animation::new(Duration::from_millis(720)).with_easing(ease_out_cubic),
            move |ring, progress| {
                let mut frame = sweep_frame.get();
                frame.sweep = TAU * progress;
                sweep_frame.set(frame);
                ring
            },
        )
        .into_any_element();

        for (index, id) in game_ids.iter().enumerate() {
            let emphasis_frame = Rc::clone(&frame);
            let target = if selected == Some(index) { 1.0_f32 } else { 0. };
            ring = ring
                .with_spring(
                    SharedString::from(format!("disk-ring-emphasis-{id}")),
                    SpringAnimation::new(SELECTION_SPRING).to(target),
                    move |ring, value| {
                        let mut frame = emphasis_frame.get();
                        frame.emphasis[index] = value;
                        emphasis_frame.set(frame);
                        ring
                    },
                )
                .into_any_element();
        }

        let (center_title, center_bytes, center_color) = selected
            .and_then(|index| {
                let game = &games[index];
                Some((game.name.clone(), game.bytes?, colors[index]))
            })
            .unwrap_or_else(|| ("Còn trống".into(), breakdown.free, cx.theme().foreground));

        let ring_box = div()
            .id("disk-usage-ring")
            .relative()
            .size(px(layout.chart_size))
            .flex_shrink_0()
            .mx_auto()
            .when(!game_ids.is_empty(), |el| el.cursor_pointer())
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if !matches!(event, ClickEvent::Keyboard(_)) {
                    let current_frame = frame.get();
                    if let Some(index) =
                        game_slice_at(&slices, current_frame, layout, event.position())
                    {
                        let clicked_id = &game_ids[index];
                        if this.disk_usage.selected_game.as_deref() == Some(clicked_id.as_str()) {
                            this.disk_usage.selected_game = None;
                        } else {
                            this.disk_usage.selected_game = Some(clicked_id.clone());
                            this.disk_usage
                                .games_scroll
                                .scroll_to_item(index, ScrollStrategy::Top);
                        }
                        cx.notify();
                    } else if this.disk_usage.selected_game.is_some()
                        && is_ring_center(current_frame, layout, event.position())
                    {
                        this.disk_usage.selected_game = None;
                        cx.notify();
                    }
                }
            }))
            .child(ring)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .max_w(px(layout.center_label_max_w))
                            .truncate()
                            .text_xs()
                            .text_color(neutral)
                            .child(center_title),
                    )
                    .child(
                        div()
                            .text_size(px(layout.center_font))
                            .font_bold()
                            .text_color(center_color)
                            .child(format_bytes(center_bytes)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(neutral)
                            .child(format!("{} ổ đĩa", percent_of_drive(center_bytes, total))),
                    ),
            );

        let legend = div()
            .rounded_xl()
            .bg(well)
            .px_3()
            .py_2()
            .when(layout.horizontal_chart_card, |el| {
                el.flex_1().min_w(px(200.))
            })
            .when(!layout.horizontal_chart_card, |el| el.w_full())
            .flex()
            .flex_col()
            .children(groups.map(|(label, bytes, color)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1p5()
                    .text_xs()
                    .child(div().size(px(8.)).rounded_full().bg(color))
                    .child(div().flex_1().child(label))
                    .child(div().font_medium().child(format_bytes(bytes)))
                    .child(
                        div()
                            .w(px(52.))
                            .text_right()
                            .text_color(neutral)
                            .child(percent_of_drive(bytes, total)),
                    )
            }));

        if layout.horizontal_chart_card {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_5()
                .w_full()
                .child(ring_box)
                .child(legend)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .when(layout.side_by_side, |el| el.flex_1().min_h_0())
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(layout.side_by_side, |el| el.flex_1().min_h_0())
                        .child(ring_box),
                )
                .child(legend)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partitions_the_whole_drive_and_groups_games_after_the_top_five() {
        let disk = DriveDiskInfo {
            total_bytes: 500,
            free_bytes: 100,
        };
        let sizes = [125, 75, 50, 40, 30, 25, 15];
        assert_eq!(
            DiskBreakdown::from_sizes(disk, sizes.into_iter()),
            Some(DiskBreakdown {
                other_games: 40,
                other_data: 40,
                free: 100
            }),
        );
        assert_eq!(percent_of_drive(sizes[0], disk.total_bytes), "25.0%");
    }

    #[test]
    fn rejects_measurements_that_cannot_fit_in_the_used_space() {
        let disk = DriveDiskInfo {
            total_bytes: 500,
            free_bytes: 100,
        };
        assert_eq!(
            DiskBreakdown::from_sizes(disk, [250, 200].into_iter()),
            None
        );
    }

    #[test]
    fn ring_hit_testing_ignores_the_center_and_non_game_slices() {
        let color = Hsla::default();
        let layout = DiskLayout::compute(1440., 900., false, 5);
        let slices = [
            DiskSlice {
                end: FRAC_PI_2,
                color,
                game_index: Some(0),
            },
            DiskSlice {
                end: TAU,
                color,
                game_index: None,
            },
        ];
        let center = point(px(10.), px(20.));
        let frame = RingFrame {
            center,
            sweep: TAU,
            ..RingFrame::default()
        };
        let diag = layout.ring_radius * std::f32::consts::FRAC_1_SQRT_2;
        let inside_game_slice = point(center.x + px(diag), center.y - px(diag));
        let inside_other_slice = point(center.x - px(diag), center.y + px(diag));
        assert_eq!(
            game_slice_at(&slices, frame, layout, inside_game_slice),
            Some(0)
        );
        assert_eq!(
            game_slice_at(&slices, frame, layout, inside_other_slice),
            None
        );
        assert_eq!(game_slice_at(&slices, frame, layout, center), None);
        assert!(is_ring_center(frame, layout, center));
        let revealing = RingFrame {
            sweep: 0.2,
            ..frame
        };
        assert_eq!(
            game_slice_at(&slices, revealing, layout, inside_game_slice),
            None
        );
    }

    #[test]
    fn responsive_layout_scales_across_wide_compact_and_narrow_viewports() {
        let wide = DiskLayout::compute(1600., 960., false, 5);
        assert!(wide.side_by_side);
        assert!(wide.show_drive_free_hint);
        assert!(wide.chart_size >= 300.);

        let compact = DiskLayout::compute(820., 640., true, 5);
        assert!(compact.side_by_side);
        assert!(compact.chart_size <= 240.);
        assert!(compact.ring_radius + (compact.selected_width + 8.) / 2. < compact.chart_size / 2.);

        let narrow = DiskLayout::compute(640., 640., true, 5);
        assert!(!narrow.side_by_side);
        assert!(narrow.horizontal_chart_card);

        let short = DiskLayout::compute(1280., 460., false, 5);
        assert!(!short.side_by_side);
    }
}
