use crate::models::GameEntry;
use crate::ui::{GameVaultApp, VietHoaSubTab};
use crate::ui_sections::render_game_mini_banner;
use crate::viethoa::{
    VietHoaAccess, VietHoaMatch, VietHoaSource, build_fallback_search_links,
};
use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    scroll::ScrollableElement as _,
    spinner::Spinner,
};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use std::collections::HashMap;

fn source_accent(source: VietHoaSource, cx: &Context<GameVaultApp>) -> Hsla {
    match source {
        VietHoaSource::CanhCutTeam => cx.theme().info,
        VietHoaSource::TheRedTeam => cx.theme().danger,
        VietHoaSource::MeVietHoa => cx.theme().primary,
        VietHoaSource::GameThuanViet => cx.theme().success,
        VietHoaSource::VietHoaGameCo => cx.theme().warning,
    }
}

fn source_initials(source: VietHoaSource) -> &'static str {
    match source {
        VietHoaSource::CanhCutTeam => "CC",
        VietHoaSource::TheRedTeam => "RT",
        VietHoaSource::MeVietHoa => "MV",
        VietHoaSource::GameThuanViet => "TV",
        VietHoaSource::VietHoaGameCo => "GC",
    }
}

fn viethoa_card(cx: &Context<GameVaultApp>) -> gpui_kit::Div {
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
    pub fn render_viethoa_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sub_tab = self.viethoa_sub_tab;
        let scan_match_count = self
            .viethoa_library_scan
            .as_ref()
            .map(|r| r.matched_games.len())
            .unwrap_or(0);
        let search_count = self
            .viethoa_search_report
            .as_ref()
            .map(|r| r.results.len())
            .unwrap_or(0);

        let subtitle = match sub_tab {
            VietHoaSubTab::Search => {
                if self.is_searching_viethoa {
                    "Đang tìm đồng thời trên Cánh Cụt Team, The Red Team, Mê Việt Hóa, Game Thuần Việt & Việt Hóa Game Cổ...".to_string()
                } else if let Some(rep) = &self.viethoa_search_report {
                    let ok_sources = rep
                        .source_statuses
                        .iter()
                        .filter(|s| s.error.is_none())
                        .count();
                    format!(
                        "Kết quả cho \"{}\" • {} bản Việt hóa từ {ok_sources}/5 kho nguồn",
                        rep.query,
                        rep.results.len()
                    )
                } else {
                    "Tra cứu nhanh bản dịch tiếng Việt trên 5 kho Việt hóa PC uy tín nhất tại Việt Nam".to_string()
                }
            }
            VietHoaSubTab::LibraryScan => {
                if self.is_scanning_viethoa_library {
                    format!(
                        "Đang đối chiếu {} game trên máy bạn với danh mục Cánh Cụt Team, The Red Team & Việt Hóa Game Cổ...",
                        self.data.games.len()
                    )
                } else if let Some(scan) = &self.viethoa_library_scan {
                    let untagged = scan
                        .matched_games
                        .iter()
                        .filter(|m| !m.already_tagged)
                        .count();
                    format!(
                        "Tìm thấy {} / {} game trên máy có sẵn Việt hóa ({untagged} game chưa gắn thẻ Việt hóa)",
                        scan.matched_games.len(),
                        scan.scanned_games
                    )
                } else {
                    format!(
                        "Tự động đối chiếu toàn bộ {} game đang cài trên máy bạn để xem game nào đã có bản Việt hóa",
                        self.data.games.len()
                    )
                }
            }
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("viethoa-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.viethoa_scroll)
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .w_full()
                            .max_w(px(1360.))
                            .mx_auto()
                            // Hero Header + Mode Switcher
                            .child(
                                viethoa_card(cx).child(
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
                                                        .bg(cx.theme().primary.opacity(0.14))
                                                        .text_color(cx.theme().primary)
                                                        .child(Icon::new(IconName::BookOpen)),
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
                                                                .child("Tìm Việt hóa Game PC"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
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
                                                // 2-Mode Switcher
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
                                                            Button::new("vh-tab-search")
                                                                .xsmall()
                                                                .when(
                                                                    sub_tab
                                                                        == VietHoaSubTab::Search,
                                                                    |b| b.primary(),
                                                                )
                                                                .when(
                                                                    sub_tab
                                                                        != VietHoaSubTab::Search,
                                                                    |b| b.ghost(),
                                                                )
                                                                .icon(IconName::Search)
                                                                .label(if search_count > 0 {
                                                                    format!(
                                                                        "Tìm theo tên ({search_count})"
                                                                    )
                                                                } else {
                                                                    "Tìm theo tên".to_string()
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.viethoa_sub_tab =
                                                                            VietHoaSubTab::Search;
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            Button::new("vh-tab-libscan")
                                                                .xsmall()
                                                                .when(
                                                                    sub_tab
                                                                        == VietHoaSubTab::LibraryScan,
                                                                    |b| b.primary(),
                                                                )
                                                                .when(
                                                                    sub_tab
                                                                        != VietHoaSubTab::LibraryScan,
                                                                    |b| b.ghost(),
                                                                )
                                                                .icon(IconName::LayoutDashboard)
                                                                .label(if scan_match_count > 0 {
                                                                    format!(
                                                                        "Game máy tôi ({scan_match_count})"
                                                                    )
                                                                } else {
                                                                    "Game máy tôi".to_string()
                                                                })
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.viethoa_sub_tab =
                                                                            VietHoaSubTab::LibraryScan;
                                                                        if this
                                                                            .viethoa_library_scan
                                                                            .is_none()
                                                                            && !this.is_scanning_viethoa_library
                                                                        {
                                                                            this.scan_library_viethoa(
                                                                                false, window, cx,
                                                                            );
                                                                        } else {
                                                                            cx.notify();
                                                                        }
                                                                    },
                                                                )),
                                                        ),
                                                )
                                                // Primary CTA: Scan whole PC library
                                                .child(
                                                    Button::new("vh-btn-scan-lib")
                                                        .primary()
                                                        .small()
                                                        .icon(IconName::RefreshCw)
                                                        .loading(self.is_scanning_viethoa_library)
                                                        .label(if self.is_scanning_viethoa_library {
                                                            "Đang quét..."
                                                        } else {
                                                            "Quét game máy tôi"
                                                        })
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.scan_library_viethoa(
                                                                    true, window, cx,
                                                                );
                                                            },
                                                        )),
                                                ),
                                        ),
                                ),
                            )
                            // Body
                            .child(match sub_tab {
                                VietHoaSubTab::Search => self.render_viethoa_search_body(cx),
                                VietHoaSubTab::LibraryScan => {
                                    self.render_viethoa_library_scan_body(cx)
                                }
                            }),
                    ),
            )
            .vertical_scrollbar(&self.viethoa_scroll)
            .into_any_element()
    }

    fn render_viethoa_search_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let game_by_id: HashMap<&str, &GameEntry> = self
            .data
            .games
            .iter()
            .map(|g| (g.id.as_str(), g))
            .collect();

        // Pick up to 6 local games without "Việt hóa" tag for 1-click quick lookup
        let suggested_games: Vec<(String, String)> = self
            .data
            .games
            .iter()
            .filter(|g| {
                !g.tags.iter().any(|t| {
                    let lc = t.trim().to_lowercase();
                    lc.contains("việt hóa") || lc.contains("viet hoa")
                })
            })
            .take(6)
            .map(|g| (g.id.clone(), g.display_name().to_string()))
            .collect();

        let current_input = self.viethoa_search_input.read(cx).value().trim().to_string();
        let active_query = self
            .viethoa_search_report
            .as_ref()
            .map(|r| r.query.clone())
            .filter(|q| !q.is_empty())
            .unwrap_or_else(|| current_input.clone());

        let matched_appid = if !active_query.is_empty() {
            self.data
                .games
                .iter()
                .find(|g| {
                    crate::version::title_similarity(g.display_name(), &active_query) >= 0.75
                })
                .and_then(|g| g.steam_appid)
        } else {
            None
        };

        // 1. Search Input + Quick Installed Game Chips Card
        let search_card = viethoa_card(cx)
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
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(cx.theme().secondary.opacity(0.85))
                            .child(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.viethoa_search_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .cleanable(true),
                                ),
                            ),
                    )
                    .child(
                        Button::new("vh-run-search")
                            .primary()
                            .small()
                            .icon(IconName::Search)
                            .loading(self.is_searching_viethoa)
                            .label(if self.is_searching_viethoa {
                                "Đang tìm..."
                            } else {
                                "Tìm trên 5 kho"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_viethoa_search(window, cx);
                            })),
                    ),
            )
            .when(!suggested_games.is_empty(), |card| {
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Tìm nhanh game trên máy:"),
                        )
                        .children(suggested_games.into_iter().enumerate().map(
                            |(idx, (gid, gname))| {
                                div()
                                    .id(SharedString::from(format!("vh-qpick-{idx}")))
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(cx.theme().secondary.opacity(0.75))
                                    .text_xs()
                                    .text_color(cx.theme().foreground)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(cx.theme().primary.opacity(0.16))
                                            .text_color(cx.theme().primary)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_viethoa_for_game(gid.clone(), window, cx);
                                    }))
                                    .child(gname)
                            },
                        )),
                )
            });

        // 2. Results / Loading / Initial Directory
        let results_section: AnyElement = if self.is_searching_viethoa
            && self.viethoa_search_report.is_none()
        {
            viethoa_card(cx)
                .items_center()
                .py_12()
                .gap_3()
                .child(Spinner::new().color(cx.theme().primary))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Đang tra cứu đồng thời trên 5 kho Việt hóa PC..."),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Cánh Cụt Team · The Red Team · Mê Việt Hóa · Game Thuần Việt · Việt Hóa Game Cổ"),
                )
                .into_any_element()
        } else if let Some(report) = &self.viethoa_search_report {
            let active_src = self.viethoa_source_filter;
            let free_only = self.viethoa_free_only;
            let total_all = report.results.len();

            let filtered: Vec<&VietHoaMatch> = report
                .results
                .iter()
                .filter(|item| active_src.is_none_or(|s| item.source == s))
                .filter(|item| !free_only || item.access == VietHoaAccess::Free)
                .collect();

            div()
                .flex()
                .flex_col()
                .gap_3()
                // Source status chips + Free filter bar
                .child(
                    viethoa_card(cx).child(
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
                                            .id("vh-src-all")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_medium()
                                            .bg(if active_src.is_none() {
                                                cx.theme().primary.opacity(0.16)
                                            } else {
                                                cx.theme().secondary.opacity(0.75)
                                            })
                                            .text_color(if active_src.is_none() {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .hover(|s| s.bg(cx.theme().list_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viethoa_source_filter = None;
                                                cx.notify();
                                            }))
                                            .child(format!("Tất cả ({total_all})")),
                                    )
                                    .children(report.source_statuses.iter().enumerate().map(
                                        |(idx, st)| {
                                            let is_active = active_src == Some(st.source);
                                            let has_err = st.error.is_some();
                                            let dot = if has_err {
                                                cx.theme().warning
                                            } else {
                                                source_accent(st.source, cx)
                                            };
                                            let src = st.source;

                                            div()
                                                .id(SharedString::from(format!("vh-src-chip-{idx}")))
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
                                                .bg(if is_active {
                                                    dot.opacity(0.18)
                                                } else if has_err {
                                                    cx.theme().warning.opacity(0.1)
                                                } else {
                                                    cx.theme().secondary.opacity(0.75)
                                                })
                                                .text_color(if is_active || has_err {
                                                    dot
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .hover(|s| s.bg(cx.theme().list_hover))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.viethoa_source_filter =
                                                        if this.viethoa_source_filter == Some(src) {
                                                            None
                                                        } else {
                                                            Some(src)
                                                        };
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(dot),
                                                )
                                                .child(st.source.label())
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(if has_err {
                                                            "Lỗi".to_string()
                                                        } else {
                                                            st.count.to_string()
                                                        }),
                                                )
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("vh-free-only-pill")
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
                                    .bg(if free_only {
                                        cx.theme().success.opacity(0.16)
                                    } else {
                                        cx.theme().secondary.opacity(0.85)
                                    })
                                    .text_color(if free_only {
                                        cx.theme().success
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.viethoa_free_only = !this.viethoa_free_only;
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::Check).xsmall())
                                    .child("Chỉ Miễn phí"),
                            ),
                    ),
                )
                // Results list or empty message
                .child(if filtered.is_empty() {
                    viethoa_card(cx)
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
                                .child(format!(
                                    "Không thấy kết quả khớp trực tiếp cho \"{}\"",
                                    report.query
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Thử gõ ngắn gọn tên chính (VD: \"Witcher 3\", \"Elden Ring\") hoặc dùng các nút mở tìm nhanh Google / Diễn đàn / Steam ở ngay bên dưới."),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(filtered.into_iter().enumerate().map(|(idx, item)| {
                            self.render_viethoa_result_row(idx, item, &game_by_id, cx)
                        }))
                        .into_any_element()
                })
                .into_any_element()
        } else {
            // Landing Bento overview of the 5 integrated Vietnamese localization hubs
            let descriptions: [(VietHoaSource, &'static str, &'static str); 5] = [
                (
                    VietHoaSource::CanhCutTeam,
                    "200+ game AAA & Indie · Có Launcher cài 1-click",
                    "Miễn phí & VIP",
                ),
                (
                    VietHoaSource::TheRedTeam,
                    "Nhóm dịch kỳ cựu · Bom tấn cốt truyện cực mượt",
                    "Kho danh mục đầy đủ",
                ),
                (
                    VietHoaSource::MeVietHoa,
                    "Gần 1.000 dự án Việt hóa PC đa thể loại",
                    "Tìm trực tiếp API",
                ),
                (
                    VietHoaSource::GameThuanViet,
                    "Kho tổng hợp game thuần Việt & bản dịch chỉn chu",
                    "Tìm trực tiếp API",
                ),
                (
                    VietHoaSource::VietHoaGameCo,
                    "Chuyên JRPG & game RPG cổ điển trên Steam",
                    "Miễn phí",
                ),
            ];

            viethoa_card(cx)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child("5 kho Việt hóa đã tích hợp tìm kiếm trực tiếp"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Gõ tên game ở trên hoặc bấm \"Quét game máy tôi\""),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2p5()
                        .children(descriptions.into_iter().enumerate().map(
                            |(idx, (src, desc, badge))| {
                                let col = source_accent(src, cx);
                                let home = src.home_url().to_string();
                                div()
                                    .id(SharedString::from(format!("vh-dir-{idx}")))
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .flex_1()
                                    .min_w(px(230.))
                                    .p_3()
                                    .rounded_xl()
                                    .bg(cx.theme().secondary.opacity(0.65))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&home, window, cx);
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
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .size(px(26.))
                                                            .rounded_lg()
                                                            .bg(col.opacity(0.16))
                                                            .text_xs()
                                                            .font_bold()
                                                            .text_color(col)
                                                            .child(source_initials(src)),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .child(src.label()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(col.opacity(0.12))
                                                    .text_xs()
                                                    .text_color(col)
                                                    .child(badge),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(desc),
                                    )
                            },
                        )),
                )
                .into_any_element()
        };

        // 3. Always-handy Fallback External Search Links (when a query is typed or searched)
        let fallback_card = if active_query.len() >= 2 {
            let links = build_fallback_search_links(&active_query, matched_appid);
            Some(
                viethoa_card(cx)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "Tìm mở rộng trên cộng đồng khác cho \"{active_query}\""
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(links.into_iter().enumerate().map(|(idx, lnk)| {
                                let url = lnk.url.clone();
                                div()
                                    .id(SharedString::from(format!("vh-ext-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(cx.theme().secondary.opacity(0.75))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&url, window, cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .xsmall()
                                            .text_color(cx.theme().primary),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(lnk.label),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(lnk.description),
                                            ),
                                    )
                            })),
                    ),
            )
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(search_card)
            .child(results_section)
            .when_some(fallback_card, |el, card| el.child(card))
            .into_any_element()
    }

    fn render_viethoa_result_row(
        &self,
        idx: usize,
        item: &VietHoaMatch,
        game_by_id: &HashMap<&str, &GameEntry>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let src_col = source_accent(item.source, cx);
        let url_row = item.page_url.clone();
        let url_btn = item.page_url.clone();
        let url_copy = item.page_url.clone();
        let copy_lbl = format!("Link Việt hóa {}", item.clean_name);
        let owned_game = item
            .matched_game_id
            .as_deref()
            .and_then(|id| game_by_id.get(id).copied());
        let owned_gid_nav = item.matched_game_id.clone();
        let owned_gid_tag = item
            .matched_game_id
            .clone()
            .filter(|_| !item.already_tagged_viethoa);

        let (access_bg, access_fg) = match item.access {
            VietHoaAccess::Free => (cx.theme().success.opacity(0.15), cx.theme().success),
            VietHoaAccess::VipOrPaid => (cx.theme().warning.opacity(0.16), cx.theme().warning),
            VietHoaAccess::Unknown => (cx.theme().secondary, cx.theme().muted_foreground),
        };

        div()
            .id(SharedString::from(format!("vh-res-{idx}")))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_target(&url_row, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .flex_1()
                    .child(if let Some(g) = owned_game {
                        render_game_mini_banner(g, 58.0, 34.0, cx)
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(58.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(src_col.opacity(0.16))
                            .text_xs()
                            .font_bold()
                            .text_color(src_col)
                            .child(source_initials(item.source))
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
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(access_bg)
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(access_fg)
                                            .child(item.access.label()),
                                    )
                                    .when_some(item.matched_game_drive.clone(), |r, drv| {
                                        r.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().primary.opacity(0.14))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().primary)
                                                .child(format!("Đã cài • Ổ {drv}")),
                                        )
                                    })
                                    .when(item.already_tagged_viethoa, |r| {
                                        r.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(cx.theme().success.opacity(0.14))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().success)
                                                .child("Đã có VH ✓"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(src_col.opacity(0.12))
                                            .text_xs()
                                            .font_medium()
                                            .text_color(src_col)
                                            .child(
                                                div()
                                                    .size(px(5.))
                                                    .rounded_full()
                                                    .bg(src_col),
                                            )
                                            .child(item.source.label()),
                                    )
                                    .when_some(item.subtitle.clone(), |r, sub| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(sub),
                                        )
                                    })
                                    .when_some(item.published_at, |r, dt| {
                                        r.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(
                                                    dt.with_timezone(&Local)
                                                        .format("%d/%m/%Y")
                                                        .to_string(),
                                                ),
                                        )
                                    }),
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
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when_some(owned_gid_tag, |tray, gid| {
                        tray.child(
                            Button::new(SharedString::from(format!("vh-tag-{idx}")))
                                .ghost()
                                .xsmall()
                                .icon(
                                    Icon::new(IconName::Check).text_color(cx.theme().success),
                                )
                                .label("Gắn thẻ VH")
                                .tooltip("Đánh dấu game này đã cài Việt hóa trong Thư viện")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mark_game_as_viethoa(&gid, window, cx);
                                })),
                        )
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(14.))
                                .bg(cx.theme().border.opacity(0.55)),
                        )
                    })
                    .when_some(owned_gid_nav, |tray, gid| {
                        tray.child(
                            Button::new(SharedString::from(format!("vh-lib-{idx}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::LayoutDashboard)
                                .tooltip("Mở game này trong Thư viện")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.navigate_to_game_and_tab(gid.clone(), window, cx);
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
                        Button::new(SharedString::from(format!("vh-copy-{idx}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Copy)
                            .tooltip("Copy đường dẫn trang Việt hóa")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.copy_text(&url_copy, &copy_lbl, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .bg(cx.theme().border.opacity(0.55)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("vh-open-{idx}")))
                            .primary()
                            .xsmall()
                            .icon(IconName::ExternalLink)
                            .label("Mở trang")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_target(&url_btn, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_viethoa_library_scan_body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.is_scanning_viethoa_library && self.viethoa_library_scan.is_none() {
            return viethoa_card(cx)
                .items_center()
                .py_12()
                .gap_3()
                .child(Spinner::new().color(cx.theme().primary))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Đang tải danh mục Việt hóa & đối chiếu thư viện máy bạn..."),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Chỉ cần 3 kết nối nhẹ — kết quả được lưu đệm 15 phút để tra cứu tức thì."),
                )
                .into_any_element();
        }

        let Some(report) = &self.viethoa_library_scan else {
            return viethoa_card(cx)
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
                        .bg(cx.theme().primary.opacity(0.14))
                        .text_color(cx.theme().primary)
                        .child(Icon::new(IconName::BookOpen)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Quét nhanh toàn bộ game trên máy có sẵn Việt hóa"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("So khớp toàn bộ thư viện game của bạn với kho Cánh Cụt Team, The Red Team và Việt Hóa Game Cổ."),
                )
                .child(
                    Button::new("vh-scan-now-empty")
                        .primary()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Bắt đầu quét ngay")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.scan_library_viethoa(false, window, cx);
                        })),
                )
                .into_any_element();
        };

        let game_by_id: HashMap<&str, &GameEntry> = self
            .data
            .games
            .iter()
            .map(|g| (g.id.as_str(), g))
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Catalog summary pills
            .child(
                viethoa_card(cx).child(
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
                                .gap_2()
                                .children(report.catalog_counts.iter().map(|(src, cnt, err)| {
                                    let col = if err.is_some() {
                                        cx.theme().warning
                                    } else {
                                        source_accent(*src, cx)
                                    };
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_full()
                                        .bg(col.opacity(0.12))
                                        .text_xs()
                                        .font_medium()
                                        .text_color(col)
                                        .child(div().size(px(6.)).rounded_full().bg(col))
                                        .child(src.label())
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(if err.is_some() {
                                                    "Lỗi".to_string()
                                                } else {
                                                    format!("{cnt} dự án")
                                                }),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Bấm \"Tìm thêm 5 kho\" trên từng game để quét cả Mê Việt Hóa & Game Thuần Việt"),
                        ),
                ),
            )
            // Matched local games
            .child(if report.matched_games.is_empty() {
                viethoa_card(cx)
                    .items_center()
                    .py_10()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child("Chưa thấy game nào trên máy khớp 3 danh mục tự động"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Bạn có thể sang tab \"Tìm theo tên\" để tìm trực tiếp trên Mê Việt Hóa (~1.000 game) và Game Thuần Việt."),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(report.matched_games.iter().enumerate().map(|(idx, m)| {
                        let owned = game_by_id.get(m.game_id.as_str()).copied();
                        let gid_more = m.game_id.clone();
                        let gid_lib = m.game_id.clone();
                        let gid_tag = m.game_id.clone();

                        div()
                            .id(SharedString::from(format!("vh-lib-row-{idx}")))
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
                            .shadow_xs()
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .flex_1()
                                    .when_some(owned, |r, g| {
                                        r.child(render_game_mini_banner(g, 58.0, 34.0, cx))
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
                                                            .child(m.game_name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(cx.theme().secondary)
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child(format!("Ổ {}", m.drive)),
                                                    )
                                                    .child(if m.already_tagged {
                                                        div()
                                                            .flex_shrink_0()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(cx.theme().success.opacity(0.15))
                                                            .text_xs()
                                                            .font_medium()
                                                            .text_color(cx.theme().success)
                                                            .child("Đã gắn Việt hóa ✓")
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .flex_shrink_0()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(cx.theme().primary.opacity(0.15))
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(cx.theme().primary)
                                                            .child("Có bản Việt hóa!")
                                                            .into_any_element()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .children(m.sources.iter().enumerate().map(
                                                        |(s_idx, src_m)| {
                                                            let col =
                                                                source_accent(src_m.source, cx);
                                                            let url = src_m.page_url.clone();
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "vh-lib-src-{idx}-{s_idx}"
                                                                )))
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(col.opacity(0.14))
                                                                .text_xs()
                                                                .font_medium()
                                                                .text_color(col)
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(col.opacity(0.24)))
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.open_target(
                                                                            &url, window, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(src_m.source.label())
                                                                .when(
                                                                    src_m.access
                                                                        != VietHoaAccess::Unknown,
                                                                    |p| {
                                                                        p.child(format!(
                                                                            "• {}",
                                                                            src_m.access.label()
                                                                        ))
                                                                    },
                                                                )
                                                                .child(
                                                                    Icon::new(
                                                                        IconName::ExternalLink,
                                                                    )
                                                                    .xsmall(),
                                                                )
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
                                    .gap_0p5()
                                    .p_0p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.85))
                                    .flex_shrink_0()
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "vh-lib-more-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Search)
                                        .label("Tìm 5 kho")
                                        .tooltip("Tìm thêm trên Mê Việt Hóa, Game Thuần Việt & cộng đồng khác")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_viethoa_for_game(
                                                gid_more.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .when(!m.already_tagged, |tray| {
                                        tray.child(
                                            div()
                                                .w(px(1.))
                                                .h(px(14.))
                                                .bg(cx.theme().border.opacity(0.55)),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "vh-lib-tag-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(
                                                Icon::new(IconName::Check)
                                                    .text_color(cx.theme().success),
                                            )
                                            .label("Gắn thẻ VH")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.mark_game_as_viethoa(&gid_tag, window, cx);
                                            })),
                                        )
                                    })
                                    .child(
                                        div()
                                            .w(px(1.))
                                            .h(px(14.))
                                            .bg(cx.theme().border.opacity(0.55)),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "vh-lib-go-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::LayoutDashboard)
                                        .tooltip("Xem game trong Thư viện")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate_to_game_and_tab(
                                                gid_lib.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    /// Compact inline Việt hóa card embedded inside Game Inspector's `Fix & Patch` tab.
    pub fn render_inspector_viethoa_card(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let already_vh = game.tags.iter().any(|t| {
            let lc = t.trim().to_lowercase();
            lc.contains("việt hóa") || lc.contains("viet hoa")
        });
        let cached = self.viethoa_game_cache.get(&game.id);
        let gid_open = game.id.clone();
        let gid_tag = game.id.clone();
        let quick_links = build_fallback_search_links(game.display_name(), game.steam_appid);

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
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(Icon::new(IconName::BookOpen).xsmall().text_color(accent))
                            .child(div().text_xs().font_semibold().child("Việt hóa (5 kho VN)"))
                            .when(already_vh, |r| {
                                r.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().success.opacity(0.15))
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().success)
                                        .child("Đã cài ✓"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                Button::new("insp-vh-search")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Search)
                                    .loading(self.is_loading_game_viethoa)
                                    .label(if cached.is_some() {
                                        "Tìm lại"
                                    } else {
                                        "Tìm Việt hóa"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.fetch_viethoa_for_selected(true, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("insp-vh-fullpage")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ExternalLink)
                                    .tooltip("Mở trang tra cứu Việt hóa đầy đủ cho game này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_viethoa_for_game(gid_open.clone(), window, cx);
                                    })),
                            ),
                    ),
            )
            .when_some(cached, |card, rep| {
                if rep.results.is_empty() {
                    card.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa thấy trên 5 kho tự động — hãy bấm các nút tìm nhanh bên dưới."),
                    )
                } else {
                    card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .children(rep.results.iter().take(4).enumerate().map(|(i, item)| {
                                let col = source_accent(item.source, cx);
                                let url = item.page_url.clone();
                                div()
                                    .id(SharedString::from(format!("insp-vh-item-{i}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.65))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&url, window, cx);
                                    }))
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
                                                    .truncate()
                                                    .child(item.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_medium()
                                                            .text_color(col)
                                                            .child(item.source.label()),
                                                    )
                                                    .when(
                                                        item.access != VietHoaAccess::Unknown,
                                                        |r| {
                                                            r.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(
                                                                        if item.access
                                                                            == VietHoaAccess::Free
                                                                        {
                                                                            cx.theme().success
                                                                        } else {
                                                                            cx.theme().warning
                                                                        },
                                                                    )
                                                                    .child(format!(
                                                                        "• {}",
                                                                        item.access.label()
                                                                    )),
                                                            )
                                                        },
                                                    ),
                                            ),
                                    )
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .xsmall()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                            })),
                    )
                }
            })
            // Compact fallback quick links + 1-click tag button
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(quick_links.into_iter().take(3).enumerate().map(|(i, lnk)| {
                        let url = lnk.url.clone();
                        div()
                            .id(SharedString::from(format!("insp-vh-q-{i}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(cx.theme().secondary.opacity(0.75))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(cx.theme().list_hover)
                                    .text_color(cx.theme().foreground)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_target(&url, window, cx);
                            }))
                            .child(lnk.label)
                            .child(Icon::new(IconName::ExternalLink).xsmall())
                    }))
                    .when(!already_vh, |r| {
                        r.child(
                            Button::new("insp-vh-mark-tag")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Check).text_color(cx.theme().success))
                                .label("Đã cài VH")
                                .tooltip("Gắn thẻ Việt hóa cho game này")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mark_game_as_viethoa(&gid_tag, window, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
