use crate::analytics;
use crate::models::{
    GameEntry, PlayStatus, SiteMode, SortBy, SortDirection, StudioAccent, TableColumn,
    UpdateStatus, ViewMode, format_bytes, format_playtime,
};
use crate::themes;
use crate::ui::{
    ActiveTab, AppUpdateUiState, DriveGroup, GameVaultApp, SettingsSection, StatusFilter,
    UpdatesSubTab,
};
use crate::ui_inspector_tabs::{DragTableColumn, DragTableColumnGhost};
use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    animation::ease_out_cubic,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    switch::Switch,
    tag::Tag,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, ClickEvent, Context, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ObjectFit, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, WindowControlArea, div,
    hsla, img, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative,
    uniform_list,
};
use std::time::Duration;

impl GameVaultApp {
    /// Unified Slim 40px FM27 Studio Stage TitleBar (lives over the main canvas).
    /// Left: active view breadcrumb (+ selected game). Center: native drag region.
    /// Right: compact tonal actions, Palette Theme/Accent popover trigger, and soft pill window controls.
    pub fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vw: f32 = window.viewport_size().width.into();
        let dark = self.data.dark_mode;
        let compact_sidebar = self.is_sidebar_compact(window);
        let narrow = vw < 960.0;
        let in_library = matches!(self.active_tab, ActiveTab::Library | ActiveTab::Updates);
        let is_maximized = window.is_maximized();
        let watch_active = self.data.auto_watch_folders && self.folder_watcher.is_some();
        let updates_count = self.count_updates();

        let watch_tooltip = {
            let mut parts = Vec::new();
            parts.push(if watch_active {
                "Đang theo dõi thư mục tự động"
            } else {
                "Theo dõi thư mục đang tắt"
            }
            .to_string());
            if let Some(last) = self.data.last_auto_check_at {
                parts.push(format!(
                    "Check tự động gần nhất: {}",
                    last.with_timezone(&Local).format("%H:%M %d/%m")
                ));
            }
            parts.join(" • ")
        };

        let active_title = match self.active_tab {
            ActiveTab::Dashboard => "Tổng quan",
            ActiveTab::Library if self.favorites_only => "Yêu thích",
            ActiveTab::Library => "Tất cả game",
            ActiveTab::Updates => "Có bản mới",
            ActiveTab::History => "Bảng tin web",
            ActiveTab::VietHoa => "Việt hóa Studio",
            ActiveTab::Cleaner => "Dọn rác & Trùng lặp",
            ActiveTab::DiskUsage => "Dung lượng ổ đĩa",
            ActiveTab::Folders => "Thư mục quét",
            ActiveTab::Sites => "Trang nguồn",
            ActiveTab::Settings => "Cài đặt",
        };
        let breadcrumb_detail: Option<String> = if in_library {
            self.selected_game()
                .map(|g| g.display_name().to_string())
        } else {
            None
        };

        let check_label = if let Some((done, total, _)) = &self.check_progress {
            format!("{done}/{total}")
        } else if self.is_checking_all {
            "Đang check...".to_string()
        } else {
            "Check mới".to_string()
        };

        let app_update_pill: Option<(String, bool)> = match &self.app_update_state {
            AppUpdateUiState::Available(rel) if !self.is_app_version_skipped(&rel.version) => {
                Some((format!("Bản mới {}", rel.tag_name), false))
            }
            AppUpdateUiState::Downloading {
                downloaded, total, ..
            } => {
                let lbl = if let Some(t) = total.filter(|&t| t > 0) {
                    let pct = ((*downloaded as f64 / t as f64) * 100.0).round() as u32;
                    format!("Đang tải {pct}%")
                } else {
                    "Đang tải...".to_string()
                };
                Some((lbl, true))
            }
            AppUpdateUiState::Installing { .. } => Some(("Đang cập nhật...".to_string(), true)),
            _ => None,
        };

        let elevated = cx.theme().secondary;
        let elevated_hover = themes::surface_elevated_hover(dark, cx.theme());
        let row_hover = themes::surface_row_hover(dark);
        let accent = cx.theme().primary;
        let accent_soft = themes::accent_soft(cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;

        // Soft rounded 28x28 pill window controls (exact FM27 Studio Windows chrome)
        let win_ctrl = |id: &'static str,
                        icon: IconName,
                        area: WindowControlArea,
                        is_close: bool| {
            let hover_bg = if is_close {
                cx.theme().danger
            } else {
                elevated
            };
            let hover_fg = if is_close {
                cx.theme().danger_foreground
            } else {
                fg
            };
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded_lg()
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .window_control_area(area)
                .child(Icon::new(icon).xsmall())
        };

        div()
            .id("studio-stage-titlebar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(40.))
            .flex_shrink_0()
            .pl_3()
            .pr_0()
            .gap_2()
            .bg(cx.theme().background)
            .child(
                // Left: sidebar toggle + breadcrumb (exact FM27 Studio top-left title)
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .flex_shrink(1.)
                    .child(
                        div()
                            .id("tb-toggle-sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_lg()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_color(muted)
                            .hover(move |s| s.bg(row_hover).text_color(fg))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(if compact_sidebar {
                                    "Mở rộng thanh bên"
                                } else {
                                    "Thu gọn thanh bên"
                                })
                                .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_sidebar(window, cx);
                            }))
                            .child(
                                Icon::new(if compact_sidebar {
                                    IconName::PanelLeftOpen
                                } else {
                                    IconName::PanelLeftClose
                                })
                                .xsmall(),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(fg)
                            .flex_shrink_0()
                            .child(active_title),
                    )
                    .when_some(breadcrumb_detail.filter(|_| !narrow), |el, detail| {
                        el.child(
                            Icon::new(IconName::ChevronRight)
                                .xsmall()
                                .text_color(themes::muted_ink(cx.theme())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .truncate()
                                .max_w(px(220.))
                                .child(detail),
                        )
                    }),
            )
            .child(
                // Center native drag zone (Windows Aero Snap + double-click maximize)
                div()
                    .id("tb-drag-spacer")
                    .flex_1()
                    .h_full()
                    .min_w(px(20.))
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                // Right Toolbar + Soft Pill Window Controls
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h_full()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .pr_2()
                            // Watch status pill (compact tonal)
                            .when(watch_active && !narrow, |el| {
                                el.child(
                                    div()
                                        .id("tb-watch-pill")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(26.))
                                        .px_2()
                                        .rounded_lg()
                                        .bg(cx.theme().success.opacity(0.13))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().success)
                                        .cursor_pointer()
                                        .tooltip({
                                            let t = watch_tooltip.clone();
                                            move |window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    t.clone(),
                                                )
                                                .build(window, cx)
                                            }
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.active_tab = ActiveTab::Settings;
                                            this.settings_section = SettingsSection::Scanning;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .size(px(6.))
                                                .rounded_full()
                                                .bg(cx.theme().success),
                                        )
                                        .child("Watch"),
                                )
                            })
                            // In-app self-update pill
                            .when_some(app_update_pill, |el, (label, is_busy)| {
                                el.child(
                                    div()
                                        .id("tb-app-update-pill")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(28.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .bg(accent_soft)
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(accent)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(cx.theme().primary)
                                                .text_color(cx.theme().primary_foreground)
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_app_update_modal(window, cx);
                                        }))
                                        .child(if is_busy {
                                            Spinner::new()
                                                .xsmall()
                                                .color(accent)
                                                .into_any_element()
                                        } else {
                                            Icon::new(IconName::ArrowDown)
                                                .xsmall()
                                                .into_any_element()
                                        })
                                        .child(label),
                                )
                            })
                            // Primary Tonal Action: Quét ổ đĩa (twin of FM27 Studio's "Đọc màn hình FM27")
                            .child(
                                div()
                                    .id("tb-scan-all")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .bg(elevated)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(elevated_hover))
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "Quét lại tất cả ổ đĩa game (F5)",
                                        )
                                        .build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_scan(window, cx);
                                    }))
                                    .child(if self.is_scanning {
                                        Spinner::new().xsmall().color(accent).into_any_element()
                                    } else {
                                        Icon::new(IconName::RefreshCw)
                                            .xsmall()
                                            .text_color(accent)
                                            .into_any_element()
                                    })
                                    .when(!narrow, |el| el.child("Quét ổ đĩa")),
                            )
                            // Secondary Action: Check bản mới (twin of FM27 Studio's "Ghi hàng loạt")
                            .child(
                                div()
                                    .id("tb-check-all")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .text_xs()
                                    .font_semibold()
                                    .cursor_pointer()
                                    .when(self.is_checking_all || updates_count > 0, |el| {
                                        el.bg(accent_soft)
                                            .text_color(accent)
                                            .hover(|s| s.bg(cx.theme().primary.opacity(0.22)))
                                    })
                                    .when(!self.is_checking_all && updates_count == 0, |el| {
                                        el.text_color(muted)
                                            .hover(move |s| s.bg(row_hover).text_color(fg))
                                    })
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "Kiểm tra cập nhật toàn bộ thư viện (Ctrl+U)",
                                        )
                                        .build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_all_games(window, cx);
                                    }))
                                    .child(if self.is_checking_all {
                                        Spinner::new().xsmall().color(accent).into_any_element()
                                    } else {
                                        Icon::new(IconName::Globe).xsmall().into_any_element()
                                    })
                                    .child(check_label),
                            )
                            // Inspector toggle (Library / Updates only)
                            .when(in_library, |el| {
                                let open = self.inspector_open;
                                el.child(
                                    div()
                                        .id("tb-toggle-inspector")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(28.))
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .when(open, |b| b.bg(accent_soft).text_color(accent))
                                        .when(!open, |b| {
                                            b.text_color(muted)
                                                .hover(move |s| s.bg(row_hover).text_color(fg))
                                        })
                                        .tooltip(move |window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(if open {
                                                "Ẩn bảng chi tiết game"
                                            } else {
                                                "Hiện bảng chi tiết game"
                                            })
                                            .build(window, cx)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_inspector(cx);
                                        }))
                                        .child(
                                            Icon::new(if open {
                                                IconName::PanelRightClose
                                            } else {
                                                IconName::PanelRightOpen
                                            })
                                            .xsmall(),
                                        ),
                                )
                            })
                            // System Tray quick hide
                            .when(self.tray_controller.is_some(), |el| {
                                el.child(
                                    div()
                                        .id("tb-hide-tray")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(28.))
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .text_color(muted)
                                        .hover(move |s| s.bg(row_hover).text_color(fg))
                                        .tooltip(|window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                "Thu gọn xuống khay hệ thống",
                                            )
                                            .build(window, cx)
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.hide_to_tray_now(window, cx);
                                        }))
                                        .child(Icon::new(IconName::ArrowDown).xsmall()),
                                )
                            })
                            // FM27 Studio Theme & Accent Popover Button (Palette)
                            .child(
                                div()
                                    .id("tb-theme-menu")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .when(self.theme_menu_open, |b| {
                                        b.bg(accent_soft).text_color(accent)
                                    })
                                    .when(!self.theme_menu_open, |b| {
                                        b.text_color(muted)
                                            .hover(move |s| s.bg(row_hover).text_color(fg))
                                    })
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "Giao diện & Màu nhấn Studio",
                                        )
                                        .build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.theme_menu_open = !this.theme_menu_open;
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::Palette).xsmall()),
                            ),
                    )
                    // Soft Rounded Pill Window Controls (exact FM27 Studio spacing)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .pl_1()
                            .pr_2()
                            .h_full()
                            .flex_shrink_0()
                            .child(win_ctrl(
                                "win-ctrl-min",
                                IconName::WindowMinimize,
                                WindowControlArea::Min,
                                false,
                            ))
                            .child(win_ctrl(
                                "win-ctrl-max",
                                if is_maximized {
                                    IconName::WindowRestore
                                } else {
                                    IconName::WindowMaximize
                                },
                                WindowControlArea::Max,
                                false,
                            ))
                            .child(win_ctrl(
                                "win-ctrl-close",
                                IconName::WindowClose,
                                WindowControlArea::Close,
                                true,
                            )),
                    ),
            )
            .into_any_element()
    }

    /// Floating FM27 Studio Theme & Accent Popover anchored below the TitleBar Palette icon.
    pub fn render_theme_popover(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.theme_menu_open {
            return None;
        }
        let dark = self.data.dark_mode;
        let well = themes::surface_well(dark, cx.theme());
        let card = cx.theme().group_box;
        let elevated = cx.theme().secondary;
        let row_hover = themes::surface_row_hover(dark);
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = themes::muted_ink(cx.theme());
        let active_accent = self.data.studio_accent;
        let is_studio_theme = matches!(
            self.data.theme_preset,
            crate::models::ThemePreset::DefaultDark | crate::models::ThemePreset::DefaultLight
        );

        Some(
            div()
                .id("studio-theme-popover-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.theme_menu_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("studio-theme-popover-panel")
                        .occlude()
                        .absolute()
                        .top(px(44.))
                        .right(px(108.))
                        .w(px(236.))
                        .p_3()
                        .rounded_2xl()
                        .bg(cx.theme().popover)
                        .shadow_2xl()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        // 1. Appearance Mode (Tối / Sáng)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(muted_ink)
                                        .child("CHẾ ĐỘ HIỂN THỊ"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .p_1()
                                        .rounded_xl()
                                        .bg(well)
                                        .child(
                                            div()
                                                .id("pop-mode-dark")
                                                .flex_1()
                                                .h(px(28.))
                                                .rounded_lg()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_semibold()
                                                .cursor_pointer()
                                                .when(dark, |b| {
                                                    b.bg(card).text_color(fg).shadow_xs()
                                                })
                                                .when(!dark, |b| {
                                                    b.text_color(muted)
                                                        .hover(move |s| s.text_color(fg))
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.set_studio_dark_mode_ui(true, window, cx);
                                                    this.theme_menu_open = false;
                                                    cx.notify();
                                                }))
                                                .child(Icon::new(IconName::Moon).xsmall())
                                                .child("Tối"),
                                        )
                                        .child(
                                            div()
                                                .id("pop-mode-light")
                                                .flex_1()
                                                .h(px(28.))
                                                .rounded_lg()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_semibold()
                                                .cursor_pointer()
                                                .when(!dark, |b| {
                                                    b.bg(card).text_color(fg).shadow_xs()
                                                })
                                                .when(dark, |b| {
                                                    b.text_color(muted)
                                                        .hover(move |s| s.text_color(fg))
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.set_studio_dark_mode_ui(false, window, cx);
                                                    this.theme_menu_open = false;
                                                    cx.notify();
                                                }))
                                                .child(Icon::new(IconName::Sun).xsmall())
                                                .child("Sáng"),
                                        ),
                                ),
                        )
                        // 2. Studio Accent Swatches (2x2 grid: Emerald / Sapphire / Gold / Crimson)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(muted_ink)
                                        .child("MÀU NHẤN STUDIO"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .children(StudioAccent::ALL.chunks(2).enumerate().map(
                                            |(r_idx, pair)| {
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .gap_1p5()
                                                    .w_full()
                                                    .children(pair.iter().copied().enumerate().map(
                                                        |(c_idx, acc)| {
                                                            let selected = is_studio_theme
                                                                && active_accent == acc;
                                                            let swatch =
                                                                themes::studio_accent_swatch(acc);
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "pop-accent-{r_idx}-{c_idx}"
                                                                )))
                                                                .flex_1()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_2()
                                                                .px_2p5()
                                                                .py_1p5()
                                                                .rounded_lg()
                                                                .cursor_pointer()
                                                                .text_xs()
                                                                .when(selected, |b| {
                                                                    b.bg(elevated)
                                                                        .text_color(fg)
                                                                        .font_semibold()
                                                                })
                                                                .when(!selected, |b| {
                                                                    b.text_color(muted).hover(
                                                                        move |s| {
                                                                            s.bg(row_hover)
                                                                                .text_color(fg)
                                                                        },
                                                                    )
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.apply_studio_accent_ui(
                                                                            acc, window, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .size(px(15.))
                                                                        .rounded_full()
                                                                        .flex_shrink_0()
                                                                        .bg(swatch)
                                                                        .when(selected, |d| {
                                                                            d.child(
                                                                                div()
                                                                                    .size(px(5.5))
                                                                                    .rounded_full()
                                                                                    .bg(hsla(
                                                                                        0., 0., 0.06,
                                                                                        0.92,
                                                                                    )),
                                                                            )
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .child(acc.label()),
                                                                )
                                                        },
                                                    ))
                                            },
                                        )),
                                ),
                        )
                        // 3. Link to full 10 themes + font settings
                        .child(
                            div()
                                .id("pop-all-themes")
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .bg(well)
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(elevated).text_color(fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.theme_menu_open = false;
                                    this.active_tab = ActiveTab::Settings;
                                    this.settings_section = SettingsSection::Appearance;
                                    cx.notify();
                                }))
                                .child("10 chủ đề & Font chữ")
                                .child(Icon::new(IconName::ChevronRight).xsmall()),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Central sidebar navigation handler (shared by the expanded sidebar and the compact rail).
    fn sidebar_navigate(&mut self, tab: ActiveTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            ActiveTab::History => {
                self.open_feed_tab(self.feed_sub_tab, window, cx);
            }
            ActiveTab::Updates => {
                self.active_tab = ActiveTab::Updates;
                self.favorites_only = false;
                self.updates_sub_tab = UpdatesSubTab::UpdateAvailable;
                self.data.sort_by = SortBy::WebUpdatedAt;
                self.data.sort_dir = SortDirection::Desc;
                cx.notify();
            }
            _ => {
                self.active_tab = tab;
                if tab == ActiveTab::Library {
                    self.favorites_only = false;
                }
                cx.notify();
            }
        }
    }

    pub fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let compact = self.is_sidebar_compact(window);
        let dark = self.data.dark_mode;
        let total_games = self.data.games.len();
        let total_size = self.total_library_size();
        let updates_count = self.count_updates();
        let feed_badge_count = self
            .release_feed
            .as_ref()
            .map(|r| r.items.len())
            .unwrap_or_else(|| self.count_history_events());
        let favorites_count = self.count_favorites();
        let folders_count = self.data.scan_folders.len();
        let sites_count = self.data.sites.len();
        let junk_count = self
            .cleaner_report
            .as_ref()
            .map(|r| r.junk_items.len() + r.duplicates.len())
            .unwrap_or(0);
        let viethoa_count = self
            .viethoa_library_scan
            .as_ref()
            .map(|r| r.matched_games.len())
            .filter(|n| *n > 0);
        let drives = self.available_drives();
        let fav_active = self.active_tab == ActiveTab::Library && self.favorites_only;
        let is_tab_active = |tab: ActiveTab| {
            self.active_tab == tab && !(tab == ActiveTab::Library && self.favorites_only)
        };

        let well = themes::surface_well(dark, cx.theme());
        let elevated = cx.theme().secondary;
        let elevated_hover = themes::surface_elevated_hover(dark, cx.theme());
        let row_hover = themes::surface_row_hover(dark);
        let accent = cx.theme().primary;
        let accent_soft = themes::accent_soft(cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = themes::muted_ink(cx.theme());

        if compact {
            // Compact rail (56px, full-height FM27 Studio tonal sidebar)
            let rail_item = |id: &'static str,
                             tooltip_text: String,
                             icon: IconName,
                             active: bool,
                             icon_color: Option<Hsla>,
                             dot_warning: bool,
                             cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .cursor_pointer()
                    .when(active, |el| el.bg(elevated))
                    .when(!active, |el| el.hover(move |s| s.bg(row_hover)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip_text.clone())
                            .build(window, cx)
                    })
                    .child(Icon::new(icon).small().text_color(if active {
                        accent
                    } else {
                        icon_color.unwrap_or(muted)
                    }))
                    .when(dot_warning, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(5.))
                                .right(px(5.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(cx.theme().warning),
                        )
                    })
                    .when(!active, |el| el.text_color(fg))
            };

            return div()
                .flex()
                .flex_col()
                .items_center()
                .w(px(56.))
                .h_full()
                .flex_shrink_0()
                .bg(cx.theme().sidebar)
                .pb_3()
                .px_1p5()
                .gap_1()
                .child(
                    // Brand header top-left (40px, matches FM27 Studio titlebar height)
                    div()
                        .id("rail-brand-toggle")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(40.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("GameVault — Mở rộng thanh bên")
                                .build(window, cx)
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_sidebar(window, cx);
                        }))
                        .child(
                            img(themes::app_logo_image())
                                .size(px(26.))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    rail_item(
                        "rail-spotlight",
                        "Tìm nhanh (Ctrl+K)".to_string(),
                        IconName::Search,
                        false,
                        None,
                        false,
                        cx,
                    )
                    .bg(well)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_command_palette(window, cx);
                    })),
                )
                .child(div().h(px(4.)))
                .child(
                    rail_item(
                        "rail-dashboard",
                        "Tổng quan".to_string(),
                        IconName::ChartPie,
                        is_tab_active(ActiveTab::Dashboard),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Dashboard, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-library",
                        format!("Tất cả game ({total_games})"),
                        IconName::LayoutDashboard,
                        is_tab_active(ActiveTab::Library),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Library, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-updates",
                        format!("Có bản mới ({updates_count})"),
                        IconName::ArrowDown,
                        is_tab_active(ActiveTab::Updates),
                        None,
                        updates_count > 0,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Updates, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-favorites",
                        if favorites_count > 0 {
                            format!("Yêu thích ({favorites_count})")
                        } else {
                            "Yêu thích".to_string()
                        },
                        if fav_active || favorites_count > 0 {
                            IconName::StarFill
                        } else {
                            IconName::Star
                        },
                        fav_active,
                        (favorites_count > 0).then(|| cx.theme().warning),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_favorites_only(cx);
                    })),
                )
                .child(div().h(px(6.)))
                .child(
                    rail_item(
                        "rail-history",
                        if feed_badge_count > 0 {
                            format!("Bảng tin web ({feed_badge_count})")
                        } else {
                            "Bảng tin web".to_string()
                        },
                        IconName::Globe,
                        is_tab_active(ActiveTab::History),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::History, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-viethoa",
                        "Việt hóa".to_string(),
                        IconName::BookOpen,
                        is_tab_active(ActiveTab::VietHoa),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::VietHoa, window, cx);
                    })),
                )
                .child(div().h(px(6.)))
                .child(
                    rail_item(
                        "rail-cleaner",
                        if junk_count > 0 {
                            format!("Dọn rác ({junk_count})")
                        } else {
                            "Dọn rác".to_string()
                        },
                        IconName::HardDrive,
                        is_tab_active(ActiveTab::Cleaner),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Cleaner, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-disk-usage",
                        "Dung lượng ổ đĩa".to_string(),
                        IconName::ChartPie,
                        is_tab_active(ActiveTab::DiskUsage),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::DiskUsage, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-folders",
                        format!("Thư mục quét ({folders_count})"),
                        IconName::FolderOpen,
                        is_tab_active(ActiveTab::Folders),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Folders, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-sites",
                        format!("Trang nguồn ({sites_count})"),
                        IconName::ExternalLink,
                        is_tab_active(ActiveTab::Sites),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Sites, window, cx);
                    })),
                )
                .child(
                    rail_item(
                        "rail-settings",
                        "Cài đặt".to_string(),
                        IconName::Settings,
                        is_tab_active(ActiveTab::Settings),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_navigate(ActiveTab::Settings, window, cx);
                    })),
                )
                .child(div().flex_1())
                .into_any_element();
        }

        // ── Expanded Full-Height FM27 Studio Tonal Sidebar (208px) ──────────────────────
        // Exact FM27 Studio nav row: surface-elevated active pill (no left bar), accent icon, pill badge.
        let nav_row = |id: &'static str,
                       label: &'static str,
                       icon: IconName,
                       active: bool,
                       icon_color: Option<Hsla>,
                       badge: Option<String>,
                       highlight: bool,
                       cx: &mut Context<Self>| {
            let warning = cx.theme().warning;
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .h(px(32.))
                .px_2p5()
                .rounded_lg()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(elevated).text_color(fg).font_semibold()
                })
                .when(!active, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(row_hover).text_color(fg))
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .min_w_0()
                        .child(Icon::new(icon).xsmall().text_color(if active {
                            accent
                        } else {
                            icon_color.unwrap_or(muted.opacity(0.85))
                        }))
                        .child(div().text_xs().truncate().child(label)),
                )
                .when_some(badge, |el, txt| {
                    el.child(if highlight {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(warning.opacity(0.16))
                            .text_xs()
                            .font_semibold()
                            .text_color(warning)
                            .child(div().size(px(5.)).rounded_full().bg(warning))
                            .child(txt)
                            .into_any_element()
                    } else {
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(if active { accent_soft } else { well })
                            .text_xs()
                            .font_semibold()
                            .text_color(if active { accent } else { muted_ink })
                            .child(txt)
                            .into_any_element()
                    })
                })
        };

        let group_label = |label: &'static str, first: bool| {
            div()
                .px_2p5()
                .when(first, |d| d.mt_1())
                .when(!first, |d| d.mt_3())
                .mb_1()
                .text_xs()
                .font_semibold()
                .text_color(muted_ink)
                .child(label)
        };

        let all_drives_count = drives.len();
        let active_idx = if all_drives_count > 0 {
            self.sidebar_drive_idx % all_drives_count
        } else {
            0
        };
        let active_drive_stat = if drives.is_empty() {
            None
        } else {
            let d = &drives[active_idx];
            self.drive_stats.get(d).map(|info| (d.clone(), *info))
        };

        let watch_active = self.data.auto_watch_folders && self.folder_watcher.is_some();

        // Footer dot & drive stats (mirrors FM27 Studio's compact Arsenal Live C++ footer card)
        let (footer_dot, footer_title, footer_sub, footer_pct) =
            if let Some((drv, info)) = active_drive_stat {
                let pct = info.used_percent();
                let dot = if pct >= 90.0 {
                    cx.theme().danger
                } else if pct >= 80.0 {
                    cx.theme().warning
                } else {
                    cx.theme().success
                };
                let drv_clean = drv.trim_end_matches(':');
                let title = if all_drives_count > 1 {
                    format!("Ổ {drv_clean} · {}/{}", active_idx + 1, all_drives_count)
                } else if total_size > 0 {
                    format!("Ổ {drv_clean} · {}", format_bytes(total_size))
                } else {
                    format!("Ổ {drv_clean} · {}", format_bytes(info.total_bytes))
                };
                let free_compact = if info.free_bytes >= 1024 * 1024 * 1024 * 100 {
                    format!(
                        "{:.0} GB",
                        info.free_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
                    )
                } else {
                    format_bytes(info.free_bytes)
                };
                let sub = format!("Còn {free_compact} · {}%", pct.round() as u32);
                (dot, title, sub, Some(pct))
            } else {
                let dot = if watch_active {
                    cx.theme().success
                } else {
                    accent
                };
                let title = format!("{total_games} game");
                let sub = if total_size > 0 {
                    format!("{} · v{}", format_bytes(total_size), env!("CARGO_PKG_VERSION"))
                } else {
                    format!("Sẵn sàng · v{}", env!("CARGO_PKG_VERSION"))
                };
                (dot, title, sub, None)
            };

        div()
            .flex()
            .flex_col()
            .w(px(208.))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            // 1. Sidebar Brand Header (40px, matches FM27 Studio top-left brand row)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(40.))
                    .px_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                img(themes::app_logo_image())
                                    .size(px(22.))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .text_sm()
                                    .font_bold()
                                    .child(div().text_color(fg).child("Game"))
                                    .child(div().text_color(accent).child("Vault")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w(px(8.))
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(well)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            // 2. Sidebar Spotlight Trigger (exact FM27 Studio `[🔍 Tìm nhanh...  Ctrl+K]`)
            .child(
                div()
                    .px_2p5()
                    .pb_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("sb-spotlight-btn")
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .h(px(32.))
                            .px_2p5()
                            .rounded_lg()
                            .bg(well)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(muted)
                            .hover(move |s| s.bg(elevated).text_color(fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_command_palette(window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(Icon::new(IconName::Search).xsmall())
                                    .child(div().truncate().child("Tìm nhanh...")),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .text_color(muted_ink)
                                    .child("Ctrl+K"),
                            ),
                    ),
            )
            // 3. Scrollable Navigation Groups (exact FM27 Studio hierarchy)
            .child(
                div()
                    .id("sidebar-nav-scroll")
                    .flex_1()
                    .min_h_0()
                    .px_2p5()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .pb_2()
                            // Group 1: THƯ VIỆN
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(group_label("THƯ VIỆN", true))
                                    .child(
                                        nav_row(
                                            "nav-dashboard",
                                            "Tổng quan",
                                            IconName::ChartPie,
                                            is_tab_active(ActiveTab::Dashboard),
                                            None,
                                            None,
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Dashboard, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-library",
                                            "Tất cả game",
                                            IconName::LayoutDashboard,
                                            is_tab_active(ActiveTab::Library),
                                            None,
                                            Some(total_games.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Library, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-updates",
                                            "Có bản mới",
                                            IconName::ArrowDown,
                                            is_tab_active(ActiveTab::Updates),
                                            None,
                                            (updates_count > 0).then(|| updates_count.to_string()),
                                            updates_count > 0,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Updates, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-favorites",
                                            "Yêu thích",
                                            if fav_active || favorites_count > 0 {
                                                IconName::StarFill
                                            } else {
                                                IconName::Star
                                            },
                                            fav_active,
                                            (favorites_count > 0).then(|| cx.theme().warning),
                                            (favorites_count > 0)
                                                .then(|| favorites_count.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_favorites_only(cx);
                                        })),
                                    ),
                            )
                            // Group 2: KHÁM PHÁ & VIỆT HÓA
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(group_label("KHÁM PHÁ & VIỆT HÓA", false))
                                    .child(
                                        nav_row(
                                            "nav-history",
                                            "Bảng tin web",
                                            IconName::Globe,
                                            is_tab_active(ActiveTab::History),
                                            None,
                                            (feed_badge_count > 0)
                                                .then(|| feed_badge_count.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::History, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-viethoa",
                                            "Việt hóa",
                                            IconName::BookOpen,
                                            is_tab_active(ActiveTab::VietHoa),
                                            None,
                                            viethoa_count.map(|n| n.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::VietHoa, window, cx);
                                        })),
                                    ),
                            )
                            // Group 3: CÔNG CỤ NÂNG CAO
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(group_label("CÔNG CỤ NÂNG CAO", false))
                                    .child(
                                        nav_row(
                                            "nav-cleaner",
                                            "Dọn rác",
                                            IconName::HardDrive,
                                            is_tab_active(ActiveTab::Cleaner),
                                            None,
                                            (junk_count > 0).then(|| junk_count.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Cleaner, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-disk-usage",
                                            "Dung lượng ổ đĩa",
                                            IconName::ChartPie,
                                            is_tab_active(ActiveTab::DiskUsage),
                                            None,
                                            None,
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::DiskUsage, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-folders",
                                            "Thư mục quét",
                                            IconName::FolderOpen,
                                            is_tab_active(ActiveTab::Folders),
                                            None,
                                            Some(folders_count.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Folders, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-sites",
                                            "Trang nguồn",
                                            IconName::ExternalLink,
                                            is_tab_active(ActiveTab::Sites),
                                            None,
                                            Some(sites_count.to_string()),
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Sites, window, cx);
                                        })),
                                    )
                                    .child(
                                        nav_row(
                                            "nav-settings",
                                            "Cài đặt",
                                            IconName::Settings,
                                            is_tab_active(ActiveTab::Settings),
                                            None,
                                            None,
                                            false,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sidebar_navigate(ActiveTab::Settings, window, cx);
                                        })),
                                    ),
                            )
                            // Compact Drive Quick-Filter Pills (when >1 drive)
                            .when(all_drives_count > 1, |el| {
                                let mut drive_items: Vec<(Option<String>, String)> =
                                    Vec::with_capacity(drives.len() + 1);
                                drive_items.push((None, "Tất cả".to_string()));
                                for drv in &drives {
                                    drive_items.push((Some(drv.clone()), drv.clone()));
                                }
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(group_label("LỌC THEO Ổ ĐĨA", false))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .children(drive_items.chunks(3).enumerate().map(
                                                    |(r_idx, row)| {
                                                        let missing =
                                                            3usize.saturating_sub(row.len());
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .gap_1()
                                                            .w_full()
                                                            .children(row.iter().enumerate().map(
                                                                |(c_idx, (drv_opt, label))| {
                                                                    let active =
                                                                        self.drive_filter == *drv_opt;
                                                                    let click_val = drv_opt.clone();
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "sb-drv-{r_idx}-{c_idx}"
                                                                            ),
                                                                        ))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .h(px(24.))
                                                                        .rounded_md()
                                                                        .cursor_pointer()
                                                                        .text_xs()
                                                                        .font_semibold()
                                                                        .bg(if active {
                                                                            accent_soft
                                                                        } else {
                                                                            well
                                                                        })
                                                                        .text_color(if active {
                                                                            accent
                                                                        } else {
                                                                            muted
                                                                        })
                                                                        .hover(move |s| {
                                                                            s.bg(if active {
                                                                                accent.opacity(0.22)
                                                                            } else {
                                                                                elevated
                                                                            })
                                                                            .text_color(if active {
                                                                                accent
                                                                            } else {
                                                                                fg
                                                                            })
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                this.drive_filter =
                                                                                    click_val
                                                                                        .clone();
                                                                                if click_val
                                                                                    .is_some()
                                                                                {
                                                                                    this.active_tab =
                                                                                        ActiveTab::Library;
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        ))
                                                                        .child(
                                                                            div()
                                                                                .truncate()
                                                                                .child(label.clone()),
                                                                        )
                                                                },
                                                            ))
                                                            .children(
                                                                (0..missing)
                                                                    .map(|_| div().flex_1().min_w_0()),
                                                            )
                                                    },
                                                )),
                                        ),
                                )
                            }),
                    ),
            )
            // 4. Compact Tonal Footer Card (exact twin of FM27 Studio's bottom status card)
            .child(
                div()
                    .p_2p5()
                    .pt_1p5()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("sidebar-drive-bento")
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .px_2p5()
                            .py_2()
                            .rounded_xl()
                            .bg(elevated)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("sb-footer-cycle")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .flex_1()
                                            .min_w_0()
                                            .rounded_lg()
                                            .when(all_drives_count > 1, |d| {
                                                d.cursor_pointer()
                                                    .tooltip(|window, cx| {
                                                        gpui_kit::component::tooltip::Tooltip::new(
                                                            "Bấm để chuyển xem dung lượng ổ đĩa khác",
                                                        )
                                                        .build(window, cx)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.cycle_sidebar_drive(cx);
                                                    }))
                                            })
                                            .child(
                                                div()
                                                    .size(px(8.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(footer_dot),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(fg)
                                                            .truncate()
                                                            .child(footer_title),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(
                                                                cx.theme().mono_font_family.clone(),
                                                            )
                                                            .text_size(px(10.5))
                                                            .text_color(muted_ink)
                                                            .truncate()
                                                            .child(footer_sub),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("sb-footer-refresh")
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(26.))
                                            .rounded_lg()
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .text_color(muted)
                                            .hover(move |s| {
                                                s.bg(elevated_hover).text_color(fg)
                                            })
                                            .tooltip(|window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    "Quét lại ổ đĩa game (F5)",
                                                )
                                                .build(window, cx)
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.run_scan(window, cx);
                                            }))
                                            .child(if self.is_scanning {
                                                Spinner::new()
                                                    .xsmall()
                                                    .color(accent)
                                                    .into_any_element()
                                            } else {
                                                Icon::new(IconName::RefreshCw)
                                                    .xsmall()
                                                    .into_any_element()
                                            }),
                                    ),
                            )
                            .when_some(footer_pct, |box_el, pct| {
                                let bar_col = if pct >= 90.0 {
                                    cx.theme().danger
                                } else if pct >= 80.0 {
                                    cx.theme().warning
                                } else {
                                    accent
                                };
                                box_el.child(
                                    div()
                                        .w_full()
                                        .h(px(3.))
                                        .rounded_full()
                                        .bg(well)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .bg(bar_col)
                                                .w(relative((pct / 100.0).clamp(0.02, 1.0))),
                                        ),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    #[allow(dead_code)]
    pub fn render_topbar(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (title, subtitle) = match self.active_tab {
            ActiveTab::Dashboard => ("Tổng quan & Thống kê", "Thống kê thư viện, dung lượng ổ đĩa và thời gian chơi"),
            ActiveTab::Library => ("Thư viện Game", ""),
            ActiveTab::Updates => ("Có bản mới", ""),
            ActiveTab::History => ("Lịch sử cập nhật", "Dòng thời gian các bản cập nhật đã phát hiện và đồng bộ"),
            ActiveTab::VietHoa => (
                "Việt hóa & Tech Lab",
                "Tra cứu 5 kho VN, quét công nghệ Engine, Auto-Translator Unity & Tự dịch bằng AI/Sub",
            ),
            ActiveTab::Cleaner => ("Dọn rác & Trùng lặp", "Giải phóng dung lượng và phát hiện bản cài trùng"),
            ActiveTab::DiskUsage => ("Dung lượng ổ đĩa", "Xem dung lượng từng game trên mỗi ổ đĩa"),
            ActiveTab::Folders => ("Thư mục quét", "Các thư mục chứa game tự động quét và theo dõi"),
            ActiveTab::Sites => ("Trang web nguồn", "Nguồn kiểm tra phiên bản mới và link tải"),
            ActiveTab::Settings => ("Cài đặt & Giao diện", "Chủ đề màu sắc, tự động kiểm tra và phím tắt"),
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(46.))
            .px_5()
            .gap_3()
            .bg(cx.theme().background)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap_2p5()
                    .min_w_0()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .flex_shrink_0()
                            .child(title),
                    )
                    .when(!subtitle.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(subtitle),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Animated live progress bar strip rendered beneath Topbar whenever scanning,
    /// computing folder sizes + logos, or checking updates across sites.
    pub fn render_progress_strip(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (title, detail, pct_opt, color) = if let Some((gid, prog)) = &self.move_progress {
            let gname = self
                .data
                .games
                .iter()
                .find(|g| g.id == *gid)
                .map(|g| g.display_name().to_string())
                .unwrap_or_else(|| "Game".to_string());
            let pct = if prog.total_bytes > 0 {
                (prog.bytes_copied as f32 / prog.total_bytes as f32 * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            (
                format!("Đang chuyển ổ đĩa: {gname}"),
                format!(
                    "{} / {} • {:.1} MB/s • {}",
                    format_bytes(prog.bytes_copied),
                    format_bytes(prog.total_bytes),
                    prog.speed_mb_s,
                    prog.current_file
                ),
                Some(pct),
                cx.theme().primary,
            )
        } else if self.is_scanning {
            (
                "Đang quét nhanh các ổ đĩa...".to_string(),
                "Đọc danh sách thư mục và version".to_string(),
                None,
                cx.theme().primary,
            )
        } else if let Some((done, total, current)) = &self.check_progress {
            let pct = if *total > 0 {
                (*done as f32 / *total as f32) * 100.0
            } else {
                0.0
            };
            (
                format!("Đang kiểm tra cập nhật ({done}/{total})"),
                current.clone(),
                Some(pct),
                cx.theme().info,
            )
        } else if let Some((done, total, current)) = &self.enrich_progress {
            let pct = if *total > 0 {
                (*done as f32 / *total as f32) * 100.0
            } else {
                0.0
            };
            (
                format!("Đang tính dung lượng, logo & ảnh bìa ({done}/{total})"),
                current.clone(),
                Some(pct),
                cx.theme().success,
            )
        } else {
            return None;
        };

        let strip = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .mx_5()
            .mt_1()
            .mb_1()
            .px_3p5()
            .py_2()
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
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(Spinner::new().xsmall().color(color))
                            .child(div().text_xs().font_semibold().child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!("• {detail}")),
                            ),
                    )
                    .when_some(pct_opt, |el, pct| {
                        el.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(color.opacity(0.14))
                                .text_xs()
                                .font_semibold()
                                .text_color(color)
                                .child(format!("{}%", pct.round() as u32)),
                        )
                    }),
            )
            .child(match pct_opt {
                Some(pct) => Progress::new("global-live-progress")
                    .xsmall()
                    .color(color)
                    .value(pct),
                None => Progress::new("global-live-progress")
                    .xsmall()
                    .color(color)
                    .loading(true),
            })
            .with_animation(
                "progress-strip-enter",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_cubic),
                |this, delta| this.opacity(delta),
            )
            .into_any_element();

        Some(strip)
    }

    pub fn render_library_workspace(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let vw: f32 = window.viewport_size().width.into();
        let games: Vec<GameEntry> = self.filtered_games().into_iter().cloned().collect();
        let total_shown = games.len();
        let selected = self.selected_game().cloned();
        let group_by_drive = self.data.group_by_drive && self.drive_filter.is_none();
        let groups: Vec<DriveGroup> = if group_by_drive {
            self.grouped_filtered_games()
        } else {
            Vec::new()
        };
        let total_lib_size = self.total_library_size();
        let view_mode = self.data.view_mode;

        // Responsive inspector sizing:
        // - < 860px: single-pane drill-down when inspector is open (with Back button)
        // - 860..1120px: compact 320px inspector (paired with 56px sidebar rail -> ~500-740px list!)
        // - 1120..1380px: 370px inspector
        // - >= 1380px: 420px inspector
        let show_inspector = self.inspector_open && selected.is_some();
        let single_pane_inspector = show_inspector && vw < 860.0;
        let sidebar_w: f32 = if self.is_sidebar_compact(window) {
            56.0
        } else {
            204.0
        };
        let default_inspector_width: f32 = if vw >= 1380.0 {
            368.0
        } else if vw >= 1120.0 {
            340.0
        } else {
            320.0
        };
        let max_inspector_w = (vw - sidebar_w - 320.0).clamp(290.0, 540.0);
        let inspector_width: f32 = self
            .data
            .inspector_width_px
            .unwrap_or(default_inspector_width)
            .clamp(290.0, max_inspector_w);
        let list_pane_w = (vw
            - sidebar_w
            - if show_inspector && !single_pane_inspector {
                inspector_width + 6.0
            } else {
                0.0
            })
        .max(320.0);
        let compact_toolbar = list_pane_w < 600.0;
        let all_tags = analytics::collect_all_tags(&self.data.games, &self.data.custom_collections);
        let available_drives = self.available_drives();
        let secondary_filter_count = usize::from(matches!(
            self.status_filter,
            StatusFilter::NeedsReview | StatusFilter::UpToDate | StatusFilter::Unchecked
        )) + usize::from(self.play_status_filter.is_some())
            + usize::from(self.tag_filter.is_some())
            + usize::from(self.drive_filter.is_some())
            + usize::from(self.data.group_by_drive);
        let has_any_filter = self.status_filter != StatusFilter::All
            || self.favorites_only
            || self.play_status_filter.is_some()
            || self.tag_filter.is_some()
            || self.drive_filter.is_some();
        let bulk_count = self.selected_bulk_ids.len();
        let current_sort = self.data.sort_by;
        let sort_entity = cx.entity();
        let context_clearable = self.active_tab == ActiveTab::Library && has_any_filter;
        let upd_sub_counts = (
            self.count_updates(),
            self.count_needs_review(),
            self.count_store_newer(),
        );
        let extra_status_chips = [
            StatusFilter::NeedsReview,
            StatusFilter::UpToDate,
            StatusFilter::Unchecked,
        ];

        let dark = self.data.dark_mode;
        let card = cx.theme().group_box;
        let well = themes::surface_well(dark, cx.theme());
        let row_hover = themes::surface_row_hover(dark);
        let accent = cx.theme().primary;
        let accent_soft = themes::accent_soft(cx.theme());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let muted_ink = themes::muted_ink(cx.theme());

        let shown_size_bytes: u64 = games.iter().filter_map(|g| g.size_bytes).sum();
        let shown_updates = games
            .iter()
            .filter(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
            .count();
        let shown_with_ver = games
            .iter()
            .filter(|g| g.effective_version().is_some())
            .count();
        let shown_ver_pct = if total_shown > 0 {
            ((shown_with_ver as f32 / total_shown as f32) * 100.0).round() as u32
        } else {
            0
        };
        let all_lib_count = self.data.games.len();
        let all_updates_count = self.count_updates();
        let all_review_count = self.count_needs_review();
        let all_uptodate_count = self
            .data
            .games
            .iter()
            .filter(|g| matches!(g.status, UpdateStatus::UpToDate))
            .count();
        let all_fav_count = self.count_favorites();

        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when(!single_pane_inspector, |el| {
                el.child(
                    // Left/Center games list/grid/table pane (FM27 Studio SquadView layout)
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .overflow_hidden()
                        // Row 1: Scope Pill Bar (exact twin of FM27 Studio SquadView's top scope strip)
                        .child(if self.active_tab == ActiveTab::Updates {
                            let (n_upd, n_review, n_store) = upd_sub_counts;
                            let cur = self.updates_sub_tab;
                            let tabs: [(UpdatesSubTab, &'static str, IconName, usize, Hsla); 3] = [
                                (
                                    UpdatesSubTab::UpdateAvailable,
                                    "Có bản mới",
                                    IconName::ArrowDown,
                                    n_upd,
                                    cx.theme().warning,
                                ),
                                (
                                    UpdatesSubTab::NeedsReview,
                                    "Cần đối chiếu",
                                    IconName::Search,
                                    n_review,
                                    cx.theme().info,
                                ),
                                (
                                    UpdatesSubTab::StoreNewer,
                                    "Store mới hơn Web",
                                    IconName::Globe,
                                    n_store,
                                    cx.theme().success,
                                ),
                            ];
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .mx_4()
                                .mt_2()
                                .p_1p5()
                                .rounded_xl()
                                .bg(card)
                                .shadow_xs()
                                .children(tabs.into_iter().enumerate().map(
                                    |(i, (tab, label, icon, count, tab_col))| {
                                        let active = cur == tab;
                                        div()
                                            .id(SharedString::from(format!("upd-subtab-{i}")))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .h(px(30.))
                                            .px_2p5()
                                            .rounded_lg()
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_semibold()
                                            .when(active, |b| {
                                                b.bg(tab_col.opacity(0.15)).text_color(tab_col)
                                            })
                                            .when(!active, |b| {
                                                b.text_color(muted)
                                                    .hover(move |s| s.bg(row_hover).text_color(fg))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.updates_sub_tab = tab;
                                                if tab == UpdatesSubTab::UpdateAvailable {
                                                    this.data.sort_by = SortBy::WebUpdatedAt;
                                                    this.data.sort_dir = SortDirection::Desc;
                                                }
                                                cx.notify();
                                            }))
                                            .child(Icon::new(icon).xsmall())
                                            .child(label)
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(if active { tab_col } else { well })
                                                    .text_color(if active {
                                                        cx.theme().primary_foreground
                                                    } else {
                                                        muted_ink
                                                    })
                                                    .text_xs()
                                                    .font_bold()
                                                    .child(count.to_string()),
                                            )
                                    },
                                ))
                        } else {
                            let scope_pill = |id: &'static str,
                                              icon: IconName,
                                              label: &'static str,
                                              count: usize,
                                              active: bool| {
                                div()
                                    .id(id)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_semibold()
                                    .when(active, |b| b.bg(accent_soft).text_color(accent))
                                    .when(!active, |b| {
                                        b.text_color(muted)
                                            .hover(move |s| s.bg(row_hover).text_color(fg))
                                    })
                                    .child(Icon::new(icon).xsmall())
                                    .child(label)
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(if active { accent } else { well })
                                            .text_color(if active {
                                                cx.theme().primary_foreground
                                            } else {
                                                muted_ink
                                            })
                                            .text_xs()
                                            .font_bold()
                                            .child(count.to_string()),
                                    )
                            };
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .mx_4()
                                .mt_2()
                                .p_1p5()
                                .rounded_xl()
                                .bg(card)
                                .shadow_xs()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            scope_pill(
                                                "scope-all",
                                                IconName::LayoutDashboard,
                                                "Tất cả",
                                                all_lib_count,
                                                !self.favorites_only
                                                    && self.status_filter == StatusFilter::All,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.favorites_only = false;
                                                this.status_filter = StatusFilter::All;
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            scope_pill(
                                                "scope-updates",
                                                IconName::ArrowDown,
                                                "Có bản mới",
                                                all_updates_count,
                                                !self.favorites_only
                                                    && self.status_filter
                                                        == StatusFilter::UpdateAvailable,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.favorites_only = false;
                                                this.status_filter = StatusFilter::UpdateAvailable;
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            scope_pill(
                                                "scope-review",
                                                IconName::Search,
                                                "Đối chiếu",
                                                all_review_count,
                                                !self.favorites_only
                                                    && self.status_filter
                                                        == StatusFilter::NeedsReview,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.favorites_only = false;
                                                this.status_filter = StatusFilter::NeedsReview;
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            scope_pill(
                                                "scope-uptodate",
                                                IconName::CircleCheck,
                                                "Mới nhất",
                                                all_uptodate_count,
                                                !self.favorites_only
                                                    && self.status_filter
                                                        == StatusFilter::UpToDate,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.favorites_only = false;
                                                this.status_filter = StatusFilter::UpToDate;
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            scope_pill(
                                                "scope-fav",
                                                IconName::StarFill,
                                                "Yêu thích",
                                                all_fav_count,
                                                self.favorites_only,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.favorites_only = !this.favorites_only;
                                                cx.notify();
                                            })),
                                        ),
                                )
                                .when(context_clearable, |bar| {
                                    bar.child(
                                        div()
                                            .id("lib-clear-filter")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .h(px(26.))
                                            .px_2()
                                            .rounded_lg()
                                            .bg(cx.theme().danger.opacity(0.14))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().danger)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(cx.theme().danger)
                                                    .text_color(cx.theme().danger_foreground)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.status_filter = StatusFilter::All;
                                                this.favorites_only = false;
                                                this.play_status_filter = None;
                                                this.tag_filter = None;
                                                this.drive_filter = None;
                                                cx.notify();
                                            }))
                                            .child(Icon::new(IconName::Close).xsmall())
                                            .child("Xóa lọc"),
                                    )
                                })
                        })
                        // Row 2: Compact 4-KPI Telemetry Strip (exact FM27 Studio SquadView KPI bar)
                        .when(list_pane_w >= 540.0, |pane| {
                            let mini_kpi = |label: &'static str,
                                            sub: &'static str,
                                            val: String,
                                            val_col: Hsla| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .px_3()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(card)
                                    .shadow_xs()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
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
                                                    .truncate()
                                                    .child(sub),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_bold()
                                            .flex_shrink_0()
                                            .text_color(val_col)
                                            .child(val),
                                    )
                            };
                            pane.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .mx_4()
                                    .mt_2()
                                    .child(mini_kpi(
                                        "Hiển thị",
                                        "trong danh sách",
                                        total_shown.to_string(),
                                        fg,
                                    ))
                                    .child(mini_kpi(
                                        "Dung lượng",
                                        "tổng bộ lọc",
                                        if shown_size_bytes > 0 {
                                            format_bytes(shown_size_bytes)
                                        } else {
                                            "—".to_string()
                                        },
                                        accent,
                                    ))
                                    .child(mini_kpi(
                                        "Bản mới",
                                        "chờ cập nhật",
                                        shown_updates.to_string(),
                                        if shown_updates > 0 {
                                            cx.theme().warning
                                        } else {
                                            cx.theme().success
                                        },
                                    ))
                                    .child(mini_kpi(
                                        "Nhận diện Ver",
                                        "tỉ lệ có ver",
                                        format!("{shown_ver_pct}%"),
                                        cx.theme().info,
                                    )),
                            )
                        })
                        // Row 3: Unified Search & View Controls Card (recessed well input + tonal controls)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .mx_4()
                                .mt_2()
                                .mb_1()
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .bg(card)
                                .shadow_xs()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .flex_1()
                                        .min_w(px(160.))
                                        .max_w(px(360.))
                                        .h(px(32.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .bg(well)
                                        .child(
                                            Input::new(&self.search_input)
                                                .appearance(false)
                                                .bordered(false)
                                                .prefix(
                                                    Icon::new(IconName::Search)
                                                        .xsmall()
                                                        .text_color(muted),
                                                )
                                                .cleanable(true),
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
                                            Button::new("btn-toggle-filter-drawer")
                                                .xsmall()
                                                .when(
                                                    self.show_filter_drawer
                                                        || secondary_filter_count > 0,
                                                    |b| b.primary(),
                                                )
                                                .when(
                                                    !self.show_filter_drawer
                                                        && secondary_filter_count == 0,
                                                    |b| b.ghost(),
                                                )
                                                .icon(IconName::Settings2)
                                                .label(if secondary_filter_count > 0 {
                                                    format!("Lọc ({secondary_filter_count})")
                                                } else if compact_toolbar {
                                                    "Lọc".to_string()
                                                } else {
                                                    "Bộ lọc".to_string()
                                                })
                                                .tooltip("Mở/ẩn bộ lọc ổ đĩa, trạng thái chơi, thẻ & chọn nhiều")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.show_filter_drawer =
                                                        !this.show_filter_drawer;
                                                    cx.notify();
                                                })),
                                        )
                                        .when(view_mode == ViewMode::Table, |el| {
                                            let vis_cnt = self
                                                .data
                                                .table_prefs
                                                .ordered_visible(!group_by_drive)
                                                .len();
                                            let tot_cnt = TableColumn::ALL.len();
                                            el.child(
                                                Button::new("btn-toggle-table-cols")
                                                    .xsmall()
                                                    .when(self.show_table_columns_drawer, |b| {
                                                        b.primary()
                                                    })
                                                    .when(!self.show_table_columns_drawer, |b| {
                                                        b.ghost()
                                                    })
                                                    .icon(IconName::FileText)
                                                    .label(format!("Cột ({vis_cnt}/{tot_cnt})"))
                                                    .tooltip(
                                                        "Bật/tắt cột hiển thị & đặt lại độ rộng cột bảng",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_table_columns_drawer =
                                                            !this.show_table_columns_drawer;
                                                        cx.notify();
                                                    })),
                                            )
                                        })
                                        .child(
                                            Button::new("btn-sort-menu")
                                                .ghost()
                                                .xsmall()
                                                .label(self.data.sort_by.label())
                                                .dropdown_caret(true)
                                                .dropdown_menu(move |menu, _, _| {
                                                    let mut menu = menu.label("Sắp xếp theo");
                                                    for s in [
                                                        SortBy::Alphabet,
                                                        SortBy::Size,
                                                        SortBy::InstallDate,
                                                        SortBy::Playtime,
                                                        SortBy::WebUpdatedAt,
                                                        SortBy::OfficialUpdatedAt,
                                                    ] {
                                                        let ent = sort_entity.clone();
                                                        menu = menu.item(
                                                            PopupMenuItem::new(s.label())
                                                                .checked(current_sort == s)
                                                                .on_click(move |_, _, cx| {
                                                                    ent.update(cx, |this, cx| {
                                                                        if this.data.sort_by != s {
                                                                            this.set_sort_by(s, cx);
                                                                        }
                                                                    });
                                                                }),
                                                        );
                                                    }
                                                    menu
                                                }),
                                        )
                                        .child(
                                            Button::new("btn-sort-dir")
                                                .ghost()
                                                .xsmall()
                                                .icon(match self.data.sort_dir {
                                                    SortDirection::Asc => IconName::SortAscending,
                                                    SortDirection::Desc => IconName::SortDescending,
                                                })
                                                .tooltip(match self.data.sort_dir {
                                                    SortDirection::Asc => "Đang sắp xếp tăng dần",
                                                    SortDirection::Desc => "Đang sắp xếp giảm dần",
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_sort_dir(cx);
                                                })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_0p5()
                                                .p_0p5()
                                                .rounded_lg()
                                                .bg(well)
                                                .child(
                                                    Button::new("view-mode-list")
                                                        .xsmall()
                                                        .icon(IconName::Menu)
                                                        .when(view_mode == ViewMode::List, |b| {
                                                            b.primary()
                                                        })
                                                        .when(view_mode != ViewMode::List, |b| {
                                                            b.ghost()
                                                        })
                                                        .tooltip("Danh sách dòng ngang")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_view_mode(ViewMode::List, cx);
                                                        })),
                                                )
                                                .child(
                                                    Button::new("view-mode-grid")
                                                        .xsmall()
                                                        .icon(IconName::LayoutDashboard)
                                                        .when(view_mode == ViewMode::Grid, |b| {
                                                            b.primary()
                                                        })
                                                        .when(view_mode != ViewMode::Grid, |b| {
                                                            b.ghost()
                                                        })
                                                        .tooltip("Lưới ảnh bìa Steam")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_view_mode(ViewMode::Grid, cx);
                                                        })),
                                                )
                                                .child(
                                                    Button::new("view-mode-table")
                                                        .xsmall()
                                                        .icon(IconName::FileText)
                                                        .when(view_mode == ViewMode::Table, |b| {
                                                            b.primary()
                                                        })
                                                        .when(view_mode != ViewMode::Table, |b| {
                                                            b.ghost()
                                                        })
                                                        .tooltip("Bảng dữ liệu gọn")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_view_mode(ViewMode::Table, cx);
                                                        })),
                                                ),
                                        ),
                                ),
                        )
                        .when(
                            view_mode == ViewMode::Table && self.show_table_columns_drawer,
                            |pane| {
                                let has_custom_widths =
                                    !self.data.table_prefs.column_widths.is_empty();
                                let has_custom_order =
                                    self.data.table_prefs.is_custom_order();
                                let current_vis =
                                    self.data.table_prefs.ordered_visible(true);
                                let hidden_cols: Vec<TableColumn> = self
                                    .data
                                    .table_prefs
                                    .sanitized_order()
                                    .into_iter()
                                    .filter(|c| !self.data.table_prefs.is_visible(*c))
                                    .collect();
                                let is_compact_preset = self
                                    .data
                                    .table_prefs
                                    .matches_column_set(&TableColumn::COMPACT);
                                let is_standard_preset = self
                                    .data
                                    .table_prefs
                                    .matches_column_set(&TableColumn::STANDARD);
                                let is_all_preset =
                                    current_vis.len() == TableColumn::ALL.len();
                                let vis_len = current_vis.len();

                                pane.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2p5()
                                        .mx_3()
                                        .mb_1p5()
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
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_semibold()
                                                                .child("Tùy chỉnh cột bảng dữ liệu"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .child("Kéo thả tiêu đề cột (hoặc bấm ◀ ▶ bên dưới) để đổi vị trí • Bấm nhãn để bật/tắt • Kéo vạch phân cách để chỉnh độ rộng"),
                                                        ),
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
                                                                    Button::new("tbl-preset-compact")
                                                                        .xsmall()
                                                                        .when(is_compact_preset, |b| {
                                                                            b.primary()
                                                                        })
                                                                        .when(!is_compact_preset, |b| {
                                                                            b.ghost()
                                                                        })
                                                                        .label("Gọn nhẹ")
                                                                        .on_click(cx.listener(
                                                                            |this, _, _, cx| {
                                                                                this.apply_table_column_preset(
                                                                                    &TableColumn::COMPACT,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        )),
                                                                )
                                                                .child(
                                                                    Button::new("tbl-preset-standard")
                                                                        .xsmall()
                                                                        .when(is_standard_preset, |b| {
                                                                            b.primary()
                                                                        })
                                                                        .when(!is_standard_preset, |b| {
                                                                            b.ghost()
                                                                        })
                                                                        .label("Tiêu chuẩn")
                                                                        .on_click(cx.listener(
                                                                            |this, _, _, cx| {
                                                                                this.apply_table_column_preset(
                                                                                    &TableColumn::STANDARD,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        )),
                                                                )
                                                                .child(
                                                                    Button::new("tbl-preset-all")
                                                                        .xsmall()
                                                                        .when(is_all_preset, |b| {
                                                                            b.primary()
                                                                        })
                                                                        .when(!is_all_preset, |b| {
                                                                            b.ghost()
                                                                        })
                                                                        .label(format!(
                                                                            "Tất cả ({})",
                                                                            TableColumn::ALL.len()
                                                                        ))
                                                                        .on_click(cx.listener(
                                                                            |this, _, _, cx| {
                                                                                this.apply_table_column_preset(
                                                                                    &TableColumn::ALL,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        )),
                                                                ),
                                                        )
                                                        .when(has_custom_order, |r| {
                                                            r.child(
                                                                Button::new("tbl-reset-order")
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(IconName::RefreshCw)
                                                                    .label("Đặt lại thứ tự")
                                                                    .on_click(cx.listener(
                                                                        |this, _, window, cx| {
                                                                            this.reset_table_column_order(
                                                                                window, cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            )
                                                        })
                                                        .when(has_custom_widths, |r| {
                                                            r.child(
                                                                Button::new("tbl-reset-widths")
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(IconName::RefreshCw)
                                                                    .label("Đặt lại độ rộng")
                                                                    .on_click(cx.listener(
                                                                        |this, _, window, cx| {
                                                                            this.reset_table_column_widths(
                                                                                window, cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            // Active columns in exact display order (drag-and-drop or click ◀ ▶ to reorder)
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_1p5()
                                                .children(current_vis.into_iter().enumerate().map(
                                                    |(idx, col)| {
                                                        let required = col.is_required();
                                                        let can_left = idx > 0;
                                                        let can_right = idx + 1 < vis_len;
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "tbl-col-ord-{idx}"
                                                            )))
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_0p5()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .text_xs()
                                                            .font_medium()
                                                            .bg(cx.theme().primary.opacity(0.16))
                                                            .text_color(cx.theme().primary)
                                                            .on_drag(
                                                                DragTableColumn(col),
                                                                move |drag: &DragTableColumn, _, _, cx| {
                                                                    cx.new(|_| DragTableColumnGhost {
                                                                        label: drag.0.label(),
                                                                    })
                                                                },
                                                            )
                                                            .drag_over::<DragTableColumn>(
                                                                |style, _, _, cx| {
                                                                    style
                                                                        .bg(cx
                                                                            .theme()
                                                                            .primary
                                                                            .opacity(0.32))
                                                                        .border_1()
                                                                        .border_color(
                                                                            cx.theme().primary,
                                                                        )
                                                                },
                                                            )
                                                            .on_drop(cx.listener(
                                                                move |this, drag: &DragTableColumn, _, cx| {
                                                                    this.reorder_table_column(
                                                                        drag.0, col, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .when(can_left, |pill| {
                                                                pill.child(
                                                                    div()
                                                                        .id(SharedString::from(format!(
                                                                            "tbl-col-mv-l-{idx}"
                                                                        )))
                                                                        .px_1()
                                                                        .rounded_full()
                                                                        .cursor_pointer()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .primary
                                                                                .opacity(0.8),
                                                                        )
                                                                        .hover(|s| {
                                                                            s.bg(cx
                                                                                .theme()
                                                                                .primary
                                                                                .opacity(0.22))
                                                                                .text_color(
                                                                                    cx.theme()
                                                                                        .primary,
                                                                                )
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                this.nudge_table_column(
                                                                                    col, -1, true, cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                        .child("◀"),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "tbl-col-tog-on-{idx}"
                                                                    )))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .px_1()
                                                                    .py_0p5()
                                                                    .rounded_full()
                                                                    .when(!required, |el| {
                                                                        el.cursor_pointer()
                                                                            .hover(|s| {
                                                                                s.bg(cx
                                                                                    .theme()
                                                                                    .list_hover)
                                                                            })
                                                                            .on_click(cx.listener(
                                                                                move |this, _, _, cx| {
                                                                                    this.toggle_table_column(
                                                                                        col, cx,
                                                                                    );
                                                                                },
                                                                            ))
                                                                    })
                                                                    .child(
                                                                        Icon::new(IconName::Check)
                                                                            .xsmall(),
                                                                    )
                                                                    .child(col.label()),
                                                            )
                                                            .when(can_right, |pill| {
                                                                pill.child(
                                                                    div()
                                                                        .id(SharedString::from(format!(
                                                                            "tbl-col-mv-r-{idx}"
                                                                        )))
                                                                        .px_1()
                                                                        .rounded_full()
                                                                        .cursor_pointer()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .primary
                                                                                .opacity(0.8),
                                                                        )
                                                                        .hover(|s| {
                                                                            s.bg(cx
                                                                                .theme()
                                                                                .primary
                                                                                .opacity(0.22))
                                                                                .text_color(
                                                                                    cx.theme()
                                                                                        .primary,
                                                                                )
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                this.nudge_table_column(
                                                                                    col, 1, true, cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                        .child("▶"),
                                                                )
                                                            })
                                                    },
                                                )),
                                        )
                                        .when(!hidden_cols.is_empty(), |box_el| {
                                            box_el.child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .pt_1()
                                                    .border_t_1()
                                                    .border_color(cx.theme().border.opacity(0.45))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .mr_1()
                                                            .child("Đang ẩn:"),
                                                    )
                                                    .children(hidden_cols.into_iter().enumerate().map(
                                                        |(idx, col)| {
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "tbl-col-tog-off-{idx}"
                                                                )))
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .px_2p5()
                                                                .py_1()
                                                                .rounded_full()
                                                                .text_xs()
                                                                .font_medium()
                                                                .cursor_pointer()
                                                                .bg(cx
                                                                    .theme()
                                                                    .secondary
                                                                    .opacity(0.75))
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .hover(|s| {
                                                                    s.bg(cx.theme().list_hover)
                                                                        .text_color(
                                                                            cx.theme().foreground,
                                                                        )
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.toggle_table_column(
                                                                            col, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(IconName::Plus)
                                                                        .xsmall(),
                                                                )
                                                                .child(col.label())
                                                        },
                                                    )),
                                            )
                                        }),
                                )
                            },
                        )
                        .when(self.show_filter_drawer, |pane| {
                            let play_filters = [
                                (PlayStatus::Playing, cx.theme().primary),
                                (PlayStatus::Backlog, cx.theme().info),
                                (PlayStatus::Completed, cx.theme().success),
                                (PlayStatus::Paused, cx.theme().warning),
                            ];
                            let status_chip_color = |flt: StatusFilter, cx: &Context<Self>| -> Hsla {
                                match flt {
                                    StatusFilter::All => cx.theme().primary,
                                    StatusFilter::UpdateAvailable => cx.theme().warning,
                                    StatusFilter::NeedsReview => cx.theme().info,
                                    StatusFilter::UpToDate => cx.theme().success,
                                    StatusFilter::Unchecked => cx.theme().muted_foreground,
                                }
                            };
                            let active_filter_badges = usize::from(self.status_filter != StatusFilter::All)
                                + usize::from(self.favorites_only)
                                + usize::from(self.play_status_filter.is_some())
                                + usize::from(self.tag_filter.is_some())
                                + usize::from(self.drive_filter.is_some());

                            pane.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2p5()
                                    .mx_3()
                                    .mb_1p5()
                                    .p_3p5()
                                    .rounded_2xl()
                                    .bg(cx.theme().group_box)
                                    .shadow_sm()
                                    // Drawer Header: title + active badge + Clear / Close controls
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
                                                        Icon::new(IconName::Settings2)
                                                            .xsmall()
                                                            .text_color(cx.theme().primary),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .child("Bộ lọc nâng cao & Hiển thị"),
                                                    )
                                                    .when(active_filter_badges > 0, |el| {
                                                        el.child(
                                                            div()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(cx.theme().primary.opacity(0.16))
                                                                .text_xs()
                                                                .font_semibold()
                                                                .text_color(cx.theme().primary)
                                                                .child(format!(
                                                                    "Đang lọc {active_filter_badges}"
                                                                )),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .when(has_any_filter, |el| {
                                                        el.child(
                                                            div()
                                                                .id("flt-clear-all")
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(cx.theme().danger.opacity(0.12))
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
                                                                    |this, _, _, cx| {
                                                                        this.status_filter =
                                                                            StatusFilter::All;
                                                                        this.favorites_only = false;
                                                                        this.play_status_filter =
                                                                            None;
                                                                        this.tag_filter = None;
                                                                        this.drive_filter = None;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(IconName::Close)
                                                                        .xsmall(),
                                                                )
                                                                .child("Xóa bộ lọc"),
                                                        )
                                                    })
                                                    .child(
                                                        Button::new("flt-close-drawer")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(IconName::Close)
                                                            .tooltip("Đóng bảng bộ lọc")
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.show_filter_drawer = false;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    // Row 1: Update Status
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .w(px(76.))
                                                    .pt_1()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Cập nhật"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child({
                                                        let active =
                                                            self.status_filter == StatusFilter::All;
                                                        div()
                                                            .id("flt-ext-all")
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded_full()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .font_medium()
                                                            .bg(if active {
                                                                cx.theme().primary.opacity(0.18)
                                                            } else {
                                                                cx.theme().secondary.opacity(0.85)
                                                            })
                                                            .text_color(if active {
                                                                cx.theme().primary
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.status_filter =
                                                                        StatusFilter::All;
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child("Tất cả")
                                                    })
                                                    .children(extra_status_chips.into_iter().map(
                                                        |flt| {
                                                            let active = self.status_filter == flt;
                                                            let dot_col =
                                                                status_chip_color(flt, cx);
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "flt-ext-{flt:?}"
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
                                                                } else {
                                                                    cx.theme()
                                                                        .secondary
                                                                        .opacity(0.85)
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
                                                                        this.status_filter = if this
                                                                            .status_filter
                                                                            == flt
                                                                        {
                                                                            StatusFilter::All
                                                                        } else {
                                                                            flt
                                                                        };
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .size(px(6.))
                                                                        .rounded_full()
                                                                        .bg(dot_col),
                                                                )
                                                                .child(flt.label())
                                                        },
                                                    )),
                                            ),
                                    )
                                    // Row 2: Play Status
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .w(px(76.))
                                                    .pt_1()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Trạng thái"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child({
                                                        let active =
                                                            self.play_status_filter.is_none();
                                                        div()
                                                            .id("flt-play-all")
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded_full()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .font_medium()
                                                            .bg(if active {
                                                                cx.theme().primary.opacity(0.18)
                                                            } else {
                                                                cx.theme().secondary.opacity(0.85)
                                                            })
                                                            .text_color(if active {
                                                                cx.theme().primary
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.play_status_filter = None;
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child("Tất cả")
                                                    })
                                                    .children(play_filters.into_iter().map(
                                                        |(ps, dot_col)| {
                                                            let active =
                                                                self.play_status_filter == Some(ps);
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "flt-play-{ps:?}"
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
                                                                } else {
                                                                    cx.theme()
                                                                        .secondary
                                                                        .opacity(0.85)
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
                                                                        this.play_status_filter =
                                                                            if this
                                                                                .play_status_filter
                                                                                == Some(ps)
                                                                            {
                                                                                None
                                                                            } else {
                                                                                Some(ps)
                                                                            };
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .size(px(6.))
                                                                        .rounded_full()
                                                                        .bg(dot_col),
                                                                )
                                                                .child(ps.label())
                                                        },
                                                    )),
                                            ),
                                    )
                                    // Row 3: Drives (clean dedicated row with game counts)
                                    .when(available_drives.len() > 1, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_start()
                                                .gap_2p5()
                                                .child(
                                                    div()
                                                        .w(px(76.))
                                                        .pt_1()
                                                        .flex_shrink_0()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child("Ổ đĩa"),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .child({
                                                            let active =
                                                                self.drive_filter.is_none();
                                                            div()
                                                                .id("drw-drv-all")
                                                                .px_2p5()
                                                                .py_1()
                                                                .rounded_full()
                                                                .cursor_pointer()
                                                                .text_xs()
                                                                .font_medium()
                                                                .bg(if active {
                                                                    cx.theme().primary.opacity(0.18)
                                                                } else {
                                                                    cx.theme()
                                                                        .secondary
                                                                        .opacity(0.85)
                                                                })
                                                                .text_color(if active {
                                                                    cx.theme().primary
                                                                } else {
                                                                    cx.theme().muted_foreground
                                                                })
                                                                .hover(|s| {
                                                                    s.bg(cx.theme().list_hover)
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.drive_filter = None;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("Tất cả")
                                                        })
                                                        .children(
                                                            available_drives.into_iter().map(
                                                                |drv| {
                                                                    let active = self
                                                                        .drive_filter
                                                                        .as_deref()
                                                                        == Some(drv.as_str());
                                                                    let cnt = self
                                                                        .data
                                                                        .games
                                                                        .iter()
                                                                        .filter(|g| g.drive == drv)
                                                                        .count();
                                                                    let d_click = drv.clone();
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "drw-drv-{drv}"
                                                                            ),
                                                                        ))
                                                                        .flex()
                                                                        .flex_row()
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .px_2p5()
                                                                        .py_1()
                                                                        .rounded_full()
                                                                        .cursor_pointer()
                                                                        .text_xs()
                                                                        .font_medium()
                                                                        .bg(if active {
                                                                            cx.theme()
                                                                                .primary
                                                                                .opacity(0.18)
                                                                        } else {
                                                                            cx.theme()
                                                                                .secondary
                                                                                .opacity(0.85)
                                                                        })
                                                                        .text_color(if active {
                                                                            cx.theme().primary
                                                                        } else {
                                                                            cx.theme()
                                                                                .muted_foreground
                                                                        })
                                                                        .hover(|s| {
                                                                            s.bg(cx
                                                                                .theme()
                                                                                .list_hover)
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this,
                                                                                  _,
                                                                                  _,
                                                                                  cx| {
                                                                                this.drive_filter =
                                                                                    if this
                                                                                        .drive_filter
                                                                                        .as_deref()
                                                                                        == Some(
                                                                                            d_click
                                                                                                .as_str(),
                                                                                        )
                                                                                    {
                                                                                        None
                                                                                    } else {
                                                                                        Some(
                                                                                            d_click
                                                                                                .clone(),
                                                                                        )
                                                                                    };
                                                                                cx.notify();
                                                                            },
                                                                        ))
                                                                        .child(format!("Ổ {drv}"))
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    cx.theme()
                                                                                        .muted_foreground
                                                                                        .opacity(
                                                                                            0.75,
                                                                                        ),
                                                                                )
                                                                                .child(format!(
                                                                                    "{cnt}"
                                                                                )),
                                                                        )
                                                                },
                                                            ),
                                                        ),
                                                ),
                                        )
                                    })
                                    // Row 4: Tags (only when tags exist)
                                    .when(!all_tags.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_start()
                                                .gap_2p5()
                                                .child(
                                                    div()
                                                        .w(px(76.))
                                                        .pt_1()
                                                        .flex_shrink_0()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child("Thẻ"),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .children(
                                                            all_tags.iter().cloned().enumerate().map(
                                                                |(idx, tag)| {
                                                                    let active = self
                                                                        .tag_filter
                                                                        .as_deref()
                                                                        .is_some_and(|t| {
                                                                            t.eq_ignore_ascii_case(
                                                                                &tag,
                                                                            )
                                                                        });
                                                                    let tag_click = tag.clone();
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "flt-tag-{idx}"
                                                                            ),
                                                                        ))
                                                                        .px_2p5()
                                                                        .py_1()
                                                                        .rounded_full()
                                                                        .cursor_pointer()
                                                                        .text_xs()
                                                                        .font_medium()
                                                                        .bg(if active {
                                                                            cx.theme()
                                                                                .primary
                                                                                .opacity(0.18)
                                                                        } else {
                                                                            cx.theme()
                                                                                .secondary
                                                                                .opacity(0.85)
                                                                        })
                                                                        .text_color(if active {
                                                                            cx.theme().primary
                                                                        } else {
                                                                            cx.theme()
                                                                                .muted_foreground
                                                                        })
                                                                        .hover(|s| {
                                                                            s.bg(cx
                                                                                .theme()
                                                                                .list_hover)
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this,
                                                                                  _,
                                                                                  _,
                                                                                  cx| {
                                                                                let same = this
                                                                                    .tag_filter
                                                                                    .as_deref()
                                                                                    .is_some_and(
                                                                                        |t| {
                                                                                            t.eq_ignore_ascii_case(
                                                                                                &tag_click,
                                                                                            )
                                                                                        },
                                                                                    );
                                                                                this.tag_filter =
                                                                                    if same {
                                                                                        None
                                                                                    } else {
                                                                                        Some(
                                                                                            tag_click
                                                                                                .clone(),
                                                                                        )
                                                                                    };
                                                                                cx.notify();
                                                                            },
                                                                        ))
                                                                        .child(format!("#{tag}"))
                                                                },
                                                            ),
                                                        ),
                                                ),
                                        )
                                    })
                                    // Footer Row: Display Mode Toggles cleanly separated from filters
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2p5()
                                            .pt_2()
                                            .border_t_1()
                                            .border_color(cx.theme().border.opacity(0.45))
                                            .child(
                                                div()
                                                    .w(px(76.))
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Hiển thị"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .id("btn-group-drive")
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
                                                            .bg(if self.data.group_by_drive {
                                                                cx.theme().primary.opacity(0.18)
                                                            } else {
                                                                cx.theme().secondary.opacity(0.85)
                                                            })
                                                            .text_color(if self.data.group_by_drive {
                                                                cx.theme().primary
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.toggle_group_by_drive(cx);
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::HardDrive)
                                                                    .xsmall(),
                                                            )
                                                            .child("Nhóm theo ổ đĩa")
                                                            .when(self.data.group_by_drive, |el| {
                                                                el.child(
                                                                    Icon::new(IconName::Check)
                                                                        .xsmall(),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("btn-toggle-bulk-mode")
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
                                                            .bg(if self.bulk_select_mode {
                                                                cx.theme().primary.opacity(0.18)
                                                            } else {
                                                                cx.theme().secondary.opacity(0.85)
                                                            })
                                                            .text_color(if self.bulk_select_mode {
                                                                cx.theme().primary
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .hover(|s| s.bg(cx.theme().list_hover))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.bulk_select_mode =
                                                                        !this.bulk_select_mode;
                                                                    if !this.bulk_select_mode {
                                                                        this.selected_bulk_ids
                                                                            .clear();
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::Check).xsmall(),
                                                            )
                                                            .child("Chế độ chọn nhiều"),
                                                    ),
                                            ),
                                    ),
                            )
                        })
                        .when(bulk_count > 0, |pane| {
                            // Bulk Actions Bar (#13 — floating borderless Bento pill)
                            pane.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .mx_3()
                                    .mb_1()
                                    .px_3()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(cx.theme().primary.opacity(0.11))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().primary)
                                                    .child(format!("Đã chọn {bulk_count} game")),
                                            )
                                            .child(
                                                Button::new("bulk-select-all")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("Chọn tất cả")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.select_all_filtered_bulk(cx);
                                                    })),
                                            )
                                            .child(
                                                Button::new("bulk-clear")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::Close)
                                                    .label("Bỏ chọn")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.clear_bulk_selection(cx);
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Button::new("bulk-check-upd")
                                                    .primary()
                                                    .xsmall()
                                                    .icon(IconName::RefreshCw)
                                                    .label("Check update")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.check_selected_bulk_games(window, cx);
                                                    })),
                                            )
                                            .child(
                                                Button::new("bulk-play-playing")
                                                    .outline()
                                                    .xsmall()
                                                    .label("Đang chơi")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.bulk_apply_play_status(
                                                            PlayStatus::Playing,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("bulk-play-done")
                                                    .outline()
                                                    .xsmall()
                                                    .label("Hoàn thành")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.bulk_apply_play_status(
                                                            PlayStatus::Completed,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("bulk-track-off")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::EyeOff)
                                                    .label("Tắt theo dõi")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.bulk_apply_track_updates(
                                                            false, window, cx,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new("bulk-track-on")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::Eye)
                                                    .label("Bật theo dõi")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.bulk_apply_track_updates(
                                                            true, window, cx,
                                                        );
                                                    })),
                                            )
                                            .children(
                                                self.data
                                                    .custom_collections
                                                    .iter()
                                                    .take(3)
                                                    .cloned()
                                                    .enumerate()
                                                    .map(|(i, tag)| {
                                                        let t_click = tag.clone();
                                                        Button::new(SharedString::from(format!(
                                                            "bulk-tag-{i}"
                                                        )))
                                                        .outline()
                                                        .xsmall()
                                                        .label(format!("+#{tag}"))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.bulk_apply_tag(
                                                                    &t_click, window, cx,
                                                                );
                                                            },
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                Button::new("bulk-deep-uninstall")
                                                    .danger()
                                                    .xsmall()
                                                    .icon(IconName::TriangleAlert)
                                                    .label("Gỡ sâu...")
                                                    .tooltip(
                                                        "Quét & gỡ cài đặt sâu lần lượt các game đã chọn (kèm AppData, Save, Shortcut, Registry)",
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.open_bulk_deep_uninstall(window, cx);
                                                    })),
                                            ),
                                    ),
                            )
                        })
                        .child(if total_shown == 0 {
                            self.render_empty_library_state(cx)
                        } else if group_by_drive {
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    div()
                                        .id("games-grouped-scroll")
                                        .size_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&self.library_scroll)
                                        .px_4()
                                        .py_2()
                                        .flex()
                                        .flex_col()
                                        .gap_3()
                                        .children(groups.into_iter().map(|grp| {
                                            self.render_drive_group_section(
                                                grp,
                                                total_lib_size,
                                                list_pane_w,
                                                cx,
                                            )
                                        })),
                                )
                                .vertical_scrollbar(&self.library_scroll)
                                .into_any_element()
                        } else if view_mode == ViewMode::Table {
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    div()
                                        .id("games-scroll-table")
                                        .size_full()
                                        .overflow_scroll()
                                        .track_scroll(&self.library_scroll)
                                        .px_4()
                                        .py_2()
                                        .child(self.render_games_table_view(games, true, cx)),
                                )
                                .vertical_scrollbar(&self.library_scroll)
                                .horizontal_scrollbar(&self.library_scroll)
                                .into_any_element()
                        } else if view_mode == ViewMode::Grid {
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    div()
                                        .id("games-scroll-grid")
                                        .size_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&self.library_scroll)
                                        .px_4()
                                        .py_2()
                                        .child({
                                            let (card_w, _) =
                                                Self::fluid_grid_metrics(list_pane_w);
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .gap(px(14.))
                                                .children(games.into_iter().map(|g| {
                                                    let is_selected =
                                                        self.selected_game_id.as_deref()
                                                            == Some(g.id.as_str());
                                                    self.render_game_grid_card(
                                                        &g,
                                                        is_selected,
                                                        true,
                                                        card_w,
                                                        cx,
                                                    )
                                                }))
                                        }),
                                )
                                .vertical_scrollbar(&self.library_scroll)
                                .into_any_element()
                        } else {
                            // Virtualized uniform_list: renders ONLY visible rows so 500+ games scroll at full speed!
                            let list_games = games;
                            let count = list_games.len();
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    uniform_list(
                                        "games-virtual-list",
                                        count,
                                        cx.processor(
                                            move |this,
                                                  range: std::ops::Range<usize>,
                                                  _window,
                                                  cx| {
                                                range
                                                    .map(|ix| {
                                                        let g = &list_games[ix];
                                                        let is_selected =
                                                            this.selected_game_id.as_deref()
                                                                == Some(g.id.as_str());
                                                        div().w_full().pb_1().child(
                                                            this.render_game_row(
                                                                g,
                                                                is_selected,
                                                                true,
                                                                list_pane_w,
                                                                cx,
                                                            ),
                                                        )
                                                    })
                                                    .collect::<Vec<_>>()
                                            },
                                        ),
                                    )
                                    .size_full()
                                    .px_4()
                                    .py_2()
                                    .track_scroll(&self.library_list_scroll),
                                )
                                .vertical_scrollbar(&self.library_list_scroll)
                                .into_any_element()
                        }),
                )
            })
            .when(show_inspector && !single_pane_inspector, |el| {
                // Draggable Split Pane Divider Handle (#8 — ultra-clean subtle pill)
                el.child(
                    div()
                        .id("inspector-resize-handle")
                        .w(px(6.))
                        .h_full()
                        .flex_shrink_0()
                        .cursor_col_resize()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if self.is_resizing_inspector {
                            cx.theme().primary.opacity(0.18)
                        } else {
                            hsla(0., 0., 0., 0.)
                        })
                        .hover(|s| s.bg(cx.theme().primary.opacity(0.14)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.is_resizing_inspector = true;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(2.))
                                .h(px(28.))
                                .rounded_full()
                                .bg(if self.is_resizing_inspector {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground.opacity(0.28)
                                }),
                        ),
                )
            })
            .when(show_inspector, |el| {
                let game = selected.unwrap();
                let ambient_accent = game
                    .banner_path
                    .as_deref()
                    .or(game.cover_path.as_deref())
                    .and_then(themes::extract_dominant_accent);
                el.child(
                    // Right Floating FM27 Studio Tonal Inspector Card (Zero 1px borders, soft elevation)
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .when(single_pane_inspector, |p| p.flex_1().min_w_0())
                        .when(!single_pane_inspector, |p| {
                            p.w(px(inspector_width))
                                .flex_shrink_0()
                                .py_2()
                                .pr_3()
                        })
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .when(!single_pane_inspector, |c| {
                                    c.rounded_2xl()
                                        .bg(themes::surface_well(self.data.dark_mode, cx.theme()))
                                        .overflow_hidden()
                                })
                                .when(single_pane_inspector, |c| c.bg(cx.theme().background))
                                .when_some(ambient_accent, |c, accent| {
                                    // Ambient color bleed radiating down from the selected game's banner
                                    let peak_alpha = if self.data.dark_mode { 0.16 } else { 0.11 };
                                    c.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .right_0()
                                            .h(px(260.))
                                            .bg(linear_gradient(
                                                180.,
                                                linear_color_stop(accent.opacity(peak_alpha), 0.0),
                                                linear_color_stop(accent.opacity(0.0), 1.0),
                                            )),
                                    )
                                })
                                .child(self.render_game_inspector(
                                    &game,
                                    single_pane_inspector,
                                    window,
                                    cx,
                                )),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_drive_group_section(
        &self,
        group: DriveGroup,
        total_lib_size: u64,
        pane_w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapsed = self.collapsed_drives.contains(&group.drive);
        let drive_for_click = group.drive.clone();
        let disk_info = self.drive_stats.get(&group.drive).copied();
        let share_pct = if total_lib_size > 0 {
            (group.total_size as f32 / total_lib_size as f32) * 100.0
        } else {
            0.0
        };
        let view_mode = self.data.view_mode;

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                // Collapsible Drive Header Bar with real Windows disk space info
                div()
                    .id(SharedString::from(format!("drv-hdr-{}", group.drive)))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(cx.theme().secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_drive_collapsed(&drive_for_click, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Icon::new(if collapsed {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            )
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(format!("Ổ đĩa {}", group.drive)),
                            )
                            .child(
                                Tag::secondary()
                                    .small()
                                    .child(format!("{} game", group.games.len())),
                            )
                            .when(group.updates_count > 0, |el| {
                                el.child(
                                    Tag::warning()
                                        .small()
                                        .child(format!("{} bản mới", group.updates_count)),
                                )
                            }),
                    )
                    .when_some(disk_info, |el, disk| {
                        let used_pct = disk.used_percent();
                        let bar_color = disk_usage_color(used_pct, cx);
                        let summary = if group.total_size > 0 {
                            format!(
                                "Game: {} • Còn trống {} / {}",
                                format_bytes(group.total_size),
                                format_bytes(disk.free_bytes),
                                format_bytes(disk.total_bytes)
                            )
                        } else {
                            format!(
                                "Còn trống {} / {}",
                                format_bytes(disk.free_bytes),
                                format_bytes(disk.total_bytes)
                            )
                        };
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(summary),
                                )
                                .child(
                                    div().w(px(84.)).flex_shrink_0().child(
                                        Progress::new(SharedString::from(format!(
                                            "drv-disk-bar-{}",
                                            group.drive
                                        )))
                                        .xsmall()
                                        .color(bar_color)
                                        .value(used_pct),
                                    ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(bar_color)
                                        .flex_shrink_0()
                                        .child(format!("{}%", used_pct.round() as u32)),
                                ),
                        )
                    })
                    .when(disk_info.is_none() && group.total_size > 0, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format_bytes(group.total_size)),
                                )
                                .child(
                                    div().w(px(72.)).child(
                                        Progress::new(SharedString::from(format!(
                                            "drv-bar-{}",
                                            group.drive
                                        )))
                                        .xsmall()
                                        .color(cx.theme().primary)
                                        .value(share_pct),
                                    ),
                                ),
                        )
                    }),
            )
            .when(!collapsed, |el| match view_mode {
                ViewMode::Table => el.child(
                    div()
                        .id(SharedString::from(format!("drv-tbl-x-{}", group.drive)))
                        .w_full()
                        .pl_1()
                        .overflow_x_scrollbar()
                        .child(self.render_games_table_view(group.games, false, cx)),
                ),
                ViewMode::Grid => {
                    // Group cards sit inside an extra 4px left inset + section padding
                    let (card_w, _) = Self::fluid_grid_metrics((pane_w - 8.0).max(320.0));
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(14.))
                            .pl_1()
                            .children(group.games.into_iter().map(|g| {
                                let is_selected =
                                    self.selected_game_id.as_deref() == Some(g.id.as_str());
                                self.render_game_grid_card(&g, is_selected, false, card_w, cx)
                            })),
                    )
                }
                ViewMode::List => el.child(
                    div().flex().flex_col().gap_1().pl_1().children(
                        group.games.into_iter().map(|g| {
                            let is_selected =
                                self.selected_game_id.as_deref() == Some(g.id.as_str());
                            self.render_game_row(&g, is_selected, false, pane_w, cx)
                        }),
                    ),
                ),
            })
            .into_any_element()
    }

    fn render_empty_library_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let no_folders = self.data.scan_folders.is_empty();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .p_8()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(48.))
                    .rounded_xl()
                    .bg(cx.theme().secondary)
                    .child(Icon::new(IconName::FolderOpen)),
            )
            .child(div().text_base().font_semibold().child(if no_folders {
                "Chưa có thư mục game nào"
            } else if self.active_tab == ActiveTab::Updates {
                "Chưa có bản cập nhật mới nào"
            } else {
                "Không có game nào khớp bộ lọc"
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(if no_folders {
                        "Thêm các thư mục chứa game trên nhiều ổ đĩa (D:\\Games, E:\\Indie...) để quét siêu tốc."
                    } else if self.active_tab == ActiveTab::Updates {
                        "Bấm \"Kiểm tra cập nhật\" ở góc trên để so sánh version với các trang web nguồn."
                    } else {
                        "Thử xóa từ khóa tìm kiếm hoặc đổi bộ lọc ổ đĩa / trạng thái."
                    }),
            )
            .when(no_folders, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("empty-pick-folder")
                                .primary()
                                .icon(IconName::Plus)
                                .label("Chọn thư mục game...")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_folder_native(window, cx);
                                })),
                        )
                        .child(
                            Button::new("empty-add-sites")
                                .outline()
                                .icon(IconName::Globe)
                                .label("Thêm trang web nguồn")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = ActiveTab::Sites;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_game_row(
        &self,
        game: &GameEntry,
        is_selected: bool,
        show_drive_tag: bool,
        pane_w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game_id = game.id.clone();
        let game_id_bulk = game.id.clone();
        let game_id_ver = game.id.clone();
        let game_id_check = game.id.clone();
        let game_id_fav = game.id.clone();
        let game_id_play = game.id.clone();
        let game_id_sync = game.id.clone();
        let game_id_skip = game.id.clone();
        let is_bulk = self.selected_bulk_ids.contains(&game.id);
        let is_running = self.running_game_id.as_deref() == Some(game.id.as_str());
        let has_exe = game.executable.is_some();
        let is_fav = game.favorite;
        let entity = cx.entity();
        let game_ctx = game.clone();
        let play_status = game.play_status;
        let in_updates_tab = self.active_tab == ActiveTab::Updates;
        let show_meta_cols = pane_w >= 520.0;
        let playtime_label = if game.playtime_seconds > 0 {
            Some(format_playtime(game.playtime_seconds))
        } else {
            None
        };
        let local_ver_raw = game
            .effective_version()
            .unwrap_or("Chưa rõ ver")
            .to_string();
        let local_ver = compact_version_short(&local_ver_raw);
        let remote_ver = game
            .remote
            .as_ref()
            .and_then(|r| r.latest_version.clone())
            .map(|v| compact_version_short(&v));
        let link_count = game
            .remote
            .as_ref()
            .map(|r| r.download_links.len())
            .unwrap_or(0);
        let size_label = game.size_bytes.map(format_bytes);
        let date_label = game
            .installed_at
            .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y").to_string());

        let special_tags = collect_special_auto_badges(&game.tags);
        let show_bulk_box = self.bulk_select_mode || !self.selected_bulk_ids.is_empty();
        let row_group = SharedString::from(format!("row-grp-{}", game.id));

        // 2nd line tail
        let mut sub_tail: Vec<String> = Vec::new();
        if in_updates_tab {
            // Triage context: web source + web post date (+ store date when known)
            if let Some(r) = game.remote.as_ref() {
                if !r.site_name.trim().is_empty() {
                    sub_tail.push(r.site_name.clone());
                }
                if let Some(d) = r.effective_web_date() {
                    sub_tail.push(format!(
                        "Web {}",
                        d.with_timezone(&Local).format("%d/%m/%Y")
                    ));
                }
            }
            if let Some(off) = game.official_update.as_ref() {
                sub_tail.push(format!(
                    "Store {}",
                    off.updated_at.with_timezone(&Local).format("%d/%m/%Y")
                ));
            }
        } else {
            if !show_meta_cols {
                if let Some(sz) = size_label.clone() {
                    sub_tail.push(sz);
                }
                if show_drive_tag {
                    sub_tail.push(format!("Ổ {}", game.drive));
                }
            }
            if let Some(pt) = playtime_label {
                sub_tail.push(pt);
            } else if let Some(d) = date_label {
                sub_tail.push(d);
            }
            if link_count > 0 && remote_ver.is_none() {
                sub_tail.push(format!("{link_count} link"));
            }
        }
        let sub_tail_str = sub_tail.join(" • ");
        let show_triage_actions = in_updates_tab
            && remote_ver.is_some()
            && matches!(
                game.status,
                UpdateStatus::UpdateAvailable | UpdateStatus::NeedsReview
            );
        let overlay_bg = cx.theme().background.blend(cx.theme().list_hover);

        div()
            .id(SharedString::from(format!("row-{}", game.id)))
            .group(row_group.clone())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .overflow_hidden()
            .px_3()
            .py_2()
            .gap_3()
            .rounded_xl()
            .cursor_pointer()
            .when(is_selected, |el| el.bg(themes::accent_soft(cx.theme())))
            .when(!is_selected, |el| {
                el.bg(cx.theme().group_box)
                    .hover(|s| s.bg(themes::surface_card_hover(self.data.dark_mode, cx.theme())))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_game(game_id.clone(), window, cx);
            }))
            .when(show_bulk_box, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Checkbox::new(SharedString::from(format!("bulk-row-{}", game.id)))
                                .checked(is_bulk)
                                .tooltip("Chọn hàng loạt")
                                .on_change(cx.listener(move |this, _, _, cx| {
                                    this.toggle_bulk_select(&game_id_bulk, cx);
                                })),
                        ),
                )
            })
            .child(render_game_mini_banner(game, 60.0, 34.0, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_0p5()
                    .child(
                        // Line 1: title + badges glued right after the name
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .child(game.display_name().to_string()),
                            )
                            .when(is_fav, |el| {
                                el.child(
                                    Icon::new(IconName::StarFill)
                                        .xsmall()
                                        .text_color(cx.theme().warning),
                                )
                            })
                            .when(is_running, |el| {
                                el.child(div().flex_shrink_0().child(render_running_badge(
                                    &format!("row-run-{}", game.id),
                                    cx,
                                )))
                            })
                            .children(special_tags.into_iter().map(|(short, bg, fg)| {
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(bg)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(short)
                            }))
                            .when(play_status != PlayStatus::None, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(render_play_status_tag(play_status)),
                                )
                            }),
                    )
                    .child(
                        // Line 2: version (double-click to edit) → remote • tail
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .overflow_hidden()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                div()
                                    .id(SharedString::from(format!("row-ver-{}", game.id)))
                                    .flex_shrink_0()
                                    .max_w(px(150.))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .truncate()
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(cx.theme().foreground))
                                    .on_click(cx.listener(
                                        move |this, ev: &ClickEvent, window, cx| {
                                            if ev.click_count() >= 2 {
                                                cx.stop_propagation();
                                                this.open_quick_version_edit(
                                                    game_id_ver.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .child(local_ver),
                            )
                            .when_some(remote_ver.clone(), |el, rv| {
                                el.child(div().flex_shrink_0().child("→")).child(
                                    div()
                                        .flex_shrink_0()
                                        .max_w(px(150.))
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .font_semibold()
                                        .truncate()
                                        .text_color(if matches!(
                                            game.status,
                                            UpdateStatus::UpdateAvailable
                                        ) {
                                            cx.theme().warning
                                        } else {
                                            cx.theme().primary
                                        })
                                        .child(rv),
                                )
                            })
                            .when(!sub_tail_str.is_empty(), |el| {
                                el.child(div().flex_shrink_0().child("•")).child(
                                    div().flex_1().min_w_0().truncate().child(sub_tail_str),
                                )
                            }),
                    ),
            )
            .when(show_triage_actions, |el| {
                // Updates Triage quick actions (always visible in the Updates tab)
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new(SharedString::from(format!("upd-done-{}", game.id)))
                                .outline()
                                .xsmall()
                                .icon(IconName::Check)
                                .label("Đã cập nhật")
                                .tooltip("Đồng bộ version máy bằng bản Web")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.sync_local_version_to_web(&game_id_sync, window, cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("upd-skip-{}", game.id)))
                                .ghost()
                                .xsmall()
                                .label("Bỏ qua")
                                .tooltip("Bỏ qua bản cập nhật này")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.ignore_remote_version(&game_id_skip, window, cx);
                                })),
                        ),
                )
            })
            .when(show_meta_cols && !in_updates_tab, |el| {
                // Tabular metadata columns: size (right-aligned) + drive pill
                el.child(
                    div()
                        .w(px(74.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(size_label.clone().unwrap_or_else(|| "—".to_string())),
                )
                .child(
                    div()
                        .w(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .when(show_drive_tag, |c| {
                            c.child(
                                div()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(cx.theme().secondary)
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(game.drive.trim_end_matches(':').to_string()),
                            )
                        }),
                )
            })
            .child(
                // Fixed-width status column (never shifts)
                div()
                    .w(px(78.))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(render_quiet_row_status(&game.id, &game.status, cx)),
            )
            .child(
                // Hover Quick-Action overlay pill (absolute → zero layout shift)
                div()
                    .absolute()
                    .right_2()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .invisible()
                    .group_hover(row_group.clone(), |s| s.visible())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_lg()
                            .bg(overlay_bg)
                            .border_1()
                            .border_color(themes::card_hairline_border(self.data.dark_mode))
                            .shadow_sm()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .when(has_exe, |el| {
                                el.child(
                                    Button::new(SharedString::from(format!(
                                        "play-row-{}",
                                        game.id
                                    )))
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .tooltip("Chơi ngay")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.launch_game(game_id_play.clone(), window, cx);
                                    })),
                                )
                            })
                            .child(
                                Button::new(SharedString::from(format!("fav-row-{}", game.id)))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(if is_fav {
                                            IconName::StarFill
                                        } else {
                                            IconName::Star
                                        })
                                        .text_color(if is_fav {
                                            cx.theme().warning
                                        } else {
                                            cx.theme().muted_foreground
                                        }),
                                    )
                                    .tooltip(if is_fav {
                                        "Bỏ yêu thích"
                                    } else {
                                        "Thêm vào yêu thích"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_favorite(&game_id_fav, cx);
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("chk-{}", game.id)))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RotateCw)
                                    .tooltip("Kiểm tra bản mới cho game này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.check_single_game(
                                            game_id_check.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .context_menu(move |menu, _, _| {
                build_game_context_menu(menu, entity.clone(), game_ctx.clone(), is_bulk)
            })
            .into_any_element()
    }

    /// Fluid poster-wall geometry derived from the list pane width:
    /// returns `(card_w, poster_h)` so the grid fills 100% of the pane (no dead right strip).
    fn fluid_grid_metrics(pane_w: f32) -> (f32, f32) {
        let gap = 14.0_f32;
        // Account for sheet outer padding (10px), scroll container px_3 (24px), scrollbar gutter (14px)
        let avail = (pane_w - 50.0).max(280.0);
        let cols = (((avail + gap) / (164.0 + gap)).floor() as usize).clamp(2, 7);
        let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32)
            .floor()
            .max(142.0);
        let poster_h = (card_w * 1.42).round();
        (card_w, poster_h)
    }

    fn render_game_grid_card(
        &self,
        game: &GameEntry,
        is_selected: bool,
        show_drive_tag: bool,
        card_w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game_id = game.id.clone();
        let game_id_fav = game.id.clone();
        let game_id_play = game.id.clone();
        let is_bulk = self.selected_bulk_ids.contains(&game.id);
        let entity = cx.entity();
        let game_ctx = game.clone();
        let is_running = self.running_game_id.as_deref() == Some(game.id.as_str());
        let is_fav = game.favorite;
        let has_exe = game.executable.is_some();
        let play_status = game.play_status;
        let poster_h = (card_w * 1.42).round();
        let cover = game.cover_path.clone();
        let banner = game.banner_path.clone();
        let local_ver = compact_version_short(game.effective_version().unwrap_or("Chưa rõ ver"));
        let has_update = matches!(game.status, UpdateStatus::UpdateAvailable);
        let remote_ver = game
            .remote
            .as_ref()
            .and_then(|r| r.latest_version.as_deref())
            .map(compact_version_short);
        let size_label = game.size_bytes.map(format_bytes);
        let playtime_label = if game.playtime_seconds > 0 {
            Some(format_playtime(game.playtime_seconds))
        } else {
            None
        };
        let special_tags = collect_special_auto_badges(&game.tags);
        let (accent, _) = monogram_palette(game.display_name());
        let card_grp = SharedString::from(format!("card-grp-{}", game.id));
        let slate = if self.data.dark_mode {
            hsla(0.61, 0.24, 0.09, 1.0)
        } else {
            hsla(0.61, 0.22, 0.16, 1.0)
        };

        // Dark translucent pill — readable on ANY artwork (bright posters included)
        let poster_pill = |label: SharedString, dot: Hsla| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(20.))
                .px_1p5()
                .rounded_full()
                .bg(hsla(0., 0., 0.06, 0.82))
                .border_1()
                .border_color(hsla(0., 0., 1., 0.14))
                .text_xs()
                .font_semibold()
                .text_color(hsla(0., 0., 0.97, 1.0))
                .child(div().size(px(6.)).rounded_full().bg(dot))
                .child(label)
        };

        let status_pill: Option<AnyElement> = if is_running {
            Some(poster_pill("Đang chơi".into(), cx.theme().success).into_any_element())
        } else {
            match &game.status {
                UpdateStatus::UpdateAvailable => {
                    Some(poster_pill("Bản mới".into(), cx.theme().warning).into_any_element())
                }
                UpdateStatus::NeedsReview => {
                    Some(poster_pill("Đối chiếu".into(), cx.theme().info).into_any_element())
                }
                UpdateStatus::UpToDate => {
                    Some(poster_pill("Mới nhất".into(), cx.theme().success).into_any_element())
                }
                UpdateStatus::Checking => Some(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .rounded_full()
                        .bg(hsla(0., 0., 0.06, 0.82))
                        .child(Spinner::new().xsmall().color(cx.theme().info))
                        .into_any_element(),
                ),
                _ => None,
            }
        };

        let artwork: AnyElement = if let Some(cover_path) = cover {
            // Real vertical poster: vivid artwork + light bottom-only scrim (55% → 100%)
            div()
                .size_full()
                .relative()
                .child(img(cover_path).size_full().object_fit(ObjectFit::Cover))
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(hsla(0., 0., 0., 0.0), 0.55),
                        linear_color_stop(hsla(0., 0., 0., 0.55), 1.0),
                    )),
                )
                .into_any_element()
        } else if let Some(banner_path) = banner {
            // Wide banner on the top half, melting into a deep accent-tinted slate
            let banner_h = (poster_h * 0.5).round();
            div()
                .size_full()
                .relative()
                .bg(slate)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(accent.opacity(0.0), 0.35),
                            linear_color_stop(accent.opacity(0.22), 1.0),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(banner_h))
                        .overflow_hidden()
                        .child(img(banner_path).size_full().object_fit(ObjectFit::Cover)),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(banner_h * 0.45))
                        .h(px(banner_h * 0.56))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(slate.opacity(0.0), 0.0),
                            linear_color_stop(slate, 1.0),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(poster_h - banner_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .rounded_xl()
                                .shadow_lg()
                                .child(render_game_logo(game, 44.0, cx)),
                        ),
                )
                .into_any_element()
        } else {
            // Icon/text only: deep slate + soft 16% accent glow + centered 56×56 icon.
            // The game name is NOT repeated here (it lives once in the footer).
            div()
                .size_full()
                .relative()
                .bg(slate)
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(accent.opacity(0.16), 0.0),
                        linear_color_stop(accent.opacity(0.0), 0.75),
                    )),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .rounded_xl()
                                .shadow_lg()
                                .child(render_game_logo(game, 56.0, cx)),
                        ),
                )
                .into_any_element()
        };

        div()
            .id(SharedString::from(format!("card-{}", game.id)))
            .group(card_grp.clone())
            .flex()
            .flex_col()
            .w(px(card_w))
            .flex_shrink_0()
            .rounded_2xl()
            .overflow_hidden()
            .cursor_pointer()
            .when(is_selected, |el| {
                el.bg(themes::accent_soft(cx.theme())).shadow_md()
            })
            .when(!is_selected, |el| {
                el.bg(cx.theme().group_box)
                    .shadow_xs()
                    .hover(|s| {
                        s.bg(themes::surface_card_hover(self.data.dark_mode, cx.theme()))
                            .shadow_sm()
                    })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_game(game_id.clone(), window, cx);
            }))
            .child(
                div()
                    .relative()
                    .w(px(card_w))
                    .h(px(poster_h))
                    .overflow_hidden()
                    .bg(slate)
                    .child(artwork)
                    .child(
                        // Top overlay: status pill (left) + favorite (right, only if fav or hover)
                        div()
                            .absolute()
                            .top_2()
                            .left_2()
                            .right_2()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap_1()
                            .child(status_pill.unwrap_or_else(|| div().into_any_element()))
                            .child(
                                div()
                                    .rounded_full()
                                    .bg(hsla(0., 0., 0.06, 0.72))
                                    .when(!is_fav, |d| {
                                        d.invisible().group_hover(card_grp.clone(), |s| s.visible())
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "fav-card-{}",
                                            game.id
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(
                                            Icon::new(if is_fav {
                                                IconName::StarFill
                                            } else {
                                                IconName::Star
                                            })
                                            .text_color(if is_fav {
                                                cx.theme().warning
                                            } else {
                                                hsla(0., 0., 0.95, 0.95)
                                            }),
                                        )
                                        .tooltip(if is_fav {
                                            "Bỏ yêu thích"
                                        } else {
                                            "Thêm vào yêu thích"
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_favorite(&game_id_fav, cx);
                                        })),
                                    ),
                            ),
                    )
                    .when(play_status != PlayStatus::None || playtime_label.is_some(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_2()
                                .left_2()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .when(play_status != PlayStatus::None, |b| {
                                    b.child(render_play_status_tag(play_status))
                                })
                                .when_some(playtime_label.clone(), |b, pt| {
                                    b.child(
                                        div()
                                            .px_1p5()
                                            .h(px(20.))
                                            .flex()
                                            .items_center()
                                            .rounded_full()
                                            .bg(hsla(0., 0., 0.06, 0.82))
                                            .border_1()
                                            .border_color(hsla(0., 0., 1., 0.14))
                                            .text_xs()
                                            .font_medium()
                                            .text_color(hsla(0., 0., 0.96, 1.0))
                                            .child(pt),
                                    )
                                }),
                        )
                    })
                    .when(has_exe, |el| {
                        // Round ▶ quick-play button (bottom-right, on hover)
                        el.child(
                            div()
                                .absolute()
                                .bottom_2()
                                .right_2()
                                .invisible()
                                .group_hover(card_grp.clone(), |s| s.visible())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "play-card-{}",
                                        game.id
                                    )))
                                    .primary()
                                    .small()
                                    .rounded(px(999.))
                                    .icon(IconName::Play)
                                    .tooltip("Chơi ngay")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.launch_game(game_id_play.clone(), window, cx);
                                    })),
                                ),
                        )
                    }),
            )
            .child(
                // Ultra-compact 2-line footer
                div()
                    .flex()
                    .flex_col()
                    .px_2p5()
                    .py_2()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child(game.display_name().to_string()),
                            )
                            .children(special_tags.into_iter().take(1).map(|(short, bg, fg)| {
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(bg)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(short)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(11.))
                            .text_color(cx.theme().muted_foreground)
                            .child(match (has_update, remote_ver) {
                                (true, Some(rv)) => div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(cx.theme().warning)
                                    .font_medium()
                                    .child(format!("{local_ver} → {rv}")),
                                _ => div().min_w_0().truncate().child(local_ver),
                            })
                            .child({
                                let mut right: Vec<String> = Vec::new();
                                if let Some(sz) = size_label {
                                    right.push(sz);
                                }
                                if show_drive_tag {
                                    right.push(game.drive.trim_end_matches(':').to_string());
                                }
                                div()
                                    .flex_shrink_0()
                                    .font_medium()
                                    .child(right.join(" · "))
                            }),
                    ),
            )
            .context_menu(move |menu, _, _| {
                build_game_context_menu(menu, entity.clone(), game_ctx.clone(), is_bulk)
            })
            .into_any_element()
    }

    fn render_game_inspector(
        &self,
        game: &GameEntry,
        single_pane: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game_id_play = game.id.clone();
        let game_id_fav = game.id.clone();
        let game_id_check = game.id.clone();
        let is_running = self.running_game_id.as_deref() == Some(game.id.as_str());
        let is_fav = game.favorite;
        let banner_valid = game.banner_path.clone();
        let steam_appid = game.steam_appid;
        let has_exe = game.executable.is_some();
        let folder_str = game.path.to_string_lossy().to_string();
        let size_label = game.size_bytes.map(format_bytes);
        let install_label = game
            .installed_at
            .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string());

        div()
            .id("inspector-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p_3()
            .gap_3()
            .overflow_y_scrollbar()
            .when(single_pane, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            Button::new("insp-back-list")
                                .ghost()
                                .xsmall()
                                .icon(IconName::ArrowLeft)
                                .label("Quay lại danh sách")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.inspector_open = false;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                // Animated entrance container keyed per selected game
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        // Hero Banner (with floating Play CTA & Close) or Classic Bento Header
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(if let Some(banner_path) = banner_valid {
                                let fav_id = game_id_fav.clone();
                                let play_id = game_id_play.clone();
                                let art_id = game.id.clone();
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(144.))
                                    .rounded_xl()
                                    .overflow_hidden()
                                    .shadow_sm()
                                    .bg(cx.theme().group_box)
                                    .child(
                                        img(banner_path)
                                            .size_full()
                                            .object_fit(ObjectFit::Cover),
                                    )
                                    .child(
                                        // Smooth dark scrim so title & floating Play button pop cleanly
                                        div().absolute().inset_0().bg(linear_gradient(
                                            180.,
                                            linear_color_stop(hsla(0., 0., 0., 0.16), 0.0),
                                            linear_color_stop(hsla(0., 0., 0., 0.86), 1.0),
                                        )),
                                    )
                                    .child(
                                        // Top overlay: status pill left, art picker + star + close right
                                        div()
                                            .absolute()
                                            .top_2()
                                            .left_2p5()
                                            .right_2()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(if is_running {
                                                render_running_badge(
                                                    &format!("insp-run-{}", game.id),
                                                    cx,
                                                )
                                            } else {
                                                render_status_badge(
                                                    &format!("insp-{}", game.id),
                                                    &game.status,
                                                    cx,
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .rounded_full()
                                                            .bg(hsla(0., 0., 0., 0.45))
                                                            .child(
                                                                Button::new("insp-art-banner")
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(
                                                                        Icon::new(IconName::Palette)
                                                                            .text_color(hsla(
                                                                                0., 0., 0.94, 0.92,
                                                                            )),
                                                                    )
                                                                    .tooltip(
                                                                        "Đổi ảnh bìa / Chọn lại game Steam chuẩn",
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.open_steam_picker(
                                                                                art_id.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .rounded_full()
                                                            .bg(hsla(0., 0., 0., 0.45))
                                                            .child(
                                                                Button::new("insp-fav-banner")
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(
                                                                        Icon::new(if is_fav {
                                                                            IconName::StarFill
                                                                        } else {
                                                                            IconName::Star
                                                                        })
                                                                        .text_color(if is_fav {
                                                                            cx.theme().warning
                                                                        } else {
                                                                            hsla(0., 0., 0.94, 0.9)
                                                                        }),
                                                                    )
                                                                    .tooltip(if is_fav {
                                                                        "Bỏ yêu thích"
                                                                    } else {
                                                                        "Thêm vào yêu thích"
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.toggle_favorite(
                                                                                &fav_id, cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .rounded_full()
                                                            .bg(hsla(0., 0., 0., 0.45))
                                                            .child(
                                                                Button::new("insp-close-btn")
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(
                                                                        Icon::new(IconName::Close)
                                                                            .text_color(hsla(
                                                                                0., 0., 0.94, 0.9,
                                                                            )),
                                                                    )
                                                                    .tooltip("Đóng bảng chi tiết")
                                                                    .on_click(cx.listener(
                                                                        |this, _, _, cx| {
                                                                            this.inspector_open =
                                                                                false;
                                                                            cx.notify();
                                                                        },
                                                                    )),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        // Bottom overlay: title + meta left, floating terracotta Play button right!
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .right_0()
                                            .p_3()
                                            .flex()
                                            .flex_row()
                                            .items_end()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_bold()
                                                            .text_color(hsla(0., 0., 0.99, 1.0))
                                                            .truncate()
                                                            .child(game.display_name().to_string()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(hsla(0., 0., 0.88, 0.9))
                                                            .truncate()
                                                            .child(format!(
                                                                "Ổ {}{}{}",
                                                                game.drive,
                                                                size_label
                                                                    .as_deref()
                                                                    .map(|s| format!(" • {s}"))
                                                                    .unwrap_or_default(),
                                                                install_label
                                                                    .as_deref()
                                                                    .map(|d| format!(" • {d}"))
                                                                    .unwrap_or_default()
                                                            )),
                                                    ),
                                            )
                                            .when(has_exe, |el| {
                                                el.child(
                                                    Button::new("insp-play")
                                                        .primary()
                                                        .small()
                                                        .icon(IconName::Play)
                                                        .loading(is_running)
                                                        .tooltip(
                                                            "Chơi game & tự động tính giờ chơi (Enter)",
                                                        )
                                                        .label(if is_running {
                                                            "Đang chơi"
                                                        } else {
                                                            "Chơi"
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
                                                )
                                            }),
                                    )
                                    .into_any_element()
                            } else {
                                let fav_id = game_id_fav.clone();
                                let play_id = game_id_play.clone();
                                let art_id = game.id.clone();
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
                                            .items_start()
                                            .gap_2p5()
                                            .child(render_game_logo(game, 48.0, cx))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_bold()
                                                            .truncate()
                                                            .child(game.display_name().to_string()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .truncate()
                                                            .child(format!(
                                                                "Ổ {}{}",
                                                                game.drive,
                                                                size_label
                                                                    .as_deref()
                                                                    .map(|s| format!(" • {s}"))
                                                                    .unwrap_or_default()
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_0p5()
                                                    .flex_shrink_0()
                                                    .child(
                                                        Button::new("insp-art-classic")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(
                                                                Icon::new(IconName::Palette)
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    ),
                                                            )
                                                            .tooltip(
                                                                "Đổi ảnh bìa / Chọn lại game Steam chuẩn",
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.open_steam_picker(
                                                                        art_id.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("insp-fav-classic")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(
                                                                Icon::new(if is_fav {
                                                                    IconName::StarFill
                                                                } else {
                                                                    IconName::Star
                                                                })
                                                                .text_color(if is_fav {
                                                                    cx.theme().warning
                                                                } else {
                                                                    cx.theme().muted_foreground
                                                                }),
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.toggle_favorite(
                                                                        &fav_id, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("insp-close-btn")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(IconName::Close)
                                                            .tooltip("Đóng bảng chi tiết")
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.inspector_open = false;
                                                                    cx.notify();
                                                                },
                                                            )),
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
                                            .child(if is_running {
                                                render_running_badge(
                                                    &format!("insp-run-{}", game.id),
                                                    cx,
                                                )
                                            } else {
                                                render_status_badge(
                                                    &format!("insp-{}", game.id),
                                                    &game.status,
                                                    cx,
                                                )
                                            })
                                            .when(has_exe, |el| {
                                                el.child(
                                                    Button::new("insp-play")
                                                        .primary()
                                                        .xsmall()
                                                        .icon(IconName::Play)
                                                        .loading(is_running)
                                                        .label(if is_running {
                                                            "Đang chơi"
                                                        } else {
                                                            "Chơi"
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
                                                )
                                            }),
                                    )
                                    .into_any_element()
                            })
                            .child(
                                // Compact quick actions strip (Open Folder, Check Update, Steam/SteamDB)
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Button::new("insp-open-dir")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::FolderOpen)
                                                    .label("Thư mục")
                                                    .tooltip(folder_str.clone())
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_target(
                                                                &folder_str,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("insp-check-one")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::RefreshCw)
                                                    .loading(matches!(
                                                        game.status,
                                                        UpdateStatus::Checking
                                                    ))
                                                    .label("Check mới")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.check_single_game(
                                                                game_id_check.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child({
                                                // Overflow `⋯` menu — destructive "Gỡ sâu" isolated here
                                                let ent = cx.entity();
                                                let id_art = game.id.clone();
                                                let id_ver = game.id.clone();
                                                let id_uninst = game.id.clone();
                                                Button::new("insp-more-menu")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("⋯")
                                                    .tooltip("Thêm thao tác")
                                                    .dropdown_menu(move |menu, _, _| {
                                                        let e1 = ent.clone();
                                                        let e2 = ent.clone();
                                                        let e3 = ent.clone();
                                                        let id_art = id_art.clone();
                                                        let id_ver = id_ver.clone();
                                                        let id_uninst = id_uninst.clone();
                                                        menu.item(
                                                            PopupMenuItem::new("Đổi ảnh bìa Steam...")
                                                                .icon(IconName::Palette)
                                                                .on_click(move |_, window, cx| {
                                                                    e1.update(cx, |this, cx| {
                                                                        this.open_steam_picker(
                                                                            id_art.clone(),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    });
                                                                }),
                                                        )
                                                        .item(
                                                            PopupMenuItem::new("Sửa nhanh version...")
                                                                .icon(IconName::Settings2)
                                                                .on_click(move |_, window, cx| {
                                                                    e2.update(cx, |this, cx| {
                                                                        this.open_quick_version_edit(
                                                                            id_ver.clone(),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    });
                                                                }),
                                                        )
                                                        .separator()
                                                        .item(
                                                            PopupMenuItem::element(|_, cx| {
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_2()
                                                                    .text_color(cx.theme().danger)
                                                                    .child(
                                                                        Icon::new(
                                                                            IconName::TriangleAlert,
                                                                        )
                                                                        .xsmall(),
                                                                    )
                                                                    .child("Gỡ sâu game...")
                                                            })
                                                            .on_click(move |_, window, cx| {
                                                                e3.update(cx, |this, cx| {
                                                                    this.open_deep_uninstall(
                                                                        id_uninst.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                        )
                                                    })
                                            }),
                                    )
                                    .when_some(steam_appid, |el, appid| {
                                        let steam_url =
                                            format!("https://store.steampowered.com/app/{appid}");
                                        let steamdb_url =
                                            format!("https://steamdb.info/app/{appid}/");
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_0p5()
                                                .child(
                                                    Button::new("insp-open-steam")
                                                        .ghost()
                                                        .xsmall()
                                                        .label("Steam")
                                                        .tooltip(format!("Steam AppID {appid}"))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.open_target(
                                                                    &steam_url, window, cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("insp-open-steamdb")
                                                        .ghost()
                                                        .xsmall()
                                                        .label("DB")
                                                        .tooltip("Mở trên SteamDB")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.open_target(
                                                                    &steamdb_url,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    .child(self.render_inspector_tabs_section(game, window, cx))
                    .with_animation(
                        SharedString::from(format!("insp-fade-{}", game.id)),
                        Animation::new(Duration::from_millis(190)).with_easing(ease_out_cubic),
                        |this, delta| this.opacity(0.35 + 0.65 * delta).pt(px(6.0 * (1.0 - delta))),
                    ),
            )
            .into_any_element()
    }

    pub fn render_folders_view(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let folders = self.data.scan_folders.clone();
        let hairline = themes::card_hairline_border(self.data.dark_mode);

        // Group folders by drive (each drive gets ONE compact header + its folder rows)
        let mut by_drive: std::collections::BTreeMap<String, Vec<_>> =
            std::collections::BTreeMap::new();
        for f in &folders {
            by_drive
                .entry(Self::folder_drive_label(&f.path))
                .or_default()
                .push(f.clone());
        }
        let total_games_in_folders: usize = folders
            .iter()
            .map(|f| self.folder_game_count(&f.path))
            .sum();
        let drive_count = by_drive.len();

        let header = section_page_header(
            IconName::FolderOpen,
            cx.theme().primary,
            "Thư mục quét",
            format!(
                "{} thư mục • {} game • {} ổ đĩa",
                folders.len(),
                total_games_in_folders,
                drive_count
            ),
            Button::new("fld-rescan")
                .outline()
                .small()
                .icon(IconName::RefreshCw)
                .loading(self.is_scanning)
                .label("Quét lại")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.run_scan(window, cx);
                }))
                .into_any_element(),
            cx,
        );

        // 1-line compact "add folder" bar
        let add_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .p_2()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(hairline)
            .child(
                Button::new("btn-pick-folder-native")
                    .primary()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label("Chọn thư mục...")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pick_folder_native(window, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px_2p5()
                    .rounded_lg()
                    .bg(themes::surface_well(self.data.dark_mode, cx.theme()))
                    .child(
                        Input::new(&self.folder_path_input)
                            .appearance(false)
                            .bordered(false),
                    ),
            )
            .child(
                Button::new("btn-add-folder-manual")
                    .outline()
                    .small()
                    .icon(IconName::Plus)
                    .label("Thêm")
                    .tooltip("Thêm đường dẫn đã dán (mỗi thư mục con cấp 1 = 1 game)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_folder_from_input(window, cx);
                    })),
            );

        let groups_el: AnyElement = if folders.is_empty() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .p_8()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(hairline)
                .child(
                    Icon::new(IconName::FolderOpen)
                        .text_color(cx.theme().muted_foreground),
                )
                .child(div().text_sm().font_semibold().child("Chưa có thư mục nào"))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Bấm \"Chọn thư mục...\" để thêm thư mục chứa game trên các ổ đĩa của bạn."),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .children(by_drive.into_iter().map(|(drv, drv_folders)| {
                    let disk_info = self.drive_stats.get(&drv).copied();
                    let drv_games: usize = drv_folders
                        .iter()
                        .map(|f| self.folder_game_count(&f.path))
                        .sum();
                    let (pct, col) = disk_info
                        .map(|d| {
                            let p = d.used_percent();
                            let c = if p >= 90.0 {
                                cx.theme().danger
                            } else if p >= 80.0 {
                                cx.theme().warning
                            } else {
                                cx.theme().success
                            };
                            (p, c)
                        })
                        .unwrap_or((0.0, cx.theme().muted_foreground));

                    div()
                        .flex()
                        .flex_col()
                        .rounded_xl()
                        .overflow_hidden()
                        .bg(cx.theme().group_box)
                        .border_1()
                        .border_color(hairline)
                        .child(
                            // Drive header: `Ổ B: • 39 game • 94% đầy • Trống 232.7 GB`
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .px_3p5()
                                .pt_2p5()
                                .pb_2()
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
                                                .text_xs()
                                                .child(
                                                    Icon::new(IconName::HardDrive)
                                                        .small()
                                                        .text_color(cx.theme().muted_foreground),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_bold()
                                                        .child(format!(
                                                            "Ổ {}",
                                                            drv.trim_end_matches(':')
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!("• {drv_games} game")),
                                                )
                                                .when_some(disk_info, |r, d| {
                                                    r.child(
                                                        div()
                                                            .font_semibold()
                                                            .text_color(if pct >= 80.0 {
                                                                col
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            })
                                                            .child(format!(
                                                                "• {}% đầy",
                                                                pct.round() as u32
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .truncate()
                                                            .child(format!(
                                                                "• Trống {}",
                                                                format_bytes(d.free_bytes)
                                                            )),
                                                    )
                                                }),
                                        )
                                        .when_some(disk_info, |r, d| {
                                            r.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "Tổng {}",
                                                        format_bytes(d.total_bytes)
                                                    )),
                                            )
                                        }),
                                )
                                .when(disk_info.is_some(), |c| {
                                    c.child(
                                        div()
                                            .w_full()
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(cx.theme().secondary)
                                            .child(
                                                div()
                                                    .h_full()
                                                    .rounded_full()
                                                    .w(relative((pct / 100.0).clamp(0.0, 1.0)))
                                                    .bg(col),
                                            ),
                                    )
                                }),
                        )
                        .children(drv_folders.into_iter().map(|folder| {
                            let id_toggle = folder.id.clone();
                            let id_del = folder.id.clone();
                            let path_open = folder.path.to_string_lossy().to_string();
                            let count = self.folder_game_count(&folder.path);
                            let exists = self
                                .folder_exists
                                .get(&folder.id)
                                .copied()
                                .unwrap_or(true);
                            let path_str = folder.path.to_string_lossy().to_string();
                            let trimmed = path_str.trim_end_matches(['\\', '/']);
                            let is_drive_root = folder.path.parent().is_none()
                                || (trimmed.len() <= 2 && trimmed.ends_with(':'));
                            let is_steam_common = folder
                                .path
                                .file_name()
                                .map(|n| n.to_string_lossy().eq_ignore_ascii_case("common"))
                                .unwrap_or(false);
                            let smart_label = if is_steam_common {
                                "Steam Library (common)".to_string()
                            } else {
                                folder.label.clone()
                            };

                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .px_3p5()
                                .py_2()
                                .border_t_1()
                                .border_color(hairline)
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(28.))
                                        .flex_shrink_0()
                                        .rounded_lg()
                                        .bg(if exists {
                                            cx.theme().primary.opacity(0.12)
                                        } else {
                                            cx.theme().danger.opacity(0.12)
                                        })
                                        .child(
                                            Icon::new(if exists {
                                                IconName::FolderOpen
                                            } else {
                                                IconName::CircleAlert
                                            })
                                            .small()
                                            .text_color(if exists {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().danger
                                            }),
                                        ),
                                )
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
                                                        .text_sm()
                                                        .font_semibold()
                                                        .truncate()
                                                        .when(!folder.enabled, |d| {
                                                            d.text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                        })
                                                        .child(smart_label),
                                                )
                                                .when(is_drive_root, |r| {
                                                    r.child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_1()
                                                            .flex_shrink_0()
                                                            .px_1p5()
                                                            .rounded_full()
                                                            .bg(cx.theme().warning.opacity(0.15))
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(cx.theme().warning)
                                                            .child(
                                                                Icon::new(IconName::TriangleAlert)
                                                                    .xsmall(),
                                                            )
                                                            .child("Gốc ổ đĩa"),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px_1p5()
                                                        .rounded_full()
                                                        .bg(cx.theme().secondary)
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!("{count} game")),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_xs()
                                                .truncate()
                                                .text_color(if exists {
                                                    cx.theme().muted_foreground
                                                } else {
                                                    cx.theme().danger
                                                })
                                                .child(if exists {
                                                    path_str.clone()
                                                } else {
                                                    format!("{path_str} (Không tồn tại)")
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(
                                            Switch::new(SharedString::from(format!(
                                                "sw-dir-{}",
                                                folder.id
                                            )))
                                            .small()
                                            .checked(folder.enabled)
                                            .on_change(cx.listener(
                                                move |this, val, window, cx| {
                                                    this.toggle_scan_folder(
                                                        &id_toggle, *val, window, cx,
                                                    );
                                                },
                                            )),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "open-dir-{}",
                                                folder.id
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(
                                                Icon::new(IconName::FolderOpen)
                                                    .xsmall()
                                                    .text_color(cx.theme().foreground),
                                            )
                                            .tooltip("Mở trong Explorer")
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.open_target(&path_open, window, cx);
                                                },
                                            )),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "del-dir-{}",
                                                folder.id
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(
                                                Icon::new(IconName::Close)
                                                    .xsmall()
                                                    .text_color(cx.theme().danger),
                                            )
                                            .tooltip("Gỡ thư mục khỏi danh sách quét")
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.remove_scan_folder(&id_del, window, cx);
                                                },
                                            )),
                                        ),
                                )
                        }))
                }))
                .into_any_element()
        };

        // Compact, de-emphasised exe-version fallback toggle (bottom)
        let exe_fallback = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_2p5()
            .rounded_xl()
            .border_1()
            .border_color(hairline)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child("Dự phòng đọc version từ file .exe"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Ưu tiên: Tên thư mục → version.txt / steam_emu.ini / GOG / MicrosoftGame.Config → Unity. Chỉ bật nếu muốn đoán thêm từ .exe."),
                    ),
            )
            .child(
                Switch::new("sw-exe-fallback")
                    .small()
                    .checked(self.data.use_exe_version_fallback)
                    .on_change(cx.listener(|this, val, window, cx| {
                        this.toggle_exe_version_fallback(*val, window, cx);
                    })),
            );

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("folders-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.folders_scroll)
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
                            .child(add_bar)
                            .child(groups_el)
                            .child(exe_fallback),
                    ),
            )
            .vertical_scrollbar(&self.folders_scroll)
            .into_any_element()
    }

    pub fn render_sites_view(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sites = self.data.sites.clone();
        let test_res = self.site_test_result.clone();
        let is_editing = self.editing_site_id.is_some();
        let drawer_open = self.sites_add_drawer_open || is_editing;
        let hairline = themes::card_hairline_border(self.data.dark_mode);
        let enabled_count = sites.iter().filter(|s| s.enabled).count();

        let header = section_page_header(
            IconName::Globe,
            cx.theme().info,
            "Trang nguồn",
            format!(
                "{} trang • {} đang bật • dùng để đối chiếu version mới",
                sites.len(),
                enabled_count
            ),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("btn-export-sites-tab")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowUp)
                        .label("Xuất JSON")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.export_sites_dialog(window, cx);
                        })),
                )
                .child(
                    Button::new("btn-import-sites-tab")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowDown)
                        .label("Nhập JSON")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.import_sites_dialog(window, cx);
                        })),
                )
                .child(
                    Button::new("btn-toggle-site-drawer")
                        .when(drawer_open, |b| b.outline())
                        .when(!drawer_open, |b| b.primary())
                        .small()
                        .icon(if drawer_open {
                            IconName::Close
                        } else {
                            IconName::Plus
                        })
                        .label(if drawer_open {
                            "Đóng biểu mẫu"
                        } else {
                            "Thêm trang nguồn"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if drawer_open {
                                this.sites_add_drawer_open = false;
                                if this.editing_site_id.is_some() {
                                    this.clear_site_form(window, cx);
                                }
                            } else {
                                this.sites_add_drawer_open = true;
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
            cx,
        );

        let list_el: AnyElement = if sites.is_empty() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .p_8()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(hairline)
                .child(Icon::new(IconName::Globe).text_color(cx.theme().muted_foreground))
                .child(div().text_sm().font_semibold().child("Chưa có trang web nguồn nào"))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Bấm \"Thêm trang nguồn\" để thêm các trang tải game bạn thường dùng."),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .rounded_xl()
                .overflow_hidden()
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(hairline)
                .children(sites.into_iter().enumerate().map(|(idx, site)| {
                    let id_toggle = site.id.clone();
                    let id_edit = site.id.clone();
                    let id_del = site.id.clone();
                    let site_for_test = site.clone();
                    let open_base = site.base_url.clone();
                    let (avatar_bg, avatar_fg) = monogram_palette(&site.name);
                    let initials = game_initials(&site.name);
                    let clean_domain = site
                        .base_url
                        .trim()
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .trim_end_matches('/')
                        .to_string();
                    let is_editing_this = self.editing_site_id.as_deref() == Some(site.id.as_str());

                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3p5()
                        .py_2p5()
                        .when(idx > 0, |r| r.border_t_1().border_color(hairline))
                        .when(is_editing_this, |r| r.bg(cx.theme().primary.opacity(0.08)))
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .child(
                            // High-contrast solid avatar
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(34.))
                                .flex_shrink_0()
                                .rounded_lg()
                                .bg(avatar_bg)
                                .shadow_xs()
                                .text_xs()
                                .font_bold()
                                .text_color(avatar_fg)
                                .when(!site.enabled, |a| a.opacity(0.5))
                                .child(initials),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_sm()
                                                .font_semibold()
                                                .truncate()
                                                .child(site.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .rounded_full()
                                                .bg(cx.theme().info.opacity(0.14))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().info)
                                                .child(site.mode.label()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(clean_domain),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    Switch::new(SharedString::from(format!("sw-site-{}", site.id)))
                                        .small()
                                        .checked(site.enabled)
                                        .on_change(cx.listener(move |this, val, _, cx| {
                                            this.toggle_site(&id_toggle, *val, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "test-site-{}",
                                        site.id
                                    )))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Search)
                                    .label("Test")
                                    .tooltip("Chạy thử tìm kiếm trên nguồn này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.run_test_site(site_for_test.clone(), window, cx);
                                    })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "open-site-{}",
                                        site.id
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(IconName::ExternalLink)
                                            .xsmall()
                                            .text_color(cx.theme().foreground),
                                    )
                                    .tooltip("Mở trang web")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&open_base, window, cx);
                                    })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "edit-site-{}",
                                        site.id
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(IconName::Settings2)
                                            .xsmall()
                                            .text_color(cx.theme().foreground),
                                    )
                                    .tooltip("Sửa cấu hình")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.sites_add_drawer_open = true;
                                        this.load_site_into_form(&id_edit, window, cx);
                                    })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "del-site-{}",
                                        site.id
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(IconName::Close)
                                            .xsmall()
                                            .text_color(cx.theme().danger),
                                    )
                                    .tooltip("Xóa trang nguồn")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_site(&id_del, window, cx);
                                    })),
                                ),
                        )
                }))
                .into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("sites-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.sites_scroll)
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
                            .child(list_el)
                            .when(drawer_open, |el| {
                                el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .shadow_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div().text_sm().font_semibold().child(if is_editing {
                                    "Chỉnh sửa trang web nguồn"
                                } else {
                                    "Thêm trang web tải game mới (hỗ trợ nhiều trang, không cần đăng nhập)"
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_1()
                                    .child(
                                        Button::new("mode-wp")
                                            .xsmall()
                                            .when(
                                                self.new_site_mode == SiteMode::WordPressJson,
                                                |b| b.primary(),
                                            )
                                            .when(
                                                self.new_site_mode != SiteMode::WordPressJson,
                                                |b| b.outline(),
                                            )
                                            .label("WordPress API (Nhanh nhất)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_site_preset(
                                                    SiteMode::WordPressJson,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("mode-html")
                                            .xsmall()
                                            .when(self.new_site_mode == SiteMode::HtmlScrape, |b| {
                                                b.primary()
                                            })
                                            .when(self.new_site_mode != SiteMode::HtmlScrape, |b| {
                                                b.outline()
                                            })
                                            .label("HTML Selector")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_site_preset(
                                                    SiteMode::HtmlScrape,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("mode-rss")
                                            .xsmall()
                                            .when(self.new_site_mode == SiteMode::RssFeed, |b| {
                                                b.primary()
                                            })
                                            .when(self.new_site_mode != SiteMode::RssFeed, |b| {
                                                b.outline()
                                            })
                                            .label("RSS / Atom Feed")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_site_preset(
                                                    SiteMode::RssFeed,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Mẹo: Hỗ trợ WordPress API, HTML CSS Selector và cả RSS / Atom Feed (vd: https://site.com/feed/?s={query}). App tự tách version mới nhất và gom toàn bộ link host tải."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Tên trang web"),
                                    )
                                    .child(Input::new(&self.site_name_input)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Địa chỉ gốc (Base URL)"),
                                    )
                                    .child(Input::new(&self.site_url_input)),
                            ),
                    )
                    .when(
                        self.show_advanced_site_fields
                            || self.new_site_mode == SiteMode::HtmlScrape,
                        |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Mẫu URL tìm kiếm ({query})"),
                                                    )
                                                    .child(Input::new(&self.site_search_tpl_input)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Selector kết quả tìm kiếm"),
                                                    )
                                                    .child(Input::new(&self.site_result_sel_input)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Selector vùng Version"),
                                                    )
                                                    .child(Input::new(&self.site_ver_sel_input)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Regex Version (tuỳ chọn)"),
                                                    )
                                                    .child(Input::new(&self.site_ver_regex_input)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Selector vùng Link tải"),
                                                    )
                                                    .child(Input::new(&self.site_dl_sel_input)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child("Tên miền host bổ sung (vd: dl.host.com)"),
                                                    )
                                                    .child(Input::new(&self.site_hosts_input)),
                                            ),
                                    ),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .pt_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("btn-save-site")
                                            .primary()
                                            .small()
                                            .icon(IconName::Plus)
                                            .label(if is_editing {
                                                "Lưu cấu hình"
                                            } else {
                                                "Thêm trang nguồn"
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_site_from_form(window, cx);
                                            })),
                                    )
                                    .when(is_editing, |el| {
                                        el.child(
                                            Button::new("btn-cancel-edit-site")
                                                .ghost()
                                                .small()
                                                .label("Hủy sửa")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.clear_site_form(window, cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("btn-toggle-adv")
                                            .ghost()
                                            .small()
                                            .icon(IconName::Settings2)
                                            .label(if self.show_advanced_site_fields {
                                                "Ẩn tùy chọn nâng cao"
                                            } else {
                                                "Tùy chọn CSS / Regex"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_advanced_site_fields =
                                                    !this.show_advanced_site_fields;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(210.))
                                            .child(Input::new(&self.site_test_query_input)),
                                    )
                                    .child(
                                        Button::new("btn-test-form-site")
                                            .outline()
                                            .small()
                                            .icon(IconName::Search)
                                            .loading(self.is_testing_site)
                                            .label("Test thử")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(site) = this.build_site_from_form(cx) {
                                                    this.run_test_site(site, window, cx);
                                                }
                                            })),
                                    ),
                            ),
                    )
                                )
                            })
            .when_some(test_res, |el, res| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_4()
                        .rounded_xl()
                        .bg(cx.theme().group_box)
                        .shadow_xs()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(div().text_sm().font_semibold().child(format!(
                                    "Kết quả test \"{}\" trên {}",
                                    res.query, res.site_name
                                )))
                                .child(
                                    Button::new("close-test-res")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.site_test_result = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .when_some(res.error, |el, err| {
                            el.child(div().text_xs().text_color(cx.theme().danger).child(err))
                        })
                        .when(!res.candidates.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "Tìm thấy {} bài viết • Version mẫu: {} • Trích xuất được {} link tải",
                                        res.candidates.len(),
                                        res.sample_version.as_deref().unwrap_or("Chưa thấy"),
                                        res.sample_links.len()
                                    )),
                            )
                            .child(div().flex().flex_col().gap_1().children(
                                res.candidates.into_iter().take(4).map(|c| {
                                    div().text_xs().child(format!(
                                        "• {} (khớp {}%){}",
                                        c.title,
                                        (c.score * 100.0).round() as u32,
                                        c.detected_version
                                            .as_deref()
                                            .map(|v| format!(" — {v}"))
                                            .unwrap_or_default()
                                    ))
                                }),
                            ))
                        })
                        .when(!res.sample_links.is_empty(), |el| {
                            el.child(
                                div().flex().flex_row().flex_wrap().gap_1().children(
                                    res.sample_links
                                        .into_iter()
                                        .take(8)
                                        .map(|l| Tag::info().small().child(l.host)),
                                ),
                            )
                        }),
                )
            })
                    ),
            )
            .vertical_scrollbar(&self.sites_scroll)
            .into_any_element()
    }
}

/// Unified 56px PageHeader (same anatomy as Dashboard / Cleaner / Settings):
/// tonal icon tile + bold title + muted subtitle on the left, trailing actions on the right.
fn section_page_header(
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

/// Renders a cinematic mini-banner thumbnail (`60x34` / `30x18`) for horizontal game rows and
/// sidebar pinned items: prefers Steam wide banner -> cover -> exe icon -> warm gradient monogram.
pub fn render_game_mini_banner(
    game: &GameEntry,
    w_px: f32,
    h_px: f32,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    let banner = game.banner_path.clone();
    let cover = game.cover_path.clone();
    let icon = game.icon_path.clone();

    if let Some(path) = banner.or(cover) {
        return div()
            .w(px(w_px))
            .h(px(h_px))
            .flex_shrink_0()
            .rounded_lg()
            .overflow_hidden()
            .shadow_xs()
            .bg(cx.theme().secondary)
            .child(img(path).size_full().object_fit(ObjectFit::Cover))
            .into_any_element();
    }

    let (bg, fg) = monogram_palette(game.display_name());
    if let Some(icon_path) = icon {
        let icon_sz = (h_px - 6.0).max(14.0);
        return div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(w_px))
            .h(px(h_px))
            .flex_shrink_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(linear_gradient(
                135.,
                linear_color_stop(bg.opacity(0.32), 0.0),
                linear_color_stop(cx.theme().secondary, 1.0),
            ))
            .child(img(icon_path).size(px(icon_sz)).rounded_sm())
            .into_any_element();
    }

    let initials = game_initials(game.display_name());
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(w_px))
        .h(px(h_px))
        .flex_shrink_0()
        .rounded_lg()
        .bg(linear_gradient(
            135.,
            linear_color_stop(bg, 0.0),
            linear_color_stop(bg.opacity(0.68), 1.0),
        ))
        .text_color(fg)
        .child(div().text_xs().font_bold().child(initials))
        .into_any_element()
}

/// Shortens overly verbose versions like `v1.015.003.123307 (Build 23868671)` to `v1.015.003.123307`
/// while preserving `Build 26490738` when Build is the primary identifier.
pub fn compact_version_short(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find(" (Build") {
        let head = trimmed[..idx].trim();
        if !head.is_empty() {
            return head.to_string();
        }
    }
    if trimmed.chars().count() > 22 {
        let mut s: String = trimmed.chars().take(21).collect();
        s.push('…');
        return s;
    }
    trimmed.to_string()
}

/// Collect concise badges for auto-detected tags (`Việt Hóa`, `Online-Fix`, `Modded`).
fn collect_special_auto_badges(tags: &[String]) -> Vec<(&'static str, Hsla, Hsla)> {
    let mut out = Vec::new();
    let mut has_vh = false;
    let mut has_of = false;
    let mut has_mod = false;

    for t in tags {
        let lc = t.trim().to_lowercase();
        if !has_vh && (lc.contains("việt hóa") || lc.contains("việt hoá") || lc.contains("viethoa"))
        {
            has_vh = true;
            out.push(("VH", hsla(0.03, 0.78, 0.50, 0.16), hsla(0.03, 0.78, 0.52, 1.0)));
        } else if !has_of && (lc.contains("online-fix") || lc.contains("onlinefix")) {
            has_of = true;
            out.push((
                "Online",
                hsla(0.56, 0.75, 0.50, 0.16),
                hsla(0.56, 0.78, 0.52, 1.0),
            ));
        } else if !has_mod && (lc == "modded" || lc == "mod" || lc == "mods") {
            has_mod = true;
            out.push((
                "Mod",
                hsla(0.75, 0.65, 0.55, 0.16),
                hsla(0.75, 0.68, 0.60, 1.0),
            ));
        }
    }
    out
}

/// "Silent normal states" status indicator for Whisper horizontal game rows:
/// - `UpdateAvailable` stands out clearly with a warm terracotta/amber pill + pulsing dot
/// - `UpToDate` whispers quietly as a tiny muted check icon
/// - `Unchecked` / `NotFound` stay completely clean and silent
fn render_quiet_row_status(
    id_prefix: &str,
    status: &UpdateStatus,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    match status {
        UpdateStatus::UpdateAvailable => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().warning.opacity(0.15))
            .child(render_pulsing_dot(
                format!("pulse-{id_prefix}"),
                cx.theme().warning,
            ))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().warning)
                    .child("Bản mới"),
            )
            .into_any_element(),
        UpdateStatus::Checking => div()
            .flex()
            .items_center()
            .px_1()
            .child(Spinner::new().xsmall().color(cx.theme().info))
            .into_any_element(),
        UpdateStatus::NeedsReview => div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().info.opacity(0.14))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().info)
            .child("Đối chiếu")
            .into_any_element(),
        UpdateStatus::Error(_) => div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().danger.opacity(0.14))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().danger)
            .child("Lỗi")
            .into_any_element(),
        UpdateStatus::UpToDate => div()
            .flex()
            .items_center()
            .px_1()
            .child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(cx.theme().success.opacity(0.75)),
            )
            .into_any_element(),
        UpdateStatus::Unchecked | UpdateStatus::NotFound => div().into_any_element(),
    }
}

/// Renders the game's extracted PNG logo or a polished colorful monogram avatar fallback.
fn render_game_logo(game: &GameEntry, size_px: f32, cx: &Context<GameVaultApp>) -> AnyElement {
    let icon_valid = game.icon_path.clone();

    if let Some(icon_path) = icon_valid {
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size_px))
            .flex_shrink_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .child(img(icon_path).size(px(size_px)).rounded_lg())
            .into_any_element()
    } else {
        let (bg, fg) = monogram_palette(game.display_name());
        let initials = game_initials(game.display_name());
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size_px))
            .flex_shrink_0()
            .rounded_lg()
            .bg(bg)
            .text_color(fg)
            .child(
                div()
                    .font_bold()
                    .when(size_px >= 50.0, |d| d.text_base())
                    .when(size_px < 50.0, |d| d.text_sm())
                    .child(initials),
            )
            .into_any_element()
    }
}

/// Crisp static glowing indicator dot (replaces continuous 60 FPS `.repeat()` animations so
/// idle CPU stays at 0% and window dragging on Windows remains silky-smooth).
fn render_pulsing_dot(_id: impl Into<SharedString>, color: Hsla) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(10.))
        .flex_shrink_0()
        .rounded_full()
        .bg(color.opacity(0.26))
        .child(div().size(px(6.)).rounded_full().bg(color))
        .into_any_element()
}

fn disk_usage_color(used_pct: f32, cx: &Context<GameVaultApp>) -> Hsla {
    if used_pct > 92.0 {
        cx.theme().danger
    } else if used_pct >= 80.0 {
        cx.theme().warning
    } else {
        cx.theme().success
    }
}

fn render_running_badge(id_prefix: &str, cx: &Context<GameVaultApp>) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(render_pulsing_dot(
            format!("run-dot-{id_prefix}"),
            cx.theme().success,
        ))
        .child(Tag::success().small().child("Đang chơi..."))
        .into_any_element()
}

fn render_play_status_tag(status: PlayStatus) -> AnyElement {
    let label = status.label();
    match status {
        PlayStatus::Playing => Tag::primary().small().child(label).into_any_element(),
        PlayStatus::Backlog => Tag::info().outline().small().child(label).into_any_element(),
        PlayStatus::Completed => Tag::success().small().child(label).into_any_element(),
        PlayStatus::Paused => Tag::warning().outline().small().child(label).into_any_element(),
        PlayStatus::None => div().into_any_element(),
    }
}

fn render_status_badge(
    id_prefix: &str,
    status: &UpdateStatus,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    let label = status.label();
    match status {
        UpdateStatus::UpdateAvailable => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .child(render_pulsing_dot(
                format!("pulse-{id_prefix}"),
                cx.theme().warning,
            ))
            .child(Tag::warning().small().child(label))
            .into_any_element(),
        UpdateStatus::Checking => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .child(Spinner::new().xsmall().color(cx.theme().info))
            .child(Tag::info().small().child(label))
            .into_any_element(),
        UpdateStatus::UpToDate => Tag::success().small().child(label).into_any_element(),
        UpdateStatus::NeedsReview => Tag::info().outline().small().child(label).into_any_element(),
        UpdateStatus::NotFound => Tag::secondary().small().child(label).into_any_element(),
        UpdateStatus::Error(_) => Tag::danger().small().child(label).into_any_element(),
        UpdateStatus::Unchecked => Tag::secondary().small().child(label).into_any_element(),
    }
}

fn game_initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    match words.as_slice() {
        [] => "GV".to_string(),
        [single] => single
            .chars()
            .take(2)
            .collect::<String>()
            .to_ascii_uppercase(),
        [first, second, ..] => {
            let a = first.chars().next().unwrap_or('G');
            let b = second.chars().next().unwrap_or('V');
            format!("{}{}", a.to_ascii_uppercase(), b.to_ascii_uppercase())
        }
    }
}

fn monogram_palette(name: &str) -> (Hsla, Hsla) {
    let mut hash: u32 = 2166136261;
    for b in name.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    const HUES: &[f32] = &[
        0.58, // Indigo / Blue
        0.74, // Violet
        0.92, // Rose
        0.07, // Warm Orange
        0.43, // Emerald
        0.52, // Cyan
        0.83, // Magenta
        0.13, // Amber
    ];
    let hue = HUES[(hash as usize) % HUES.len()];
    (hsla(hue, 0.58, 0.42, 1.0), hsla(0.0, 0.0, 0.98, 1.0))
}

pub fn build_game_context_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    entity: gpui_kit::Entity<GameVaultApp>,
    game: GameEntry,
    is_bulk: bool,
) -> gpui_kit::component::menu::PopupMenu {
    let id_play = game.id.clone();
    let id_chk = game.id.clone();
    let id_ver = game.id.clone();
    let id_art = game.id.clone();
    let id_vh = game.id.clone();
    let id_vh_tech = game.id.clone();
    let id_sync = game.id.clone();
    let id_fav = game.id.clone();
    let id_track = game.id.clone();
    let id_bulk = game.id.clone();
    let id_deep_uninstall = game.id.clone();
    let id_trash = game.id.clone();
    let folder = game.path.to_string_lossy().to_string();
    let has_exe = game.executable.is_some();
    let has_remote_ver = game
        .remote
        .as_ref()
        .and_then(|r| r.latest_version.as_ref())
        .is_some();
    let is_fav = game.favorite;
    let track = game.track_updates;

    let e1 = entity.clone();
    let e2 = entity.clone();
    let e3 = entity.clone();
    let e3b = entity.clone();
    let e3c = entity.clone();
    let e3d = entity.clone();
    let e4 = entity.clone();
    let e5 = entity.clone();
    let e6 = entity.clone();
    let e7 = entity.clone();
    let e8 = entity.clone();
    let e9a = entity.clone();
    let e9 = entity;

    menu.item(
        PopupMenuItem::new("Chơi game")
            .icon(IconName::Play)
            .disabled(!has_exe)
            .on_click(move |_, window, cx| {
                e1.update(cx, |this, cx| this.launch_game(id_play.clone(), window, cx));
            }),
    )
    .item(
        PopupMenuItem::new("Kiểm tra bản mới")
            .icon(IconName::RefreshCw)
            .on_click(move |_, window, cx| {
                e2.update(cx, |this, cx| {
                    this.check_single_game(id_chk.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Sửa nhanh version...")
            .icon(IconName::Settings2)
            .on_click(move |_, window, cx| {
                e3.update(cx, |this, cx| {
                    this.open_quick_version_edit(id_ver.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Đổi ảnh bìa / Chọn lại game Steam...")
            .icon(IconName::Palette)
            .on_click(move |_, window, cx| {
                e3b.update(cx, |this, cx| {
                    this.open_steam_picker(id_art.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Tìm bản Việt hóa...")
            .icon(IconName::BookOpen)
            .on_click(move |_, window, cx| {
                e3c.update(cx, |this, cx| {
                    this.open_viethoa_for_game(id_vh.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Quét công nghệ & Tự Việt hóa...")
            .icon(IconName::Settings2)
            .on_click(move |_, window, cx| {
                e3d.update(cx, |this, cx| {
                    this.open_viethoa_tech_for_game(id_vh_tech.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Đồng bộ bằng bản Web")
            .icon(IconName::Check)
            .disabled(!has_remote_ver)
            .on_click(move |_, window, cx| {
                e4.update(cx, |this, cx| {
                    this.sync_local_version_to_web(&id_sync, window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Mở thư mục game")
            .icon(IconName::FolderOpen)
            .on_click(move |_, window, cx| {
                e5.update(cx, |this, cx| this.open_target(&folder, window, cx));
            }),
    )
    .item(
        PopupMenuItem::new(if is_fav {
            "Bỏ yêu thích"
        } else {
            "Thêm vào yêu thích"
        })
        .icon(if is_fav {
            IconName::StarFill
        } else {
            IconName::Star
        })
        .on_click(move |_, _, cx| {
            e6.update(cx, |this, cx| this.toggle_favorite(&id_fav, cx));
        }),
    )
    .item(
        PopupMenuItem::new(if track {
            "Tắt theo dõi cập nhật"
        } else {
            "Bật theo dõi cập nhật"
        })
        .icon(if track {
            IconName::EyeOff
        } else {
            IconName::Eye
        })
        .on_click(move |_, window, cx| {
            e7.update(cx, |this, cx| {
                this.toggle_game_track_updates(&id_track, window, cx);
            });
        }),
    )
    .item(
        PopupMenuItem::new(if is_bulk {
            "Bỏ chọn hàng loạt"
        } else {
            "Chọn hàng loạt"
        })
        .icon(IconName::Check)
        .on_click(move |_, _, cx| {
            e8.update(cx, |this, cx| this.toggle_bulk_select(&id_bulk, cx));
        }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Gỡ cài đặt sâu (Clean toàn bộ)...")
            .icon(IconName::TriangleAlert)
            .on_click(move |_, window, cx| {
                e9a.update(cx, |this, cx| {
                    this.open_deep_uninstall(id_deep_uninstall.clone(), window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("Xóa game vào Thùng rác (Recycle Bin)")
            .icon(IconName::Inbox)
            .on_click(move |_, window, cx| {
                e9.update(cx, |this, cx| {
                    this.recycle_game_to_trash(id_trash.clone(), window, cx);
                });
            }),
    )
}
