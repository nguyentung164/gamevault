use crate::app_updater;
use crate::link_tools::COMMON_ALL_HOSTS;
use crate::models::{
    GameEntry, StudioAccent, ThemePreset, UI_FONT_SIZE_MAX, UI_FONT_SIZE_MIN, UiFont,
    UpdateStatus, ViewMode, clamp_ui_font_size, format_bytes,
};
use crate::themes::{card_hairline_border, theme_swatch_color};
use crate::ui::{ActiveTab, AppUpdateUiState, GameVaultApp, SettingsSection};
use crate::ui_sections::{compact_version_short, render_game_mini_banner};
use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    switch::Switch,
    tag::Tag,
};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, black, div, point, prelude::FluentBuilder as _, px, rgb,
};

#[derive(Clone, Copy)]
enum PaletteAction {
    RunScan,
    CheckAllGames,
    CheckAppUpdate,
    SwitchTab(ActiveTab),
    RunCleanerScan,
    SetViewMode(ViewMode),
    ExportSites,
    ImportSites,
    ApplyTheme(ThemePreset),
    ApplyFont(UiFont),
    ApplyFontSize(f32),
}

struct PaletteCommand {
    id: String,
    title: String,
    subtitle: String,
    shortcut: Option<&'static str>,
    keywords: String,
    icon: IconName,
    theme_preview: Option<ThemePreset>,
    action: PaletteAction,
}

const IDM_DOWNLOADER_CMD: &str =
    r#""C:\Program Files (x86)\Internet Download Manager\IDMan.exe" /d {url} /n"#;
const JDOWNLOADER_CMD: &str = "jdownloader {url}";

impl GameVaultApp {
    fn collect_palette_matches(&self) -> (Vec<PaletteCommand>, Vec<GameEntry>, bool) {
        let raw_query = self.command_palette_query.trim();
        let command_only = raw_query.starts_with('>');
        let filter_text = if command_only {
            raw_query.trim_start_matches('>').trim()
        } else {
            raw_query
        };
        let query_folded = fold_vietnamese(filter_text);

        let all_commands = build_palette_commands(self.data.theme_preset, self.data.view_mode);
        let matched_commands: Vec<PaletteCommand> = all_commands
            .into_iter()
            .filter(|cmd| {
                if query_folded.is_empty() {
                    true
                } else {
                    matches_folded_query(&cmd.title, &query_folded)
                        || matches_folded_query(&cmd.subtitle, &query_folded)
                        || matches_folded_query(&cmd.keywords, &query_folded)
                }
            })
            .collect();

        let matched_games: Vec<GameEntry> = if command_only {
            Vec::new()
        } else {
            self.data
                .games
                .iter()
                .filter(|g| {
                    if query_folded.is_empty() {
                        return true;
                    }
                    matches_folded_query(g.display_name(), &query_folded)
                        || matches_folded_query(&g.name, &query_folded)
                        || matches_folded_query(&g.drive, &query_folded)
                        || matches_folded_query(&g.notes, &query_folded)
                        || g.tags
                            .iter()
                            .any(|t| matches_folded_query(t, &query_folded))
                })
                .take(15)
                .cloned()
                .collect()
        };

        let games_first = !matched_games.is_empty() && !query_folded.is_empty();
        (matched_commands, matched_games, games_first)
    }

    pub fn move_palette_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (cmds, games, games_first) = self.collect_palette_matches();
        let total = cmds.len() + games.len();
        if total == 0 {
            self.command_palette_selected = 0;
            return;
        }
        let cur = self.command_palette_selected.min(total - 1) as isize;
        let next = (cur + delta).rem_euclid(total as isize) as usize;
        self.command_palette_selected = next;

        // Convert logical flat index into scroll-list child index (accounting for section headers)
        let first_sec_len = if games_first { games.len() } else { cmds.len() };
        let child_ix = if first_sec_len == 0 {
            next + 1
        } else if next < first_sec_len {
            next + 1
        } else {
            next + 2
        };
        self.command_palette_scroll.scroll_to_item(child_ix);
        cx.notify();
    }

    pub fn execute_selected_palette_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (cmds, games, games_first) = self.collect_palette_matches();
        let total = cmds.len() + games.len();
        if total == 0 {
            return;
        }
        let idx = self.command_palette_selected.min(total - 1);
        if games_first {
            if idx < games.len() {
                let id = games[idx].id.clone();
                self.close_overlays(window, cx);
                self.navigate_to_game_and_tab(id, window, cx);
            } else {
                let action = cmds[idx - games.len()].action;
                self.run_palette_action(action, window, cx);
            }
        } else if idx < cmds.len() {
            let action = cmds[idx].action;
            self.run_palette_action(action, window, cx);
        } else {
            let id = games[idx - cmds.len()].id.clone();
            self.close_overlays(window, cx);
            self.navigate_to_game_and_tab(id, window, cx);
        }
    }

    fn run_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlays(window, cx);
        match action {
            PaletteAction::RunScan => self.run_scan(window, cx),
            PaletteAction::CheckAllGames => self.check_all_games(window, cx),
            PaletteAction::CheckAppUpdate => self.check_app_update(true, window, cx),
            PaletteAction::SwitchTab(tab) => {
                if tab == ActiveTab::History {
                    self.open_feed_tab(self.feed_sub_tab, window, cx);
                } else {
                    self.active_tab = tab;
                    cx.notify();
                }
            }
            PaletteAction::RunCleanerScan => {
                self.active_tab = ActiveTab::Cleaner;
                self.run_cleaner_scan(window, cx);
            }
            PaletteAction::SetViewMode(mode) => {
                self.set_view_mode(mode, cx);
                if !matches!(self.active_tab, ActiveTab::Library | ActiveTab::Updates) {
                    self.active_tab = ActiveTab::Library;
                    cx.notify();
                }
            }
            PaletteAction::ExportSites => self.export_sites_dialog(window, cx),
            PaletteAction::ImportSites => self.import_sites_dialog(window, cx),
            PaletteAction::ApplyTheme(preset) => {
                self.apply_theme_preset_ui(preset, window, cx);
            }
            PaletteAction::ApplyFont(font) => {
                self.apply_ui_font_ui(font, window, cx);
            }
            PaletteAction::ApplyFontSize(sz) => {
                self.apply_ui_font_size_ui(sz, window, cx);
            }
        }
    }

    /// Global Command Palette overlay (`Ctrl+K`) with full ↑ / ↓ / Enter Raycast navigation.
    pub fn render_command_palette(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.command_palette_open {
            return None;
        }

        let raw_query = self.command_palette_query.trim();
        let (matched_commands, matched_games, games_first) = self.collect_palette_matches();
        let has_commands = !matched_commands.is_empty();
        let has_games = !matched_games.is_empty();
        let total_matches = matched_commands.len() + matched_games.len();
        let active_idx = if total_matches == 0 {
            0
        } else {
            self.command_palette_selected.min(total_matches - 1)
        };
        let query_display = raw_query.to_string();
        let cmd_offset = if games_first { matched_games.len() } else { 0 };
        let game_offset = if games_first { 0 } else { matched_commands.len() };

        let dark = self.data.dark_mode;
        let modal = div()
            .w_full()
            .max_w(px(600.))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_2xl()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "up" => {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.move_palette_selection(-1, cx);
                    }
                    "down" => {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.move_palette_selection(1, cx);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.execute_selected_palette_item(window, cx);
                    }
                    "escape" => {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.close_overlays(window, cx);
                    }
                    _ => {}
                }
            }))
            // Top search bar (recessed FM27 Studio surface-well bar, zero 1px border)
            .child(
                div()
                    .p_2p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(crate::themes::surface_well(dark, cx.theme()))
                            .child(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Input::new(&self.command_palette_input)
                                            .appearance(false)
                                            .bordered(false),
                                    ),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(cx.theme().secondary)
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Esc"),
                            )
                            .child(
                                Button::new("cp-close-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .tooltip("Đóng (Esc)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_overlays(window, cx);
                                    })),
                            ),
                    ),
            )
            // Scrollable results body with explicit height + ScrollHandle + native vertical scrollbar
            .child({
                let results_h = if total_matches == 0 {
                    156.0
                } else {
                    ((total_matches as f32) * 54.0 + 72.0).clamp(180.0, 420.0)
                };
                div()
                    .relative()
                    .w_full()
                    .h(px(results_h))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("cmd-palette-results")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.command_palette_scroll)
                            .p_2()
                            .pr_3()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .when(!has_commands && !has_games, |el| {
                                el.child(
                                    div()
                                        .py_8()
                                        .px_4()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .child(
                                            Icon::new(IconName::Search)
                                                .large()
                                                .text_color(cx.theme().muted_foreground),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .text_color(cx.theme().foreground)
                                                .child(format!(
                                                    "Không tìm thấy kết quả cho \"{}\"",
                                                    query_display
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Thử nhập tên game, ổ đĩa, thẻ hoặc gõ '>' để lọc lệnh nhanh"),
                                        ),
                                )
                            })
                            // Matching Games section (shown first when actively searching without '>')
                            .when(games_first, |el| {
                                el.child(render_palette_section_header(
                                    format!("Game phù hợp ({})", matched_games.len()),
                                    cx,
                                ))
                                .children(matched_games.iter().enumerate().map(|(idx, game)| {
                                    let is_active = game_offset + idx == active_idx;
                                    render_palette_game_row(idx, game, is_active, cx)
                                }))
                            })
                            // Quick Commands section
                            .when(has_commands, |el| {
                                el.child(render_palette_section_header(
                                    format!("Lệnh nhanh ({})", matched_commands.len()),
                                    cx,
                                ))
                                .children(matched_commands.into_iter().enumerate().map(|(idx, cmd)| {
                                    let is_active = cmd_offset + idx == active_idx;
                                    render_palette_command_row(idx, cmd, is_active, cx)
                                }))
                            })
                            // Browse Games section when query is empty
                            .when(has_games && !games_first, |el| {
                                el.child(render_palette_section_header(
                                    format!(
                                        "Thư viện ({}/{})",
                                        matched_games.len(),
                                        self.data.games.len()
                                    ),
                                    cx,
                                ))
                                .children(matched_games.iter().enumerate().map(|(idx, game)| {
                                    let is_active = game_offset + idx == active_idx;
                                    render_palette_game_row(idx, game, is_active, cx)
                                }))
                            }),
                    )
                    .vertical_scrollbar(&self.command_palette_scroll)
            })
            // Raycast-style keyboard hint footer
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_3p5()
                    .py_2()
                    .bg(cx.theme().secondary.opacity(0.6))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("↑↓ di chuyển • Enter mở • '>' chỉ lọc lệnh")
                    .child(format!("{total_matches} mục")),
            );

        Some(
            div()
                .id("cmd-palette-backdrop")
                .absolute()
                .inset_0()
                .bg(black().opacity(0.55))
                .flex()
                .items_start()
                .justify_center()
                .pt(px(68.))
                .px_4()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.close_overlays(window, cx);
                    }),
                )
                .child(modal)
                .into_any_element(),
        )
    }

    /// Full Settings workspace tab (`ActiveTab::Settings`) — 2-column Raycast/Linear layout:
    /// unified 56px PageHeader (title + search) · sticky section index (left) · section content (right).
    pub fn render_settings_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hairline = card_hairline_border(self.data.dark_mode);
        let active_section = self.settings_section;
        let query = self.settings_search_query.trim().to_string();
        let query_folded = fold_vietnamese(&query);
        let searching = !query_folded.is_empty();

        // ── Unified FM27 Studio Settings Header (borderless tonal bar + recessed search well) ──
        let page_header = div()
            .w_full()
            .flex_shrink_0()
            .px_5()
            .pt_3()
            .pb_1()
            .child(
                div()
                    .w_full()
                    .max_w(px(1280.))
                    .mx_auto()
                    .px_4()
                    .py_3()
                    .rounded_2xl()
                    .bg(cx.theme().group_box)
                    .shadow_xs()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_base()
                                    .font_bold()
                                    .text_color(cx.theme().foreground)
                                    .child("Cài đặt Studio"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child("Giao diện, màu nhấn, tải xuống, quét thư viện, khay hệ thống và cập nhật ứng dụng"),
                            ),
                    )
                    .child(
                        div()
                            .w(px(300.))
                            .h(px(32.))
                            .px_2p5()
                            .rounded_lg()
                            .bg(crate::themes::surface_well(self.data.dark_mode, cx.theme()))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                Input::new(&self.settings_search_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .cleanable(true)
                                    .prefix(
                                        Icon::new(IconName::Search)
                                            .xsmall()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            ),
                    ),
            );

        // ── Left column: fixed section index (FM27 Studio tonal elevated active pill, no left bar) ──
        let nav = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .w(px(196.))
            .flex_shrink_0()
            .pt_3()
            .children(SettingsSection::ALL.into_iter().enumerate().map(|(idx, section)| {
                let is_active = !searching && section == active_section;
                let match_count = if searching {
                    SettingsItem::ALL
                        .iter()
                        .filter(|it| it.section() == section && it.matches(&query_folded))
                        .count()
                } else {
                    0
                };
                div()
                    .id(SharedString::from(format!("settings-nav-{idx}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2p5()
                    .h(px(32.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .text_xs()
                    .when(is_active, |el| {
                        el.bg(cx.theme().secondary)
                            .text_color(cx.theme().foreground)
                            .font_semibold()
                    })
                    .when(!is_active, |el| {
                        el.text_color(cx.theme().muted_foreground).hover(|s| {
                            s.bg(crate::themes::surface_row_hover(self.data.dark_mode))
                                .text_color(cx.theme().foreground)
                        })
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings_nav_select_section(section, window, cx);
                    }))
                    .child(
                        Icon::new(settings_section_icon(section))
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(if is_active {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(section.label()))
                    .when(match_count > 0, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(crate::themes::accent_soft(cx.theme()))
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child(match_count.to_string()),
                        )
                    })
            }));

        // ── Right column content ──
        let content: AnyElement = if searching {
            let matched: Vec<SettingsItem> = SettingsItem::ALL
                .into_iter()
                .filter(|it| it.matches(&query_folded))
                .collect();
            if matched.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .py_12()
                    .child(
                        Icon::new(IconName::Search)
                            .large()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .child(format!("Không có mục cài đặt nào khớp \"{query}\"")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Thử từ khóa khác như \"theme\", \"font\", \"host\", \"khay\", \"cập nhật\"…"),
                    )
                    .into_any_element()
            } else {
                let total = matched.len();
                let mut col = div().flex().flex_col().gap_5().w_full().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_lg()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Kết quả tìm kiếm"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{total} mục khớp \"{query}\" trên tất cả các nhóm")),
                        ),
                );
                for (sec_idx, section) in SettingsSection::ALL.into_iter().enumerate() {
                    let items: Vec<SettingsItem> = matched
                        .iter()
                        .copied()
                        .filter(|it| it.section() == section)
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    let rendered: Vec<AnyElement> = items
                        .into_iter()
                        .map(|it| self.render_settings_item(it, cx))
                        .collect();
                    col = col.child(
                        div()
                            .flex()
                            .flex_col()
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
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(Icon::new(settings_section_icon(section)).xsmall())
                                            .child(section.label()),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "settings-open-sec-{sec_idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ArrowRight)
                                        .label("Mở nhóm")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.settings_nav_select_section(section, window, cx);
                                        })),
                                    ),
                            )
                            .child(settings_group_card(rendered, hairline, cx)),
                    );
                }
                col.into_any_element()
            }
        } else {
            let items: Vec<AnyElement> = SettingsItem::ALL
                .into_iter()
                .filter(|it| it.section() == active_section)
                .map(|it| self.render_settings_item(it, cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_4()
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(32.))
                                .flex_shrink_0()
                                .rounded_lg()
                                .bg(cx.theme().primary.opacity(0.14))
                                .text_color(cx.theme().primary)
                                .child(Icon::new(settings_section_icon(active_section)).small()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .child(active_section.label()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(settings_section_desc(active_section)),
                                ),
                        ),
                )
                .child(settings_group_card(items, hairline, cx))
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(page_header)
            .child(
                div().flex_1().min_h_0().w_full().child(
                    div()
                        .h_full()
                        .w_full()
                        .max_w(px(1280.))
                        .mx_auto()
                        .px_5()
                        .flex()
                        .flex_row()
                        .gap_5()
                        .child(nav)
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(
                                    div()
                                        .id("settings-scroll")
                                        .size_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&self.settings_scroll)
                                        .pt_4()
                                        .pb_8()
                                        .pr_3()
                                        .child(div().w_full().max_w(px(880.)).child(content)),
                                )
                                .vertical_scrollbar(&self.settings_scroll),
                        ),
                ),
            )
            .into_any_element()
    }

    /// Select a settings section from the left index (clears any active settings search).
    fn settings_nav_select_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_section = section;
        if !self.settings_search_query.is_empty() {
            self.settings_search_query.clear();
            self.settings_search_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.settings_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// Render one settings entry (row or block) — shared by section view and search results.
    fn render_settings_item(&self, item: SettingsItem, cx: &mut Context<Self>) -> AnyElement {
        let hairline = card_hairline_border(self.data.dark_mode);
        let games_len = self.data.games.len();
        match item {
            // ───────────────────────────── Giao diện ─────────────────────────────
            SettingsItem::LivePreview => {
                let update_count = self
                    .data
                    .games
                    .iter()
                    .filter(|g| matches!(g.status, UpdateStatus::UpdateAvailable))
                    .count();
                let sample = self.data.games.first().cloned();
                let caption = format!(
                    "Dữ liệu thật từ thư viện • {} • {} + JetBrains Mono • {}px",
                    self.data.theme_preset.label(),
                    self.data.ui_font.label(),
                    clamp_ui_font_size(self.data.ui_font_size_px) as u32
                );

                let game_row = match sample {
                    Some(g) => {
                        let ver = g
                            .effective_version()
                            .map(compact_version_short)
                            .unwrap_or_else(|| "Chưa rõ phiên bản".to_string());
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2p5()
                            .p_2()
                            .rounded_lg()
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(hairline)
                            .child(render_game_mini_banner(&g, 54.0, 30.0, cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .child(g.display_name().to_string()),
                                    )
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(format!("{ver} • Ổ {}", g.drive)),
                                    ),
                            )
                            .child(render_compact_status_tag(&g.status))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .bg(cx.theme().primary)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().primary_foreground)
                                    .child(Icon::new(IconName::Play).xsmall())
                                    .child("Chơi"),
                            )
                            .into_any_element()
                    }
                    None => div()
                        .p_3()
                        .rounded_lg()
                        .bg(cx.theme().group_box)
                        .border_1()
                        .border_color(hairline)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Thư viện trống — thêm thư mục game để xem trước bằng dữ liệu thật.")
                        .into_any_element(),
                };

                let preview = div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .h(px(136.))
                    .rounded_2xl()
                    .overflow_hidden()
                    .bg(cx.theme().background)
                    .child(
                        div()
                            .w(px(132.))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .p_2()
                            .bg(cx.theme().sidebar)
                            .children(
                                [
                                    ("Tổng quan", IconName::ChartPie, false),
                                    ("Tất cả game", IconName::LayoutDashboard, true),
                                    ("Cài đặt", IconName::Settings, false),
                                ]
                                .into_iter()
                                .map(|(lbl, icon, active)| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(26.))
                                        .px_2()
                                        .rounded_lg()
                                        .text_xs()
                                        .when(active, |el| {
                                            el.bg(cx.theme().secondary)
                                                .font_semibold()
                                                .text_color(cx.theme().foreground)
                                        })
                                        .when(!active, |el| {
                                            el.text_color(cx.theme().muted_foreground)
                                        })
                                        .child(
                                            Icon::new(icon).xsmall().text_color(if active {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().muted_foreground
                                            }),
                                        )
                                        .child(lbl)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .flex()
                            .flex_col()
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
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground)
                                            .child("Thư viện"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "{games_len} game • {update_count} bản mới"
                                            )),
                                    ),
                            )
                            .child(game_row),
                    );

                settings_block("Xem trước trực tiếp", caption, None, preview, cx)
            }

            SettingsItem::Theme => {
                let current_preset = self.data.theme_preset;
                let current_accent = self.data.studio_accent;
                let is_studio = matches!(
                    current_preset,
                    ThemePreset::DefaultDark | ThemePreset::DefaultLight
                );
                let accent_row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .pb_1()
                    .child(
                        div()
                            .w(px(52.))
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(IconName::Palette).xsmall())
                            .child("Nhấn"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .flex_1()
                            .children(StudioAccent::ALL.into_iter().map(|acc| {
                                let selected = is_studio && current_accent == acc;
                                let swatch = crate::themes::studio_accent_swatch(acc);
                                div()
                                    .id(SharedString::from(format!("settings-accent-{acc:?}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .text_xs()
                                    .when(selected, |el| {
                                        el.bg(crate::themes::accent_soft(cx.theme()))
                                            .text_color(cx.theme().primary)
                                            .font_semibold()
                                    })
                                    .when(!selected, |el| {
                                        el.bg(cx.theme().secondary)
                                            .text_color(cx.theme().muted_foreground)
                                            .hover(|s| {
                                                s.bg(crate::themes::surface_elevated_hover(
                                                    self.data.dark_mode,
                                                    cx.theme(),
                                                ))
                                                .text_color(cx.theme().foreground)
                                            })
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_studio_accent_ui(acc, window, cx);
                                    }))
                                    .child(div().size(px(12.)).rounded_full().bg(swatch))
                                    .child(acc.label())
                            })),
                    );

                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(accent_row)
                    .children(
                        [
                            ("Sáng", IconName::Sun, &ThemePreset::LIGHT[..]),
                            ("Tối", IconName::Moon, &ThemePreset::DARK[..]),
                        ]
                        .into_iter()
                        .map(|(title, icon, presets)| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(52.))
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(Icon::new(icon).xsmall())
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_2()
                                        .flex_1()
                                        .min_w_0()
                                        .children(presets.iter().copied().map(|preset| {
                                            let is_active = current_preset == preset;
                                            let (bg_col, accent_col) = theme_swatch_color(preset);
                                            let card_col = theme_card_preview_color(preset);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "settings-theme-{preset:?}"
                                                )))
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_1p5()
                                                .p_1p5()
                                                .rounded_xl()
                                                .cursor_pointer()
                                                .when(is_active, |el| {
                                                    el.bg(crate::themes::accent_soft(cx.theme()))
                                                })
                                                .when(!is_active, |el| {
                                                    el.bg(crate::themes::surface_well(
                                                        self.data.dark_mode,
                                                        cx.theme(),
                                                    ))
                                                    .hover(|s| s.bg(cx.theme().secondary))
                                                })
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.apply_theme_preset_ui(preset, window, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .h(px(26.))
                                                        .w_full()
                                                        .rounded_lg()
                                                        .bg(bg_col)
                                                        .px_1p5()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .child(render_mini_swatch(card_col, cx))
                                                                .child(render_mini_swatch(accent_col, cx)),
                                                        )
                                                        .child(
                                                            div()
                                                                .h(px(6.))
                                                                .w(px(16.))
                                                                .rounded_full()
                                                                .bg(accent_col),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_1()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_medium()
                                                                .truncate()
                                                                .text_color(if is_active {
                                                                    cx.theme().primary
                                                                } else {
                                                                    cx.theme().foreground
                                                                })
                                                                .child(preset.label()),
                                                        )
                                                        .when(is_active, |el| {
                                                            el.child(
                                                                Icon::new(IconName::CircleCheck)
                                                                    .xsmall()
                                                                    .text_color(cx.theme().primary),
                                                            )
                                                        }),
                                                )
                                        })),
                                )
                        }),
                    );
                settings_block(
                    "Chủ đề màu & Màu nhấn Studio",
                    "Studio Obsidian / Porcelain với 4 màu nhấn (Emerald, Sapphire, Gold, Crimson) cùng 8 chủ đề bổ sung.",
                    None,
                    body,
                    cx,
                )
            }

            SettingsItem::Font => {
                let current_font = self.data.ui_font;
                let sample_text = format!("Thư viện • {games_len} game • Tiếng Việt có dấu");
                let body = div().flex().flex_col().gap_2().children(UiFont::ALL.chunks(2).map(|row| {
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .w_full()
                        .children(row.iter().copied().map(|font_opt| {
                            let is_active = current_font == font_opt;
                            let fam = SharedString::from(font_opt.family_name());
                            div()
                                .id(SharedString::from(format!("settings-font-{font_opt:?}")))
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(crate::themes::accent_soft(cx.theme()))
                                })
                                .when(!is_active, |el| {
                                    el.bg(crate::themes::surface_well(
                                        self.data.dark_mode,
                                        cx.theme(),
                                    ))
                                    .hover(|s| s.bg(cx.theme().secondary))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_ui_font_ui(font_opt, window, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_1p5()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .font_family(fam.clone())
                                                .text_sm()
                                                .font_semibold()
                                                .truncate()
                                                .text_color(if is_active {
                                                    cx.theme().primary
                                                } else {
                                                    cx.theme().foreground
                                                })
                                                .child(font_opt.label()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1()
                                                .flex_shrink_0()
                                                .child(
                                                    div()
                                                        .px_1p5()
                                                        .rounded_md()
                                                        .bg(cx.theme().group_box)
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(font_opt.style_tag()),
                                                )
                                                .when(is_active, |el| {
                                                    el.child(
                                                        Icon::new(IconName::CircleCheck)
                                                            .xsmall()
                                                            .text_color(cx.theme().primary),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .font_family(fam)
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(sample_text.clone()),
                                )
                        }))
                }));
                settings_block(
                    "Font chữ",
                    "Chuẩn FM27 Studio: Plus Jakarta Sans + JetBrains Mono (tích hợp sẵn, đầy đủ tiếng Việt có dấu).",
                    None,
                    body,
                    cx,
                )
            }

            SettingsItem::FontSize => {
                let current_font_size = clamp_ui_font_size(self.data.ui_font_size_px);
                let control = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.85))
                    .children(
                        [
                            (14.0f32, "Nhỏ"),
                            (16.0f32, "Vừa"),
                            (17.0f32, "Lớn"),
                            (18.0f32, "Rất lớn"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (sz, lbl))| {
                            let active = (current_font_size - sz).abs() < 0.25;
                            Button::new(SharedString::from(format!("settings-fsz-preset-{idx}")))
                                .xsmall()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.ghost())
                                .label(lbl)
                                .tooltip(format!("{lbl} ({}px)", sz as u32))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_ui_font_size_ui(sz, window, cx);
                                }))
                        }),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(16.))
                            .mx_1()
                            .bg(cx.theme().border.opacity(0.6)),
                    )
                    .child(
                        Button::new("settings-fsz-dec")
                            .ghost()
                            .xsmall()
                            .label("−")
                            .disabled(current_font_size <= UI_FONT_SIZE_MIN)
                            .tooltip("Giảm cỡ chữ (-1px)")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_ui_font_size_ui(current_font_size - 1.0, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .w(px(40.))
                            .text_center()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child(format!("{}px", current_font_size as u32)),
                    )
                    .child(
                        Button::new("settings-fsz-inc")
                            .ghost()
                            .xsmall()
                            .label("+")
                            .disabled(current_font_size >= UI_FONT_SIZE_MAX)
                            .tooltip("Tăng cỡ chữ (+1px)")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_ui_font_size_ui(current_font_size + 1.0, window, cx);
                            })),
                    );
                settings_row(
                    "Cỡ chữ",
                    "Co giãn đồng bộ chữ, danh sách và bảng chi tiết • \"Vừa\" là mặc định (16px).",
                    control,
                    cx,
                )
            }

            SettingsItem::InspectorWidth => {
                let inspector_w = self.data.inspector_width_px.unwrap_or(420.0);
                let has_custom = self.data.inspector_width_px.is_some();
                settings_row(
                    "Độ rộng bảng chi tiết",
                    format!(
                        "Hiện tại {inspector_w:.0}px (mặc định 420px) — kéo viền trái bảng chi tiết để chỉnh."
                    ),
                    Button::new("settings-reset-inspector-width")
                        .outline()
                        .small()
                        .icon(IconName::RotateCw)
                        .label("Đặt lại")
                        .disabled(!has_custom)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.data.inspector_width_px = None;
                            this.persist();
                            cx.notify();
                        })),
                    cx,
                )
            }

            // ─────────────────────────── Tải xuống & Host ───────────────────────────
            SettingsItem::HostPriority => {
                let preferred = self.data.host_prefs.preferred_order.clone();
                let hidden = self.data.host_prefs.hidden_hosts.clone();
                let total = preferred.len();
                let others: Vec<&'static str> = COMMON_ALL_HOSTS
                    .iter()
                    .copied()
                    .filter(|h| !preferred.iter().any(|p| p.eq_ignore_ascii_case(h)))
                    .collect();
                let is_hidden_fn =
                    |host: &str| hidden.iter().any(|h| h.eq_ignore_ascii_case(host));

                let host_row = |idx: usize,
                                host: String,
                                ranked: bool,
                                cx: &mut Context<Self>|
                 -> AnyElement {
                    let is_hidden = is_hidden_fn(&host);
                    let host_toggle = host.clone();
                    let host_up = host.clone();
                    let host_down = host.clone();
                    let is_first = idx == 0;
                    let is_last = idx + 1 >= total;
                    div()
                        .id(SharedString::from(format!(
                            "settings-host-row-{}-{idx}",
                            if ranked { "r" } else { "o" }
                        )))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(36.))
                        .px_2()
                        .rounded_lg()
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .child(
                            div()
                                .w(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .justify_center()
                                .py_0p5()
                                .rounded_md()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_xs()
                                .font_semibold()
                                .when(ranked && idx < 3, |el| {
                                    el.bg(cx.theme().primary.opacity(0.14))
                                        .text_color(cx.theme().primary)
                                })
                                .when(!(ranked && idx < 3), |el| {
                                    el.bg(cx.theme().secondary)
                                        .text_color(cx.theme().muted_foreground)
                                })
                                .child(if ranked {
                                    format!("#{}", idx + 1)
                                } else {
                                    "—".to_string()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .when(is_hidden, |el| {
                                    el.line_through().text_color(cx.theme().muted_foreground)
                                })
                                .child(host.clone()),
                        )
                        .child(
                            Switch::new(SharedString::from(format!(
                                "settings-host-vis-{}-{idx}",
                                if ranked { "r" } else { "o" }
                            )))
                            .small()
                            .checked(!is_hidden)
                            .tooltip(if is_hidden {
                                "Đang ẩn — bật để hiện host này trong danh sách link"
                            } else {
                                "Đang hiện — tắt để ẩn host này"
                            })
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                this.toggle_hidden_host(&host_toggle, cx);
                            })),
                        )
                        .when(ranked, |el| {
                            el.child(
                                Button::new(SharedString::from(format!("settings-host-up-{idx}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ArrowUp)
                                    .tooltip("Đưa lên trên")
                                    .disabled(is_first)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.move_preferred_host(&host_up, -1, cx);
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "settings-host-down-{idx}"
                                )))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ArrowDown)
                                .tooltip("Đưa xuống dưới")
                                .disabled(is_last)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_preferred_host(&host_down, 1, cx);
                                })),
                            )
                        })
                        .when(!ranked, |el| el.child(div().w(px(52.)).flex_shrink_0()))
                        .into_any_element()
                };

                let ranked_rows: Vec<AnyElement> = preferred
                    .into_iter()
                    .enumerate()
                    .map(|(idx, host)| host_row(idx, host, true, cx))
                    .collect();
                let other_rows: Vec<AnyElement> = others
                    .into_iter()
                    .enumerate()
                    .map(|(idx, host)| host_row(idx, host.to_string(), false, cx))
                    .collect();
                let has_others = !other_rows.is_empty();

                let body = div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .p_1()
                    .rounded_lg()
                    .bg(cx.theme().background.opacity(0.35))
                    .border_1()
                    .border_color(hairline)
                    .children(ranked_rows)
                    .when(has_others, |el| {
                        el.child(
                            div()
                                .px_2()
                                .pt_2()
                                .pb_1()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child("Host khác (chưa xếp hạng)"),
                        )
                        .children(other_rows)
                    });

                let hidden_caption = if hidden.is_empty() {
                    "Đang hiện tất cả host".to_string()
                } else {
                    format!("Đang ẩn {} host", hidden.len())
                };
                settings_block(
                    "Thứ tự ưu tiên host",
                    "Host xếp trên được hiển thị trước trong Link tải. Công tắc để ẩn/hiện từng host.",
                    Some(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(hidden_caption)
                            .into_any_element(),
                    ),
                    body,
                    cx,
                )
            }

            SettingsItem::ExternalDownloader => {
                let current_dl_cmd = self.data.host_prefs.external_downloader_cmd.trim().to_string();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.downloader_cmd_input)),
                            )
                            .child(
                                Button::new("settings-save-dl-cmd")
                                    .primary()
                                    .small()
                                    .icon(IconName::Check)
                                    .label("Lưu lệnh")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_downloader_cmd(window, cx);
                                    })),
                            ),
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
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Mẫu nhanh:"),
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
                                    .child(
                                        Button::new("settings-dl-preset-browser")
                                            .xsmall()
                                            .when(current_dl_cmd.is_empty(), |b| b.primary())
                                            .when(!current_dl_cmd.is_empty(), |b| b.ghost())
                                            .icon(IconName::Globe)
                                            .label("Trình duyệt")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.downloader_cmd_input
                                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                                this.save_downloader_cmd(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("settings-dl-preset-idm")
                                            .xsmall()
                                            .when(current_dl_cmd == IDM_DOWNLOADER_CMD, |b| b.primary())
                                            .when(current_dl_cmd != IDM_DOWNLOADER_CMD, |b| b.ghost())
                                            .icon(IconName::SquareTerminal)
                                            .label("IDM")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.downloader_cmd_input.update(cx, |s, cx| {
                                                    s.set_value(IDM_DOWNLOADER_CMD, window, cx)
                                                });
                                                this.save_downloader_cmd(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("settings-dl-preset-jd")
                                            .xsmall()
                                            .when(current_dl_cmd == JDOWNLOADER_CMD, |b| b.primary())
                                            .when(current_dl_cmd != JDOWNLOADER_CMD, |b| b.ghost())
                                            .icon(IconName::SquareTerminal)
                                            .label("JDownloader")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.downloader_cmd_input.update(cx, |s, cx| {
                                                    s.set_value(JDOWNLOADER_CMD, window, cx)
                                                });
                                                this.save_downloader_cmd(window, cx);
                                            })),
                                    ),
                            ),
                    );
                settings_block(
                    "Trình tải ngoài",
                    "IDM / JDownloader / trình duyệt. Dùng {url} để chèn địa chỉ tải; để trống = mở bằng trình duyệt mặc định.",
                    None,
                    body,
                    cx,
                )
            }

            // ─────────────────────────── Quét & Theo dõi ───────────────────────────
            SettingsItem::LiveWatcher => settings_row(
                "Tự theo dõi thư mục game",
                "Tự quét lại thư viện sau 1.5 giây khi có thư mục game mới được thêm hoặc xóa.",
                Switch::new("settings-sw-live-watcher")
                    .checked(self.data.auto_watch_folders)
                    .on_change(cx.listener(|this, val: &bool, window, cx| {
                        this.toggle_auto_watch_folders(*val, window, cx);
                    })),
                cx,
            ),

            SettingsItem::AutoCheckInterval => {
                let auto_interval = self.data.auto_check_interval_hours;
                let interval_options: [(u32, &'static str); 4] =
                    [(0, "Tắt"), (6, "6 giờ"), (12, "12 giờ"), (24, "24 giờ")];
                let control = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.85))
                    .children(interval_options.into_iter().map(|(hours, label)| {
                        let active = auto_interval == hours;
                        Button::new(SharedString::from(format!("settings-autocheck-{hours}h")))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.ghost())
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_auto_check_interval(hours, window, cx);
                            }))
                    }));
                settings_row(
                    "Chu kỳ tự kiểm tra cập nhật",
                    "Chạy nền kiểm tra phiên bản mới và gửi thông báo Windows khi có bản cập nhật.",
                    control,
                    cx,
                )
            }

            SettingsItem::ExeFallback => settings_row(
                "Lấy phiên bản từ file .exe (dự phòng)",
                "Khi không đọc được phiên bản từ file cấu hình/Steam, dùng thông tin phiên bản của file .exe. Thư viện sẽ được quét lại sau khi đổi.",
                Switch::new("settings-sw-exe-fallback")
                    .checked(self.data.use_exe_version_fallback)
                    .on_change(cx.listener(|this, val: &bool, window, cx| {
                        this.toggle_exe_version_fallback(*val, window, cx);
                    })),
                cx,
            ),

            SettingsItem::Collections => {
                let collections = self.data.custom_collections.clone();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.new_collection_input)),
                            )
                            .child(
                                Button::new("settings-add-collection")
                                    .outline()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label("Thêm")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_custom_collection(window, cx);
                                    })),
                            ),
                    )
                    .child(if collections.is_empty() {
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.5))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa có bộ sưu tập nào. Nhập tên thẻ phía trên rồi bấm \"Thêm\".")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_1p5()
                            .children(collections.into_iter().enumerate().map(|(idx, tag)| {
                                let tag_remove = tag.clone();
                                let tagged_games = self
                                    .data
                                    .games
                                    .iter()
                                    .filter(|g| g.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)))
                                    .count();
                                div()
                                    .id(SharedString::from(format!("settings-col-chip-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .pl_2p5()
                                    .pr_0p5()
                                    .py_0p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.6))
                                    .border_1()
                                    .border_color(hairline)
                                    .child(div().text_xs().font_medium().child(tag.clone()))
                                    .when(tagged_games > 0, |el| {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .rounded_full()
                                                .bg(cx.theme().group_box)
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("{tagged_games}")),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "settings-col-rm-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .tooltip("Xóa bộ sưu tập")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_custom_collection(&tag_remove, cx);
                                        })),
                                    )
                            }))
                            .into_any_element()
                    });
                settings_block(
                    "Bộ sưu tập & thẻ",
                    "Danh sách thẻ để gắn nhanh trong bảng chi tiết và lọc thư viện game.",
                    None,
                    body,
                    cx,
                )
            }

            // ─────────────────────────── Khay & Thông báo ───────────────────────────
            SettingsItem::MinimizeToTray => settings_row(
                "Thu nhỏ xuống khay khi bấm đóng (×)",
                "Giữ GameVault chạy nền để theo dõi thư mục & kiểm tra bản mới. Chuột phải biểu tượng ở khay để thoát hẳn.",
                Switch::new("settings-sw-min-tray")
                    .checked(self.data.minimize_to_tray)
                    .on_change(cx.listener(|this, val: &bool, window, cx| {
                        this.toggle_minimize_to_tray(*val, window, cx);
                    })),
                cx,
            ),

            SettingsItem::UpdateNotifications => {
                let interval = self.data.auto_check_interval_hours;
                let (label, color) = if interval == 0 {
                    ("Đang tắt".to_string(), cx.theme().muted_foreground)
                } else {
                    (format!("Mỗi {interval} giờ"), cx.theme().success)
                };
                settings_row(
                    "Thông báo Windows khi có bản mới",
                    "Gửi thông báo hệ thống sau mỗi lần kiểm tra nền phát hiện bản cập nhật. Đổi chu kỳ ở nhóm \"Quét & Theo dõi\".",
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(color.opacity(0.14))
                        .text_xs()
                        .font_semibold()
                        .text_color(color)
                        .child(label),
                    cx,
                )
            }

            // ─────────────────────────── Cập nhật app ───────────────────────────
            SettingsItem::AppUpdate => {
                let (status_text, status_color, available_release, is_busy) =
                    match &self.app_update_state {
                        AppUpdateUiState::Idle => (
                            "Chưa kiểm tra trong phiên này.".to_string(),
                            cx.theme().muted_foreground,
                            None,
                            false,
                        ),
                        AppUpdateUiState::Checking => (
                            "Đang kết nối GitHub Releases để kiểm tra bản mới...".to_string(),
                            cx.theme().primary,
                            None,
                            true,
                        ),
                        AppUpdateUiState::UpToDate {
                            checked_at,
                            latest_tag,
                        } => {
                            let time_s = checked_at.with_timezone(&Local).format("%H:%M %d/%m");
                            let tag_note = latest_tag
                                .as_deref()
                                .map(|t| format!(" (mới nhất: {t})"))
                                .unwrap_or_default();
                            (
                                format!("Bạn đang dùng bản mới nhất{tag_note} • Kiểm tra lúc {time_s}"),
                                cx.theme().success,
                                None,
                                false,
                            )
                        }
                        AppUpdateUiState::NoReleasesYet { checked_at } => {
                            let time_s = checked_at.with_timezone(&Local).format("%H:%M %d/%m");
                            (
                                format!("Chưa có bản phát hành nào trên GitHub Releases • Kiểm tra lúc {time_s}"),
                                cx.theme().muted_foreground,
                                None,
                                false,
                            )
                        }
                        AppUpdateUiState::Available(rel) => (
                            format!(
                                "Đã có phiên bản mới {} ({}) — sẵn sàng cập nhật ngay trong ứng dụng!",
                                rel.tag_name,
                                if rel.asset_size > 0 {
                                    format_bytes(rel.asset_size)
                                } else {
                                    rel.asset_name.clone()
                                }
                            ),
                            cx.theme().success,
                            Some(rel.clone()),
                            false,
                        ),
                        AppUpdateUiState::Downloading {
                            release,
                            downloaded,
                            total,
                            stage_label,
                        } => {
                            let progress_txt = if let Some(t) = total.filter(|&t| t > 0) {
                                let pct = ((*downloaded as f64 / t as f64) * 100.0).round() as u32;
                                format!(
                                    "{stage_label} ({pct}% • {} / {})",
                                    format_bytes(*downloaded),
                                    format_bytes(t)
                                )
                            } else {
                                stage_label.clone()
                            };
                            (progress_txt, cx.theme().primary, Some(release.clone()), true)
                        }
                        AppUpdateUiState::Installing { release } => (
                            format!(
                                "Đang thay thế GameVault.exe sang {} và khởi động lại...",
                                release.tag_name
                            ),
                            cx.theme().primary,
                            Some(release.clone()),
                            true,
                        ),
                        AppUpdateUiState::Error { message, release } => (
                            format!("Lỗi: {message}"),
                            cx.theme().danger,
                            release.clone(),
                            false,
                        ),
                    };

                let body = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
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
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_sm()
                                            .font_semibold()
                                            .child(format!("v{}", app_updater::CURRENT_VERSION)),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .rounded_full()
                                            .bg(cx.theme().secondary)
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "{}/{}",
                                                app_updater::GITHUB_REPO_OWNER,
                                                app_updater::GITHUB_REPO_NAME
                                            )),
                                    ),
                            )
                            .child(div().text_xs().text_color(status_color).child(status_text)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when_some(available_release, |el, rel| {
                                let tag = rel.tag_name.clone();
                                el.child(
                                    Button::new("settings-open-app-update")
                                        .primary()
                                        .small()
                                        .icon(IconName::ArrowDown)
                                        .label(format!("Cập nhật {tag}"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_app_update_modal(window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("settings-check-app-update")
                                    .outline()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .loading(is_busy)
                                    .disabled(is_busy)
                                    .label("Kiểm tra")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_app_update(true, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("settings-open-github-releases")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .tooltip("Mở trang GitHub Releases")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_target(app_updater::RELEASES_PAGE_URL, window, cx);
                                    })),
                            ),
                    );
                settings_block(
                    "Cập nhật GameVault",
                    "Kiểm tra, xác thực SHA-256 và cập nhật GameVault.exe trực tiếp từ GitHub Releases.",
                    None,
                    body,
                    cx,
                )
            }

            SettingsItem::AutoAppUpdate => settings_row(
                "Tự kiểm tra khi khởi động",
                "Kiểm tra ngầm bản phát hành mới trên GitHub sau khi mở GameVault (không làm chậm khởi động).",
                Switch::new("settings-sw-auto-app-update")
                    .checked(self.data.auto_check_app_updates)
                    .on_change(cx.listener(|this, val: &bool, _, cx| {
                        this.toggle_auto_check_app_updates(*val, cx);
                    })),
                cx,
            ),

            // ─────────────────────────── Phím tắt ───────────────────────────
            SettingsItem::Shortcuts => {
                let shortcuts: [(&'static str, &'static str); 8] = [
                    ("Ctrl+K", "Mở bảng lệnh nhanh (Command Palette)"),
                    ("Ctrl+F", "Tìm kiếm trong thư viện"),
                    ("F5", "Quét lại thư mục game"),
                    ("Ctrl+U", "Kiểm tra bản mới cho tất cả game"),
                    ("↑+↓", "Chọn game trước / sau"),
                    ("Enter", "Chơi game đang chọn"),
                    ("Esc", "Đóng hộp thoại / lớp phủ"),
                    (">", "Trong bảng lệnh: chỉ lọc lệnh"),
                ];
                let body = div().flex().flex_col().children(shortcuts.into_iter().enumerate().map(
                    |(idx, (keys, desc))| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .py_2()
                            .when(idx > 0, |el| el.border_t_1().border_color(hairline))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(desc),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .children(keys.split('+').map(|k| {
                                        div()
                                            .min_w(px(22.))
                                            .px_1p5()
                                            .py_0p5()
                                            .flex()
                                            .justify_center()
                                            .rounded_md()
                                            .bg(cx.theme().secondary)
                                            .border_1()
                                            .border_color(hairline)
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(k)
                                    })),
                            )
                    },
                ));
                settings_block(
                    "Phím tắt bàn phím",
                    "Điều khiển GameVault nhanh hơn không cần chuột.",
                    None,
                    body,
                    cx,
                )
            }

            // ─────────────────────────── Giới thiệu ───────────────────────────
            SettingsItem::About => {
                let sites_count = self.data.sites.len();
                let folders_count = self.data.scan_folders.len();
                let stats: [(&'static str, String); 4] = [
                    ("Phiên bản", format!("v{}", app_updater::CURRENT_VERSION)),
                    ("Game trong thư viện", games_len.to_string()),
                    ("Thư mục quét", folders_count.to_string()),
                    ("Trang nguồn", sites_count.to_string()),
                ];
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .p_2p5()
                            .rounded_xl()
                            .bg(crate::themes::surface_well(self.data.dark_mode, cx.theme()))
                            .child(
                                gpui_kit::img(crate::themes::app_logo_image())
                                    .size(px(44.))
                                    .object_fit(gpui_kit::ObjectFit::Contain),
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
                                                    .flex()
                                                    .flex_row()
                                                    .text_base()
                                                    .font_bold()
                                                    .child(
                                                        div()
                                                            .text_color(cx.theme().foreground)
                                                            .child("Game"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(cx.theme().primary)
                                                            .child("Vault"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().secondary)
                                                    .font_family(
                                                        cx.theme().mono_font_family.clone(),
                                                    )
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "v{}",
                                                        app_updater::CURRENT_VERSION
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Fast multi-drive PC Game Library Manager & Multi-Site Update Tracker"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children(stats.into_iter().map(|(lbl, val)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .flex_1()
                                    .min_w_0()
                                    .px_3()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(crate::themes::surface_well(
                                        self.data.dark_mode,
                                        cx.theme(),
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(lbl),
                                    )
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .child(val),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("settings-about-github")
                                    .outline()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .label("GitHub Releases")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_target(app_updater::RELEASES_PAGE_URL, window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{}/{} • Rust + GPUI",
                                        app_updater::GITHUB_REPO_OWNER,
                                        app_updater::GITHUB_REPO_NAME
                                    )),
                            ),
                    );
                settings_block(
                    "GameVault",
                    "Thư viện game đa ổ đĩa & theo dõi cập nhật từ nhiều trang nguồn.",
                    None,
                    body,
                    cx,
                )
            }
        }
    }

    /// Quick-Edit Local Version Popover / Modal.
    pub fn render_quick_version_popover(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game_id = self.quick_version_game_id.as_ref()?;
        let game = self.data.games.iter().find(|g| g.id == *game_id)?;

        let gid_sync = game.id.clone();
        let game_name = game.display_name().to_string();
        let detected_ver = game.detected_version.clone();
        let version_source = game.version_source.label();
        let remote_ver = game
            .remote
            .as_ref()
            .and_then(|r| r.latest_version.clone());
        let remote_site = game.remote.as_ref().map(|r| r.site_name.clone());

        let modal = div()
            .w_full()
            .max_w(px(460.))
            .bg(cx.theme().popover)
            .rounded_xl()
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap_2()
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
                                    .child("Sửa nhanh phiên bản trên máy"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(game_name),
                            ),
                    )
                    .child(
                        Button::new("qver-close-btn")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Đóng (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_overlays(window, cx);
                            })),
                    ),
            )
            // Version context summary
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .p_2p5()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .shadow_xs()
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
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Tự nhận diện"),
                            )
                            .child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child(
                                        detected_ver
                                            .unwrap_or_else(|| "Chưa nhận diện".to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!("Nguồn: {version_source}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .pl_3()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Phiên bản Web"),
                            )
                            .child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .font_semibold()
                                    .when(remote_ver.is_some(), |el| {
                                        el.text_color(cx.theme().primary)
                                    })
                                    .truncate()
                                    .child(
                                        remote_ver
                                            .clone()
                                            .unwrap_or_else(|| "Chưa kiểm tra".to_string()),
                                    ),
                            )
                            .when_some(remote_site, |el, site| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(site),
                                )
                            }),
                    ),
            )
            // Quick version input
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Nhập version thủ công (nhấn Enter để lưu, để trống để dùng bản tự nhận diện):"),
                    )
                    .child(Input::new(&self.quick_version_input)),
            )
            // Action row
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pt_1()
                    .when_some(remote_ver, |el, ver| {
                        el.child(
                            Button::new("qver-sync-web-btn")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label(format!("Đồng bộ bằng bản Web ({ver})"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.sync_local_version_to_web(&gid_sync, window, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("qver-cancel-btn")
                                    .ghost()
                                    .small()
                                    .label("Hủy")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_overlays(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("qver-save-btn")
                                    .primary()
                                    .small()
                                    .icon(IconName::Check)
                                    .label("Lưu version")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.commit_quick_version_edit(window, cx);
                                    })),
                            ),
                    ),
            );

        Some(
            div()
                .id("quick-ver-backdrop")
                .absolute()
                .inset_0()
                .bg(black().opacity(0.55))
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.close_overlays(window, cx);
                    }),
                )
                .child(modal)
                .into_any_element(),
        )
    }

    /// A1: Steam Match & Custom Artwork Picker Modal (fix misidentified games or choose local images).
    pub fn render_steam_picker_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game_id = self.steam_picker_game_id.as_ref()?;
        let game = self.data.games.iter().find(|g| g.id == *game_id)?;
        let game_name = game.display_name().to_string();
        let current_appid = game.steam_appid;
        let gid_banner = game.id.clone();
        let gid_cover = game.id.clone();
        let results = self.steam_picker_results.clone();
        let is_searching = self.is_searching_steam;
        let is_applying = self.is_applying_steam_art;

        let modal = div()
            .w_full()
            .max_w(px(540.))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap_2()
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
                                        Icon::new(IconName::Palette)
                                            .small()
                                            .text_color(cx.theme().primary),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_bold()
                                            .child("Đổi ảnh bìa & Nhận diện Steam"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(if let Some(id) = current_appid {
                                        format!("{game_name} • Steam AppID hiện tại: #{id}")
                                    } else {
                                        format!("{game_name} • Chưa ghép Steam AppID")
                                    }),
                            ),
                    )
                    .child(
                        Button::new("steam-picker-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Đóng (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_overlays(window, cx);
                            })),
                    ),
            )
            // Search bar
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.steam_picker_input).cleanable(true)),
                    )
                    .child(
                        Button::new("steam-picker-search-btn")
                            .primary()
                            .small()
                            .icon(IconName::Search)
                            .loading(is_searching)
                            .label(if is_searching { "Đang tìm..." } else { "Tìm Steam" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_steam_picker_search(window, cx);
                            })),
                    ),
            )
            // Results list
            .child(
                div()
                    .id("steam-picker-results")
                    .max_h(px(290.))
                    .overflow_y_scrollbar()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(is_searching && results.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .py_8()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(
                                    gpui_kit::component::spinner::Spinner::new()
                                        .small()
                                        .color(cx.theme().primary),
                                )
                                .child("Đang tra cứu Steam Store..."),
                        )
                    })
                    .when(!is_searching && results.is_empty(), |el| {
                        el.child(
                            div()
                                .py_8()
                                .px_4()
                                .text_center()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Không có kết quả Steam nào. Thử gõ tên tiếng Anh gốc hoặc chọn ảnh từ máy bên dưới."),
                        )
                    })
                    .children(results.into_iter().enumerate().map(|(idx, cand)| {
                        let is_curr = current_appid == Some(cand.appid);
                        let gid_apply = game_id.clone();
                        let appid = cand.appid;
                        let cname = cand.name.clone();
                        let store_url = format!("https://store.steampowered.com/app/{appid}/");

                        div()
                            .id(SharedString::from(format!("steam-cand-{idx}-{appid}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2p5()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(if is_curr {
                                cx.theme().primary.opacity(0.12)
                            } else {
                                cx.theme().secondary.opacity(0.6)
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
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
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(cand.name.clone()),
                                            )
                                            .when(is_curr, |r| {
                                                r.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(cx.theme().primary.opacity(0.18))
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(cx.theme().primary)
                                                        .child("Đang dùng"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "AppID #{appid} • Tự cập nhật Cover, Banner, Patch Notes & PCGamingWiki"
                                            )),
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
                                        Button::new(SharedString::from(format!(
                                            "steam-cand-open-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ExternalLink)
                                        .tooltip("Xem trang Steam này trên trình duyệt")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_target(&store_url, window, cx);
                                        })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "steam-cand-pick-{idx}"
                                        )))
                                        .primary()
                                        .xsmall()
                                        .disabled(is_applying)
                                        .loading(is_applying)
                                        .icon(IconName::Check)
                                        .label("Chọn")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_steam_candidate_to_game(
                                                gid_apply.clone(),
                                                appid,
                                                cname.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    ),
                            )
                    })),
            )
            // Footer: Pick local image files directly from PC
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Hoặc chọn ảnh trực tiếp từ máy:"),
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
                            .child(
                                Button::new("steam-pick-local-banner")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("Đổi Banner")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pick_custom_artwork_file(
                                            gid_banner.clone(),
                                            true,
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
                                Button::new("steam-pick-local-cover")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("Đổi Cover")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pick_custom_artwork_file(
                                            gid_cover.clone(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            );

        Some(
            div()
                .id("steam-picker-backdrop")
                .absolute()
                .inset_0()
                .bg(black().opacity(0.58))
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.close_overlays(window, cx);
                    }),
                )
                .child(modal)
                .into_any_element(),
        )
    }

    /// In-App Self-Updater Modal: shows release changelog, live download/SHA-256 progress,
    /// and 1-click "Cập nhật & Khởi động lại".
    pub fn render_app_update_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.app_update_modal_open {
            return None;
        }

        let (release, progress_info, is_installing, error_msg) = match &self.app_update_state {
            AppUpdateUiState::Available(rel) => (Some(rel.clone()), None, false, None),
            AppUpdateUiState::Downloading {
                release,
                downloaded,
                total,
                stage_label,
            } => (
                Some(release.clone()),
                Some((*downloaded, *total, stage_label.clone())),
                false,
                None,
            ),
            AppUpdateUiState::Installing { release } => (
                Some(release.clone()),
                Some((
                    release.asset_size,
                    (release.asset_size > 0).then_some(release.asset_size),
                    "Đang thay thế GameVault.exe & khởi động lại...".to_string(),
                )),
                true,
                None,
            ),
            AppUpdateUiState::Error { message, release } => {
                (release.clone(), None, false, Some(message.clone()))
            }
            _ => return None,
        };

        let rel = release?;
        let is_busy = progress_info.is_some() || is_installing;
        let release_for_install = rel.clone();
        let release_url = rel.html_url.clone();
        let skip_ver = rel.version.clone();
        let published_str = rel
            .published_at
            .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string());
        let size_str = (rel.asset_size > 0).then(|| format_bytes(rel.asset_size));
        let has_sha256 = rel.sha256_url.is_some();

        let dark = self.data.dark_mode;
        let modal = div()
            .w_full()
            .max_w(px(560.))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_2xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(36.))
                                    .flex_shrink_0()
                                    .rounded_xl()
                                    .bg(cx.theme().success.opacity(0.16))
                                    .text_color(cx.theme().success)
                                    .child(Icon::new(IconName::ArrowDown).small()),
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
                                            .truncate()
                                            .child(format!("Cập nhật {}", rel.name)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .flex_wrap()
                                            .gap_1p5()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("v{}", app_updater::CURRENT_VERSION))
                                            .child(Icon::new(IconName::ArrowRight).xsmall())
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(cx.theme().success)
                                                    .child(rel.tag_name.clone()),
                                            )
                                            .when_some(size_str, |el, sz| {
                                                el.child(format!("• {sz}"))
                                            })
                                            .when_some(published_str, |el, dt| {
                                                el.child(format!("• {dt}"))
                                            }),
                                    ),
                            ),
                    )
                    .when(!is_installing, |el| {
                        el.child(
                            Button::new("app-update-close")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_overlays(window, cx);
                                })),
                        )
                    }),
            )
            // Verification & asset info pills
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
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(cx.theme().secondary)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(IconName::File).xsmall())
                            .child(rel.asset_name.clone()),
                    )
                    .when(has_sha256, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(cx.theme().success.opacity(0.14))
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().success)
                                .child(Icon::new(IconName::CircleCheck).xsmall())
                                .child("Xác thực SHA-256"),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(cx.theme().primary.opacity(0.12))
                            .text_xs()
                            .text_color(cx.theme().primary)
                            .child(Icon::new(IconName::Info).xsmall())
                            .child("Giữ nguyên toàn bộ thư viện & cài đặt"),
                    ),
            )
            // Scrollable release notes / changelog
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Có gì mới trong phiên bản này"),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .max_h(px(230.))
                            .rounded_xl()
                            .bg(crate::themes::surface_well(dark, cx.theme()))
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("app-update-notes-scroll")
                                    .w_full()
                                    .max_h(px(230.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.app_update_notes_scroll)
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(rel.notes.lines().map(|line| {
                                        let trimmed = line.trim();
                                        let is_heading = trimmed.starts_with('#');
                                        let display_line = if is_heading {
                                            trimmed.trim_start_matches('#').trim().to_string()
                                        } else if let Some(rest) = trimmed
                                            .strip_prefix("- ")
                                            .or_else(|| trimmed.strip_prefix("* "))
                                        {
                                            format!("• {rest}")
                                        } else {
                                            trimmed.to_string()
                                        };
                                        div()
                                            .text_xs()
                                            .when(is_heading, |el| {
                                                el.font_semibold()
                                                    .pt_1()
                                                    .text_color(cx.theme().foreground)
                                            })
                                            .when(!is_heading, |el| {
                                                el.text_color(cx.theme().muted_foreground)
                                            })
                                            .child(if display_line.is_empty() {
                                                " ".to_string()
                                            } else {
                                                display_line
                                            })
                                    })),
                            )
                            .vertical_scrollbar(&self.app_update_notes_scroll),
                    ),
            )
            // Live download & install progress bar
            .when_some(progress_info, |el, (downloaded, total, stage_label)| {
                let pct_opt = total
                    .filter(|&t| t > 0)
                    .map(|t| ((downloaded as f32 / t as f32) * 100.0).clamp(0.0, 100.0));
                let right_label = match (pct_opt, total) {
                    (Some(pct), Some(t)) if !is_installing => {
                        format!(
                            "{:.0}%  ({} / {})",
                            pct,
                            format_bytes(downloaded),
                            format_bytes(t)
                        )
                    }
                    _ if is_installing => "Hoàn tất...".to_string(),
                    _ => format_bytes(downloaded),
                };

                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .p_3()
                        .rounded_xl()
                        .bg(crate::themes::accent_soft(cx.theme()))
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
                                        .text_color(cx.theme().primary)
                                        .child(Spinner::new().xsmall().color(cx.theme().primary))
                                        .child(stage_label),
                                )
                                .child(
                                    div()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .child(right_label),
                                ),
                        )
                        .child(match pct_opt {
                            Some(pct) if !is_installing => Progress::new("app-update-progress-bar")
                                .small()
                                .color(cx.theme().primary)
                                .value(pct),
                            _ => Progress::new("app-update-progress-bar")
                                .small()
                                .color(cx.theme().primary)
                                .loading(true),
                        }),
                )
            })
            // Error callout if previous install/download failed
            .when_some(error_msg, |el, msg| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_2()
                        .p_3()
                        .rounded_xl()
                        .bg(cx.theme().danger.opacity(0.12))
                        .border_1()
                        .border_color(cx.theme().danger.opacity(0.35))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(cx.theme().danger),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(msg),
                        ),
                )
            })
            // Footer actions
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("app-update-open-github")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .label("GitHub")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&release_url, window, cx);
                                    })),
                            )
                            .when(!is_busy, |el| {
                                el.child(
                                    Button::new("app-update-skip")
                                        .ghost()
                                        .small()
                                        .label("Bỏ qua bản này")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.skip_app_update_version(
                                                skip_ver.clone(),
                                                window,
                                                cx,
                                            );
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
                            .when(!is_installing, |el| {
                                el.child(
                                    Button::new("app-update-later")
                                        .ghost()
                                        .small()
                                        .label(if is_busy { "Thu gọn" } else { "Để sau" })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_overlays(window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("app-update-install-now")
                                    .primary()
                                    .small()
                                    .icon(IconName::ArrowDown)
                                    .loading(is_busy)
                                    .disabled(is_busy)
                                    .label(if is_installing {
                                        "Đang khởi động lại..."
                                    } else if is_busy {
                                        "Đang tải..."
                                    } else {
                                        "Cập nhật & Khởi động lại"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_app_update_install(
                                            release_for_install.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            );

        Some(
            div()
                .id("app-update-modal-backdrop")
                .absolute()
                .inset_0()
                .bg(black().opacity(0.60))
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.close_overlays(window, cx);
                    }),
                )
                .child(modal)
                .into_any_element(),
        )
    }
}

fn build_palette_commands(
    active_preset: ThemePreset,
    active_view: ViewMode,
) -> Vec<PaletteCommand> {
    let mut cmds = vec![
        PaletteCommand {
            id: "scan".into(),
            title: "Quét lại ổ đĩa (F5)".into(),
            subtitle: "Quét nhanh tất cả thư mục game đã cấu hình".into(),
            shortcut: Some("F5"),
            keywords: "scan quet lai o dia folder rescan f5".into(),
            icon: IconName::RefreshCw,
            theme_preview: None,
            action: PaletteAction::RunScan,
        },
        PaletteCommand {
            id: "check-all".into(),
            title: "Kiểm tra cập nhật toàn bộ (Ctrl+U)".into(),
            subtitle: "Đối chiếu bản mới nhất trên các trang web nguồn".into(),
            shortcut: Some("Ctrl+U"),
            keywords: "check update kiem tra cap nhat toan bo web ctrl+u".into(),
            icon: IconName::Bell,
            theme_preview: None,
            action: PaletteAction::CheckAllGames,
        },
        PaletteCommand {
            id: "check-app-update".into(),
            title: "Kiểm tra cập nhật ứng dụng GameVault".into(),
            subtitle: format!(
                "Kiểm tra bản phát hành mới trên GitHub (hiện tại v{})",
                app_updater::CURRENT_VERSION
            ),
            shortcut: None,
            keywords: "app update cap nhat ung dung phien ban moi github self update".into(),
            icon: IconName::ArrowDown,
            theme_preview: None,
            action: PaletteAction::CheckAppUpdate,
        },
        PaletteCommand {
            id: "tab-dashboard".into(),
            title: "Mở Tổng quan & Thống kê (Dashboard)".into(),
            subtitle: "Biểu đồ dung lượng ổ đĩa, thời gian chơi & trạng thái".into(),
            shortcut: None,
            keywords: "dashboard tong quan thong ke bieu do".into(),
            icon: IconName::ChartPie,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::Dashboard),
        },
        PaletteCommand {
            id: "tab-library".into(),
            title: "Mở Thư viện Game".into(),
            subtitle: "Xem và quản lý toàn bộ game đã cài".into(),
            shortcut: None,
            keywords: "library thu vien game".into(),
            icon: IconName::LayoutDashboard,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::Library),
        },
        PaletteCommand {
            id: "tab-history".into(),
            title: "Mở Bảng tin web & Lịch sử (Release Radar)".into(),
            subtitle: "Xem game mới đăng trực tiếp từ các trang nguồn & nhật ký máy".into(),
            shortcut: None,
            keywords: "feed bang tin web radar history lich su cap nhat timeline release".into(),
            icon: IconName::Globe,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::History),
        },
        PaletteCommand {
            id: "tab-cleaner".into(),
            title: "Mở Dọn rác & Game trùng lặp".into(),
            subtitle: "Quản lý Redist thừa, file backup và game bị trùng".into(),
            shortcut: None,
            keywords: "cleaner don rac game trung lap junk duplicate".into(),
            icon: IconName::Delete,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::Cleaner),
        },
        PaletteCommand {
            id: "tab-disk-usage".into(),
            title: "Mở Dung lượng ổ đĩa".into(),
            subtitle: "Xem dung lượng từng game trên mỗi ổ đĩa".into(),
            shortcut: None,
            keywords: "disk usage storage dung luong o dia game".into(),
            icon: IconName::ChartPie,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::DiskUsage),
        },
        PaletteCommand {
            id: "tab-viethoa".into(),
            title: "Mở tra cứu Việt hóa Game PC".into(),
            subtitle: "Tìm bản Việt hóa trên Cánh Cụt Team, The Red Team, Mê Việt Hóa, Game Thuần Việt...".into(),
            shortcut: None,
            keywords: "viet hoa viethoa tieng viet patch ngon ngu canh cut red team".into(),
            icon: IconName::BookOpen,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::VietHoa),
        },
        PaletteCommand {
            id: "run-cleaner".into(),
            title: "Quét rác & Tìm game trùng ngay".into(),
            subtitle: "Chuyển sang tab Dọn rác và bắt đầu quét ngay lập tức".into(),
            shortcut: None,
            keywords: "quet rac scan junk cleaner o dia".into(),
            icon: IconName::HardDrive,
            theme_preview: None,
            action: PaletteAction::RunCleanerScan,
        },
        PaletteCommand {
            id: "tab-settings".into(),
            title: "Mở Cài đặt & Theme".into(),
            subtitle: "Chỉnh giao diện, thứ tự ưu tiên host và tự động hóa".into(),
            shortcut: None,
            keywords: "settings cai dat theme host downloader".into(),
            icon: IconName::Settings,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::Settings),
        },
        PaletteCommand {
            id: "tab-sites".into(),
            title: "Mở Trang web nguồn".into(),
            subtitle: "Thêm hoặc chỉnh sửa nguồn tìm bản cập nhật & link tải".into(),
            shortcut: None,
            keywords: "sites trang web nguon rss wordpress scraper".into(),
            icon: IconName::Globe,
            theme_preview: None,
            action: PaletteAction::SwitchTab(ActiveTab::Sites),
        },
        PaletteCommand {
            id: "view-list".into(),
            title: "Chế độ xem: Danh sách".into(),
            subtitle: if active_view == ViewMode::List {
                "Đang chọn".into()
            } else {
                "Hiển thị danh sách đầy đủ thông tin".into()
            },
            shortcut: None,
            keywords: "view mode list danh sach che do xem".into(),
            icon: IconName::FileText,
            theme_preview: None,
            action: PaletteAction::SetViewMode(ViewMode::List),
        },
        PaletteCommand {
            id: "view-grid".into(),
            title: "Chế độ xem: Lưới ảnh bìa".into(),
            subtitle: if active_view == ViewMode::Grid {
                "Đang chọn".into()
            } else {
                "Hiển thị thẻ ảnh bìa Steam dạng lưới".into()
            },
            shortcut: None,
            keywords: "view mode grid luoi anh bia poster che do xem".into(),
            icon: IconName::LayoutDashboard,
            theme_preview: None,
            action: PaletteAction::SetViewMode(ViewMode::Grid),
        },
        PaletteCommand {
            id: "view-table".into(),
            title: "Chế độ xem: Bảng gọn".into(),
            subtitle: if active_view == ViewMode::Table {
                "Đang chọn".into()
            } else {
                "Hiển thị dạng bảng dữ liệu siêu gọn".into()
            },
            shortcut: None,
            keywords: "view mode table bang gon compact che do xem".into(),
            icon: IconName::SquareTerminal,
            theme_preview: None,
            action: PaletteAction::SetViewMode(ViewMode::Table),
        },
        PaletteCommand {
            id: "export-sites".into(),
            title: "Xuất cấu hình trang nguồn (JSON)".into(),
            subtitle: "Lưu danh sách trang web nguồn ra file .json".into(),
            shortcut: None,
            keywords: "export xuat cau hinh trang nguon json backup".into(),
            icon: IconName::ExternalLink,
            theme_preview: None,
            action: PaletteAction::ExportSites,
        },
        PaletteCommand {
            id: "import-sites".into(),
            title: "Nhập cấu hình trang nguồn (JSON)".into(),
            subtitle: "Nhập danh sách trang web nguồn từ file .json".into(),
            shortcut: None,
            keywords: "import nhap cau hinh trang nguon json restore".into(),
            icon: IconName::Inbox,
            theme_preview: None,
            action: PaletteAction::ImportSites,
        },
    ];

    for preset in ThemePreset::ALL {
        let is_current = active_preset == preset;
        cmds.push(PaletteCommand {
            id: format!("theme-{preset:?}"),
            title: format!("Đổi giao diện: {}", preset.label()),
            subtitle: if is_current {
                "Đang sử dụng".into()
            } else if preset.is_dark() {
                "Áp dụng theme nền tối".into()
            } else {
                "Áp dụng theme nền sáng".into()
            },
            shortcut: None,
            keywords: format!(
                "theme doi giao dien mau sac {} {}",
                preset.label(),
                if preset.is_dark() { "dark toi" } else { "light sang" }
            ),
            icon: if preset.is_dark() {
                IconName::Moon
            } else {
                IconName::Sun
            },
            theme_preview: Some(preset),
            action: PaletteAction::ApplyTheme(preset),
        });
    }

    for font_opt in UiFont::ALL {
        cmds.push(PaletteCommand {
            id: format!("font-{font_opt:?}"),
            title: format!("Đổi font chữ: {}", font_opt.label()),
            subtitle: format!("Phong cách {}", font_opt.style_tag()),
            shortcut: None,
            keywords: format!(
                "font chu typography {} {}",
                font_opt.label(),
                font_opt.style_tag()
            ),
            icon: IconName::FileText,
            theme_preview: None,
            action: PaletteAction::ApplyFont(font_opt),
        });
    }

    for (sz, lbl) in [
        (14.0f32, "Nhỏ gọn (14px)"),
        (15.0f32, "Vừa (15px)"),
        (16.0f32, "Mặc định (16px)"),
        (17.0f32, "Lớn (17px)"),
        (18.0f32, "Rất lớn (18px)"),
    ] {
        cmds.push(PaletteCommand {
            id: format!("fontsize-{}", sz as u32),
            title: format!("Cỡ chữ toàn app: {lbl}"),
            subtitle: "Co giãn đồng bộ toàn bộ giao diện".into(),
            shortcut: None,
            keywords: format!("font size co chu zoom scale {} {lbl}", sz as u32),
            icon: IconName::Settings2,
            theme_preview: None,
            action: PaletteAction::ApplyFontSize(sz),
        });
    }

    cmds
}

fn render_palette_section_header(title: String, cx: &Context<GameVaultApp>) -> AnyElement {
    div()
        .px_2p5()
        .pt_1p5()
        .pb_0p5()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(title)
        .into_any_element()
}

fn render_palette_command_row(
    idx: usize,
    cmd: PaletteCommand,
    is_active: bool,
    cx: &mut Context<GameVaultApp>,
) -> AnyElement {
    let action = cmd.action;
    div()
        .id(SharedString::from(format!("cp-cmd-{idx}-{}", cmd.id)))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2p5()
        .px_2p5()
        .py_2()
        .rounded_lg()
        .cursor_pointer()
        .when(is_active, |el| el.bg(cx.theme().list_active).shadow_xs())
        .when(!is_active, |el| el.hover(|s| s.bg(cx.theme().list_hover)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.run_palette_action(action, window, cx);
        }))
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
                        .w(px(3.))
                        .h(px(22.))
                        .flex_shrink_0()
                        .rounded_full()
                        .when(is_active, |b| b.bg(cx.theme().primary)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .flex_shrink_0()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .text_color(cx.theme().primary)
                        .child(Icon::new(cmd.icon).xsmall()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_sm().font_medium().truncate().child(cmd.title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(cmd.subtitle),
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
                .when_some(cmd.theme_preview, |el, preset| {
                    let (bg_col, accent_col) = theme_swatch_color(preset);
                    let card_col = theme_card_preview_color(preset);
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(render_mini_swatch(bg_col, cx))
                            .child(render_mini_swatch(card_col, cx))
                            .child(render_mini_swatch(accent_col, cx)),
                    )
                })
                .when_some(cmd.shortcut, |el, key| {
                    el.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(cx.theme().secondary)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(key),
                    )
                })
                .when(is_active, |el| {
                    el.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(cx.theme().primary.opacity(0.16))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child("Enter"),
                    )
                }),
        )
        .into_any_element()
}

fn render_palette_game_row(
    idx: usize,
    game: &GameEntry,
    is_active: bool,
    cx: &mut Context<GameVaultApp>,
) -> AnyElement {
    let nav_id = game.id.clone();
    let play_id = game.id.clone();
    let has_exe = game.executable.is_some();
    let title = game.display_name().to_string();
    let drive = game.drive.clone();
    let version = game
        .effective_version()
        .map(compact_version_short)
        .unwrap_or_else(|| "—".to_string());
    let tags_preview = if game.tags.is_empty() {
        None
    } else {
        Some(game.tags.iter().take(2).cloned().collect::<Vec<_>>().join(" • "))
    };
    let status = game.status.clone();

    div()
        .id(SharedString::from(format!("cp-game-wrap-{idx}-{}", game.id)))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded_lg()
        .when(is_active, |el| el.bg(cx.theme().list_active).shadow_xs())
        .when(!is_active, |el| el.hover(|s| s.bg(cx.theme().list_hover)))
        .child(
            div()
                .id(SharedString::from(format!("cp-game-hit-{idx}-{}", game.id)))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_overlays(window, cx);
                    this.navigate_to_game_and_tab(nav_id.clone(), window, cx);
                }))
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
                                .w(px(3.))
                                .h(px(20.))
                                .flex_shrink_0()
                                .rounded_full()
                                .when(is_active, |b| b.bg(cx.theme().primary)),
                        )
                        .child(render_game_mini_banner(game, 38.0, 22.0, cx))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .flex_1()
                                .child(div().text_sm().font_medium().truncate().child(title))
                                .when_some(tags_preview, |el, tags_str| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(tags_str),
                                    )
                                }),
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
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{drive} • {version}")),
                        )
                        .when(matches!(status, UpdateStatus::UpdateAvailable), |el| {
                            el.child(render_compact_status_tag(&status))
                        }),
                ),
        )
        .when(has_exe, |el| {
            el.child(
                div()
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new(SharedString::from(format!("cp-play-{idx}-{}", game.id)))
                            .primary()
                            .xsmall()
                            .icon(IconName::Play)
                            .label("Chơi")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_overlays(window, cx);
                                this.launch_game(play_id.clone(), window, cx);
                            })),
                    ),
            )
        })
        .into_any_element()
}

#[allow(dead_code)]
fn settings_card(
    icon: IconName,
    title: &'static str,
    subtitle: &'static str,
    cx: &Context<GameVaultApp>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3p5()
        .p_4()
        .rounded_xl()
        .bg(cx.theme().group_box)
        .shadow_xs()
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .flex_shrink_0()
                        .rounded_lg()
                        .bg(cx.theme().secondary)
                        .text_color(cx.theme().primary)
                        .child(Icon::new(icon).xsmall()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(div().text_sm().font_semibold().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(subtitle),
                        ),
                ),
        )
}

fn theme_card_preview_color(preset: ThemePreset) -> Hsla {
    match preset {
        ThemePreset::DefaultDark => rgb(0x1a1e28).into(),
        ThemePreset::DefaultLight => rgb(0xffffff).into(),
        ThemePreset::CatppuccinMocha => rgb(0x313244).into(),
        ThemePreset::CatppuccinLatte => rgb(0xffffff).into(),
        ThemePreset::MatchaNight => rgb(0x25302c).into(),
        ThemePreset::MatchaMilk => rgb(0xfbfdfb).into(),
        ThemePreset::SakuraDusk => rgb(0x2d2530).into(),
        ThemePreset::RosePineDawn => rgb(0xfffaf3).into(),
        ThemePreset::Nord => rgb(0x3b4252).into(),
        ThemePreset::SkyCloud => rgb(0xfbfdff).into(),
    }
}

#[allow(dead_code)]
fn render_swatch_circle(color: Hsla, cx: &Context<GameVaultApp>) -> AnyElement {
    div()
        .size(px(16.))
        .rounded_full()
        .bg(color)
        .border_1()
        .border_color(cx.theme().border)
        .into_any_element()
}

fn render_mini_swatch(color: Hsla, cx: &Context<GameVaultApp>) -> AnyElement {
    div()
        .size(px(11.))
        .rounded_full()
        .bg(color)
        .border_1()
        .border_color(cx.theme().border)
        .into_any_element()
}

#[allow(dead_code)]
fn render_status_dot(status: &UpdateStatus, cx: &Context<GameVaultApp>) -> AnyElement {
    let color = match status {
        UpdateStatus::UpdateAvailable => cx.theme().warning,
        UpdateStatus::UpToDate => cx.theme().success,
        UpdateStatus::NeedsReview | UpdateStatus::Checking => cx.theme().info,
        UpdateStatus::Error(_) => cx.theme().danger,
        UpdateStatus::Unchecked | UpdateStatus::NotFound => cx.theme().muted_foreground.opacity(0.5),
    };
    div()
        .size(px(8.))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
        .into_any_element()
}

fn render_compact_status_tag(status: &UpdateStatus) -> AnyElement {
    let label = status.label();
    match status {
        UpdateStatus::UpdateAvailable => Tag::warning().small().child(label).into_any_element(),
        UpdateStatus::UpToDate => Tag::success().small().child(label).into_any_element(),
        UpdateStatus::NeedsReview | UpdateStatus::Checking => {
            Tag::info().outline().small().child(label).into_any_element()
        }
        UpdateStatus::Error(_) => Tag::danger().small().child(label).into_any_element(),
        UpdateStatus::Unchecked | UpdateStatus::NotFound => {
            Tag::secondary().small().child(label).into_any_element()
        }
    }
}

/// Lowercases and strips Vietnamese diacritics so queries like "quet", "luoi", "cai dat"
/// match Vietnamese labels cleanly in the Command Palette.
fn fold_vietnamese(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(char::to_lowercase) {
        let mapped = match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
            'đ' => 'd',
            other => other,
        };
        out.push(mapped);
    }
    out
}

fn matches_folded_query(haystack: &str, query_folded: &str) -> bool {
    if query_folded.is_empty() {
        return true;
    }
    let hay = fold_vietnamese(haystack);
    if hay.contains(query_folded) {
        return true;
    }
    // Multi-word token match (all query words present in haystack)
    let mut words = query_folded.split_whitespace();
    if let Some(first) = words.next() {
        if words.clone().next().is_some() {
            return hay.contains(first) && words.all(|w| hay.contains(w));
        }
    }
    // Lightweight fuzzy subsequence match for single-token queries >= 3 chars
    if query_folded.chars().count() >= 3 && !query_folded.contains(' ') {
        let mut hay_chars = hay.chars();
        return query_folded
            .chars()
            .all(|qc| hay_chars.any(|hc| hc == qc));
    }
    false
}


// ───────────────────────── Settings (2-column Raycast/Linear layout) ─────────────────────────

/// Every individual settings entry, tagged with its section + search keywords so the settings
/// search can filter across all groups without building every row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsItem {
    LivePreview,
    Theme,
    Font,
    FontSize,
    InspectorWidth,
    HostPriority,
    ExternalDownloader,
    LiveWatcher,
    AutoCheckInterval,
    ExeFallback,
    Collections,
    MinimizeToTray,
    UpdateNotifications,
    AppUpdate,
    AutoAppUpdate,
    Shortcuts,
    About,
}

impl SettingsItem {
    const ALL: [Self; 17] = [
        Self::LivePreview,
        Self::Theme,
        Self::Font,
        Self::FontSize,
        Self::InspectorWidth,
        Self::HostPriority,
        Self::ExternalDownloader,
        Self::LiveWatcher,
        Self::AutoCheckInterval,
        Self::ExeFallback,
        Self::Collections,
        Self::MinimizeToTray,
        Self::UpdateNotifications,
        Self::AppUpdate,
        Self::AutoAppUpdate,
        Self::Shortcuts,
        Self::About,
    ];

    fn section(self) -> SettingsSection {
        match self {
            Self::LivePreview
            | Self::Theme
            | Self::Font
            | Self::FontSize
            | Self::InspectorWidth => SettingsSection::Appearance,
            Self::HostPriority | Self::ExternalDownloader => SettingsSection::Downloads,
            Self::LiveWatcher | Self::AutoCheckInterval | Self::ExeFallback | Self::Collections => {
                SettingsSection::Scanning
            }
            Self::MinimizeToTray | Self::UpdateNotifications => SettingsSection::Tray,
            Self::AppUpdate | Self::AutoAppUpdate => SettingsSection::Updates,
            Self::Shortcuts => SettingsSection::Shortcuts,
            Self::About => SettingsSection::About,
        }
    }

    /// Searchable text (title + synonyms, Vietnamese & English).
    fn search_text(self) -> &'static str {
        match self {
            Self::LivePreview => "Xem trước trực tiếp preview giao diện",
            Self::Theme => "Chủ đề màu theme sáng tối dark light màu sắc giao diện",
            Self::Font => "Font chữ phông chữ typography kiểu chữ",
            Self::FontSize => "Cỡ chữ font size kích thước chữ phóng to thu nhỏ",
            Self::InspectorWidth => "Độ rộng bảng chi tiết inspector width",
            Self::HostPriority => "Thứ tự ưu tiên host tải ẩn hiện host link tải download",
            Self::ExternalDownloader => "Trình tải ngoài IDM JDownloader trình duyệt download manager",
            Self::LiveWatcher => "Tự theo dõi thư mục game auto watch live watcher quét tự động",
            Self::AutoCheckInterval => "Chu kỳ tự kiểm tra cập nhật interval định kỳ check",
            Self::ExeFallback => "Lấy phiên bản từ file exe fallback dự phòng version",
            Self::Collections => "Bộ sưu tập thẻ collections tags",
            Self::MinimizeToTray => "Thu nhỏ xuống khay hệ thống system tray đóng chạy nền",
            Self::UpdateNotifications => "Thông báo Windows notification bản mới",
            Self::AppUpdate => "Cập nhật GameVault ứng dụng app update github releases phiên bản",
            Self::AutoAppUpdate => "Tự kiểm tra cập nhật ứng dụng khi khởi động auto update",
            Self::Shortcuts => "Phím tắt bàn phím keyboard shortcuts hotkey ctrl",
            Self::About => "Giới thiệu about GameVault phiên bản thông tin",
        }
    }

    fn matches(self, query_folded: &str) -> bool {
        if query_folded.is_empty() {
            return true;
        }
        let hay = fold_vietnamese(&format!(
            "{} {}",
            self.search_text(),
            self.section().label()
        ));
        query_folded.split_whitespace().all(|w| hay.contains(w))
    }
}

fn settings_section_icon(section: SettingsSection) -> IconName {
    match section {
        SettingsSection::Appearance => IconName::Palette,
        SettingsSection::Downloads => IconName::ArrowDown,
        SettingsSection::Scanning => IconName::Search,
        SettingsSection::Tray => IconName::Bell,
        SettingsSection::Updates => IconName::RotateCw,
        SettingsSection::Shortcuts => IconName::SquareTerminal,
        SettingsSection::About => IconName::Info,
    }
}

fn settings_section_desc(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::Appearance => "Chủ đề màu, font chữ, cỡ chữ và bố cục — xem trước bằng dữ liệu thật.",
        SettingsSection::Downloads => "Thứ tự ưu tiên host, ẩn host chậm và kết nối trình tải ngoài.",
        SettingsSection::Scanning => "Theo dõi thư mục, chu kỳ kiểm tra bản mới và cách nhận diện phiên bản.",
        SettingsSection::Tray => "Chạy nền ở khay hệ thống và thông báo khi có bản cập nhật.",
        SettingsSection::Updates => "Cập nhật chính GameVault từ GitHub Releases.",
        SettingsSection::Shortcuts => "Các phím tắt có sẵn trong ứng dụng.",
        SettingsSection::About => "Thông tin phiên bản và thư viện của bạn.",
    }
}

/// Card that stacks settings entries with hairline dividers between them.
fn settings_group_card(
    items: Vec<AnyElement>,
    _hairline: Hsla,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap_1()
        .rounded_2xl()
        .bg(cx.theme().group_box)
        .shadow_xs()
        .overflow_hidden()
        .children(items.into_iter().map(|item| div().w_full().child(item)))
        .into_any_element()
}

/// Clean setting row: `Label + short description  ↔  Control`.
fn settings_row(
    title: &'static str,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .px_4()
        .py_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(desc.into()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

/// Setting block: header (title + description, optional trailing) with a full-width body below.
fn settings_block(
    title: &'static str,
    desc: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    body: impl IntoElement,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .px_4()
        .py_3p5()
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(cx.theme().foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(desc.into()),
                        ),
                )
                .when_some(trailing, |el, t| el.child(div().flex_shrink_0().child(t))),
        )
        .child(body)
        .into_any_element()
}
