use crate::app_updater;
use crate::link_tools::COMMON_ALL_HOSTS;
use crate::models::{
    GameEntry, ThemePreset, UI_FONT_SIZE_MAX, UI_FONT_SIZE_MIN, UiFont, UpdateStatus, ViewMode,
    clamp_ui_font_size, format_bytes,
};
use crate::themes::theme_swatch_color;
use crate::ui::{ActiveTab, AppUpdateUiState, GameVaultApp};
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
    Window, black, div, prelude::FluentBuilder as _, px, rgb,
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

        let modal = div()
            .w_full()
            .max_w(px(600.))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_lg()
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
            // Top search bar
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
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

    /// Full Settings & Themes workspace tab (`ActiveTab::Settings`).
    pub fn render_settings_view(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current_preset = self.data.theme_preset;
        let current_font = self.data.ui_font;
        let current_font_size = clamp_ui_font_size(self.data.ui_font_size_px);
        let preferred_hosts = self.data.host_prefs.preferred_order.clone();
        let total_preferred = preferred_hosts.len();
        let hidden_hosts = self.data.host_prefs.hidden_hosts.clone();
        let current_dl_cmd = self.data.host_prefs.external_downloader_cmd.trim().to_string();
        let auto_watch = self.data.auto_watch_folders;
        let auto_interval = self.data.auto_check_interval_hours;
        let inspector_w = self.data.inspector_width_px.unwrap_or(420.0);
        let has_custom_inspector_w = self.data.inspector_width_px.is_some();
        let sites_count = self.data.sites.len();
        let collections = self.data.custom_collections.clone();

        let render_theme_row = |group_title: &'static str,
                                icon: IconName,
                                presets: &[ThemePreset],
                                cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(icon).xsmall())
                        .child(group_title),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .w_full()
                        .children(presets.iter().copied().map(|preset| {
                            let is_active = current_preset == preset;
                            let (bg_col, accent_col) = theme_swatch_color(preset);
                            let card_col = theme_card_preview_color(preset);

                            div()
                                .id(SharedString::from(format!("settings-theme-{preset:?}")))
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .p_2()
                                .rounded_xl()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(cx.theme().primary.opacity(0.14))
                                        .border_1()
                                        .border_color(cx.theme().primary.opacity(0.75))
                                })
                                .when(!is_active, |el| {
                                    el.bg(cx.theme().secondary.opacity(0.6))
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_theme_preset_ui(preset, window, cx);
                                }))
                                // Ultra-compact live palette swatch bar (22px)
                                .child(
                                    div()
                                        .h(px(22.))
                                        .w_full()
                                        .rounded_lg()
                                        .bg(bg_col)
                                        .px_2()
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
                                // Compact 1-line title + active check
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
                                                .font_semibold()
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
        };

        // Card 1: Compact Themes (5 Light + 5 Dark) & Business-Cool UI Font Picker
        let theme_card = settings_card(
            IconName::Palette,
            "Giao diện & Font chữ",
            "5 theme sáng, 5 theme tối tinh gọn và bộ font chữ hiện đại rõ nét tiếng Việt.",
            cx,
        )
        .child(render_theme_row(
            "Giao diện Sáng (5)",
            IconName::Sun,
            &ThemePreset::LIGHT,
            cx,
        ))
        .child(render_theme_row(
            "Giao diện Tối (5)",
            IconName::Moon,
            &ThemePreset::DARK,
            cx,
        ))
        // Compact Typography / Business-Cool Font Picker
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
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
                                .child("Font chữ giao diện (Business & Tối giản)"),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(cx.theme().primary.opacity(0.14))
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child(current_font.label()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(UiFont::ALL.chunks(3).map(|row| {
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .w_full()
                                .children(row.iter().copied().map(|font_opt| {
                                    let is_active = current_font == font_opt;
                                    let fam = SharedString::from(font_opt.family_name());
                                    div()
                                        .id(SharedString::from(format!(
                                            "settings-font-{font_opt:?}"
                                        )))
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
                                            el.bg(cx.theme().primary.opacity(0.14))
                                                .border_1()
                                                .border_color(cx.theme().primary.opacity(0.75))
                                        })
                                        .when(!is_active, |el| {
                                            el.bg(cx.theme().secondary.opacity(0.6))
                                                .hover(|s| s.bg(cx.theme().list_hover))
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
                                                        .text_xs()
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
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .bg(cx.theme().group_box)
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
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
                                                .child("Thư viện game • 126 mục • v1.11.5"),
                                        )
                                }))
                        })),
                ),
        )
        // Global App Font Size row (compact presets + fine stepper 13px..20px)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child("Cỡ chữ toàn ứng dụng"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Co giãn đồng bộ toàn bộ chữ, danh sách, thẻ và bảng chi tiết"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        // Curated size preset segmented tray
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
                                        (14.0f32, "Nhỏ gọn"),
                                        (15.0f32, "Vừa"),
                                        (16.0f32, "Mặc định"),
                                        (17.0f32, "Lớn"),
                                        (18.0f32, "Rất lớn"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, (sz, lbl))| {
                                        let active = (current_font_size - sz).abs() < 0.25;
                                        Button::new(SharedString::from(format!(
                                            "settings-fsz-preset-{idx}"
                                        )))
                                        .xsmall()
                                        .when(active, |b| b.primary())
                                        .when(!active, |b| b.ghost())
                                        .label(lbl)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_ui_font_size_ui(sz, window, cx);
                                        }))
                                    }),
                                ),
                        )
                        // Fine stepper: [ - | 16px | + ]
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .p_0p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.85))
                                .child(
                                    Button::new("settings-fsz-dec")
                                        .ghost()
                                        .xsmall()
                                        .label("−")
                                        .disabled(current_font_size <= UI_FONT_SIZE_MIN)
                                        .tooltip("Giảm cỡ chữ (-1px)")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_ui_font_size_ui(
                                                current_font_size - 1.0,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .w(px(38.))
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
                                            this.apply_ui_font_size_ui(
                                                current_font_size + 1.0,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        );

        // Card 2: Smart Download Rules (Host Priority, Hidden Hosts, External Downloader)
        let host_rules_card = settings_card(
            IconName::Globe,
            "Quản lý Host tải & Trình tải ngoài (Smart Download Rules)",
            "Tự động sắp xếp các host tải nhanh lên đầu, ẩn host tốc độ chậm và kết nối IDM / JDownloader.",
            cx,
        )
        // 2A: Preferred order
        .child(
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
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child("Thứ tự ưu tiên host tải"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Bấm ↑ / ↓ để thay đổi thứ hạng"),
                        ),
                )
                .child(
                    div()
                        .id("settings-preferred-hosts-list")
                        .max_h(px(280.))
                        .overflow_y_scrollbar()
                        .rounded_xl()
                        .bg(cx.theme().background.opacity(0.35))
                        .shadow_xs()
                        .p_1p5()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(preferred_hosts.into_iter().enumerate().map(|(idx, host)| {
                            let host_up = host.clone();
                            let host_down = host.clone();
                            let is_hidden = hidden_hosts
                                .iter()
                                .any(|h| h.eq_ignore_ascii_case(&host));
                            let is_first = idx == 0;
                            let is_last = idx + 1 >= total_preferred;

                            div()
                                .id(SharedString::from(format!("settings-host-row-{idx}-{host}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            if idx < 3 {
                                                Tag::primary()
                                                    .small()
                                                    .child(format!("#{}", idx + 1))
                                                    .into_any_element()
                                            } else {
                                                Tag::secondary()
                                                    .small()
                                                    .child(format!("#{}", idx + 1))
                                                    .into_any_element()
                                            },
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .when(is_hidden, |el| {
                                                    el.line_through()
                                                        .text_color(cx.theme().muted_foreground)
                                                })
                                                .child(host.clone()),
                                        )
                                        .when(is_hidden, |el| {
                                            el.child(Tag::secondary().small().child("Đang ẩn"))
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
                                            Button::new(SharedString::from(format!(
                                                "settings-host-up-{idx}-{host}"
                                            )))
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
                                                "settings-host-down-{idx}-{host}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ArrowDown)
                                            .tooltip("Đưa xuống dưới")
                                            .disabled(is_last)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.move_preferred_host(&host_down, 1, cx);
                                            })),
                                        ),
                                )
                        })),
                ),
        )
        // 2B: Hidden hosts chip grid (borderless Arc Warm tonal pills)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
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
                                .child("Ẩn host không muốn dùng"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(if hidden_hosts.is_empty() {
                                    "Đang hiển thị tất cả host".to_string()
                                } else {
                                    format!("Đang ẩn {} host", hidden_hosts.len())
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1p5()
                        .children(COMMON_ALL_HOSTS.iter().enumerate().map(|(idx, host)| {
                            let host_str = (*host).to_string();
                            let is_hidden = hidden_hosts
                                .iter()
                                .any(|h| h.eq_ignore_ascii_case(host));

                            div()
                                .id(SharedString::from(format!(
                                    "settings-hide-host-{idx}-{host}"
                                )))
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .when(is_hidden, |el| {
                                    el.bg(cx.theme().secondary.opacity(0.45))
                                        .text_color(cx.theme().muted_foreground)
                                        .hover(|s| s.bg(cx.theme().secondary))
                                })
                                .when(!is_hidden, |el| {
                                    el.bg(cx.theme().secondary.opacity(0.9))
                                        .shadow_xs()
                                        .text_color(cx.theme().foreground)
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_hidden_host(&host_str, cx);
                                }))
                                .child(
                                    Icon::new(if is_hidden {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .xsmall()
                                    .text_color(if is_hidden {
                                        cx.theme().muted_foreground
                                    } else {
                                        cx.theme().primary
                                    }),
                                )
                                .child(
                                    div()
                                        .when(is_hidden, |d| d.line_through())
                                        .child(*host),
                                )
                        })),
                ),
        )
        // 2C: External downloader command
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child("Trình tải ngoài (IDM / JDownloader / Trình duyệt)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Dùng {url} để chèn địa chỉ tải. Để trống để mở liên kết bằng trình duyệt mặc định."),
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
                                        .label("Mặc định trình duyệt")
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
                ),
        );

        // Card 3: Background Automation & Config Backup
        let interval_options: [(u32, &'static str); 4] = [
            (0, "Tắt (0h)"),
            (6, "6 giờ"),
            (12, "12 giờ"),
            (24, "24 giờ"),
        ];

        let automation_card = settings_card(
            IconName::Bell,
            "Tự động hóa nền & Sao lưu cấu hình",
            "Tự động cập nhật thư viện khi ổ đĩa thay đổi, lên lịch kiểm tra bản mới và sao lưu trang web nguồn.",
            cx,
        )
        // Live Watcher row
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Tự theo dõi thư mục game (Live Watcher)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Tự động quét lại thư viện sau 1.5 giây khi có thư mục game mới thêm vào hoặc xóa đi."),
                        ),
                )
                .child(
                    Switch::new("settings-sw-live-watcher")
                        .checked(auto_watch)
                        .on_change(cx.listener(|this, val, window, cx| {
                            this.toggle_auto_watch_folders(*val, window, cx);
                        })),
                ),
        )
        // Auto-check interval row
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_3()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Tự kiểm tra cập nhật định kỳ"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Tự chạy nền kiểm tra phiên bản mới và gửi thông báo Windows khi phát hiện bản cập nhật."),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .p_1()
                        .rounded_lg()
                        .bg(cx.theme().background.opacity(0.5))
                        .children(interval_options.into_iter().map(|(hours, label)| {
                            let active = auto_interval == hours;
                            Button::new(SharedString::from(format!(
                                "settings-autocheck-{hours}h"
                            )))
                            .xsmall()
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.ghost())
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_auto_check_interval(hours, window, cx);
                            }))
                        })),
                ),
        )
        // System Tray behavior row (A4)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Thu nhỏ xuống khay hệ thống (System Tray) khi bấm đóng (×)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Giữ GameVault chạy nền theo dõi thư mục & check bản mới cả ngày. Chuột phải biểu tượng ở góc khay để thoát hẳn."),
                        ),
                )
                .child(
                    Switch::new("settings-sw-min-tray")
                        .checked(self.data.minimize_to_tray)
                        .on_change(cx.listener(|this, val, window, cx| {
                            this.toggle_minimize_to_tray(*val, window, cx);
                        })),
                ),
        )
        // Inspector width row
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Độ rộng bảng chi tiết (Inspector)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "Hiện tại: {:.0} px (mặc định 420 px — kéo viền trái của bảng chi tiết để chỉnh)",
                                    inspector_w
                                )),
                        ),
                )
                .child(
                    div()
                        .rounded_lg()
                        .bg(cx.theme().secondary.opacity(0.85))
                        .child(
                            Button::new("settings-reset-inspector-width")
                                .ghost()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label("Đặt lại mặc định")
                                .disabled(!has_custom_inspector_w)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.data.inspector_width_px = None;
                                    this.persist();
                                    cx.notify();
                                })),
                        ),
                ),
        )
        // Export / Import sites row
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_3()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Xuất / Nhập danh sách trang nguồn (.json)"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "Đang lưu {sites_count} trang nguồn — dễ dàng sao lưu hoặc chuyển sang máy khác."
                                )),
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
                        .child(
                            Button::new("settings-export-sites")
                                .ghost()
                                .small()
                                .icon(IconName::ExternalLink)
                                .label("Xuất (.json)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.export_sites_dialog(window, cx);
                                })),
                        )
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(14.))
                                .bg(cx.theme().border.opacity(0.55)),
                        )
                        .child(
                            Button::new("settings-import-sites")
                                .ghost()
                                .small()
                                .icon(IconName::Inbox)
                                .label("Nhập (.json)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.import_sites_dialog(window, cx);
                                })),
                        ),
                ),
        );

        // Card 4: Custom Collections & Tags
        let collections_card = settings_card(
            IconName::FolderOpen,
            "Bộ sưu tập & Thẻ tùy chỉnh (Collections / Tags)",
            "Quản lý danh sách bộ sưu tập để gắn nhanh trong bảng chi tiết hoặc lọc thư viện game.",
            cx,
        )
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
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label("Thêm bộ sưu tập")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_custom_collection(window, cx);
                        })),
                ),
        )
        .child(if collections.is_empty() {
            div()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().background.opacity(0.4))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Chưa có bộ sưu tập nào. Hãy nhập tên thẻ phía trên rồi bấm \"Thêm bộ sưu tập\".")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .children(collections.into_iter().enumerate().map(|(idx, tag)| {
                    let tag_remove = tag.clone();
                    let tagged_games = self
                        .data
                        .games
                        .iter()
                        .filter(|g| g.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)))
                        .count();

                    div()
                        .id(SharedString::from(format!("settings-col-chip-{idx}-{tag}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .pl_2p5()
                        .pr_1()
                        .py_1()
                        .rounded_lg()
                        .bg(cx.theme().background.opacity(0.55))
                        .child(div().text_xs().font_medium().child(tag.clone()))
                        .when(tagged_games > 0, |el| {
                            el.child(
                                div()
                                    .px_1p5()
                                    .rounded_full()
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{tagged_games}")),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!(
                                "settings-col-rm-{idx}-{tag}"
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

        // Card 5: GameVault In-App Self-Updater
        let (update_status_text, update_status_color, available_release_for_card, is_update_busy) =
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
                        format!(
                            "Chưa có bản phát hành nào trên GitHub Releases • Kiểm tra lúc {time_s}"
                        ),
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

        let app_update_card = settings_card(
            IconName::ArrowDown,
            "Cập nhật ứng dụng GameVault",
            "Tự động kiểm tra, xác thực SHA-256 và cập nhật GameVault.exe trực tiếp từ GitHub Releases.",
            cx,
        )
        .child(
            div()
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
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(format!("Phiên bản hiện tại: v{}", app_updater::CURRENT_VERSION)),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().secondary)
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "{}/{}",
                                            app_updater::GITHUB_REPO_OWNER,
                                            app_updater::GITHUB_REPO_NAME
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(update_status_color)
                                .child(update_status_text),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .when_some(available_release_for_card, |el, rel| {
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
                                .ghost()
                                .small()
                                .icon(IconName::RefreshCw)
                                .loading(is_update_busy)
                                .disabled(is_update_busy)
                                .label("Kiểm tra cập nhật")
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
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.45))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("Tự động kiểm tra cập nhật ứng dụng khi khởi động"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Kiểm tra ngầm bản phát hành mới trên GitHub sau khi mở GameVault (không làm chậm khởi động)."),
                        ),
                )
                .child(
                    Switch::new("settings-sw-auto-app-update")
                        .checked(self.data.auto_check_app_updates)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.toggle_auto_check_app_updates(*val, cx);
                        })),
                ),
        );

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("settings-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.settings_scroll)
                    .p_5()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(960.))
                            .flex()
                            .flex_col()
                            .gap_5()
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
                                            .size(px(34.))
                                            .rounded_lg()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .text_color(cx.theme().primary)
                                            .child(Icon::new(IconName::Settings).small()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_bold()
                                                    .child("Cài đặt & Giao diện"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Tùy chỉnh theme, quy tắc lọc host tải, tự động hóa nền và cập nhật ứng dụng"),
                                            ),
                                    ),
                            )
                            .child(theme_card)
                            .child(host_rules_card)
                            .child(automation_card)
                            .child(collections_card)
                            .child(app_update_card),
                    ),
            )
            .vertical_scrollbar(&self.settings_scroll)
            .into_any_element()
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

        let modal = div()
            .w_full()
            .max_w(px(560.))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_lg()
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
                            .bg(cx.theme().secondary.opacity(0.55))
                            .border_1()
                            .border_color(cx.theme().border.opacity(0.45))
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
                        .bg(cx.theme().primary.opacity(0.10))
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.3))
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
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.45))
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
        ThemePreset::DefaultDark => rgb(0x28232f).into(),
        ThemePreset::DefaultLight => rgb(0xfaf8f5).into(),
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
