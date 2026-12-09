//! "Việt hóa Studio" — unified header (dynamic title + translation engine chip), community
//! search (5 Vietnamese hubs), library catalog matching & the compact Inspector Việt hóa card.
//! Studio Tự Việt hóa / AI engine panel live in `ui_viethoa_lab.rs`.

use crate::models::GameEntry;
use crate::themes::card_hairline_border;
use crate::ui::{GameVaultApp, VietHoaSubTab};
use crate::ui_sections::render_game_mini_banner;
use crate::viethoa::{VietHoaAccess, VietHoaMatch, VietHoaSource, build_fallback_search_links};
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
use std::collections::{HashMap, HashSet};

/// Neutral, non-alarming accent per community hub (never `danger` red — The Red Team is a
/// brand name, not an error).
fn source_accent(source: VietHoaSource, cx: &Context<GameVaultApp>) -> Hsla {
    match source {
        VietHoaSource::CanhCutTeam => cx.theme().info,
        VietHoaSource::TheRedTeam => cx.theme().primary,
        VietHoaSource::MeVietHoa => cx.theme().success,
        VietHoaSource::GameThuanViet => cx.theme().muted_foreground,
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

fn source_short_label(source: VietHoaSource) -> &'static str {
    match source {
        VietHoaSource::CanhCutTeam => "Cánh Cụt",
        VietHoaSource::TheRedTeam => "The Red Team",
        VietHoaSource::MeVietHoa => "Mê Việt Hóa",
        VietHoaSource::GameThuanViet => "Game Thuần Việt",
        VietHoaSource::VietHoaGameCo => "VH Game Cổ",
    }
}

fn viethoa_card(cx: &Context<GameVaultApp>, _dark: bool) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_2xl()
        .bg(cx.theme().group_box)
        .shadow_xs()
}

fn is_viethoa_tagged(game: &GameEntry) -> bool {
    game.tags.iter().any(|t| {
        let lc = t.trim().to_lowercase();
        lc.contains("việt hóa") || lc.contains("viet hoa")
    })
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

impl GameVaultApp {
    /// (dot color, engine short name, status text) for the always-visible header engine chip.
    fn vhs_engine_chip_state(&self, cx: &Context<Self>) -> (Hsla, &'static str, String) {
        let cfg = &self.data.viethoa_ai_config;
        let p = cfg.provider;
        let bridge_running = self
            .ai_bridge_handle
            .as_ref()
            .map(|h| h.stats().running)
            .unwrap_or(false);

        let (dot, status) = if p.is_sub_cli() {
            match self.detected_sub_clis.iter().find(|s| s.provider == p) {
                Some(st) if st.installed => (cx.theme().success, "Sẵn sàng".to_string()),
                Some(_) => (cx.theme().warning, "Chưa cài".to_string()),
                None if bridge_running => (cx.theme().success, "Bridge đang chạy".to_string()),
                None => (cx.theme().muted_foreground, "Chưa kiểm tra".to_string()),
            }
        } else if p.needs_api_key() {
            if cfg.api_key.trim().is_empty() {
                (cx.theme().info, "Thiếu API Key".to_string())
            } else {
                (cx.theme().info, "API Key".to_string())
            }
        } else if matches!(
            p,
            crate::models::AiProviderKind::OllamaLocal
                | crate::models::AiProviderKind::OpenAiCompatible
        ) {
            (cx.theme().info, "Local / Proxy".to_string())
        } else {
            (cx.theme().warning, "Miễn phí".to_string())
        };

        let status = if bridge_running && !status.contains("Bridge") {
            format!("{status} · Bridge ●")
        } else {
            status
        };
        let dot = if bridge_running && p.is_sub_cli() {
            cx.theme().success
        } else {
            dot
        };
        (dot, p.short_label(), status)
    }

    pub fn render_viethoa_view(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sub_tab = self.viethoa_sub_tab;
        let dark = self.data.dark_mode;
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
        let tech_scanned_count = self
            .viethoa_tech_report
            .as_ref()
            .map(|r| r.scanned_games)
            .unwrap_or(0);

        let (title, title_icon) = match sub_tab {
            VietHoaSubTab::Search => ("Việt hóa Studio", IconName::BookOpen),
            VietHoaSubTab::LibraryScan => ("Kho Việt hóa cộng đồng", IconName::Inbox),
            VietHoaSubTab::TechLab => ("Studio Tự Việt hóa", IconName::Palette),
            VietHoaSubTab::AiHub => ("Động cơ dịch AI & Tài khoản", IconName::SquareTerminal),
        };

        let subtitle = match sub_tab {
            VietHoaSubTab::Search => {
                if self.is_searching_viethoa {
                    "Đang tìm đồng thời trên Cánh Cụt · The Red Team · Mê Việt Hóa · Game Thuần Việt · VH Game Cổ...".to_string()
                } else if let Some(rep) = &self.viethoa_search_report {
                    let ok_sources = rep
                        .source_statuses
                        .iter()
                        .filter(|s| s.error.is_none())
                        .count();
                    format!(
                        "Kết quả cho \"{}\" • {} bản Việt hóa từ {ok_sources}/5 kho",
                        rep.query,
                        rep.results.len()
                    )
                } else {
                    "Tìm bản Việt hóa cộng đồng — hoặc tự dịch bằng AI chỉ với 3 cú bấm".to_string()
                }
            }
            VietHoaSubTab::LibraryScan => {
                if self.is_scanning_viethoa_library {
                    format!(
                        "Đang đối chiếu {} game trên máy với danh mục 3 kho cộng đồng...",
                        self.data.games.len()
                    )
                } else if let Some(scan) = &self.viethoa_library_scan {
                    let untagged = scan
                        .matched_games
                        .iter()
                        .filter(|m| !m.already_tagged)
                        .count();
                    format!(
                        "{} / {} game trên máy có sẵn bản Việt hóa • {untagged} game chưa gắn thẻ",
                        scan.matched_games.len(),
                        scan.scanned_games
                    )
                } else {
                    format!(
                        "Đối chiếu {} game đang cài với danh mục Việt hóa cộng đồng",
                        self.data.games.len()
                    )
                }
            }
            VietHoaSubTab::TechLab => {
                if self.is_scanning_viethoa_tech {
                    format!(
                        "Đang phân tích Engine, Font, Text & Bảo vệ cho {} game...",
                        self.data.games.len()
                    )
                } else if let Some(tech) = &self.viethoa_tech_report {
                    format!(
                        "{} game • {} tự dịch ngay • {} Unity Auto-VH • {} cần tool / bảo vệ",
                        tech.scanned_games,
                        tech.direct_count,
                        tech.auto_translate_count,
                        tech.tool_required_count + tech.protected_count
                    )
                } else {
                    "Phân tích → Chọn cách → Dịch thử → Chơi thử, có sao lưu & khôi phục gốc 1-click".to_string()
                }
            }
            VietHoaSubTab::AiHub => format!(
                "Đang dùng: {} • Văn phong: {}",
                self.data.viethoa_ai_config.provider.label(),
                self.data.viethoa_ai_config.tone.label()
            ),
        };

        let (eng_dot, eng_name, eng_status) = self.vhs_engine_chip_state(cx);
        let drawer_open = self.viethoa_ai_drawer_open && sub_tab != VietHoaSubTab::AiHub;
        let chip_active = drawer_open || sub_tab == VietHoaSubTab::AiHub;

        // ── Translation engine chip (fixed, right side of header) ──
        let engine_chip = div()
            .id("vh-engine-chip")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .rounded_full()
            .cursor_pointer()
            .bg(if chip_active {
                cx.theme().primary.opacity(0.14)
            } else {
                cx.theme().secondary.opacity(0.85)
            })
            .border_1()
            .border_color(if chip_active {
                cx.theme().primary.opacity(0.45)
            } else {
                card_hairline_border(dark)
            })
            .hover(|s| s.bg(cx.theme().list_hover))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.viethoa_sub_tab == VietHoaSubTab::AiHub {
                    // Collapse full-screen engine page back into the slide-over drawer.
                    this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                    this.viethoa_ai_drawer_open = true;
                } else {
                    this.viethoa_ai_drawer_open = !this.viethoa_ai_drawer_open;
                }
                if this.viethoa_ai_drawer_open && this.detected_sub_clis.is_empty() {
                    this.scan_installed_sub_clis(window, cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child("Động cơ dịch"),
            )
            .child(div().size(px(8.)).rounded_full().bg(eng_dot))
            .child(div().text_xs().font_semibold().child(eng_name))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("· {eng_status}")),
            )
            .child(
                Icon::new(if drawer_open {
                    IconName::Close
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .text_color(cx.theme().muted_foreground),
            );

        // ── 3 clear sub-tabs (FM27 Studio recessed surface-well segmented bar) ──
        let tabs = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_xl()
            .bg(crate::themes::surface_well(dark, cx.theme()))
            .child(
                Button::new("vh-tab-search")
                    .small()
                    .when(sub_tab == VietHoaSubTab::Search, |b| b.primary())
                    .when(sub_tab != VietHoaSubTab::Search, |b| b.ghost())
                    .icon(IconName::Search)
                    .label(if search_count > 0 {
                        format!("Khám phá & Tìm kiếm ({search_count})")
                    } else {
                        "Khám phá & Tìm kiếm".to_string()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.viethoa_sub_tab = VietHoaSubTab::Search;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("vh-tab-libscan")
                    .small()
                    .when(sub_tab == VietHoaSubTab::LibraryScan, |b| b.primary())
                    .when(sub_tab != VietHoaSubTab::LibraryScan, |b| b.ghost())
                    .icon(IconName::Inbox)
                    .label(if scan_match_count > 0 {
                        format!("Có sẵn trên kho ({scan_match_count})")
                    } else {
                        "Có sẵn trên kho".to_string()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.viethoa_sub_tab = VietHoaSubTab::LibraryScan;
                        if this.viethoa_library_scan.is_none() && !this.is_scanning_viethoa_library
                        {
                            this.scan_library_viethoa(false, window, cx);
                        } else {
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::new("vh-tab-techlab")
                    .small()
                    .when(sub_tab == VietHoaSubTab::TechLab, |b| b.primary())
                    .when(sub_tab != VietHoaSubTab::TechLab, |b| b.ghost())
                    .icon(IconName::Palette)
                    .label(if tech_scanned_count > 0 {
                        format!("Studio Tự dịch ({tech_scanned_count})")
                    } else {
                        "Studio Tự dịch".to_string()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                        if this.viethoa_tech_report.is_none()
                            && !this.is_scanning_viethoa_tech
                            && !this.data.games.is_empty()
                        {
                            this.scan_library_viethoa_tech(window, cx);
                        } else {
                            cx.notify();
                        }
                    })),
            );

        let header = viethoa_card(cx, dark)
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
                                    .flex_shrink_0()
                                    .rounded_xl()
                                    .bg(cx.theme().primary.opacity(0.14))
                                    .text_color(cx.theme().primary)
                                    .child(Icon::new(title_icon)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(div().text_base().font_bold().child(title))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(engine_chip),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(tabs)
                    .when(sub_tab == VietHoaSubTab::AiHub, |r| {
                        r.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Đang mở toàn màn hình — bấm chip Động cơ dịch để thu gọn"),
                        )
                    }),
            );

        let body = match sub_tab {
            VietHoaSubTab::Search => self.render_viethoa_search_body(cx),
            VietHoaSubTab::LibraryScan => self.render_viethoa_library_scan_body(cx),
            VietHoaSubTab::TechLab => self.render_viethoa_tech_lab_body(cx),
            VietHoaSubTab::AiHub => self.render_viethoa_ai_hub_body(cx),
        };

        let drawer = if drawer_open {
            Some(self.render_viethoa_ai_drawer(cx))
        } else {
            None
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .relative()
                    .size_full()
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
                                    .child(header)
                                    .child(body),
                            ),
                    )
                    .vertical_scrollbar(&self.viethoa_scroll),
            )
            .when_some(drawer, |el, d| el.child(d))
            .into_any_element()
    }

    fn render_viethoa_search_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let game_by_id: HashMap<&str, &GameEntry> =
            self.data.games.iter().map(|g| (g.id.as_str(), g)).collect();

        // Deduplicated local quick picks: untagged games first, unique by cleaned name.
        let mut seen_names: HashSet<String> = HashSet::new();
        let suggested_games: Vec<(String, String, String)> = self
            .data
            .games
            .iter()
            .filter(|g| !is_viethoa_tagged(g))
            .chain(self.data.games.iter().filter(|g| is_viethoa_tagged(g)))
            .filter(|g| {
                let key = crate::version::clean_game_name(g.display_name())
                    .trim()
                    .to_lowercase();
                !key.is_empty() && seen_names.insert(key)
            })
            .take(6)
            .map(|g| {
                let full = g.display_name().to_string();
                (g.id.clone(), truncate_label(&full, 28), full)
            })
            .collect();

        let current_input = self
            .viethoa_search_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let active_query = self
            .viethoa_search_report
            .as_ref()
            .map(|r| r.query.clone())
            .filter(|q| !q.is_empty())
            .unwrap_or_else(|| current_input.clone());

        let matched_game: Option<&GameEntry> = if !active_query.is_empty() {
            self.data
                .games
                .iter()
                .find(|g| crate::version::title_similarity(g.display_name(), &active_query) >= 0.75)
        } else {
            None
        };
        let matched_appid = matched_game.and_then(|g| g.steam_appid);
        let matched_gid = matched_game.map(|g| g.id.clone());

        let is_landing = self.viethoa_search_report.is_none() && !self.is_searching_viethoa;
        let show_quick_chips =
            !suggested_games.is_empty() && (!is_landing || !current_input.is_empty());

        // 1. Search input (+ compact deduplicated quick chips once the user is searching)
        let search_card = viethoa_card(cx, dark)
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
            .when(show_quick_chips, |card| {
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
                        .children(suggested_games.iter().enumerate().map(
                            |(idx, (gid, short, _full))| {
                                let gid = gid.clone();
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
                                    .child(short.clone())
                            },
                        )),
                )
            });

        // 2. Results / Loading / Landing overview
        let results_section: AnyElement = if self.is_searching_viethoa
            && self.viethoa_search_report.is_none()
        {
            viethoa_card(cx, dark)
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
            let ok_sources = report
                .source_statuses
                .iter()
                .filter(|s| s.error.is_none())
                .count();

            if total_all == 0 {
                // Smart bridge: no community translation → jump straight into the AI Studio.
                let gid_bridge = matched_gid.clone();
                viethoa_card(cx, dark)
                    .border_color(cx.theme().primary.opacity(0.35))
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
                                            .flex_shrink_0()
                                            .rounded_xl()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .text_color(cx.theme().primary)
                                            .child(Icon::new(IconName::Palette)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child(format!(
                                                        "Chưa thấy bản dịch cộng đồng cho \"{}\"",
                                                        report.query
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "Đã tra {ok_sources}/5 kho. Bạn có thể tự Việt hóa bằng AI — GameVault tự sao lưu bản gốc & khôi phục 1-click."
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("vh-bridge-to-studio")
                                    .primary()
                                    .small()
                                    .icon(IconName::Palette)
                                    .label("Mở Studio Tự Việt hóa bằng AI →")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(gid) = gid_bridge.clone() {
                                            this.open_viethoa_tech_for_game(gid, window, cx);
                                        } else {
                                            this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                                            if this.viethoa_tech_report.is_none()
                                                && !this.is_scanning_viethoa_tech
                                                && !this.data.games.is_empty()
                                            {
                                                this.scan_library_viethoa_tech(window, cx);
                                            }
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .into_any_element()
            } else {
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
                    .child(
                        viethoa_card(cx, dark).py_3().child(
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
                                                    .id(SharedString::from(format!(
                                                        "vh-src-chip-{idx}"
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
                                                    .bg(if is_active {
                                                        dot.opacity(0.18)
                                                    } else {
                                                        cx.theme().secondary.opacity(0.75)
                                                    })
                                                    .text_color(if is_active {
                                                        cx.theme().foreground
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    })
                                                    .hover(|s| s.bg(cx.theme().list_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.viethoa_source_filter =
                                                            if this.viethoa_source_filter
                                                                == Some(src)
                                                            {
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
                                                    .child(source_short_label(st.source))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child(if has_err {
                                                                "lỗi".to_string()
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
                    .child(if filtered.is_empty() {
                        viethoa_card(cx, dark)
                            .items_center()
                            .py_8()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Không có kết quả khớp bộ lọc hiện tại"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Bấm \"Tất cả\" hoặc tắt \"Chỉ Miễn phí\" để xem toàn bộ kết quả."),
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
            }
        } else {
            self.vhs_render_search_landing(&suggested_games, &game_by_id, cx)
        };

        // 3. Fallback external search links (compact)
        let fallback_card = if active_query.len() >= 2 && !is_landing {
            let links = build_fallback_search_links(&active_query, matched_appid);
            Some(
                viethoa_card(cx, dark)
                    .py_3()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Tìm mở rộng trên cộng đồng khác cho \"{active_query}\""
                            )),
                    )
                    .child(div().flex().flex_row().flex_wrap().gap_1p5().children(
                        links.into_iter().enumerate().map(|(idx, lnk)| {
                            let url = lnk.url.clone();
                            div()
                                .id(SharedString::from(format!("vh-ext-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.7))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_target(&url, window, cx);
                                }))
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(div().text_xs().font_medium().child(lnk.label))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("· {}", lnk.description)),
                                )
                        }),
                    )),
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

    /// Landing (no query yet): quick library overview + Smart Scan + local game picks with real
    /// cover art + one even row of the 5 integrated hubs.
    fn vhs_render_search_landing(
        &self,
        suggested_games: &[(String, String, String)],
        game_by_id: &HashMap<&str, &GameEntry>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let total_games = self.data.games.len();
        let lib_matches = self
            .viethoa_library_scan
            .as_ref()
            .map(|r| r.matched_games.len().to_string())
            .unwrap_or_else(|| "—".to_string());
        let self_translatable = self
            .viethoa_tech_report
            .as_ref()
            .map(|r| (r.direct_count + r.auto_translate_count).to_string())
            .unwrap_or_else(|| "—".to_string());
        let any_scanning = self.is_scanning_viethoa_library || self.is_scanning_viethoa_tech;

        let stat_tile = |value: String, label: &'static str, accent: Hsla| {
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w(px(130.))
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(cx.theme().secondary.opacity(0.55))
                .child(div().text_lg().font_bold().text_color(accent).child(value))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
        };

        let overview = viethoa_card(cx, dark)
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
                            .flex_col()
                            .gap_0p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Tổng quan nhanh thư viện"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("1 cú bấm: quét công nghệ từng game + tìm bản Việt hóa có sẵn trên kho cộng đồng."),
                            ),
                    )
                    .child(
                        Button::new("vh-smart-scan")
                            .primary()
                            .small()
                            .icon(IconName::RefreshCw)
                            .loading(any_scanning)
                            .label(if any_scanning {
                                "Đang quét thông minh..."
                            } else {
                                "Quét thông minh"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.is_scanning_viethoa_tech {
                                    this.scan_library_viethoa_tech(window, cx);
                                }
                                if !this.is_scanning_viethoa_library {
                                    this.scan_library_viethoa(false, window, cx);
                                }
                                if !this.data.games.is_empty() {
                                    this.viethoa_sub_tab = VietHoaSubTab::LibraryScan;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(stat_tile(
                        total_games.to_string(),
                        "game trên máy",
                        cx.theme().foreground,
                    ))
                    .child(stat_tile(
                        lib_matches,
                        "có sẵn bản Việt hóa trên kho",
                        cx.theme().success,
                    ))
                    .child(stat_tile(
                        self_translatable,
                        "tự dịch được bằng AI / Auto-VH",
                        cx.theme().primary,
                    )),
            )
            .when(!suggested_games.is_empty(), |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child("Chọn nhanh game trên máy"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(suggested_games.chunks(3).enumerate().map(
                                    |(row_i, row)| {
                                        let missing = 3usize.saturating_sub(row.len());
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_2()
                                            .w_full()
                                            .children(row.iter().enumerate().map(
                                                |(col_i, (gid, short, full))| {
                                                    let idx = row_i * 3 + col_i;
                                                    let gid_search = gid.clone();
                                                    let gid_studio = gid.clone();
                                                    let thumb =
                                                        game_by_id.get(gid.as_str()).copied();
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "vh-land-game-{idx}"
                                                        )))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_2p5()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .p_2()
                                                        .rounded_xl()
                                                        .bg(crate::themes::surface_well(
                                                            dark,
                                                            cx.theme(),
                                                        ))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().secondary))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.open_viethoa_for_game(
                                                                    gid_search.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(match thumb {
                                                            Some(g) => render_game_mini_banner(
                                                                g, 64.0, 36.0, cx,
                                                            ),
                                                            None => div()
                                                                .w(px(64.))
                                                                .h(px(36.))
                                                                .flex_shrink_0()
                                                                .rounded_md()
                                                                .bg(cx.theme().secondary)
                                                                .into_any_element(),
                                                        })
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
                                                                        .child(short.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .muted_foreground,
                                                                        )
                                                                        .truncate()
                                                                        .child(
                                                                            if full.chars().count()
                                                                                > 28
                                                                            {
                                                                                full.clone()
                                                                            } else {
                                                                                "Bấm để tìm trên 5 kho"
                                                                                    .to_string()
                                                                            },
                                                                        ),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    |_, _, cx| {
                                                                        cx.stop_propagation()
                                                                    },
                                                                )
                                                                .child(
                                                                    Button::new(
                                                                        SharedString::from(format!(
                                                                            "vh-land-studio-{idx}"
                                                                        )),
                                                                    )
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(IconName::Palette)
                                                                    .label("Tự dịch")
                                                                    .tooltip(
                                                                        "Mở Studio Tự Việt hóa cho game này",
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.open_viethoa_tech_for_game(
                                                                                gid_studio.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                },
                                            ))
                                            .children(
                                                (0..missing).map(|_| div().flex_1().min_w_0()),
                                            )
                                    },
                                )),
                        ),
                )
            });

        // One even row of 5 hub pills — neutral colors, no 4+1 orphan.
        let hubs = viethoa_card(cx, dark)
            .py_3()
            .gap_2()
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
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Tìm đồng thời trên 5 kho Việt hóa PC uy tín"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Bấm để mở trang kho"),
                    ),
            )
            .child(
                div().flex().flex_row().gap_2().w_full().children(
                    VietHoaSource::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(idx, src)| {
                            let home = src.home_url().to_string();
                            div()
                                .id(SharedString::from(format!("vh-hub-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .min_w_0()
                                .px_2p5()
                                .py_2()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.5))
                                .border_1()
                                .border_color(card_hairline_border(dark))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_target(&home, window, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(24.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .bg(cx.theme().foreground.opacity(0.08))
                                        .text_xs()
                                        .font_bold()
                                        .text_color(cx.theme().foreground)
                                        .child(source_initials(src)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .truncate()
                                        .child(source_short_label(src)),
                                )
                        }),
                ),
            );

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(overview)
            .child(hubs)
            .into_any_element()
    }

    fn render_viethoa_result_row(
        &self,
        idx: usize,
        item: &VietHoaMatch,
        game_by_id: &HashMap<&str, &GameEntry>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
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
            .border_1()
            .border_color(card_hairline_border(dark))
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
                            .bg(src_col.opacity(0.14))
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
                                                .child("Đã Việt hóa ✓"),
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
                                            .text_xs()
                                            .font_medium()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(div().size(px(6.)).rounded_full().bg(src_col))
                                            .child(item.source.label()),
                                    )
                                    .when_some(item.subtitle.clone(), |r, sub| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!("· {sub}")),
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
                                .icon(Icon::new(IconName::Check).text_color(cx.theme().success))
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
        let dark = self.data.dark_mode;
        if self.is_scanning_viethoa_library && self.viethoa_library_scan.is_none() {
            return viethoa_card(cx, dark)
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
                        .child(
                            "Chỉ 3 kết nối nhẹ — kết quả được lưu đệm 15 phút để tra cứu tức thì.",
                        ),
                )
                .into_any_element();
        }

        let Some(report) = &self.viethoa_library_scan else {
            return viethoa_card(cx, dark)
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
                        .child(Icon::new(IconName::Inbox)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child("Xem game nào trên máy đã có bản Việt hóa cộng đồng"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Đối chiếu 3/5 kho danh mục (Cánh Cụt Team, The Red Team, Việt Hóa Game Cổ) — 2 kho còn lại tra theo tên ở tab Khám phá."),
                )
                .child(
                    Button::new("vh-scan-now-empty")
                        .primary()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Bắt đầu đối chiếu")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.scan_library_viethoa(false, window, cx);
                        })),
                )
                .into_any_element();
        };

        let game_by_id: HashMap<&str, &GameEntry> =
            self.data.games.iter().map(|g| (g.id.as_str(), g)).collect();

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Catalog summary pills (honest coverage note) + re-scan
            .child(
                viethoa_card(cx, dark).py_3().child(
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
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .child("Đối chiếu 3/5 kho danh mục (2 kho tra theo tên)"),
                                )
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
                                        .bg(cx.theme().secondary.opacity(0.75))
                                        .text_xs()
                                        .font_medium()
                                        .child(div().size(px(6.)).rounded_full().bg(col))
                                        .child(source_short_label(*src))
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(if err.is_some() {
                                                    "lỗi kết nối".to_string()
                                                } else {
                                                    format!("{cnt} dự án")
                                                }),
                                        )
                                })),
                        )
                        .child(
                            Button::new("vh-lib-rescan")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .loading(self.is_scanning_viethoa_library)
                                .label("Đối chiếu lại")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.scan_library_viethoa(true, window, cx);
                                })),
                        ),
                ),
            )
            .child(if report.matched_games.is_empty() {
                viethoa_card(cx, dark)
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
                            .child("Thử tab \"Khám phá & Tìm kiếm\" để tra theo tên trên Mê Việt Hóa & Game Thuần Việt — hoặc tự dịch trong Studio."),
                    )
                    .child(
                        Button::new("vh-lib-empty-studio")
                            .outline()
                            .small()
                            .icon(IconName::Palette)
                            .label("Mở Studio Tự Việt hóa")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                                if this.viethoa_tech_report.is_none()
                                    && !this.is_scanning_viethoa_tech
                                    && !this.data.games.is_empty()
                                {
                                    this.scan_library_viethoa_tech(window, cx);
                                }
                                cx.notify();
                            })),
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
                            .border_1()
                            .border_color(card_hairline_border(dark))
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
                                                            .child("Đã Việt hóa ✓")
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
                                                                .bg(cx.theme().secondary.opacity(0.75))
                                                                .text_xs()
                                                                .font_medium()
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(col.opacity(0.18)))
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.open_target(
                                                                            &url, window, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .size(px(6.))
                                                                        .rounded_full()
                                                                        .bg(col),
                                                                )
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
                                                                    .xsmall()
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    ),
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
        let dark = self.data.dark_mode;
        let already_vh = is_viethoa_tagged(game);
        let cached = self.viethoa_game_cache.get(&game.id);
        let tech_cached = self.viethoa_tech_cache.get(&game.id);
        let has_managed_patch = self.viethoa_managed_patch_game_ids.contains(&game.id);
        let has_update_conflict = has_managed_patch
            && matches!(game.status, crate::models::UpdateStatus::UpdateAvailable);
        let gid_open = game.id.clone();
        let gid_tech = game.id.clone();
        let gid_toggle = game.id.clone();
        let quick_links = build_fallback_search_links(game.display_name(), game.steam_appid);

        // Consistent status pill toggle: "✓ Đã Việt hóa" ⇄ "Chưa Việt hóa"
        let (pill_bg, pill_fg, pill_border) = if already_vh {
            (
                cx.theme().success.opacity(0.15),
                cx.theme().success,
                cx.theme().success.opacity(0.4),
            )
        } else {
            (
                cx.theme().secondary.opacity(0.6),
                cx.theme().muted_foreground,
                card_hairline_border(dark),
            )
        };
        let status_pill = div()
            .id("insp-vh-status-pill")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .px_2()
            .py_0p5()
            .rounded_full()
            .cursor_pointer()
            .bg(pill_bg)
            .border_1()
            .border_color(pill_border)
            .text_xs()
            .font_medium()
            .text_color(pill_fg)
            .hover(|s| s.bg(cx.theme().list_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                let tagged = this
                    .data
                    .games
                    .iter()
                    .find(|g| g.id == gid_toggle)
                    .map(is_viethoa_tagged)
                    .unwrap_or(false);
                if tagged {
                    if let Some(g) = this.data.games.iter_mut().find(|g| g.id == gid_toggle) {
                        g.tags.retain(|t| {
                            let lc = t.trim().to_lowercase();
                            !(lc.contains("việt hóa") || lc.contains("viet hoa"))
                        });
                    }
                    this.persist();
                    cx.notify();
                } else {
                    this.mark_game_as_viethoa(&gid_toggle, window, cx);
                }
            }))
            .child(
                Icon::new(if already_vh {
                    IconName::CircleCheck
                } else {
                    IconName::Plus
                })
                .xsmall(),
            )
            .child(if already_vh {
                "Đã Việt hóa"
            } else {
                "Chưa Việt hóa"
            });

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .p_3()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(card_hairline_border(dark))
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
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(Icon::new(IconName::BookOpen).xsmall().text_color(accent))
                            .child(div().text_xs().font_semibold().child("Việt hóa"))
                            .child(status_pill),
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
                                    .outline()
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
                                Button::new("insp-vh-techlab")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Palette)
                                    .label(
                                        tech_cached
                                            .map(|t| t.engine.short_badge())
                                            .unwrap_or("Tự dịch"),
                                    )
                                    .tooltip("Mở Studio Tự Việt hóa: phân tích Engine & tự dịch bằng AI cho game này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_viethoa_tech_for_game(gid_tech.clone(), window, cx);
                                    })),
                            )
                            .child(
                                Button::new("insp-vh-fullpage")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ExternalLink)
                                    .tooltip("Mở Việt hóa Studio đầy đủ cho game này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_viethoa_for_game(gid_open.clone(), window, cx);
                                    })),
                            ),
                    ),
            )
            .when(has_update_conflict, |card| {
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(cx.theme().danger.opacity(0.14))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .text_color(cx.theme().danger),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().danger)
                                .child("Game đang cài Patch Việt hóa — cập nhật bản mới có thể làm hỏng patch!"),
                        ),
                )
            })
            .when_some(tech_cached, |card, tech| {
                let fcol = match tech.feasibility {
                    crate::viethoa_tech::FeasibilityLevel::DirectTranslatable => cx.theme().success,
                    crate::viethoa_tech::FeasibilityLevel::AutoTranslateReady => cx.theme().info,
                    crate::viethoa_tech::FeasibilityLevel::ToolRequired => cx.theme().warning,
                    crate::viethoa_tech::FeasibilityLevel::ProtectedOrHard => cx.theme().danger,
                };
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(cx.theme().secondary.opacity(0.55))
                        .child(div().size(px(6.)).rounded_full().bg(fcol))
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child(tech.engine.label()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("· {}", tech.feasibility.label())),
                        )
                        .when(!tech.translatable_files.is_empty(), |r| {
                            r.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("· {} file text", tech.translatable_files.len())),
                            )
                        }),
                )
            })
            .when_some(cached, |card, rep| {
                if rep.results.is_empty() {
                    card.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa thấy trên 5 kho tự động — thử Studio Tự dịch hoặc các link tìm thêm bên dưới."),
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
                                    .bg(cx.theme().secondary.opacity(0.55))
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
                                                            .size(px(5.))
                                                            .rounded_full()
                                                            .bg(col),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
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
            // Footer: thin, muted text links
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x_2()
                    .gap_y_0p5()
                    .pt_1()
                    .border_t_1()
                    .border_color(card_hairline_border(dark))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground.opacity(0.8))
                            .child("Tìm thêm:"),
                    )
                    .children(quick_links.into_iter().take(3).enumerate().map(|(i, lnk)| {
                        let url = lnk.url.clone();
                        div()
                            .id(SharedString::from(format!("insp-vh-q-{i}")))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .cursor_pointer()
                            .hover(|s| s.text_color(cx.theme().foreground))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_target(&url, window, cx);
                            }))
                            .child(if i == 0 {
                                lnk.label.to_string()
                            } else {
                                format!("· {}", lnk.label)
                            })
                    })),
            )
            .into_any_element()
    }
}
