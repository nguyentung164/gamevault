use crate::analytics;
use crate::link_tools::{self, LinkHealth};
use crate::models::{
    DownloadLink, GameEntry, PlayStatus, SortDirection, TableColumn, UpdateHistoryEntry,
    UpdateStatus, format_bytes, format_playtime,
};
use crate::pcgw::{self, PcgwGameInfo, PcgwSupportStatus};
use crate::save_manager;
use crate::scraper_engine;
use crate::steam_news::PatchNoteItem;
use crate::themes;
use crate::ui::{GameVaultApp, InspectorTab};
use crate::ui_sections::{
    build_game_context_menu, compact_version_short, render_game_mini_banner,
};
use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::Input,
    menu::ContextMenuExt as _,
    progress::Progress,
    spinner::Spinner,
    tag::Tag,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, Context, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, hsla, img,
    prelude::FluentBuilder as _, pulsating_between, px,
};
use std::time::Duration;

#[derive(Clone, Copy)]
pub(crate) struct DragTableColumn(pub TableColumn);

pub(crate) struct DragTableColumnGhost {
    pub label: &'static str,
}

impl Render for DragTableColumnGhost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1()
            .rounded_lg()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().primary)
            .shadow_md()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(self.label)
    }
}

impl GameVaultApp {
    #[allow(dead_code)]
    pub fn render_inspector_tabs_section(
        &self,
        game: &GameEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dynamic_accent = game
            .banner_path
            .as_deref()
            .or(game.cover_path.as_deref())
            .and_then(themes::extract_dominant_accent);
        let accent = dynamic_accent.unwrap_or(cx.theme().primary);

        let pcgw_fix_count = self
            .pcgw_cache
            .get(&game.id)
            .map(|p| p.fixes.len())
            .unwrap_or(0);
        let patch_badge = if pcgw_fix_count > 0 {
            Some(pcgw_fix_count.to_string())
        } else {
            game.steam_appid.map(|_| "Fix".to_string())
        };
        let save_badge = (!self.save_backups.is_empty()).then(|| self.save_backups.len().to_string());
        let history_badge =
            (!game.update_history.is_empty()).then(|| game.update_history.len().to_string());

        let tabs: [(InspectorTab, &'static str, IconName, Option<String>); 4] = [
            (InspectorTab::Overview, "Tải & Link", IconName::ExternalLink, None),
            (
                InspectorTab::PatchNotes,
                "Fix & Patch",
                IconName::FileText,
                patch_badge,
            ),
            (
                InspectorTab::SaveAndMove,
                "Save / Ổ",
                IconName::HardDrive,
                save_badge,
            ),
            (
                InspectorTab::History,
                "Quản lý",
                IconName::Settings2,
                history_badge,
            ),
        ];

        let active_tab = self.inspector_tab;
        let tab_content = match active_tab {
            InspectorTab::Overview => self.render_inspector_overview_tab(game, window, cx),
            InspectorTab::PatchNotes => {
                self.render_inspector_patch_notes_tab(game, accent, window, cx)
            }
            InspectorTab::SaveAndMove => {
                self.render_inspector_save_move_tab(game, accent, window, cx)
            }
            InspectorTab::History => self.render_inspector_manage_and_history_tab(game, accent, cx),
        };

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .w_full()
            .min_w_0()
            .child(
                // 4-Tab Strip (recessed warm pill tray inside Arc inset Inspector)
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .p_1()
                    .rounded_xl()
                    .bg(cx.theme().background.opacity(0.7))
                    .children(tabs.into_iter().enumerate().map(
                        |(idx, (tab, label, icon, badge))| {
                            let is_active = active_tab == tab;
                            div()
                                .id(SharedString::from(format!("insp-tab-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .cursor_pointer()
                                .text_xs()
                                .when(is_active, |el| {
                                    el.bg(cx.theme().group_box)
                                        .shadow_xs()
                                        .text_color(cx.theme().foreground)
                                        .font_semibold()
                                })
                                .when(!is_active, |el| {
                                    el.text_color(cx.theme().muted_foreground).hover(|s| {
                                        s.bg(cx.theme().group_box.opacity(0.65))
                                            .text_color(cx.theme().foreground)
                                    })
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_inspector_tab(tab, window, cx);
                                }))
                                .child(
                                    Icon::new(icon).xsmall().text_color(if is_active {
                                        accent
                                    } else {
                                        cx.theme().muted_foreground
                                    }),
                                )
                                .child(div().child(label))
                                .when_some(badge, |el, text| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .text_xs()
                                            .bg(if is_active {
                                                accent.opacity(0.22)
                                            } else {
                                                cx.theme().group_box
                                            })
                                            .text_color(if is_active {
                                                cx.theme().foreground
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .child(text),
                                    )
                                })
                        },
                    )),
            )
            .child(tab_content)
            .into_any_element()
    }

    fn render_inspector_overview_tab(
        &self,
        game: &GameEntry,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .w_full()
            .min_w_0()
            .child(self.render_overview_version_card(game, cx))
            .when_some(self.render_overview_remote_links_card(game, cx), |el, card| {
                el.child(card)
            })
            .when_some(self.render_overview_quick_search_card(game, cx), |el, card| {
                el.child(card)
            })
            .into_any_element()
    }

    fn render_overview_version_card(
        &self,
        game: &GameEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gid_quick_ver = game.id.clone();
        let gid_sync = game.id.clone();
        let gid_ignore = game.id.clone();
        let gid_clear_ignore = game.id.clone();
        let gid_track = game.id.clone();
        let local_ver = game
            .effective_version()
            .unwrap_or("Chưa nhận diện được")
            .to_string();
        let local_source = game.effective_version_source().label();
        let remote = game.remote.clone();
        let remote_ver = remote
            .as_ref()
            .and_then(|r| r.latest_version.clone())
            .filter(|v| !v.trim().is_empty());
        let can_sync_or_ignore = remote_ver.is_some()
            && matches!(
                game.status,
                UpdateStatus::UpdateAvailable | UpdateStatus::NeedsReview
            );
        let ignored_version = game.ignored_version.clone();
        let track_updates = game.track_updates;
        let status_error = match &game.status {
            UpdateStatus::Error(err) => Some(err.clone()),
            _ => None,
        };

        let local_short = compact_version_short(&local_ver);
        let remote_short = remote_ver.as_deref().map(compact_version_short);
        let is_update = matches!(game.status, UpdateStatus::UpdateAvailable);
        let is_up_to_date = matches!(game.status, UpdateStatus::UpToDate);
        let web_updated_dt = remote.as_ref().and_then(|r| r.effective_web_date());
        let web_published_dt = remote.as_ref().and_then(|r| r.web_published_at);
        let official_update = game.official_update.clone();
        let platform_badge = game.platform.short_badge();
        let has_date_meta = web_updated_dt.is_some()
            || official_update.is_some()
            || !platform_badge.is_empty();

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .p_3()
            .rounded_xl()
            .bg(if is_update {
                cx.theme().group_box.blend(cx.theme().warning.opacity(0.07))
            } else {
                cx.theme().group_box
            })
            .shadow_xs()
            .child(
                // Compact visual Version Diff Pill bar (Local ---> Remote)
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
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
                                    .child("Phiên bản"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(if let Some(r) = remote.as_ref() {
                                        format!("{local_source} • {}", r.site_name)
                                    } else {
                                        format!("Nguồn: {local_source}")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .p_2()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(cx.theme().group_box)
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child(local_short),
                            )
                            .when_some(remote_short, |el, rv| {
                                el.child(
                                    Icon::new(IconName::ArrowRight)
                                        .xsmall()
                                        .text_color(if is_update {
                                            cx.theme().warning
                                        } else {
                                            cx.theme().muted_foreground
                                        }),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(if is_update {
                                            cx.theme().warning.opacity(0.18)
                                        } else if is_up_to_date {
                                            cx.theme().success.opacity(0.15)
                                        } else {
                                            cx.theme().group_box
                                        })
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(if is_update {
                                            cx.theme().warning
                                        } else if is_up_to_date {
                                            cx.theme().success
                                        } else {
                                            cx.theme().foreground
                                        })
                                        .child(rv),
                                )
                            })
                            .when(remote_ver.is_none(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Chưa có dữ liệu web"),
                                )
                            })
                            .when(is_up_to_date, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .justify_end()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().success)
                                                .child(Icon::new(IconName::Check).xsmall())
                                                .child("Mới nhất"),
                                        ),
                                )
                            }),
                    ),
            )
            .when(has_date_meta, |card| {
                let web_line = web_updated_dt.map(|wdt| {
                    let main_s = wdt.with_timezone(&Local).format("%d/%m/%Y").to_string();
                    let pub_extra = web_published_dt
                        .filter(|p| (wdt.timestamp() - p.timestamp()).abs() > 86_400)
                        .map(|p| {
                            format!(
                                " (đăng gốc {})",
                                p.with_timezone(&Local).format("%d/%m/%Y")
                            )
                        })
                        .unwrap_or_default();
                    format!("{main_s}{pub_extra}")
                });
                let store_ahead_of_web = match (official_update.as_ref(), web_updated_dt) {
                    (Some(off), Some(wdt)) => {
                        off.updated_at.timestamp() > wdt.timestamp() + 3 * 86_400
                    }
                    _ => false,
                };

                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .py_1p5()
                        .rounded_lg()
                        .bg(cx.theme().secondary.opacity(0.65))
                        .when_some(web_line, |box_el, wtext| {
                            box_el.child(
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
                                            .child("Ngày web đăng"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .child(wtext),
                                    ),
                            )
                        })
                        .when_some(official_update, |box_el, off| {
                            let off_date = off
                                .updated_at
                                .with_timezone(&Local)
                                .format("%d/%m/%Y")
                                .to_string();
                            let store_name = off.store.label();
                            let ver_suffix = off
                                .version_label
                                .as_deref()
                                .map(|v| format!(" • {}", compact_version_short(v)))
                                .unwrap_or_default();
                            let match_suffix = if off.matched_web_version {
                                " ✓"
                            } else {
                                ""
                            };
                            let note_opt = off.note_title.clone();
                            box_el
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
                                                .child(format!("Update gốc ({store_name})")),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(if store_ahead_of_web {
                                                    cx.theme().warning
                                                } else if off.matched_web_version {
                                                    cx.theme().success
                                                } else {
                                                    cx.theme().foreground
                                                })
                                                .truncate()
                                                .child(format!(
                                                    "{off_date}{ver_suffix}{match_suffix}"
                                                )),
                                        ),
                                )
                                .when(store_ahead_of_web, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().warning)
                                            .child("Store gốc đã có bản cập nhật mới hơn bản web"),
                                    )
                                })
                                .when_some(note_opt, |el, note| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(note),
                                    )
                                })
                        })
                        .when(!platform_badge.is_empty() && game.official_update.is_none(), |box_el| {
                            box_el.child(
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
                                            .child("Nền tảng phát hiện"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(cx.theme().foreground)
                                            .child(game.platform.label()),
                                    ),
                            )
                        }),
                )
            })
            .when_some(ignored_version, |el, ver| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_lg()
                        .bg(cx.theme().secondary)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::EyeOff)
                                        .xsmall()
                                        .text_color(cx.theme().warning),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(format!("Đang bỏ qua {ver}")),
                                ),
                        )
                        .child(
                            Button::new("insp-clear-ignored-ver")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Eye)
                                .label("Bật lại")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_ignored_version(
                                        &gid_clear_ignore,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("insp-quick-ver-edit")
                            .outline()
                            .xsmall()
                            .icon(IconName::FileText)
                            .label("Sửa nhanh ver")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_quick_version_edit(
                                    gid_quick_ver.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .when(can_sync_or_ignore, |el| {
                        el.child(
                            Button::new("insp-sync-ver-web")
                                .primary()
                                .xsmall()
                                .icon(IconName::Check)
                                .label("Đồng bộ bằng bản Web")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.sync_local_version_to_web(&gid_sync, window, cx);
                                })),
                        )
                        .child(
                            Button::new("insp-ignore-remote-ver")
                                .ghost()
                                .xsmall()
                                .icon(IconName::EyeOff)
                                .label("Bỏ qua bản này")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.ignore_remote_version(&gid_ignore, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("insp-toggle-track-updates")
                            .xsmall()
                            .when(track_updates, |b| b.outline())
                            .when(!track_updates, |b| b.ghost())
                            .icon(if track_updates {
                                IconName::Bell
                            } else {
                                IconName::EyeOff
                            })
                            .label(if track_updates {
                                "Theo dõi update"
                            } else {
                                "Đang tắt theo dõi"
                            })
                            .tooltip(if track_updates {
                                "Game này đang tham gia kiểm tra cập nhật hàng loạt"
                            } else {
                                "Đang bỏ qua game này khi kiểm tra hàng loạt"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_game_track_updates(&gid_track, window, cx);
                            })),
                    ),
            )
            .when_some(status_error, |el, err| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_1p5()
                        .p_2()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .xsmall()
                                .text_color(cx.theme().danger),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(err),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_overview_status_tags_notes_card(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current_play_status = game.play_status;
        let playtime_label = format_playtime(game.playtime_seconds);
        let last_played_label = game
            .last_played_at
            .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string());
        let all_tags = analytics::collect_all_tags(&self.data.games, &self.data.custom_collections);
        let game_tags = game.tags.clone();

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
                    .flex_wrap()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::Play).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Thời gian chơi:"),
                            )
                            .child(div().text_xs().font_semibold().child(playtime_label)),
                    )
                    .when_some(last_played_label, |el, lp| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Gần nhất: {lp}")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Trạng thái chơi"),
                    )
                    .child(div().flex().flex_row().flex_wrap().gap_1().children(
                        PlayStatus::ALL.into_iter().map(|st| {
                            let active = current_play_status == st;
                            let gid = game.id.clone();
                            Button::new(SharedString::from(format!("insp-pstat-{st:?}")))
                                .xsmall()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.outline())
                                .label(st.pill_label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_play_status(&gid, st, cx);
                                }))
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Thẻ & Bộ sưu tập"),
                    )
                    .when(!all_tags.is_empty(), |el| {
                        el.child(div().flex().flex_row().flex_wrap().gap_1().children(
                            all_tags.into_iter().enumerate().map(|(idx, tag)| {
                                let is_active = game_tags
                                    .iter()
                                    .any(|t| t.trim().eq_ignore_ascii_case(&tag));
                                let tag_for_click = tag.clone();
                                div()
                                    .id(SharedString::from(format!("insp-tag-pill-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .border_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .when(is_active, |p| {
                                        p.bg(accent.opacity(0.18))
                                            .border_color(accent.opacity(0.8))
                                            .text_color(cx.theme().foreground)
                                            .font_medium()
                                    })
                                    .when(!is_active, |p| {
                                        p.bg(cx.theme().secondary)
                                            .border_color(cx.theme().border)
                                            .text_color(cx.theme().muted_foreground)
                                            .hover(|s| {
                                                s.border_color(accent.opacity(0.5))
                                                    .text_color(cx.theme().foreground)
                                            })
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_tag_for_selected(&tag_for_click, cx);
                                    }))
                                    .when(is_active, |p| {
                                        p.child(
                                            Icon::new(IconName::Check)
                                                .xsmall()
                                                .text_color(accent),
                                        )
                                    })
                                    .child(tag)
                            }),
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.new_tag_input)),
                            )
                            .child(
                                Button::new("insp-add-custom-tag")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .tooltip("Thêm thẻ mới vào game này")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_custom_tag_for_selected(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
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
                                    .child("Ghi chú cá nhân"),
                            )
                            .child(
                                Button::new("insp-overview-save-notes")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Check)
                                    .label("Lưu ghi chú")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_selected_game_notes(true, window, cx);
                                    })),
                            ),
                    )
                    .child(Input::new(&self.edit_notes_input)),
            )
            .into_any_element()
    }

    fn render_overview_manual_edit_card(
        &self,
        game: &GameEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gid_unpin = game.id.clone();
        let has_pinned = game
            .pinned_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty());

        div()
            .flex()
            .flex_col()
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
                    .justify_between()
                    .gap_2()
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
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Chỉnh sửa thủ công"),
                            )
                            .when(has_pinned, |el| {
                                el.child(Tag::info().small().child("Đã ghim URL"))
                            }),
                    )
                    .child(
                        Button::new("insp-toggle-manual-edit")
                            .ghost()
                            .xsmall()
                            .icon(if self.show_manual_edit {
                                IconName::EyeOff
                            } else {
                                IconName::Eye
                            })
                            .label(if self.show_manual_edit {
                                "Thu gọn"
                            } else {
                                "Mở chỉnh sửa"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_manual_edit = !this.show_manual_edit;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.show_manual_edit, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_1()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Tên chuẩn (dùng để tìm kiếm)"),
                                )
                                .child(Input::new(&self.edit_name_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Version trên máy (ghi đè auto-detect)"),
                                )
                                .child(Input::new(&self.edit_version_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("URL bài viết ghim cố định (tuỳ chọn)"),
                                )
                                .child(Input::new(&self.edit_url_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_2()
                                .pt_1()
                                .child(
                                    Button::new("insp-overview-save-manual")
                                        .primary()
                                        .xsmall()
                                        .icon(IconName::Check)
                                        .label("Lưu thay đổi")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.save_manual_game_edits(window, cx);
                                        })),
                                )
                                .when(has_pinned, |b| {
                                    b.child(
                                        Button::new("insp-overview-unpin")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Close)
                                            .label("Gỡ ghim URL")
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.unpin_game_url(
                                                        &gid_unpin,
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                    )
                                }),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_overview_quick_search_card(
        &self,
        game: &GameEntry,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let quick_browser_searches: Vec<(String, String)> = self
            .data
            .sites
            .iter()
            .filter(|s| s.enabled)
            .map(|s| {
                (
                    s.name.clone(),
                    scraper_engine::build_site_search_url(s, game.display_name()),
                )
            })
            .collect();
        if quick_browser_searches.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .shadow_xs()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child("Tìm nhanh trên trình duyệt"),
                )
                .child(div().flex().flex_row().flex_wrap().gap_1p5().children(
                    quick_browser_searches.into_iter().enumerate().map(
                        |(idx, (site_name, search_url))| {
                            div()
                                .id(SharedString::from(format!("insp-qsearch-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.85))
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().foreground)
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(cx.theme().primary.opacity(0.16))
                                        .text_color(cx.theme().primary)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_target(&search_url, window, cx);
                                }))
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(site_name)
                        },
                    ),
                ))
                .into_any_element(),
        )
    }

    fn render_overview_remote_links_card(
        &self,
        game: &GameEntry,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let remote_info = game.remote.clone()?;
        let game_id = game.id.clone();
        let page_url_open = remote_info.page_url.clone();
        let page_url_copy = remote_info.page_url.clone();
        let raw_count = remote_info.download_links.len();
        let filtered_links: Vec<DownloadLink> = link_tools::apply_host_preferences(
            &remote_info.download_links,
            &self.data.host_prefs,
        );
        let link_count = filtered_links.len();
        let hidden_count = raw_count.saturating_sub(link_count);
        let alt_candidates: Vec<_> = remote_info
            .candidates
            .into_iter()
            .filter(|c| c.page_url != remote_info.page_url)
            .take(5)
            .collect();

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .p_3()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .shadow_xs()
                // Header Row 1: Title + count pill (left) & Split pill [Bài gốc | Copy URL] (right)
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
                                .gap_1p5()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(cx.theme().foreground)
                                        .truncate()
                                        .child("Link tải"),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().primary.opacity(0.15))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().primary)
                                        .child(link_count.to_string()),
                                )
                                .when(hidden_count > 0, |h| {
                                    h.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("(ẩn {hidden_count})")),
                                    )
                                }),
                        )
                        .child(
                            // Cohesive split pill: [↗ Bài gốc | 📋]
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
                                    Button::new("insp-open-post-url")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ExternalLink)
                                        .label("Bài gốc")
                                        .tooltip("Mở bài viết nguồn trên trình duyệt")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_target(&page_url_open, window, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(px(13.))
                                        .bg(cx.theme().border.opacity(0.55)),
                                )
                                .child(
                                    Button::new("insp-copy-post-url")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Copy)
                                        .tooltip("Copy URL bài viết gốc")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_text(
                                                &page_url_copy,
                                                "Link bài viết gốc",
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                // Header Row 2: Source pill + Post title caption
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(cx.theme().secondary)
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().muted_foreground)
                                .child(remote_info.site_name),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .flex_1()
                                .min_w_0()
                                .child(remote_info.post_title),
                        ),
                )
                // Full-width balanced 2-button action bar (only when links exist — never wraps awkwardly!)
                .when(!filtered_links.is_empty(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .w_full()
                            .child(
                                div()
                                    .id("insp-dl-copy-all")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .flex_1()
                                    .min_w_0()
                                    .py_1p5()
                                    .px_2()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.85))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.copy_all_selected_links(window, cx);
                                    }))
                                    .child(Icon::new(IconName::Copy).xsmall())
                                    .child(div().truncate().child("Copy tất cả")),
                            )
                            .child(
                                div()
                                    .id("insp-dl-check-health")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .flex_1()
                                    .min_w_0()
                                    .py_1p5()
                                    .px_2()
                                    .rounded_lg()
                                    .bg(cx.theme().primary.opacity(0.14))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().primary)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(cx.theme().primary)
                                            .text_color(cx.theme().primary_foreground)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_selected_links_health(window, cx);
                                    }))
                                    .child(if self.is_checking_links {
                                        Spinner::new()
                                            .xsmall()
                                            .color(cx.theme().primary)
                                            .into_any_element()
                                    } else {
                                        Icon::new(IconName::Globe).xsmall().into_any_element()
                                    })
                                    .child(div().truncate().child(if self.is_checking_links {
                                        "Đang check..."
                                    } else {
                                        "Check link"
                                    })),
                            ),
                    )
                })
                // Single-column spacious Download Link rows (ZERO text/icon collision at any Inspector width!)
                .child(if filtered_links.is_empty() {
                    div()
                        .p_2p5()
                        .rounded_lg()
                        .bg(cx.theme().secondary)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(if hidden_count > 0 {
                            format!(
                                "Tất cả {hidden_count} link đã bị ẩn theo bộ lọc host ưu tiên trong Cài đặt. Bấm \"Bài gốc\" để xem trực tiếp."
                            )
                        } else {
                            "Không tự trích xuất được link host trực tiếp (trang có thể ẩn link sau nút rút gọn/JS). Bấm \"Bài gốc\" để mở trên trình duyệt.".to_string()
                        })
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .children(filtered_links.into_iter().enumerate().map(|(idx, dl)| {
                            let u_copy = dl.url.clone();
                            let u_open = dl.url.clone();
                            let u_open_btn = dl.url.clone();
                            let host_label = dl.host.clone();
                            let sub_label = clean_link_preview(&dl.url, &dl.label, &dl.host);
                            let health = self.link_health_map.get(&dl.url).cloned();

                            div()
                                .id(SharedString::from(format!("insp-dl-chip-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .w_full()
                                .min_w_0()
                                .px_2p5()
                                .py_2()
                                .rounded_xl()
                                .bg(cx.theme().secondary.opacity(0.55))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().list_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_download_link(&u_open, window, cx);
                                }))
                                // Left: Host badge + health pill on line 1, readable URL on line 2
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1p5()
                                                .min_w_0()
                                                .child(render_host_badge(
                                                    &dl.host,
                                                    dl.is_torrent,
                                                ))
                                                .when_some(health, |el, h| {
                                                    el.child(render_link_health_badge(&h, cx))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(sub_label),
                                        ),
                                )
                                // Right: Cohesive segmented pill tray [Copy | Open]
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_0p5()
                                        .p_0p5()
                                        .rounded_lg()
                                        .bg(cx.theme().group_box)
                                        .flex_shrink_0()
                                        .on_mouse_down(
                                            gpui_kit::MouseButton::Left,
                                            |_, _, cx| cx.stop_propagation(),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "insp-dl-copy-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Copy)
                                            .tooltip("Copy link tải")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.copy_text(
                                                    &u_copy,
                                                    &host_label,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            div()
                                                .w(px(1.))
                                                .h(px(13.))
                                                .bg(cx.theme().border.opacity(0.5)),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "insp-dl-open-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .icon(
                                                Icon::new(IconName::ExternalLink)
                                                    .text_color(cx.theme().primary),
                                            )
                                            .tooltip("Mở link tải")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_download_link(&u_open_btn, window, cx);
                                            })),
                                        ),
                                )
                        }))
                        .into_any_element()
                })
                .when(!alt_candidates.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border.opacity(0.45))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Kết quả khác từ các trang nguồn"),
                            )
                            .children(alt_candidates.into_iter().enumerate().map(|(idx, cand)| {
                                let g_id = game_id.clone();
                                let s_id = cand.site_id.clone();
                                let url = cand.page_url.clone();
                                let pct = (cand.score * 100.0).round() as u32;
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .px_2p5()
                                    .py_2()
                                    .gap_2()
                                    .rounded_xl()
                                    .bg(cx.theme().secondary.opacity(0.55))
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
                                                    .font_medium()
                                                    .truncate()
                                                    .child(cand.title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .truncate()
                                                    .child(format!(
                                                        "{} • khớp {pct}%{}",
                                                        cand.site_name,
                                                        cand.detected_version
                                                            .as_deref()
                                                            .map(|v| format!(" • {v}"))
                                                            .unwrap_or_default()
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("insp-pin-alt-{idx}")))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().primary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(cx.theme().primary)
                                                    .text_color(cx.theme().primary_foreground)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.pin_candidate_and_check(
                                                    g_id.clone(),
                                                    s_id.clone(),
                                                    url.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(Icon::new(IconName::Check).xsmall())
                                            .child("Ghim"),
                                    )
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_overview_watched_sources_card(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let watched_sources = game.watched_sources.clone();

        div()
            .flex()
            .flex_col()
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
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::Globe).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Theo dõi đa nguồn song song"),
                            ),
                    )
                    .when(!watched_sources.is_empty(), |el| {
                        el.child(
                            Tag::secondary()
                                .small()
                                .child(format!("{} nguồn", watched_sources.len())),
                        )
                    }),
            )
            .child(if watched_sources.is_empty() {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Dán thêm link bài viết từ các trang nguồn khác để kiểm tra song song và luôn lấy phiên bản mới nhất.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(watched_sources.into_iter().enumerate().map(|(idx, ws)| {
                        let url_open = ws.page_url.clone();
                        let url_rm = ws.page_url.clone();
                        let url_short = truncate_middle(&ws.page_url, 42);
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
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
                                                    .text_xs()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(ws.site_name),
                                            )
                                            .when_some(ws.latest_version, |el, ver| {
                                                el.child(Tag::info().small().child(ver))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(url_short),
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
                                            "insp-watch-open-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ExternalLink)
                                        .tooltip("Mở bài viết nguồn")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_target(&url_open, window, cx);
                                        })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "insp-watch-rm-{idx}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .tooltip("Gỡ nguồn theo dõi này")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_watched_url_for_selected(&url_rm, cx);
                                        })),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.new_watch_url_input)),
                    )
                    .child(
                        Button::new("insp-add-watch-url")
                            .outline()
                            .xsmall()
                            .icon(IconName::Plus)
                            .label("Thêm URL")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_watched_url_for_selected(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_patch_notes_tab(
        &self,
        game: &GameEntry,
        accent: Hsla,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pcgw_card = self.render_pcgw_fixes_card(game, accent, cx);

        let steam_section = match game.steam_appid {
            None => div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .p_4()
                .rounded_xl()
                .bg(cx.theme().group_box)
                .shadow_xs()
                .child(Icon::new(IconName::Info).text_color(cx.theme().muted_foreground))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .child("Chưa nhận diện Steam AppID cho Patch Notes"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Quét lại thư viện hoặc tải ảnh bìa Steam để tự lấy Patch Notes chính thức."),
                )
                .into_any_element(),
            Some(appid) => {
                let cached_items: Option<Vec<PatchNoteItem>> =
                    self.patch_notes_cache.get(&appid).cloned();
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .p_2p5()
                            .rounded_xl()
                            .bg(cx.theme().group_box)
                            .shadow_xs()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .child(Icon::new(IconName::BookOpen).xsmall().text_color(accent))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(format!("Steam Patch Notes • #{appid}")),
                                    ),
                            )
                            .child(
                                Button::new("insp-patch-refresh")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.is_loading_patch_notes)
                                    .label("Làm mới")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.fetch_patch_notes_for_selected(true, window, cx);
                                    })),
                            ),
                    )
                    .child(if self.is_loading_patch_notes {
                        render_skeleton_cards("skel-patch", 2, cx)
                    } else {
                        match cached_items {
                            None => div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .p_4()
                                .rounded_xl()
                                .bg(cx.theme().group_box)
                                .shadow_xs()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Chưa tải Patch Notes cho game này."),
                                )
                                .child(
                                    Button::new("insp-patch-load-now")
                                        .primary()
                                        .xsmall()
                                        .icon(IconName::RefreshCw)
                                        .label("Tải Patch Notes ngay")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.fetch_patch_notes_for_selected(true, window, cx);
                                        })),
                                )
                                .into_any_element(),
                            Some(items) if items.is_empty() => div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_1p5()
                                .p_4()
                                .rounded_xl()
                                .bg(cx.theme().group_box)
                                .shadow_xs()
                                .child(
                                    Icon::new(IconName::FileText)
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Steam chưa có bài Patch Notes nào cho game này."),
                                )
                                .into_any_element(),
                            Some(items) => div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(items.into_iter().enumerate().map(|(idx, item)| {
                                    let url = item.url.clone();
                                    let date_str = item
                                        .published_at
                                        .with_timezone(&Local)
                                        .format("%d/%m/%Y")
                                        .to_string();
                                    let has_feed = !item.feed_label.trim().is_empty();
                                    let has_summary = !item.summary.trim().is_empty();
                                    let has_url = !url.trim().is_empty();

                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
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
                                                .gap_1p5()
                                                .child(
                                                    Tag::secondary()
                                                        .small()
                                                        .child(if has_feed {
                                                            item.feed_label
                                                        } else {
                                                            "Steam News".to_string()
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(Icon::new(IconName::Calendar).xsmall())
                                                        .child(date_str),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .child(item.title),
                                        )
                                        .when(has_summary, |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(item.summary),
                                            )
                                        })
                                        .when(has_url, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_end()
                                                    .pt_1()
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "insp-patch-read-{idx}"
                                                        )))
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::ExternalLink)
                                                        .label("Đọc chi tiết")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.open_target(&url, window, cx);
                                                            },
                                                        )),
                                                    ),
                                            )
                                        })
                                }))
                                .into_any_element(),
                        }
                    })
                    .into_any_element()
            }
        };

        let viethoa_card = self.render_inspector_viethoa_card(game, accent, cx);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .min_w_0()
            .child(viethoa_card)
            .child(pcgw_card)
            .child(steam_section)
            .into_any_element()
    }

    fn render_pcgw_fixes_card(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cached: Option<&PcgwGameInfo> = self.pcgw_cache.get(&game.id);
        let open_url = cached
            .map(|c| c.page_url.clone())
            .unwrap_or_else(|| pcgw::fallback_pcgw_url(game.steam_appid, game.display_name()));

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
                            .child(Icon::new(IconName::Settings2).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child("Fixes & Tweaks • PCGamingWiki"),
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
                                Button::new("insp-pcgw-refresh")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.is_loading_pcgw)
                                    .tooltip("Tải lại mẹo sửa lỗi từ PCGamingWiki")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.fetch_pcgw_for_selected(true, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("insp-pcgw-open")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::ExternalLink)
                                    .label("Wiki")
                                    .tooltip("Mở trang PCGamingWiki của game")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&open_url, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(if self.is_loading_pcgw {
                render_skeleton_cards("skel-pcgw", 2, cx)
            } else if let Some(info) = cached {
                let mut trait_pills: Vec<String> = Vec::new();
                if let Some(eng) = &info.engine {
                    trait_pills.push(format!("Engine: {eng}"));
                }
                if let Some(fps) = &info.fps_info {
                    trait_pills.push(fps.clone());
                }
                if let Some(uw) = &info.ultrawide_info {
                    trait_pills.push(uw.clone());
                }
                if let Some(hdr) = &info.hdr_info {
                    trait_pills.push(hdr.clone());
                }
                if let Some(ctrl) = &info.controller_info {
                    trait_pills.push(ctrl.clone());
                }

                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(!trait_pills.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_1()
                                .children(trait_pills.into_iter().map(|pill| {
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(cx.theme().secondary)
                                        .text_xs()
                                        .text_color(cx.theme().foreground)
                                        .child(pill)
                                })),
                        )
                    })
                    .child(if !info.found {
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa tìm thấy bài viết khớp tự động trên PCGamingWiki — bấm nút \"Wiki\" để tìm trực tiếp.")
                            .into_any_element()
                    } else if info.fixes.is_empty() {
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Game chạy khá ổn định, chưa ghi nhận lỗi lớn cần vá trên PCGamingWiki. Bấm \"Wiki\" để xem đủ mục tinh chỉnh.")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .children(info.fixes.iter().map(|fix| {
                                let (badge_bg, badge_fg) = match fix.status {
                                    PcgwSupportStatus::Issue => (
                                        cx.theme().danger.opacity(0.14),
                                        cx.theme().danger,
                                    ),
                                    PcgwSupportStatus::Workaround | PcgwSupportStatus::Limited => (
                                        cx.theme().warning.opacity(0.15),
                                        cx.theme().warning,
                                    ),
                                    PcgwSupportStatus::Supported => (
                                        cx.theme().success.opacity(0.15),
                                        cx.theme().success,
                                    ),
                                    PcgwSupportStatus::Info => (
                                        cx.theme().info.opacity(0.14),
                                        cx.theme().info,
                                    ),
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_2p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(badge_bg)
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(badge_fg)
                                                    .child(fix.category.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(fix.status.label()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(fix.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(fix.detail.clone()),
                                    )
                            }))
                            .into_any_element()
                    })
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_2p5()
                    .rounded_lg()
                    .bg(cx.theme().secondary)
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Tra cứu nhanh mở khóa 60 FPS, Ultrawide, sửa crash Windows 11."),
                    )
                    .child(
                        Button::new("insp-pcgw-load-btn")
                            .primary()
                            .xsmall()
                            .label("Tải mẹo fix")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.fetch_pcgw_for_selected(true, window, cx);
                            })),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_inspector_save_move_tab(
        &self,
        game: &GameEntry,
        accent: Hsla,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let save_path = game.save_path.clone();
        let save_path_display = save_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "Chưa chọn thư mục Save".to_string());
        let suggested_saves = if save_path.is_none() {
            save_manager::suggest_save_paths(game)
        } else {
            Vec::new()
        };
        let backups = self.save_backups.clone();
        let is_backing_up = self.is_backing_up_save;

        let cur_path_display = game.path.to_string_lossy().to_string();
        let cur_size_label = game
            .size_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "Đang tính...".to_string());
        let cur_scan_root_lc = game
            .scan_root
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();

        let move_in_progress = self.move_progress.clone();
        let is_moving_any = move_in_progress.is_some();

        let dest_folders: Vec<_> = self
            .data
            .scan_folders
            .iter()
            .filter(|f| {
                let f_lc = f
                    .path
                    .to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .to_ascii_lowercase();
                f_lc != cur_scan_root_lc
            })
            .cloned()
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .min_w_0()
            .child(
                // Section A — Save Game Backup & Restore (#3)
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
                                    .child(Icon::new(IconName::Inbox).xsmall().text_color(accent))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Sao lưu & khôi phục Save"),
                                    ),
                            )
                            .when(!backups.is_empty(), |el| {
                                el.child(
                                    Tag::secondary()
                                        .small()
                                        .child(format!("{} bản sao lưu", backups.len())),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .text_xs()
                            .text_color(if save_path.is_some() {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(save_path_display),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("insp-save-pick")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("Chọn thư mục Save...")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_save_folder_native(window, cx);
                                    })),
                            )
                            .when_some(save_path.clone(), |el, sp| {
                                let sp_str = sp.to_string_lossy().to_string();
                                el.child(
                                    Button::new("insp-save-open")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ExternalLink)
                                        .label("Mở thư mục Save")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_target(&sp_str, window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("insp-save-backup")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Inbox)
                                    .loading(is_backing_up)
                                    .label(if is_backing_up {
                                        "Đang nén Backup..."
                                    } else {
                                        "Backup Save (.zip)"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_save_backup(window, cx);
                                    })),
                            ),
                    )
                    .when(!suggested_saves.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .pt_1p5()
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Gợi ý thư mục Save phát hiện trên máy (bấm để gắn):"),
                                )
                                .child(div().flex().flex_col().gap_1().children(
                                    suggested_saves.into_iter().enumerate().map(
                                        |(idx, (label, path))| {
                                            let path_display =
                                                truncate_middle(&path.to_string_lossy(), 48);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "insp-save-sug-{idx}"
                                                )))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .px_2()
                                                .py_1p5()
                                                .rounded_lg()
                                                .bg(cx.theme().secondary)
                                                .cursor_pointer()
                                                .hover(|s| s.border_color(accent.opacity(0.7)))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.set_game_save_path(
                                                            path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_medium()
                                                                .truncate()
                                                                .child(label),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .truncate()
                                                                .child(path_display),
                                                        ),
                                                )
                                                .child(
                                                    Icon::new(IconName::Plus)
                                                        .xsmall()
                                                        .text_color(accent),
                                                )
                                        },
                                    ),
                                )),
                        )
                    })
                    .child(
                        // Backups list
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("DANH SÁCH BACKUP ({})", backups.len())),
                            )
                            .child(if backups.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Chưa có bản sao lưu nào. Nên Backup Save trước khi cập nhật bản game mới để tránh mất tiến trình.")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .children(backups.into_iter().enumerate().map(|(idx, bk)| {
                                        let restore_path = bk.path.clone();
                                        let del_path = bk.path.clone();
                                        let created_str = bk
                                            .created_at
                                            .with_timezone(&Local)
                                            .format("%d/%m/%Y %H:%M")
                                            .to_string();
                                        let size_str = format_bytes(bk.size_bytes);

                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .p_2()
                                            .rounded_lg()
                                            .bg(cx.theme().secondary)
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
                                                                Tag::info()
                                                                    .small()
                                                                    .child(bk.version_tag),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_xs()
                                                                    .font_medium()
                                                                    .truncate()
                                                                    .child(bk.filename),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .child(format!(
                                                                "{size_str} • {created_str}"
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
                                                            "insp-save-restore-{idx}"
                                                        )))
                                                        .outline()
                                                        .xsmall()
                                                        .icon(IconName::Replace)
                                                        .label("Khôi phục")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.run_save_restore(
                                                                    restore_path.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "insp-save-del-{idx}"
                                                        )))
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::Delete)
                                                        .tooltip("Xóa bản backup này")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.delete_save_backup_ui(
                                                                    del_path.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    ),
                                            )
                                    }))
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                // Section B — Move Game Across Drives (#6)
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
                            .gap_1p5()
                            .child(Icon::new(IconName::HardDrive).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("CHUYỂN GAME SANG Ổ ĐĨA KHÁC"),
                            ),
                    )
                    .child(
                        // Current path, drive & size summary
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Tag::secondary()
                                            .small()
                                            .child(format!("Ổ {}", game.drive)),
                                    )
                                    .child(Tag::secondary().small().child(cur_size_label)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(cur_path_display),
                            ),
                    )
                    .when_some(move_in_progress, |el, (moving_label, prog)| {
                        let is_this_game =
                            moving_label == game.display_name() || moving_label == game.id;
                        let pct = if prog.total_bytes > 0 {
                            ((prog.bytes_copied as f64 / prog.total_bytes as f64) * 100.0)
                                .clamp(0.0, 100.0) as f32
                        } else {
                            0.0
                        };
                        let heading = if is_this_game {
                            "Đang di chuyển game này...".to_string()
                        } else {
                            format!("Đang di chuyển: {moving_label}")
                        };
                        let copied_str = format_bytes(prog.bytes_copied);
                        let total_str = format_bytes(prog.total_bytes);
                        let speed_str = format!("{:.1} MB/s", prog.speed_mb_s);

                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .p_2p5()
                                .rounded_md()
                                .bg(accent.opacity(0.12))
                                .border_1()
                                .border_color(accent.opacity(0.6))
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
                                                .child(Spinner::new().xsmall().color(accent))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .truncate()
                                                        .child(heading),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(accent)
                                                .child(format!("{}%", pct.round() as u32)),
                                        ),
                                )
                                .child(
                                    Progress::new("insp-move-game-progress")
                                        .xsmall()
                                        .color(accent)
                                        .value(pct),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("{copied_str} / {total_str}"))
                                        .child(speed_str),
                                )
                                .when(!prog.current_file.is_empty(), |f| {
                                    f.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(format!("File: {}", prog.current_file)),
                                    )
                                }),
                        )
                    })
                    .when(!dest_folders.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Chuyển nhanh sang thư mục quét khác:"),
                                )
                                .children(dest_folders.into_iter().enumerate().map(
                                    |(idx, folder)| {
                                        let dest_path = folder.path.clone();
                                        let drive = GameVaultApp::folder_drive_label(&folder.path);
                                        let disk_info = self
                                            .drive_stats
                                            .get(&drive)
                                            .copied()
                                            .or_else(|| {
                                                self.drive_stats
                                                    .iter()
                                                    .find(|(k, _)| k.eq_ignore_ascii_case(&drive))
                                                    .map(|(_, v)| *v)
                                            });
                                        let free_label = disk_info.map(|d| {
                                            format!("Trống {}", format_bytes(d.free_bytes))
                                        });
                                        let low_space = match (disk_info, game.size_bytes) {
                                            (Some(d), Some(sz)) => d.free_bytes < sz,
                                            _ => false,
                                        };
                                        let path_text = folder.path.to_string_lossy().to_string();

                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .p_2()
                                            .rounded_lg()
                                            .bg(cx.theme().secondary)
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
                                                            .flex_wrap()
                                                            .items_center()
                                                            .gap_1p5()
                                                            .child(
                                                                Tag::secondary()
                                                                    .small()
                                                                    .child(format!("Ổ {drive}")),
                                                            )
                                                            .when_some(free_label, |fl, txt| {
                                                                fl.child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_medium()
                                                                        .text_color(if low_space {
                                                                            cx.theme().danger
                                                                        } else {
                                                                            cx.theme().success
                                                                        })
                                                                        .child(txt),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            )
                                                            .truncate()
                                                            .child(path_text),
                                                    ),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "insp-move-dest-{idx}"
                                                )))
                                                .outline()
                                                .xsmall()
                                                .disabled(is_moving_any)
                                                .icon(IconName::Replace)
                                                .label("Chuyển tới đây")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.start_move_game(
                                                            dest_path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            )
                                    },
                                )),
                        )
                    })
                    .child(
                        div().flex().flex_row().child(
                            Button::new("insp-move-pick-other")
                                .outline()
                                .xsmall()
                                .disabled(is_moving_any)
                                .icon(IconName::FolderOpen)
                                .label("Chọn thư mục đích khác...")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_move_destination_native(window, cx);
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_manage_and_history_tab(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gid_recycle = game.id.clone();
        let gid_deep_uninstall = game.id.clone();

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .w_full()
            .min_w_0()
            .child(self.render_overview_status_tags_notes_card(game, accent, cx))
            .child(self.render_overview_manual_edit_card(game, cx))
            .child(self.render_overview_watched_sources_card(game, accent, cx))
            .child(self.render_inspector_history_tab(game, accent, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("insp-recycle-game-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Inbox)
                            .label("Đưa vào Thùng rác")
                            .tooltip(
                                "Chỉ chuyển thư mục game vào Thùng rác Windows (có thể khôi phục lại)",
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recycle_game_to_trash(gid_recycle.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("insp-deep-uninstall-game")
                            .danger()
                            .xsmall()
                            .icon(IconName::Delete)
                            .label("Gỡ cài đặt sâu...")
                            .tooltip(
                                "Quét & xóa sạch toàn bộ: thư mục game, Save, AppData, Shortcut, Registry & cache GameVault",
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_deep_uninstall(gid_deep_uninstall.clone(), window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_history_tab(
        &self,
        game: &GameEntry,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut entries: Vec<UpdateHistoryEntry> = game.update_history.clone();
        entries.sort_by(|a, b| b.recorded_at.cmp(&a.recorded_at));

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
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::Calendar).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("Lịch sử cập nhật ({})", entries.len())),
                            ),
                    ),
            )
            .child(if entries.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1p5()
                    .py_5()
                    .px_3()
                    .child(Icon::new(IconName::Calendar).text_color(cx.theme().muted_foreground))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child("Chưa có mốc lịch sử cập nhật nào"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Mỗi khi phát hiện phiên bản mới hoặc đồng bộ bản Web, mốc thay đổi version sẽ được ghi nhận tự động tại đây."),
                    )
                    .into_any_element()
            } else {
                let total = entries.len();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(entries.into_iter().enumerate().map(|(idx, entry)| {
                        let is_last = idx + 1 == total;
                        let from_str = entry
                            .from_version
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Chưa rõ")
                            .to_string();
                        let time_str = entry
                            .recorded_at
                            .with_timezone(&Local)
                            .format("%d/%m/%Y %H:%M")
                            .to_string();

                        div()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .gap_2p5()
                            .child(
                                // Timeline dot + connecting line
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .w(px(12.))
                                    .flex_shrink_0()
                                    .pt_1p5()
                                    .child(
                                        div()
                                            .size(px(8.))
                                            .rounded_full()
                                            .bg(if idx == 0 {
                                                accent
                                            } else {
                                                cx.theme().muted_foreground
                                            }),
                                    )
                                    .when(!is_last, |l| {
                                        l.child(
                                            div()
                                                .flex_1()
                                                .w(px(1.5))
                                                .mt_1()
                                                .bg(cx.theme().border),
                                        )
                                    }),
                            )
                            .child(
                                // Event detail card
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .p_2()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(from_str),
                                            )
                                            .child(
                                                div()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("→"),
                                            )
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(cx.theme().success)
                                                    .child(entry.to_version),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap_1p5()
                                            .child(
                                                Tag::secondary()
                                                    .small()
                                                    .child(entry.site_name),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(time_str),
                                            ),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    #[allow(dead_code)]
    pub fn render_games_table_view(
        &self,
        games: Vec<GameEntry>,
        show_drive_col: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_rows = games.len();
        let selected_in_view = games
            .iter()
            .filter(|g| self.selected_bulk_ids.contains(&g.id))
            .count();
        let all_checked = total_rows > 0 && selected_in_view == total_rows;
        let some_checked = selected_in_view > 0 && selected_in_view < total_rows;
        let group_key = games
            .first()
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "empty".to_string());

        let cols = self.data.table_prefs.ordered_visible(show_drive_col);
        let col_widths: Vec<(TableColumn, f32)> = cols
            .iter()
            .map(|&c| (c, self.data.table_prefs.width_of(c)))
            .collect();
        // Exact total width so headers and rows align 1-to-1 during horizontal scroll & column resize
        let total_table_w: f32 =
            24.0 + 28.0 + col_widths.iter().map(|(_, w)| *w + 8.0).sum::<f32>();
        let active_resize_col = self.resizing_table_col.map(|(c, _, _)| c);
        let active_sort = self.data.sort_by;
        let active_sort_dir = self.data.sort_dir;

        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(total_table_w))
            .rounded_xl()
            .shadow_xs()
            .overflow_hidden()
            .bg(cx.theme().group_box)
            .child(
                // Resizable & Sortable Table Header Row
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(36.))
                    .px_3()
                    .bg(cx.theme().secondary.opacity(0.8))
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        div()
                            .w(px(28.))
                            .pr_2()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                Checkbox::new(SharedString::from(format!(
                                    "tbl-bulk-all-{group_key}"
                                )))
                                .xsmall()
                                .checked(all_checked)
                                .indeterminate(some_checked)
                                .accessibility_label("Chọn tất cả game trong bảng")
                                .on_change(cx.listener(move |this, _, _, cx| {
                                    if all_checked {
                                        this.clear_bulk_selection(cx);
                                    } else {
                                        this.select_all_filtered_bulk(cx);
                                    }
                                })),
                            ),
                    )
                    .children(col_widths.iter().enumerate().map(|(c_idx, &(col, col_w))| {
                        let is_resizing_this = active_resize_col == Some(col);
                        let sort_opt = col.sort_key();
                        let is_sorted = sort_opt == Some(active_sort);
                        let right_align = col.is_right_aligned();
                        let gk = group_key.clone();

                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w(px(col_w + 8.0))
                            .h_full()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("tbl-hdr-{gk}-{c_idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .w(px(col_w))
                                    .h_full()
                                    .px_1()
                                    .rounded_md()
                                    .overflow_hidden()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.text_color(cx.theme().foreground)
                                            .bg(cx.theme().list_hover.opacity(0.6))
                                    })
                                    .when(right_align, |d| d.justify_end())
                                    .when(sort_opt.is_some(), |d| {
                                        let sk = sort_opt.unwrap();
                                        d.on_click(cx.listener(move |this, _, _, cx| {
                                            this.click_table_sort_header(sk, cx);
                                        }))
                                    })
                                    .on_drag(DragTableColumn(col), move |drag: &DragTableColumn, _, _, cx| {
                                        cx.new(|_| DragTableColumnGhost {
                                            label: drag.0.label(),
                                        })
                                    })
                                    .drag_over::<DragTableColumn>(|style, _, _, cx| {
                                        style
                                            .bg(cx.theme().primary.opacity(0.18))
                                            .border_l_2()
                                            .border_color(cx.theme().primary)
                                    })
                                    .on_drop(cx.listener(
                                        move |this, drag: &DragTableColumn, _, cx| {
                                            this.reorder_table_column(drag.0, col, cx);
                                        },
                                    ))
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .truncate()
                                            .when(is_sorted, |t| {
                                                t.text_color(cx.theme().primary)
                                            })
                                            .child(col.label()),
                                    )
                                    .when(is_sorted, |d| {
                                        d.child(
                                            Icon::new(match active_sort_dir {
                                                SortDirection::Asc => IconName::SortAscending,
                                                SortDirection::Desc => IconName::SortDescending,
                                            })
                                            .xsmall()
                                            .text_color(cx.theme().primary),
                                        )
                                    }),
                            )
                            .child(
                                // Interactive Column Resize Divider Handle (drag left/right!)
                                div()
                                    .id(SharedString::from(format!("tbl-res-{gk}-{c_idx}")))
                                    .w(px(8.))
                                    .h_full()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_col_resize()
                                    .hover(|s| s.bg(cx.theme().primary.opacity(0.14)))
                                    .when(is_resizing_this, |s| {
                                        s.bg(cx.theme().primary.opacity(0.22))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            let start_x: f32 = ev.position.x.into();
                                            this.resizing_table_col = Some((col, start_x, col_w));
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(if is_resizing_this { px(2.) } else { px(1.) })
                                            .h(px(16.))
                                            .rounded_full()
                                            .bg(if is_resizing_this {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().border.opacity(0.75)
                                            }),
                                    ),
                            )
                    })),
            )
            .children(games.into_iter().enumerate().map(|(idx, game)| {
                let is_selected = self.selected_game_id.as_deref() == Some(game.id.as_str());
                let is_bulk_checked = self.selected_bulk_ids.contains(&game.id);
                let is_running = self.running_game_id.as_deref() == Some(game.id.as_str());
                let is_fav = game.favorite;
                let is_checking = matches!(game.status, UpdateStatus::Checking);
                let has_exe = game.executable.is_some();
                let entity = cx.entity();
                let game_ctx = game.clone();

                let gid_select = game.id.clone();
                let gid_bulk = game.id.clone();

                let row_bg = if is_selected {
                    cx.theme().list_active
                } else if idx % 2 == 1 {
                    cx.theme().secondary.opacity(0.32)
                } else {
                    cx.theme().group_box
                };

                div()
                    .id(SharedString::from(format!("tbl-row-{}", game.id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(42.))
                    .px_3()
                    .cursor_pointer()
                    .bg(row_bg)
                    .when(!is_selected, |el| {
                        el.hover(|s| s.bg(cx.theme().list_hover))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_game(gid_select.clone(), window, cx);
                    }))
                    .context_menu(move |menu, _, _| {
                        build_game_context_menu(menu, entity.clone(), game_ctx.clone(), is_bulk_checked)
                    })
                    .child(
                        // Bulk Checkbox
                        div()
                            .w(px(28.))
                            .pr_2()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Checkbox::new(SharedString::from(format!("tbl-bulk-{}", game.id)))
                                    .xsmall()
                                    .checked(is_bulk_checked)
                                    .accessibility_label(format!("Chọn {}", game.display_name()))
                                    .on_change(cx.listener(move |this, _, _, cx| {
                                        this.toggle_bulk_select(&gid_bulk, cx);
                                    })),
                            ),
                    )
                    .children(col_widths.iter().map(|&(col, col_w)| {
                        self.render_table_cell(
                            &game,
                            col,
                            col_w,
                            is_running,
                            is_fav,
                            is_checking,
                            has_exe,
                            cx,
                        )
                    }))
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_table_cell(
        &self,
        game: &GameEntry,
        col: TableColumn,
        col_w: f32,
        is_running: bool,
        is_fav: bool,
        is_checking: bool,
        has_exe: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cell_w = col_w + 8.0;
        match col {
            TableColumn::Name => div()
                .flex()
                .flex_row()
                .items_center()
                .w(px(cell_w))
                .pr_2()
                .flex_shrink_0()
                .overflow_hidden()
                .gap_2()
                .child(render_game_mini_banner(game, 38.0, 22.0, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(game.display_name().to_string()),
                )
                .when(!game.track_updates, |el| {
                    el.child(
                        Icon::new(IconName::EyeOff)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    )
                })
                .into_any_element(),

            TableColumn::Drive => div()
                .flex()
                .items_center()
                .w(px(cell_w))
                .pr_2()
                .flex_shrink_0()
                .overflow_hidden()
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_md()
                        .bg(cx.theme().secondary.opacity(0.85))
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child(game.drive.clone()),
                )
                .into_any_element(),

            TableColumn::Size => {
                let size_str = game
                    .size_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".to_string());
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_right()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(size_str)
                    .into_any_element()
            }

            TableColumn::LocalVersion => {
                let gid_ver = game.id.clone();
                let local_ver_raw = game.effective_version().unwrap_or("Chưa rõ");
                let local_ver = compact_version_short(local_ver_raw);
                div()
                    .flex()
                    .items_center()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id(SharedString::from(format!("tbl-ver-{}", game.id)))
                            .max_w_full()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .text_xs()
                            .font_medium()
                            .text_color(if game.effective_version().is_some() {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            })
                            .truncate()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().secondary))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_quick_version_edit(gid_ver.clone(), window, cx);
                            }))
                            .child(local_ver),
                    )
                    .into_any_element()
            }

            TableColumn::RemoteVersion => {
                let remote_ver = game
                    .remote
                    .as_ref()
                    .and_then(|r| r.latest_version.as_deref())
                    .filter(|v| !v.trim().is_empty())
                    .map(compact_version_short)
                    .unwrap_or_else(|| "—".to_string());
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .truncate()
                    .when(matches!(game.status, UpdateStatus::UpdateAvailable), |el| {
                        el.font_semibold().text_color(cx.theme().warning)
                    })
                    .when(matches!(game.status, UpdateStatus::NeedsReview), |el| {
                        el.font_medium().text_color(cx.theme().info)
                    })
                    .when(
                        !matches!(
                            game.status,
                            UpdateStatus::UpdateAvailable | UpdateStatus::NeedsReview
                        ),
                        |el| el.text_color(cx.theme().muted_foreground),
                    )
                    .child(remote_ver)
                    .into_any_element()
            }

            TableColumn::WebUpdatedAt => {
                let web_dt = game.remote.as_ref().and_then(|r| r.effective_web_date());
                let dt_str = web_dt
                    .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y").to_string())
                    .unwrap_or_else(|| "—".to_string());
                let newer_than_install = match (web_dt, game.installed_at) {
                    (Some(w), Some(inst)) => w.timestamp() > inst.timestamp() + 86_400,
                    _ => false,
                };
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .truncate()
                    .when(newer_than_install, |el| {
                        el.font_medium().text_color(cx.theme().info)
                    })
                    .when(!newer_than_install, |el| {
                        el.text_color(cx.theme().muted_foreground)
                    })
                    .child(dt_str)
                    .into_any_element()
            }

            TableColumn::OfficialUpdatedAt => {
                let Some(off) = game.official_update.as_ref() else {
                    return div()
                        .w(px(cell_w))
                        .pr_2()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("—")
                        .into_any_element();
                };
                let dt_str = off
                    .updated_at
                    .with_timezone(&Local)
                    .format("%d/%m/%Y")
                    .to_string();
                let store_badge = off.store.short_badge();
                let web_dt = game.remote.as_ref().and_then(|r| r.effective_web_date());
                let store_ahead_of_web = web_dt
                    .is_some_and(|w| off.updated_at.timestamp() > w.timestamp() + 3 * 86_400);

                let (badge_bg, badge_fg) = if off.matched_web_version {
                    (cx.theme().success.opacity(0.16), cx.theme().success)
                } else if store_ahead_of_web {
                    (cx.theme().warning.opacity(0.16), cx.theme().warning)
                } else {
                    (cx.theme().secondary, cx.theme().muted_foreground)
                };

                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .when(store_ahead_of_web, |el| {
                                el.font_medium().text_color(cx.theme().warning)
                            })
                            .when(!store_ahead_of_web && off.matched_web_version, |el| {
                                el.font_medium().text_color(cx.theme().foreground)
                            })
                            .when(!store_ahead_of_web && !off.matched_web_version, |el| {
                                el.text_color(cx.theme().muted_foreground)
                            })
                            .child(dt_str),
                    )
                    .when(!store_badge.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .px_1()
                                .py_0p5()
                                .rounded_md()
                                .bg(badge_bg)
                                .text_xs()
                                .font_medium()
                                .text_color(badge_fg)
                                .child(if off.matched_web_version {
                                    format!("{store_badge} ✓")
                                } else {
                                    store_badge.to_string()
                                }),
                        )
                    })
                    .into_any_element()
            }

            TableColumn::Status => div()
                .flex()
                .items_center()
                .w(px(cell_w))
                .pr_2()
                .flex_shrink_0()
                .overflow_hidden()
                .child(render_compact_status_pill(&game.status, is_running, cx))
                .into_any_element(),

            TableColumn::InstallDate => {
                let dt_str = game
                    .installed_at
                    .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y").to_string())
                    .unwrap_or_else(|| "—".to_string());
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(dt_str)
                    .into_any_element()
            }

            TableColumn::PlayStatus => {
                let (bg, fg, lbl) = match game.play_status {
                    PlayStatus::Playing => (
                        cx.theme().primary.opacity(0.15),
                        cx.theme().primary,
                        "Đang chơi",
                    ),
                    PlayStatus::Backlog => {
                        (cx.theme().info.opacity(0.15), cx.theme().info, "Chờ chơi")
                    }
                    PlayStatus::Completed => (
                        cx.theme().success.opacity(0.15),
                        cx.theme().success,
                        "Hoàn thành",
                    ),
                    PlayStatus::Paused => (
                        cx.theme().warning.opacity(0.15),
                        cx.theme().warning,
                        "Tạm dừng",
                    ),
                    PlayStatus::None => (
                        hsla(0., 0., 0., 0.),
                        cx.theme().muted_foreground,
                        "—",
                    ),
                };
                div()
                    .flex()
                    .items_center()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(if game.play_status == PlayStatus::None {
                        div()
                            .text_xs()
                            .text_color(fg)
                            .child(lbl)
                            .into_any_element()
                    } else {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(bg)
                            .text_xs()
                            .font_medium()
                            .text_color(fg)
                            .truncate()
                            .child(lbl)
                            .into_any_element()
                    })
                    .into_any_element()
            }

            TableColumn::Tags => {
                let tags = &game.tags;
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(if tags.is_empty() {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("—")
                            .into_any_element()
                    } else {
                        let extra = tags.len().saturating_sub(2);
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .overflow_hidden()
                            .children(tags.iter().take(2).map(|t| {
                                let lc = t.to_lowercase();
                                let (bg, fg) = if lc.contains("việt hóa") || lc.contains("viet hoa")
                                {
                                    (cx.theme().success.opacity(0.16), cx.theme().success)
                                } else if lc.contains("online") || lc.contains("co-op") {
                                    (cx.theme().info.opacity(0.16), cx.theme().info)
                                } else if lc.contains("mod") {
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
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(t.clone())
                            }))
                            .when(extra > 0, |r| {
                                r.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("+{extra}")),
                                )
                            })
                            .into_any_element()
                    })
                    .into_any_element()
            }

            TableColumn::SourceSite => {
                let site = game
                    .remote
                    .as_ref()
                    .map(|r| r.site_name.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "—".to_string());
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(site)
                    .into_any_element()
            }

            TableColumn::DownloadLinks => {
                let cnt = game
                    .remote
                    .as_ref()
                    .map(|r| r.download_links.len())
                    .unwrap_or(0);
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(if cnt > 0 {
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(cx.theme().primary.opacity(0.14))
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().primary)
                            .child(format!("{cnt} link"))
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("—")
                            .into_any_element()
                    })
                    .into_any_element()
            }

            TableColumn::Playtime => {
                let pt = if game.playtime_seconds > 0 {
                    format_playtime(game.playtime_seconds)
                } else {
                    "—".to_string()
                };
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_right()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(pt)
                    .into_any_element()
            }

            TableColumn::LastPlayed => {
                let lp = game
                    .last_played_at
                    .map(|dt| dt.with_timezone(&Local).format("%d/%m/%Y").to_string())
                    .unwrap_or_else(|| "—".to_string());
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(lp)
                    .into_any_element()
            }

            TableColumn::SteamAppId => {
                let appid = game.steam_appid.filter(|&id| id > 0);
                div()
                    .flex()
                    .items_center()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(if let Some(id) = appid {
                        let url = format!("https://store.steampowered.com/app/{id}/");
                        div()
                            .id(SharedString::from(format!("tbl-appid-{}", game.id)))
                            .text_xs()
                            .text_color(cx.theme().info)
                            .truncate()
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_target(&url, window, cx);
                            }))
                            .child(format!("#{id}"))
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("—")
                            .into_any_element()
                    })
                    .into_any_element()
            }

            TableColumn::VersionSource => div()
                .w(px(cell_w))
                .pr_2()
                .flex_shrink_0()
                .overflow_hidden()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(game.version_source.label())
                .into_any_element(),

            TableColumn::FolderPath => div()
                .w(px(cell_w))
                .pr_2()
                .flex_shrink_0()
                .overflow_hidden()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(game.path.to_string_lossy().to_string())
                .into_any_element(),

            TableColumn::Notes => {
                let note = game.notes.trim();
                div()
                    .w(px(cell_w))
                    .pr_2()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(if note.is_empty() {
                        "—".to_string()
                    } else {
                        note.replace('\n', " ")
                    })
                    .into_any_element()
            }

            TableColumn::Actions => {
                let gid_play = game.id.clone();
                let gid_fav = game.id.clone();
                let gid_check = game.id.clone();
                div()
                    .w(px(cell_w))
                    .pr_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_0p5()
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(has_exe, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("tbl-play-{}", game.id)))
                                .ghost()
                                .xsmall()
                                .icon(
                                    Icon::new(IconName::Play).text_color(if is_running {
                                        cx.theme().success
                                    } else {
                                        cx.theme().primary
                                    }),
                                )
                                .tooltip("Chơi game ngay")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.launch_game(gid_play.clone(), window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("tbl-fav-{}", game.id)))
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
                                this.toggle_favorite(&gid_fav, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("tbl-check-{}", game.id)))
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .loading(is_checking)
                            .tooltip("Kiểm tra bản mới cho game này")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.check_single_game(gid_check.clone(), window, cx);
                            })),
                    )
                    .into_any_element()
            }
        }
    }
}

fn render_host_badge(host: &str, is_torrent: bool) -> AnyElement {
    let lower = host.trim().to_ascii_lowercase();
    let (dot, bg, fg) = if is_torrent || lower.contains("torrent") || lower.contains("magnet") {
        (
            hsla(0.08, 0.88, 0.56, 1.0),
            hsla(0.08, 0.78, 0.48, 0.14),
            hsla(0.08, 0.85, 0.54, 1.0),
        )
    } else if lower.contains("fshare") {
        (
            hsla(0.01, 0.82, 0.56, 1.0),
            hsla(0.01, 0.78, 0.50, 0.14),
            hsla(0.01, 0.80, 0.54, 1.0),
        )
    } else if lower.contains("gofile") {
        (
            hsla(0.55, 0.82, 0.54, 1.0),
            hsla(0.55, 0.75, 0.48, 0.14),
            hsla(0.55, 0.80, 0.54, 1.0),
        )
    } else if lower.contains("buzzheavier") || lower.contains("fuckingfast") {
        (
            hsla(0.75, 0.72, 0.62, 1.0),
            hsla(0.75, 0.65, 0.54, 0.14),
            hsla(0.75, 0.70, 0.62, 1.0),
        )
    } else if lower.contains("pixeldrain") || lower.contains("datanodes") {
        (
            hsla(0.45, 0.72, 0.48, 1.0),
            hsla(0.45, 0.68, 0.44, 0.14),
            hsla(0.45, 0.70, 0.48, 1.0),
        )
    } else if lower.contains("mega") {
        (
            hsla(0.98, 0.78, 0.56, 1.0),
            hsla(0.98, 0.72, 0.50, 0.14),
            hsla(0.98, 0.78, 0.58, 1.0),
        )
    } else if lower.contains("google") || lower.contains("mediafire") || lower.contains("1fichier") {
        (
            hsla(0.60, 0.78, 0.56, 1.0),
            hsla(0.60, 0.74, 0.52, 0.14),
            hsla(0.60, 0.78, 0.58, 1.0),
        )
    } else {
        (
            hsla(0.58, 0.50, 0.54, 1.0),
            hsla(0.58, 0.40, 0.50, 0.12),
            hsla(0.58, 0.55, 0.56, 1.0),
        )
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .overflow_hidden()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(bg)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(div().size(px(6.)).rounded_full().bg(dot).flex_shrink_0())
        .child(div().truncate().child(host.to_string()))
        .into_any_element()
}

/// Pulsing Bento skeleton placeholder cards while loading Steam Patch Notes or PCGamingWiki Fixes.
fn render_skeleton_cards(
    id_prefix: &'static str,
    count: usize,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children((0..count).map(|i| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_xl()
                .bg(cx.theme().secondary)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().w(px(88.)).h(px(12.)).rounded_md().bg(cx.theme().group_box))
                        .child(div().w(px(56.)).h(px(10.)).rounded_md().bg(cx.theme().group_box)),
                )
                .child(div().w_full().h(px(13.)).rounded_md().bg(cx.theme().group_box))
                .child(div().w(px(210.)).h(px(10.)).rounded_md().bg(cx.theme().group_box))
                .with_animation(
                    SharedString::from(format!("{id_prefix}-{i}")),
                    Animation::new(Duration::from_millis(1200))
                        .repeat()
                        .with_easing(pulsating_between(0.45, 0.95)),
                    |el, delta| el.opacity(delta),
                )
        }))
        .into_any_element()
}

fn render_link_health_badge(health: &LinkHealth, cx: &Context<GameVaultApp>) -> AnyElement {
    match health {
        LinkHealth::Checking => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().info)
            .child(Spinner::new().xsmall().color(cx.theme().info))
            .child("Đang check")
            .into_any_element(),
        LinkHealth::Alive => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().success.opacity(0.15))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().success)
            .child(Icon::new(IconName::CircleCheck).xsmall())
            .child("Sống")
            .into_any_element(),
        LinkHealth::Dead(reason) => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().danger.opacity(0.15))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().danger)
            .child(Icon::new(IconName::CircleX).xsmall())
            .child(if reason.is_empty() {
                "Chết".to_string()
            } else {
                format!("Chết ({})", truncate_end(reason, 18))
            })
            .into_any_element(),
        LinkHealth::Unknown => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().group_box)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(cx.theme().muted_foreground),
            )
            .child("Không rõ")
            .into_any_element(),
    }
}

fn render_compact_status_pill(
    status: &UpdateStatus,
    is_running: bool,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    if is_running {
        return div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().success.opacity(0.16))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().success)
            .child("Đang chơi")
            .into_any_element();
    }
    match status {
        UpdateStatus::UpdateAvailable => div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().warning.opacity(0.16))
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().warning)
            .child("Bản mới")
            .into_any_element(),
        UpdateStatus::Checking => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().info)
            .child(Spinner::new().xsmall().color(cx.theme().info))
            .child("Check...")
            .into_any_element(),
        UpdateStatus::UpToDate => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().success.opacity(0.85))
            .child(Icon::new(IconName::Check).xsmall())
            .child("Mới nhất")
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
        UpdateStatus::NotFound => div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("Không thấy")
            .into_any_element(),
        UpdateStatus::Error(_) => div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(cx.theme().danger.opacity(0.15))
            .text_xs()
            .font_medium()
            .text_color(cx.theme().danger)
            .child("Lỗi")
            .into_any_element(),
        UpdateStatus::Unchecked => div()
            .text_xs()
            .text_color(cx.theme().muted_foreground.opacity(0.75))
            .child("—")
            .into_any_element(),
    }
}

fn clean_link_preview(url: &str, label: &str, host: &str) -> String {
    let trimmed_label = label.trim();
    if !trimmed_label.is_empty()
        && !trimmed_label.eq_ignore_ascii_case(&format!("Tải qua {host}"))
        && !trimmed_label.eq_ignore_ascii_case(host)
    {
        return trimmed_label.to_string();
    }
    let stripped = url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    truncate_middle(stripped, 42)
}

#[allow(dead_code)]
fn render_mini_game_logo(
    game: &GameEntry,
    size_px: f32,
    cx: &Context<GameVaultApp>,
) -> AnyElement {
    if let Some(icon_path) = game.icon_path.clone() {
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size_px))
            .flex_shrink_0()
            .rounded_md()
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .child(img(icon_path).size(px(size_px)).rounded_md())
            .into_any_element()
    } else {
        let (bg, fg) = mini_monogram_palette(game.display_name());
        let initials = mini_game_initials(game.display_name());
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size_px))
            .flex_shrink_0()
            .rounded_md()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(bg.opacity(0.6))
            .child(div().text_xs().font_bold().child(initials))
            .into_any_element()
    }
}

fn mini_game_initials(name: &str) -> String {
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

fn mini_monogram_palette(name: &str) -> (Hsla, Hsla) {
    let mut hash: u32 = 2166136261;
    for b in name.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    const HUES: &[f32] = &[0.58, 0.74, 0.92, 0.07, 0.43, 0.52, 0.83, 0.13];
    let hue = HUES[(hash as usize) % HUES.len()];
    (hsla(hue, 0.58, 0.42, 1.0), hsla(0.0, 0.0, 0.98, 1.0))
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let head = max_chars.saturating_sub(14);
    let tail = 11;
    let left: String = chars[..head].iter().collect();
    let right: String = chars[chars.len() - tail..].iter().collect();
    format!("{left}...{right}")
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let head: String = chars[..max_chars.saturating_sub(1)].iter().collect();
    format!("{head}…")
}
