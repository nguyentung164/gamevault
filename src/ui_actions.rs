#![allow(dead_code)]

use crate::analytics;
use crate::app_updater::{self, AppReleaseInfo, AppUpdateCheckOutcome, DownloadStage};
use crate::automation;
use crate::cleaner::{self, JunkItem, JunkKind};
use crate::link_tools::{self, LinkHealth};
use crate::models::{PlayStatus, ThemePreset, UpdateStatus, format_bytes};
use crate::move_game;
use crate::pcgw;
use crate::save_manager;
use crate::scraper_engine;
use crate::steam_news;
use crate::themes;
use crate::ui::{ActiveTab, AppUpdateUiState, GameVaultApp, InspectorTab};
use crate::ui_uninstaller::UninstallModalState;
use crate::uninstaller::{
    self, DeleteMode, UninstallOptions, UninstallProgress, UninstallReport, UninstallStage,
};
use chrono::Utc;
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{Context, Window};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

impl GameVaultApp {
    // ── Theme Presets, Studio Accent, UI Font & Font Size (#11) ─────────────
    pub fn apply_theme_preset_ui(
        &mut self,
        preset: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.theme_preset = preset;
        self.data.dark_mode = preset.is_dark();
        themes::apply_theme_preset(
            preset,
            self.data.studio_accent,
            self.data.ui_font,
            self.data.ui_font_size_px,
            Some(window),
            cx,
        );
        self.persist();
        cx.notify();
    }

    pub fn apply_studio_accent_ui(
        &mut self,
        accent: crate::models::StudioAccent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.studio_accent = accent;
        let target_preset = if self.data.dark_mode {
            ThemePreset::DefaultDark
        } else {
            ThemePreset::DefaultLight
        };
        self.data.theme_preset = target_preset;
        themes::apply_theme_preset(
            target_preset,
            accent,
            self.data.ui_font,
            self.data.ui_font_size_px,
            Some(window),
            cx,
        );
        self.persist();
        cx.notify();
    }

    pub fn set_studio_dark_mode_ui(
        &mut self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = if dark {
            ThemePreset::DefaultDark
        } else {
            ThemePreset::DefaultLight
        };
        self.apply_theme_preset_ui(preset, window, cx);
    }

    pub fn apply_ui_font_ui(
        &mut self,
        font: crate::models::UiFont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.ui_font = font;
        themes::apply_ui_font(font, cx);
        self.persist();
        window.refresh();
        cx.notify();
    }

    pub fn apply_ui_font_size_ui(
        &mut self,
        size_px: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = crate::models::clamp_ui_font_size(size_px);
        self.data.ui_font_size_px = clamped;
        themes::apply_ui_font_size(clamped, Some(window), cx);
        self.persist();
        cx.notify();
    }

    // ── Command Palette & Quick-Fill Overlays (#12, #14) ────────────────────
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_menu_open = false;
        self.command_palette_open = true;
        self.command_palette_query.clear();
        self.command_palette_selected = 0;
        self.command_palette_scroll.scroll_to_item(0);
        self.command_palette_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn cycle_sidebar_drive(&mut self, cx: &mut Context<Self>) {
        let count = self.available_drives().len();
        if count > 1 {
            self.sidebar_drive_idx = (self.sidebar_drive_idx + 1) % count;
            cx.notify();
        }
    }

    pub fn reroll_dashboard_pick(&mut self, cx: &mut Context<Self>) {
        self.dashboard_pick_seed = self.dashboard_pick_seed.wrapping_add(1);
        cx.notify();
    }

    pub fn close_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_menu_open = false;
        self.command_palette_open = false;
        self.viethoa_ai_drawer_open = false;
        self.quick_version_game_id = None;
        self.steam_picker_game_id = None;
        if !matches!(self.app_update_state, AppUpdateUiState::Installing { .. }) {
            self.app_update_modal_open = false;
        }
        if !matches!(self.uninstall_modal, Some(UninstallModalState::Executing { .. })) {
            self.uninstall_modal = None;
            self.uninstall_queue.clear();
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn open_quick_version_edit(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = self
            .data
            .games
            .iter()
            .find(|g| g.id == game_id)
            .and_then(|g| g.effective_version().map(String::from))
            .unwrap_or_default();
        self.quick_version_game_id = Some(game_id);
        self.quick_version_input.update(cx, |s, cx| {
            s.set_value(initial, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn commit_quick_version_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.quick_version_game_id.take() else {
            return;
        };
        let val = self.quick_version_input.read(cx).value().trim().to_string();
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.manual_version = if val.is_empty() { None } else { Some(val) };
            let remote_ver = game
                .remote
                .as_ref()
                .and_then(|r| r.latest_version.as_deref());
            if remote_ver.is_some() {
                game.status = automation::resolve_status_with_ignore(
                    game.effective_version(),
                    remote_ver,
                    game.ignored_version.as_deref(),
                );
            }
        }
        self.persist();
        if self.selected_game_id.as_deref() == Some(game_id.as_str()) {
            self.sync_inspector_inputs(&game_id, window, cx);
        }
        self.focus_handle.focus(window, cx);
        window.push_notification(Notification::success("Đã cập nhật version trên máy"), cx);
        cx.notify();
    }

    pub fn sync_local_version_to_web(
        &mut self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            if let Some(remote) = game.remote.clone() {
                if let Some(latest) = remote.latest_version {
                    automation::record_update_history(game, &latest, &remote.site_name);
                    game.manual_version = Some(latest);
                    game.ignored_version = None;
                    game.status = UpdateStatus::UpToDate;
                    let id = game.id.clone();
                    self.persist();
                    self.sync_inspector_inputs(&id, window, cx);
                    self.quick_version_game_id = None;
                    window.push_notification(
                        Notification::success("Đã đồng bộ version trên máy bằng bản Web hiện tại"),
                        cx,
                    );
                    cx.notify();
                    return;
                }
            }
        }
        window.push_notification(
            Notification::warning("Game này chưa có phiên bản Web để đồng bộ"),
            cx,
        );
    }

    // ── Ignore Version & Track Updates (#2, #13) ────────────────────────────
    pub fn ignore_remote_version(
        &mut self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            if let Some(latest) = game.remote.as_ref().and_then(|r| r.latest_version.clone()) {
                game.ignored_version = Some(latest.clone());
                game.status = UpdateStatus::UpToDate;
                self.persist();
                window.push_notification(
                    Notification::info(format!("Đã bỏ qua bản cập nhật {latest}")),
                    cx,
                );
                cx.notify();
            }
        }
    }

    pub fn clear_ignored_version(
        &mut self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.ignored_version = None;
            let remote_ver = game
                .remote
                .as_ref()
                .and_then(|r| r.latest_version.as_deref());
            if remote_ver.is_some() {
                game.status = scraper_engine::compute_update_status(
                    game.effective_version(),
                    remote_ver,
                );
            }
            self.persist();
            window.push_notification(Notification::info("Đã bật lại thông báo bản cập nhật"), cx);
            cx.notify();
        }
    }

    pub fn toggle_game_track_updates(
        &mut self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.track_updates = !game.track_updates;
            let on = game.track_updates;
            self.persist();
            window.push_notification(
                Notification::info(if on {
                    "Đã bật theo dõi cập nhật cho game này"
                } else {
                    "Đã tạm bỏ qua game này khi Kiểm tra cập nhật hàng loạt"
                }),
                cx,
            );
            cx.notify();
        }
    }

    // ── Multi-Source Watched URLs (#4) ──────────────────────────────────────
    pub fn add_watched_url_for_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        let url = self.new_watch_url_input.read(cx).value().trim().to_string();
        if url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
            window.push_notification(
                Notification::warning("Vui lòng nhập URL hợp lệ bắt đầu bằng http:// hoặc https://"),
                cx,
            );
            return;
        }
        let matched = self.data.sites.iter().find(|s| {
            !s.base_url.is_empty()
                && url
                    .to_ascii_lowercase()
                    .starts_with(&s.base_url.to_ascii_lowercase())
        });
        let site_id = matched.map(|s| s.id.clone()).unwrap_or_default();
        let site_name = matched
            .map(|s| s.name.clone())
            .unwrap_or_else(|| {
                url::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(String::from))
                    .unwrap_or_else(|| "Nguồn ngoài".to_string())
            });

        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            automation::add_watched_source(game, site_id, site_name, url);
        }
        self.new_watch_url_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.persist();
        window.push_notification(
            Notification::success("Đã thêm nguồn theo dõi song song cho game"),
            cx,
        );
        cx.notify();
    }

    pub fn remove_watched_url_for_selected(
        &mut self,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            automation::remove_watched_source(game, url);
            self.persist();
            cx.notify();
        }
    }

    // ── Host Rules, Link Health, Copy All & Downloader (#2) ─────────────────
    pub fn toggle_hidden_host(&mut self, host: &str, cx: &mut Context<Self>) {
        let list = &mut self.data.host_prefs.hidden_hosts;
        if let Some(pos) = list.iter().position(|h| h.eq_ignore_ascii_case(host)) {
            list.remove(pos);
        } else {
            list.push(host.to_string());
        }
        self.persist();
        cx.notify();
    }

    pub fn move_preferred_host(&mut self, host: &str, delta: isize, cx: &mut Context<Self>) {
        let order = &mut self.data.host_prefs.preferred_order;
        if let Some(idx) = order.iter().position(|h| h.eq_ignore_ascii_case(host)) {
            let new_idx = (idx as isize + delta).clamp(0, order.len().saturating_sub(1) as isize)
                as usize;
            if new_idx != idx {
                let item = order.remove(idx);
                order.insert(new_idx, item);
                self.persist();
                cx.notify();
            }
        }
    }

    pub fn save_downloader_cmd(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.host_prefs.external_downloader_cmd =
            self.downloader_cmd_input.read(cx).value().trim().to_string();
        self.persist();
        window.push_notification(Notification::success("Đã lưu lệnh trình tải ngoài"), cx);
        cx.notify();
    }

    pub fn open_download_link(&self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = link_tools::open_with_downloader(url, &self.data.host_prefs) {
            window.push_notification(
                Notification::error(format!("Không mở được link: {err}")),
                cx,
            );
        }
    }

    pub fn copy_all_selected_links(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.selected_game() else {
            return;
        };
        let Some(remote) = &game.remote else {
            return;
        };
        let filtered = link_tools::apply_host_preferences(&remote.download_links, &self.data.host_prefs);
        if filtered.is_empty() {
            window.push_notification(Notification::warning("Không có link tải nào để copy"), cx);
            return;
        }
        let text = link_tools::format_copy_all_links(&filtered);
        self.copy_text(&text, &format!("{} link tải (dán vào JDownloader/IDM)", filtered.len()), window, cx);
    }

    pub fn check_selected_links_health(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_checking_links {
            return;
        }
        let Some(game) = self.selected_game() else {
            return;
        };
        let Some(remote) = &game.remote else {
            return;
        };
        let urls: Vec<String> = link_tools::apply_host_preferences(&remote.download_links, &self.data.host_prefs)
            .into_iter()
            .map(|l| l.url)
            .collect();
        if urls.is_empty() {
            return;
        }
        self.is_checking_links = true;
        for u in &urls {
            self.link_health_map.insert(u.clone(), LinkHealth::Checking);
        }
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        cx.spawn_in(window, async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(link_tools::check_links_health_batch(&client, urls))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let alive = results.values().filter(|v| matches!(v, LinkHealth::Alive)).count();
                let dead = results.values().filter(|v| matches!(v, LinkHealth::Dead(_))).count();
                for (u, h) in results {
                    app.link_health_map.insert(u, h);
                }
                app.is_checking_links = false;
                window.push_notification(
                    Notification::info(format!(
                        "Kiểm tra link xong: {alive} sống, {dead} die"
                    )),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    // ── Export / Import Site Profiles (#4) ──────────────────────────────────
    pub fn export_sites_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sites = self.data.sites.clone();
        cx.spawn_in(window, async move |_, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Xuất danh sách trang web nguồn")
                        .set_file_name("gamevault_sites.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                })
                .await;
            if let Some(path) = picked {
                let res = link_tools::export_sites_to_file(&sites, &path);
                let _ = cx.update(|window, cx| match res {
                    Ok(n) => window.push_notification(
                        Notification::success(format!("Đã xuất {n} trang nguồn ra {}", path.display())),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("Lỗi xuất file: {e}")),
                        cx,
                    ),
                });
            }
        })
        .detach();
    }

    pub fn import_sites_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Nhập danh sách trang web nguồn (.json)")
                        .add_filter("JSON", &["json"])
                        .pick_file()
                })
                .await;
            if let Some(path) = picked {
                let res = link_tools::import_sites_from_file(&path);
                let _ = this.update_in(cx, |app, window, cx| match res {
                    Ok(imported) => {
                        let mut added = 0usize;
                        for site in imported {
                            let exists = app
                                .data
                                .sites
                                .iter()
                                .any(|s| s.base_url.eq_ignore_ascii_case(&site.base_url));
                            if !exists {
                                app.data.sites.push(site);
                                added += 1;
                            }
                        }
                        app.persist();
                        window.push_notification(
                            Notification::success(format!("Đã nhập thêm {added} trang nguồn mới")),
                            cx,
                        );
                        cx.notify();
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("Lỗi nhập file: {e}")),
                        cx,
                    ),
                });
            }
        })
        .detach();
    }

    // ── Steam Patch Notes (#7) ──────────────────────────────────────────────
    pub fn set_inspector_tab(
        &mut self,
        tab: InspectorTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_tab = tab;
        match tab {
            InspectorTab::PatchNotes => {
                self.fetch_patch_notes_for_selected(false, window, cx);
                self.fetch_pcgw_for_selected(false, window, cx);
            }
            InspectorTab::SaveAndMove => self.refresh_selected_save_backups(),
            _ => {}
        }
        cx.notify();
    }

    pub fn fetch_patch_notes_for_selected(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(appid) = self.selected_game().and_then(|g| g.steam_appid) else {
            return;
        };
        if !force && self.patch_notes_cache.contains_key(&appid) {
            return;
        }
        if self.is_loading_patch_notes {
            return;
        }
        self.is_loading_patch_notes = true;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(steam_news::fetch_steam_patch_notes(&client, appid, 6))
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_loading_patch_notes = false;
                match res {
                    Ok(items) => {
                        app.patch_notes_cache.insert(appid, items);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("Không tải được Steam Patch Notes: {e}")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── PCGamingWiki Fixes & Tweaks ─────────────────────────────────────────
    pub fn fetch_pcgw_for_selected(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.selected_game().cloned() else {
            return;
        };
        let game_id = game.id.clone();
        if !force && self.pcgw_cache.contains_key(&game_id) {
            return;
        }
        if self.is_loading_pcgw {
            return;
        }
        self.is_loading_pcgw = true;
        cx.notify();

        let steam_appid = game.steam_appid;
        let game_name = game.display_name().to_string();
        let client = self.http_client.clone();
        let rt = self.runtime.clone();

        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(pcgw::fetch_pcgw_info(&client, steam_appid, &game_name))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.is_loading_pcgw = false;
                match res {
                    Ok(info) => {
                        app.pcgw_cache.insert(game_id, info);
                    }
                    Err(e) => {
                        if force {
                            window.push_notification(
                                Notification::warning(format!("Không tải được PCGamingWiki: {e}")),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Save Game Backup & Restore (#3) ─────────────────────────────────────
    pub fn refresh_selected_save_backups(&mut self) {
        if let Some(id) = self.selected_game_id.as_deref() {
            self.save_backups = save_manager::list_backups(id);
        } else {
            self.save_backups.clear();
        }
    }

    pub fn set_game_save_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            game.save_path = Some(path.clone());
        }
        self.persist();
        self.refresh_selected_save_backups();
        window.push_notification(
            Notification::success(format!("Đã gắn thư mục Save: {}", path.display())),
            cx,
        );
        cx.notify();
    }

    pub fn pick_save_folder_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Chọn thư mục Save Game")
                        .pick_folder()
                })
                .await;
            if let Some(path) = picked {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.set_game_save_path(path, window, cx);
                });
            }
        })
        .detach();
    }

    pub fn run_save_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_backing_up_save {
            return;
        }
        let Some(game) = self.selected_game().cloned() else {
            return;
        };
        let Some(save_dir) = game.save_path.clone() else {
            window.push_notification(
                Notification::warning("Hãy chọn hoặc gắn thư mục Save trước khi Backup"),
                cx,
            );
            return;
        };
        let game_id = game.id.clone();
        let ver = game.effective_version().map(String::from);
        self.is_backing_up_save = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    save_manager::backup_save_folder(&game_id, &save_dir, ver.as_deref())
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_backing_up_save = false;
                app.refresh_selected_save_backups();
                match res {
                    Ok(info) => window.push_notification(
                        Notification::success(format!(
                            "Backup Save thành công: {} ({})",
                            info.filename,
                            format_bytes(info.size_bytes)
                        )),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("Lỗi Backup Save: {e}")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_save_restore(
        &mut self,
        backup_zip: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(save_dir) = self.selected_game().and_then(|g| g.save_path.clone()) else {
            window.push_notification(
                Notification::warning("Chưa có thư mục Save đích để khôi phục"),
                cx,
            );
            return;
        };
        cx.spawn_in(window, async move |_, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { save_manager::restore_save_backup(&backup_zip, &save_dir) })
                .await;
            let _ = cx.update(|window, cx| match res {
                Ok(n) => window.push_notification(
                    Notification::success(format!("Đã khôi phục thành công {n} file Save!")),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(format!("Lỗi khôi phục Save: {e}")),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub fn delete_save_backup_ui(
        &mut self,
        backup_zip: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = save_manager::delete_backup(&backup_zip) {
            window.push_notification(Notification::error(format!("Không xóa được: {e}")), cx);
        } else {
            self.refresh_selected_save_backups();
            window.push_notification(Notification::info("Đã xóa bản backup Save"), cx);
            cx.notify();
        }
    }

    // ── Move Game Across Drives (#6) ────────────────────────────────────────
    pub fn start_move_game(
        &mut self,
        dest_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.move_progress.is_some() {
            window.push_notification(
                Notification::warning("Đang có một tiến trình di chuyển game khác chạy"),
                cx,
            );
            return;
        }
        let Some(game) = self.selected_game().cloned() else {
            return;
        };
        let game_id = game.id.clone();
        let game_name = game.display_name().to_string();
        self.move_progress = Some((
            game_name.clone(),
            move_game::MoveProgress {
                bytes_copied: 0,
                total_bytes: game.size_bytes.unwrap_or(0),
                speed_mb_s: 0.0,
                current_file: "Đang chuẩn bị di chuyển...".to_string(),
            },
        ));
        cx.notify();

        let (tx, rx) = std::sync::mpsc::channel::<Result<move_game::MoveProgress, anyhow::Result<move_game::MoveOutcome>>>();
        let rx = Arc::new(Mutex::new(rx));

        cx.background_executor()
            .spawn(async move {
                let tx_prog = tx.clone();
                let outcome = move_game::move_game_directory(&game, &dest_root, move |p| {
                    let _ = tx_prog.send(Ok(p));
                });
                let _ = tx.send(Err(outcome));
            })
            .detach();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let item = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                let Some(msg) = item else {
                    break;
                };
                match msg {
                    Ok(prog) => {
                        let _ = this.update(cx, |app, cx| {
                            app.move_progress = Some((game_name.clone(), prog));
                            cx.notify();
                        });
                    }
                    Err(outcome) => {
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.move_progress = None;
                            match outcome {
                                Ok(done) => {
                                    if let Some(g) = app.data.games.iter_mut().find(|g| g.id == game_id) {
                                        g.path = done.new_game_path.clone();
                                        g.scan_root = done.new_scan_root.clone();
                                        g.drive = done.new_drive.clone();
                                        g.executable = done.new_executable.clone();
                                    }
                                    app.refresh_drive_stats();
                                    app.persist();
                                    window.push_notification(
                                        Notification::success(format!(
                                            "Đã chuyển {} sang {} ({})",
                                            game_name,
                                            done.new_drive,
                                            if done.was_instant_rename {
                                                "tức thì"
                                            } else {
                                                "đã xác minh toàn vẹn"
                                            }
                                        )),
                                        cx,
                                    );
                                }
                                Err(e) => {
                                    window.push_notification(
                                        Notification::error(format!("Lỗi chuyển ổ: {e}")),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn pick_move_destination_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Chọn thư mục gốc ổ đĩa đích để chuyển game sang")
                        .pick_folder()
                })
                .await;
            if let Some(dest) = picked {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.start_move_game(dest, window, cx);
                });
            }
        })
        .detach();
    }

    // ── Storage Cleaner & Recycle Bin (#1, #13) ─────────────────────────────
    pub fn run_cleaner_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_scanning_junk {
            return;
        }
        self.is_scanning_junk = true;
        cx.notify();

        let games = self.data.games.clone();
        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { cleaner::scan_storage_junk(&games) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let junk_count = report.junk_items.len();
                let dup_count = report.duplicates.len();
                let total_gb = format_bytes(report.total_junk_bytes);
                app.cleaner_selected_ids = report
                    .junk_items
                    .iter()
                    .filter(|j| matches!(j.kind, JunkKind::RedistFolder | JunkKind::OriginalBackup))
                    .map(|j| j.id.clone())
                    .collect();
                app.cleaner_report = Some(report);
                app.is_scanning_junk = false;
                window.push_notification(
                    Notification::info(format!(
                        "Tìm thấy {junk_count} mục rác ({total_gb}) và {dup_count} nhóm game trùng"
                    )),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_cleaner_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.cleaner_selected_ids.remove(id) {
            self.cleaner_selected_ids.insert(id.to_string());
        }
        cx.notify();
    }

    pub fn select_cleaner_by_kind(&mut self, kind: Option<JunkKind>, select: bool, cx: &mut Context<Self>) {
        if let Some(report) = &self.cleaner_report {
            for item in &report.junk_items {
                if kind.is_none() || kind == Some(item.kind) {
                    if select {
                        self.cleaner_selected_ids.insert(item.id.clone());
                    } else {
                        self.cleaner_selected_ids.remove(&item.id);
                    }
                }
            }
            cx.notify();
        }
    }

    pub fn clean_selected_junk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_cleaning_junk {
            return;
        }
        let items: Vec<JunkItem> = self
            .cleaner_report
            .as_ref()
            .map(|r| {
                r.junk_items
                    .iter()
                    .filter(|j| self.cleaner_selected_ids.contains(&j.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if items.is_empty() {
            window.push_notification(Notification::warning("Chưa chọn mục rác nào để dọn"), cx);
            return;
        }
        self.is_cleaning_junk = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let (deleted, freed, errs) = cx
                .background_executor()
                .spawn(async move { cleaner::clean_junk_items(&items) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_cleaning_junk = false;
                if let Some(report) = &mut app.cleaner_report {
                    report.junk_items.retain(|j| j.path.exists());
                    report.total_junk_bytes = report.junk_items.iter().map(|j| j.size_bytes).sum();
                    app.cleaner_selected_ids
                        .retain(|id| report.junk_items.iter().any(|j| &j.id == id));
                }
                app.refresh_drive_stats();
                if errs.is_empty() {
                    window.push_notification(
                        Notification::success(format!(
                            "Đã chuyển {deleted} mục vào Thùng rác — giải phóng {}!",
                            format_bytes(freed)
                        )),
                        cx,
                    );
                } else {
                    window.push_notification(
                        Notification::warning(format!(
                            "Đã dọn {deleted} mục ({}), {} mục lỗi",
                            format_bytes(freed),
                            errs.len()
                        )),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn recycle_game_to_trash(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        let path = game.path.clone();
        let name = game.display_name().to_string();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { cleaner::move_to_recycle_bin(&path) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| match res {
                Ok(()) => {
                    app.data.games.retain(|g| g.id != game_id);
                    app.selected_bulk_ids.remove(&game_id);
                    if app.selected_game_id.as_deref() == Some(game_id.as_str()) {
                        app.selected_game_id = app.data.games.first().map(|g| g.id.clone());
                    }
                    app.refresh_drive_stats();
                    app.persist();
                    window.push_notification(
                        Notification::success(format!("Đã đưa \"{name}\" vào Thùng rác Windows")),
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => {
                    window.push_notification(
                        Notification::error(format!("Không thể xóa \"{name}\": {e}")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    // ── Deep Uninstaller (Full System & Leftover Cleanup) ───────────────────
    pub fn open_deep_uninstall(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.uninstall_modal,
            Some(UninstallModalState::Executing { .. })
        ) {
            window.push_notification(
                Notification::warning("Đang có một tiến trình gỡ game khác đang chạy"),
                cx,
            );
            return;
        }
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };

        let game_name = game.display_name().to_string();
        let game_path = game.path.clone();
        let game_cover = game.cover_path.clone().or_else(|| game.icon_path.clone());
        let expected_id = game.id.clone();

        self.command_palette_open = false;
        self.quick_version_game_id = None;
        self.steam_picker_game_id = None;
        self.uninstall_modal = Some(UninstallModalState::Scanning {
            game_id: expected_id.clone(),
            game_name: game_name.clone(),
            game_path: game_path.clone(),
            cover_path: game_cover.clone(),
        });
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let plan = cx
                .background_executor()
                .spawn(async move { uninstaller::scan_deep_uninstall(&game) })
                .await;

            let _ = this.update(cx, |app, cx| {
                // Only transition if user didn't cancel while scanning
                let still_scanning_same = matches!(
                    &app.uninstall_modal,
                    Some(UninstallModalState::Scanning { game_id, .. }) if game_id == &expected_id
                );
                if !still_scanning_same {
                    return;
                }
                let selected_ids = plan.default_selected_ids();
                let has_saves = plan.has_save_items();
                let has_reg = plan.has_registry_items();
                let has_native = plan.native_uninstaller.is_some();
                let has_running = !plan.running_processes.is_empty();

                app.uninstall_modal = Some(UninstallModalState::Review {
                    plan: Box::new(plan),
                    cover_path: game_cover,
                    selected_ids,
                    active_category_filter: None,
                    delete_mode: DeleteMode::Permanent,
                    run_native_uninstaller: has_native,
                    backup_saves: has_saves,
                    backup_registry: has_reg,
                    kill_processes: has_running,
                    remove_from_library: true,
                    confirm_armed: false,
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_bulk_deep_uninstall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_bulk_ids.is_empty() {
            return;
        }
        // Preserve visible game ordering for deterministic queue
        let mut queue: Vec<String> = self
            .data
            .games
            .iter()
            .filter(|g| self.selected_bulk_ids.contains(&g.id))
            .map(|g| g.id.clone())
            .collect();
        if queue.is_empty() {
            return;
        }
        let first = queue.remove(0);
        self.uninstall_queue = queue;
        self.open_deep_uninstall(first, window, cx);
    }

    pub fn close_deep_uninstall_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.uninstall_modal,
            Some(UninstallModalState::Executing { .. })
        ) {
            return;
        }
        self.uninstall_modal = None;
        self.uninstall_queue.clear();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn continue_next_queued_uninstall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.uninstall_queue.is_empty() {
            let next_id = self.uninstall_queue.remove(0);
            if self.data.games.iter().any(|g| g.id == next_id) {
                self.open_deep_uninstall(next_id, window, cx);
                return;
            }
        }
        self.close_deep_uninstall_modal(window, cx);
    }

    pub fn execute_deep_uninstall_now(
        &mut self,
        dry_run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(UninstallModalState::Review {
            plan,
            cover_path,
            selected_ids,
            delete_mode,
            run_native_uninstaller,
            backup_saves,
            backup_registry,
            kill_processes,
            remove_from_library,
            ..
        }) = self.uninstall_modal.clone()
        else {
            return;
        };

        if selected_ids.is_empty() && !remove_from_library {
            window.push_notification(
                Notification::warning("Hãy chọn ít nhất một mục để gỡ cài đặt"),
                cx,
            );
            return;
        }

        let game_id = plan.game_id.clone();
        let game_name = plan.game_name.clone();
        let total_items = selected_ids.len();

        let options = UninstallOptions {
            selected_item_ids: selected_ids,
            delete_mode,
            run_native_uninstaller,
            backup_saves_before_delete: backup_saves,
            backup_registry_before_delete: backup_registry,
            kill_running_processes: kill_processes,
            remove_from_library,
            dry_run,
        };

        self.uninstall_modal = Some(UninstallModalState::Executing {
            game_name: game_name.clone(),
            cover_path: cover_path.clone(),
            progress: UninstallProgress {
                stage: UninstallStage::CleaningItem {
                    index: 0,
                    total: total_items,
                    label: if dry_run {
                        "Đang chạy mô phỏng (Dry-run)...".to_string()
                    } else {
                        "Đang khởi tạo tiến trình gỡ sâu...".to_string()
                    },
                    category: uninstaller::UninstallCategory::GameDirectory,
                },
                completed_items: 0,
                total_items,
                freed_bytes: 0,
                percent: 2.0,
                log_line: None,
            },
            logs: vec![if dry_run {
                format!("[DRY-RUN] Mô phỏng gỡ sâu \"{game_name}\" ({total_items} mục)...")
            } else {
                format!("Bắt đầu gỡ sâu \"{game_name}\" ({total_items} mục)...")
            }],
            delete_mode,
        });
        cx.notify();

        let (tx, rx) =
            std::sync::mpsc::channel::<Result<UninstallProgress, UninstallReport>>();
        let rx = Arc::new(Mutex::new(rx));

        let plan_for_worker = (*plan).clone();
        cx.background_executor()
            .spawn(async move {
                let tx_prog = tx.clone();
                let report =
                    uninstaller::execute_deep_uninstall(&plan_for_worker, &options, move |p| {
                        let _ = tx_prog.send(Ok(p));
                    });
                let _ = tx.send(Err(report));
            })
            .detach();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let msg = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                let Some(ev) = msg else {
                    break;
                };
                match ev {
                    Ok(prog) => {
                        let _ = this.update(cx, |app, cx| {
                            if let Some(UninstallModalState::Executing {
                                progress,
                                logs,
                                ..
                            }) = &mut app.uninstall_modal
                            {
                                if let Some(ref line) = prog.log_line {
                                    logs.push(line.clone());
                                    if logs.len() > 200 {
                                        let drop_n = logs.len() - 200;
                                        logs.drain(0..drop_n);
                                    }
                                }
                                *progress = prog;
                                cx.notify();
                            }
                        });
                    }
                    Err(report) => {
                        let _ = this.update_in(cx, |app, window, cx| {
                            let final_logs = match &app.uninstall_modal {
                                Some(UninstallModalState::Executing { logs, .. }) => logs.clone(),
                                _ => Vec::new(),
                            };

                            // Remove uninstalled game from library ONLY on real execution (never dry-run)
                            if remove_from_library && !report.dry_run {
                                app.data.games.retain(|g| g.id != game_id);
                                app.selected_bulk_ids.remove(&game_id);
                                app.pcgw_cache.remove(&game_id);
                                app.viethoa_game_cache.remove(&game_id);
                                if app.selected_game_id.as_deref() == Some(game_id.as_str()) {
                                    app.selected_game_id =
                                        app.data.games.first().map(|g| g.id.clone());
                                    app.save_backups.clear();
                                }
                                app.refresh_drive_stats();
                                app.persist();
                            }

                            let notif = if report.dry_run {
                                Notification::info(format!(
                                    "[Dry-run] Mô phỏng \"{}\" xong: sẽ dọn {} mục ({}) — chưa có file nào bị xóa",
                                    report.game_name,
                                    report.deleted_count,
                                    format_bytes(report.freed_bytes),
                                ))
                            } else if report.failed_count == 0 {
                                Notification::success(format!(
                                    "Đã gỡ sạch \"{}\" — dọn {} mục, giải phóng {}!",
                                    report.game_name,
                                    report.deleted_count,
                                    format_bytes(report.freed_bytes),
                                ))
                            } else {
                                Notification::warning(format!(
                                    "Đã gỡ \"{}\" ({} mục sạch, {} mục lỗi — giải phóng {})",
                                    report.game_name,
                                    report.deleted_count,
                                    report.failed_count,
                                    format_bytes(report.freed_bytes),
                                ))
                            };
                            window.push_notification(notif, cx);

                            app.uninstall_modal = Some(UninstallModalState::Completed {
                                report: Box::new(report),
                                logs: final_logs,
                                delete_mode,
                            });
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    // ── Custom Tags / Collections & Bulk Actions (#13, #15) ─────────────────
    pub fn toggle_tag_for_selected(&mut self, tag: &str, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game_id.clone() else {
            return;
        };
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            if !analytics::remove_tag_from_game(game, tag) {
                analytics::add_tag_to_game(game, tag);
            }
            self.persist();
            cx.notify();
        }
    }

    pub fn add_custom_tag_for_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tag = self.new_tag_input.read(cx).value().trim().to_string();
        if tag.is_empty() {
            return;
        }
        if !self
            .data
            .custom_collections
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&tag))
        {
            self.data.custom_collections.push(tag.clone());
        }
        if let Some(game_id) = self.selected_game_id.clone() {
            if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
                analytics::add_tag_to_game(game, &tag);
            }
        }
        self.new_tag_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.persist();
        cx.notify();
    }

    pub fn add_custom_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tag = self.new_collection_input.read(cx).value().trim().to_string();
        if tag.is_empty() {
            return;
        }
        if !self
            .data
            .custom_collections
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&tag))
        {
            self.data.custom_collections.push(tag);
            self.persist();
        }
        self.new_collection_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn remove_custom_collection(&mut self, tag: &str, cx: &mut Context<Self>) {
        self.data
            .custom_collections
            .retain(|t| !t.eq_ignore_ascii_case(tag));
        if self
            .tag_filter
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(tag))
        {
            self.tag_filter = None;
        }
        self.persist();
        cx.notify();
    }

    pub fn toggle_bulk_select(&mut self, game_id: &str, cx: &mut Context<Self>) {
        if !self.selected_bulk_ids.remove(game_id) {
            self.selected_bulk_ids.insert(game_id.to_string());
        }
        cx.notify();
    }

    pub fn clear_bulk_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_bulk_ids.clear();
        cx.notify();
    }

    pub fn select_all_filtered_bulk(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .filtered_games()
            .into_iter()
            .map(|g| g.id.clone())
            .collect();
        for id in ids {
            self.selected_bulk_ids.insert(id);
        }
        cx.notify();
    }

    pub fn bulk_apply_play_status(
        &mut self,
        status: PlayStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = analytics::bulk_set_play_status(
            &mut self.data.games,
            &self.selected_bulk_ids,
            status,
        );
        self.persist();
        window.push_notification(
            Notification::success(format!("Đã đổi trạng thái {n} game → {}", status.label())),
            cx,
        );
        cx.notify();
    }

    pub fn bulk_apply_track_updates(
        &mut self,
        track: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = analytics::bulk_set_track_updates(
            &mut self.data.games,
            &self.selected_bulk_ids,
            track,
        );
        self.persist();
        window.push_notification(
            Notification::info(format!(
                "Đã {} theo dõi cập nhật cho {n} game",
                if track { "bật" } else { "tắt" }
            )),
            cx,
        );
        cx.notify();
    }

    pub fn bulk_apply_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let n = analytics::bulk_add_tag(&mut self.data.games, &self.selected_bulk_ids, tag);
        self.persist();
        window.push_notification(
            Notification::success(format!("Đã gắn thẻ \"{tag}\" cho {n} game")),
            cx,
        );
        cx.notify();
    }

    pub fn check_selected_bulk_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_checking_all || self.selected_bulk_ids.is_empty() {
            return;
        }
        let target_ids = self.selected_bulk_ids.clone();
        let games_snapshot: Vec<_> = self
            .data
            .games
            .iter()
            .filter(|g| target_ids.contains(&g.id))
            .cloned()
            .collect();
        if games_snapshot.is_empty() {
            return;
        }
        let total = games_snapshot.len();
        self.is_checking_all = true;
        self.check_progress = Some((0, total, "Đang kiểm tra nhóm game đã chọn...".to_string()));
        for g in &mut self.data.games {
            if target_ids.contains(&g.id) {
                g.status = UpdateStatus::Checking;
            }
        }
        cx.notify();

        let sites_snapshot = self.data.sites.clone();
        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let rx = Arc::new(Mutex::new(rx));

        cx.background_executor()
            .spawn(async move {
                rt.block_on(async move {
                    let sem = Arc::new(Semaphore::new(6));
                    let mut handles = Vec::with_capacity(games_snapshot.len());
                    for g in games_snapshot {
                        let permit_sem = sem.clone();
                        let c = client.clone();
                        let sites = sites_snapshot.clone();
                        let tx_one = tx.clone();
                        handles.push(tokio::spawn(async move {
                            let _permit = permit_sem.acquire_owned().await;
                            let id = g.id.clone();
                            let name = g.display_name().to_string();
                            let (status, remote, store_res) =
                                crate::store_updates::check_game_with_store_updates(&c, &g, &sites)
                                    .await;
                            let _ = tx_one.send((id, name, status, remote, store_res));
                        }));
                    }
                    drop(tx);
                    for h in handles {
                        let _ = h.await;
                    }
                });
            })
            .detach();

        cx.spawn_in(window, async move |this, cx| {
            let mut done = 0usize;
            let mut updates_found = 0usize;
            loop {
                let rx_clone = rx.clone();
                let next_item = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                let Some((id, name, status, remote, store_res)) = next_item else {
                    break;
                };
                done += 1;
                if matches!(status, UpdateStatus::UpdateAvailable) {
                    updates_found += 1;
                }
                let updated = this.update(cx, |app, cx| {
                    if let Some(g) = app.data.games.iter_mut().find(|g| g.id == id) {
                        g.status = status;
                        if let Some(r) = remote {
                            if let Some(ver) = &r.latest_version {
                                if matches!(g.status, UpdateStatus::UpdateAvailable) {
                                    automation::record_update_history(g, ver, &r.site_name);
                                }
                            }
                            g.remote = Some(r);
                        }
                        if let Some(off) = store_res.official_update {
                            g.official_update = Some(off);
                        }
                        if g.steam_appid.is_none() && store_res.resolved_steam_appid.is_some() {
                            g.steam_appid = store_res.resolved_steam_appid;
                        }
                        if let Some(new_gog_id) = store_res.resolved_gog_id {
                            g.gog_product_id = Some(new_gog_id);
                        }
                        if g.platform == crate::models::GamePlatform::Unknown {
                            if let Some(p) = store_res.detected_platform {
                                g.platform = p;
                            }
                        }
                    }
                    app.check_progress = Some((done, total, name));
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_checking_all = false;
                app.check_progress = None;
                app.persist();
                if updates_found > 0 {
                    automation::send_windows_toast(
                        "GameVault — Phát hiện bản cập nhật mới",
                        &format!("Có {updates_found} game trong nhóm đã chọn có phiên bản mới."),
                    );
                }
                window.push_notification(
                    Notification::info(format!(
                        "Đã kiểm tra xong {total} game đã chọn ({updates_found} bản mới)"
                    )),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    // ── Background File Watcher & Periodic Auto-Check (#5) ──────────────────
    pub fn restart_folder_watcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_watcher = None;
        if !self.data.auto_watch_folders || self.data.scan_folders.is_empty() {
            return;
        }
        let Ok((watcher, rx)) = automation::start_folder_watcher(&self.data.scan_folders) else {
            return;
        };
        self.folder_watcher = Some(watcher);
        let rx = Arc::new(Mutex::new(rx));

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let changed = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                if changed.is_none() {
                    break;
                }
                // Wait 1.5s debounce before triggering quick rescan
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let ok = this.update_in(cx, |app, window, cx| {
                    if app.data.auto_watch_folders && !app.is_scanning && app.move_progress.is_none()
                    {
                        app.run_scan(window, cx);
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn toggle_auto_watch_folders(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.auto_watch_folders = enabled;
        self.persist();
        self.restart_folder_watcher(window, cx);
        cx.notify();
    }

    pub fn set_auto_check_interval(
        &mut self,
        hours: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.auto_check_interval_hours = hours;
        self.persist();
        if hours > 0 {
            window.push_notification(
                Notification::info(format!("Đã bật tự kiểm tra cập nhật mỗi {hours} giờ")),
                cx,
            );
        } else {
            window.push_notification(Notification::info("Đã tắt tự kiểm tra định kỳ"), cx);
        }
        cx.notify();
    }

    pub fn start_periodic_auto_check_loop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(120)).await;
            let ok = this.update_in(cx, |app, window, cx| {
                let due = automation::is_auto_check_due(
                    app.data.auto_check_interval_hours,
                    app.data.last_auto_check_at,
                    Utc::now(),
                );
                if due && !app.is_checking_all && !app.data.games.is_empty() {
                    app.data.last_auto_check_at = Some(Utc::now());
                    app.persist();
                    app.check_all_games(window, cx);
                }
            });
            if ok.is_err() {
                break;
            }
        })
        .detach();
    }

    // ── Resizable Inspector Width (#8) ──────────────────────────────────────
    pub fn set_inspector_width_px(&mut self, width: f32, cx: &mut Context<Self>) {
        let clamped = width.clamp(290.0, 620.0);
        self.data.inspector_width_px = Some(clamped);
        cx.notify();
    }

    pub fn navigate_to_game_and_tab(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = ActiveTab::Library;
        self.select_game(game_id, window, cx);
    }

    // ── Live Multi-Site Web Release Feed (Release Radar) ────────────────────
    pub fn open_feed_tab(
        &mut self,
        sub_tab: crate::ui::FeedSubTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = ActiveTab::History;
        self.feed_sub_tab = sub_tab;
        if sub_tab == crate::ui::FeedSubTab::WebReleases
            && self.release_feed.is_none()
            && !self.is_loading_feed
        {
            self.fetch_release_feed(false, window, cx);
        }
        cx.notify();
    }

    pub fn fetch_release_feed(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_loading_feed {
            return;
        }
        if !force && self.release_feed.is_some() {
            return;
        }
        let enabled_sites: Vec<_> = self
            .data
            .sites
            .iter()
            .filter(|s| s.enabled)
            .cloned()
            .collect();
        if enabled_sites.is_empty() {
            window.push_notification(
                Notification::warning("Chưa có trang web nguồn nào được bật để tải bảng tin"),
                cx,
            );
            return;
        }

        self.is_loading_feed = true;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let games_snapshot = self.data.games.clone();

        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    let mut rep = rt.block_on(crate::release_feed::fetch_all_site_releases(
                        &client,
                        &enabled_sites,
                        25,
                    ));
                    // Pre-compute all library cross-references OFF the UI thread (O(1) during render!)
                    crate::release_feed::attach_library_matches(&mut rep, &games_snapshot);
                    rep
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let count = report.items.len();
                let ok_sites = report
                    .site_statuses
                    .iter()
                    .filter(|s| s.error.is_none())
                    .count();
                let wishlist_hits = crate::release_feed::sync_wishlist_with_feed(
                    &mut app.data.wishlist,
                    &report.items,
                );
                if wishlist_hits > 0 {
                    app.persist();
                    automation::send_windows_toast(
                        "GameVault — Game Chờ tải có bản mới",
                        &format!(
                            "Có {wishlist_hits} game trong danh sách Chờ tải vừa có bản mới trên web!"
                        ),
                    );
                    window.push_notification(
                        Notification::success(format!(
                            "Phát hiện {wishlist_hits} game Chờ tải có bài đăng / bản mới!"
                        )),
                        cx,
                    );
                }
                app.release_feed = Some(report);
                app.is_loading_feed = false;
                if force {
                    window.push_notification(
                        Notification::success(format!(
                            "Đã tải {count} bài game mới nhất từ {ok_sites} trang nguồn"
                        )),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── A1: Steam Match & Custom Artwork Picker Modal ───────────────────────
    pub fn open_steam_picker(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_query = self
            .data
            .games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| crate::version::clean_game_name(g.display_name()))
            .unwrap_or_default();
        self.command_palette_open = false;
        self.quick_version_game_id = None;
        self.steam_picker_game_id = Some(game_id);
        self.steam_picker_results.clear();
        self.steam_picker_input.update(cx, |s, cx| {
            s.set_value(initial_query.clone(), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
        if initial_query.trim().len() >= 2 {
            self.run_steam_picker_search(window, cx);
        }
    }

    pub fn run_steam_picker_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_searching_steam {
            return;
        }
        let query = self.steam_picker_input.read(cx).value().trim().to_string();
        if query.len() < 2 {
            window.push_notification(
                Notification::warning("Nhập ít nhất 2 ký tự để tìm trên Steam Store"),
                cx,
            );
            return;
        }
        self.is_searching_steam = true;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::steam_art::search_steam_candidates(&client, &query))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.is_searching_steam = false;
                match res {
                    Ok(list) => {
                        app.steam_picker_results = list;
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("Lỗi tìm Steam: {err}")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_steam_candidate_to_game(
        &mut self,
        game_id: String,
        appid: u32,
        steam_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying_steam_art {
            return;
        }
        let Some(existing) = self.data.games.iter().find(|g| g.id == game_id) else {
            return;
        };
        let old_cover = existing.cover_path.clone();
        let old_banner = existing.banner_path.clone();

        self.is_applying_steam_art = true;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let gid_bg = game_id.clone();

        cx.spawn_in(window, async move |this, cx| {
            let art = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::steam_art::force_cache_artwork_for_appid(
                        &client,
                        &gid_bg,
                        appid,
                        old_cover.as_deref(),
                        old_banner.as_deref(),
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.is_applying_steam_art = false;
                if let Some(g) = app.data.games.iter_mut().find(|g| g.id == game_id) {
                    let prev_appid = g.steam_appid;
                    g.steam_appid = Some(appid);
                    if let Some(c) = art.cover_path {
                        g.cover_path = Some(c);
                    }
                    if let Some(b) = art.banner_path {
                        g.banner_path = Some(b);
                    }
                    if let Some(prev) = prev_appid {
                        app.patch_notes_cache.remove(&prev);
                    }
                    app.patch_notes_cache.remove(&appid);
                    app.pcgw_cache.remove(&game_id);
                }
                app.steam_picker_game_id = None;
                app.persist();
                window.push_notification(
                    Notification::success(format!(
                        "Đã cập nhật ảnh & Steam AppID #{appid} ({steam_name})"
                    )),
                    cx,
                );
                // Refresh Patch Notes & PCGamingWiki immediately with the new Steam AppID
                app.fetch_patch_notes_for_selected(true, window, cx);
                app.fetch_pcgw_for_selected(true, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pick_custom_artwork_file(
        &mut self,
        game_id: String,
        is_banner: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old_path = self.data.games.iter().find(|g| g.id == game_id).and_then(|g| {
            if is_banner {
                g.banner_path.clone()
            } else {
                g.cover_path.clone()
            }
        });

        let title = if is_banner {
            "Chọn ảnh Banner ngang cho game (JPG / PNG / WebP)"
        } else {
            "Chọn ảnh bìa dọc (Cover) cho game (JPG / PNG / WebP)"
        };

        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title(title)
                        .add_filter("Ảnh (JPG, PNG, WebP)", &["jpg", "jpeg", "png", "webp"])
                        .pick_file()
                })
                .await;

            let Some(src) = picked else {
                return;
            };

            let gid_bg = game_id.clone();
            let imported = cx
                .background_executor()
                .spawn(async move {
                    crate::steam_art::import_local_artwork(
                        &gid_bg,
                        &src,
                        is_banner,
                        old_path.as_deref(),
                    )
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| match imported {
                Ok(dest) => {
                    if let Some(g) = app.data.games.iter_mut().find(|g| g.id == game_id) {
                        if is_banner {
                            g.banner_path = Some(dest);
                        } else {
                            g.cover_path = Some(dest);
                        }
                    }
                    app.persist();
                    window.push_notification(
                        Notification::success(if is_banner {
                            "Đã đổi ảnh Banner từ máy"
                        } else {
                            "Đã đổi ảnh bìa Cover từ máy"
                        }),
                        cx,
                    );
                    cx.notify();
                }
                Err(err) => {
                    window.push_notification(Notification::error(err.to_string()), cx);
                }
            });
        })
        .detach();
    }

    // ── A2 & B3: Wishlist ("Chờ tải") & Release Radar Hide/Unhide ───────────
    pub fn is_wishlisted(&self, clean_name: &str, page_url: &str) -> bool {
        let u_norm = page_url.trim().trim_end_matches('/');
        self.data.wishlist.iter().any(|w| {
            w.page_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case(u_norm)
                || w.clean_name.eq_ignore_ascii_case(clean_name.trim())
        })
    }

    pub fn toggle_wishlist_item(
        &mut self,
        title: String,
        clean_name: String,
        site_name: String,
        page_url: String,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let u_norm = page_url.trim().trim_end_matches('/').to_string();
        if let Some(pos) = self.data.wishlist.iter().position(|w| {
            w.page_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case(&u_norm)
                || w.clean_name.eq_ignore_ascii_case(clean_name.trim())
        }) {
            let removed = self.data.wishlist.remove(pos);
            self.persist();
            window.push_notification(
                Notification::info(format!("Đã bỏ khỏi Chờ tải: {}", removed.clean_name)),
                cx,
            );
        } else {
            let item = crate::models::WishlistItem {
                id: format!("wl_{}", Utc::now().timestamp_millis()),
                title,
                clean_name: clean_name.clone(),
                site_name,
                page_url,
                version,
                saved_at: Utc::now(),
                latest_seen_version: None,
                latest_seen_url: None,
                latest_seen_site: None,
                has_new_release: false,
            };
            self.data.wishlist.insert(0, item);
            self.persist();
            window.push_notification(
                Notification::success(format!("Đã lưu vào Chờ tải: {clean_name}")),
                cx,
            );
        }
        cx.notify();
    }

    pub fn remove_wishlist_item(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pos) = self.data.wishlist.iter().position(|w| w.id == id) {
            let removed = self.data.wishlist.remove(pos);
            self.persist();
            window.push_notification(
                Notification::info(format!("Đã xóa khỏi Chờ tải: {}", removed.clean_name)),
                cx,
            );
            cx.notify();
        }
    }

    pub fn clear_wishlist_new_badge(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(w) = self.data.wishlist.iter_mut().find(|w| w.id == id) {
            if w.has_new_release {
                w.has_new_release = false;
                if let Some(ver) = w.latest_seen_version.clone() {
                    w.version = Some(ver);
                }
                if let Some(url) = w.latest_seen_url.clone() {
                    w.page_url = url;
                }
                if let Some(site) = w.latest_seen_site.clone() {
                    w.site_name = site;
                }
                self.persist();
                cx.notify();
            }
        }
    }

    pub fn hide_feed_item(
        &mut self,
        page_url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = page_url.trim().to_ascii_lowercase();
        if !key.is_empty() && !self.data.hidden_feed_urls.contains(&key) {
            self.data.hidden_feed_urls.push(key);
            self.persist();
            window.push_notification(
                Notification::info("Đã ẩn bài viết khỏi Bảng tin web"),
                cx,
            );
            cx.notify();
        }
    }

    pub fn unhide_all_feed_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.data.hidden_feed_urls.len();
        if count == 0 {
            return;
        }
        self.data.hidden_feed_urls.clear();
        self.persist();
        window.push_notification(
            Notification::success(format!("Đã hiện lại {count} bài viết đã ẩn")),
            cx,
        );
        cx.notify();
    }

    // ── A4: Windows System Tray Integration ─────────────────────────────────
    pub fn init_system_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((controller, rx)) = crate::tray::TrayController::start() else {
            return;
        };
        controller.remember_main_window();
        self.tray_controller = Some(controller);
        let rx = Arc::new(Mutex::new(rx));

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let ev = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                let Some(event) = ev else {
                    break;
                };
                let ok = this.update_in(cx, |app, window, cx| match event {
                    crate::tray::TrayEvent::Show => {
                        if let Some(tray) = app.tray_controller.as_ref() {
                            tray.restore_main_window();
                        }
                        window.activate_window();
                        cx.notify();
                    }
                    crate::tray::TrayEvent::Scan => {
                        window.activate_window();
                        app.run_scan(window, cx);
                    }
                    crate::tray::TrayEvent::CheckUpdates => {
                        app.check_all_games(window, cx);
                    }
                    crate::tray::TrayEvent::Quit => {
                        app.force_quit = true;
                        app.tray_controller = None;
                        cx.quit();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn hide_to_tray_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tray) = self.tray_controller.as_ref() {
            if tray.hide_main_window() {
                automation::send_windows_toast(
                    "GameVault đang chạy nền",
                    "Bấm vào biểu tượng GameVault ở khay hệ thống (System Tray) để mở lại cửa sổ.",
                );
                return;
            }
        }
        window.push_notification(
            Notification::warning("Không thể thu xuống khay hệ thống trên môi trường hiện tại"),
            cx,
        );
    }

    pub fn toggle_minimize_to_tray(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.minimize_to_tray = enabled;
        self.persist();
        window.push_notification(
            Notification::info(if enabled {
                "Bấm đóng (×) sẽ thu nhỏ GameVault xuống khay hệ thống"
            } else {
                "Bấm đóng (×) sẽ thoát hoàn toàn ứng dụng"
            }),
            cx,
        );
        cx.notify();
    }

    // ── Vietnamese Localization (Việt hóa) Multi-Source Finder & Library Scan ──
    pub fn open_viethoa_for_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self
            .data
            .games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| crate::version::clean_game_name(g.display_name()))
            .unwrap_or_default();
        self.active_tab = ActiveTab::VietHoa;
        self.viethoa_sub_tab = crate::ui::VietHoaSubTab::Search;
        self.viethoa_source_filter = None;
        self.viethoa_search_input.update(cx, |s, cx| {
            s.set_value(query.clone(), window, cx);
        });
        cx.notify();
        if query.trim().len() >= 2 {
            self.run_viethoa_search(window, cx);
        }
    }

    pub fn run_viethoa_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_searching_viethoa {
            return;
        }
        let query = self.viethoa_search_input.read(cx).value().trim().to_string();
        if query.len() < 2 {
            window.push_notification(
                Notification::warning("Nhập ít nhất 2 ký tự tên game để tìm bản Việt hóa"),
                cx,
            );
            return;
        }

        self.is_searching_viethoa = true;
        self.viethoa_sub_tab = crate::ui::VietHoaSubTab::Search;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let games_snapshot = self.data.games.clone();

        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::viethoa::search_viethoa_all_sources(
                        &client,
                        &query,
                        &games_snapshot,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let count = report.results.len();
                let ok_sites = report
                    .source_statuses
                    .iter()
                    .filter(|s| s.error.is_none())
                    .count();
                app.viethoa_search_report = Some(report);
                app.is_searching_viethoa = false;
                if count > 0 {
                    window.push_notification(
                        Notification::success(format!(
                            "Tìm thấy {count} bản Việt hóa trên {ok_sites}/5 kho nguồn"
                        )),
                        cx,
                    );
                } else {
                    window.push_notification(
                        Notification::info("Không thấy trên 5 kho tự động — hãy thử các nút tìm nhanh Google / Steam / Diễn đàn bên dưới"),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn scan_library_viethoa(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_scanning_viethoa_library {
            return;
        }
        if self.data.games.is_empty() {
            window.push_notification(
                Notification::warning("Chưa có game nào trong thư viện để đối chiếu Việt hóa"),
                cx,
            );
            return;
        }

        self.is_scanning_viethoa_library = true;
        self.viethoa_sub_tab = crate::ui::VietHoaSubTab::LibraryScan;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let games_snapshot = self.data.games.clone();

        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::viethoa::scan_library_for_viethoa(
                        &client,
                        &games_snapshot,
                        force,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let found = report.matched_games.len();
                let new_untagged = report
                    .matched_games
                    .iter()
                    .filter(|m| !m.already_tagged)
                    .count();
                app.viethoa_library_scan = Some(report);
                app.is_scanning_viethoa_library = false;
                window.push_notification(
                    Notification::success(format!(
                        "Tìm thấy {found} game trên máy bạn đã có bản Việt hóa ({new_untagged} game chưa gắn thẻ)"
                    )),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn fetch_viethoa_for_selected(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.selected_game().cloned() else {
            return;
        };
        if !force && self.viethoa_game_cache.contains_key(&game.id) {
            return;
        }
        if self.is_loading_game_viethoa {
            return;
        }

        self.is_loading_game_viethoa = true;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let query = crate::version::clean_game_name(game.display_name());
        let games_snapshot = self.data.games.clone();
        let gid = game.id.clone();

        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::viethoa::search_viethoa_all_sources(
                        &client,
                        &query,
                        &games_snapshot,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                let count = report.results.len();
                app.viethoa_game_cache.insert(gid, report);
                app.is_loading_game_viethoa = false;
                if force {
                    window.push_notification(
                        Notification::info(if count > 0 {
                            format!("Tìm thấy {count} bản Việt hóa phù hợp trên các kho nguồn VN")
                        } else {
                            "Không tìm thấy trực tiếp — dùng các nút tìm nhanh Google / Steam bên dưới".to_string()
                        }),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn mark_game_as_viethoa(
        &mut self,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) else {
            return;
        };
        let has_tag = game.tags.iter().any(|t| {
            let lc = t.trim().to_lowercase();
            lc.contains("việt hóa") || lc.contains("viet hoa")
        });
        if has_tag {
            window.push_notification(
                Notification::info("Game này đã có thẻ Việt hóa"),
                cx,
            );
            return;
        }
        let gname = game.display_name().to_string();
        game.tags.push("Việt hóa".to_string());

        // Keep cached VietHoa reports immediately in sync
        if let Some(rep) = &mut self.viethoa_search_report {
            for r in &mut rep.results {
                if r.matched_game_id.as_deref() == Some(game_id) {
                    r.already_tagged_viethoa = true;
                }
            }
        }
        if let Some(scan) = &mut self.viethoa_library_scan {
            for m in &mut scan.matched_games {
                if m.game_id == game_id {
                    m.already_tagged = true;
                }
            }
        }
        self.persist();
        window.push_notification(
            Notification::success(format!("Đã gắn thẻ Việt hóa cho {gname}")),
            cx,
        );
        cx.notify();
    }

    // ── Pro Table Column Resize & Visibility Controls ───────────────────────
    pub fn toggle_table_column(
        &mut self,
        col: crate::models::TableColumn,
        cx: &mut Context<Self>,
    ) {
        self.data.table_prefs.toggle_column(col);
        self.persist();
        cx.notify();
    }

    pub fn apply_table_column_preset(
        &mut self,
        cols: &[crate::models::TableColumn],
        cx: &mut Context<Self>,
    ) {
        self.data.table_prefs.set_columns(cols);
        self.persist();
        cx.notify();
    }

    pub fn set_table_column_width(
        &mut self,
        col: crate::models::TableColumn,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        self.data.table_prefs.set_width(col, width);
        cx.notify();
    }

    pub fn reset_table_column_widths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.table_prefs.reset_widths();
        self.persist();
        window.push_notification(
            Notification::info("Đã đặt lại độ rộng mặc định cho các cột bảng"),
            cx,
        );
        cx.notify();
    }

    pub fn reorder_table_column(
        &mut self,
        from: crate::models::TableColumn,
        to: crate::models::TableColumn,
        cx: &mut Context<Self>,
    ) {
        if self.data.table_prefs.move_column(from, to) {
            self.persist();
            cx.notify();
        }
    }

    pub fn nudge_table_column(
        &mut self,
        col: crate::models::TableColumn,
        delta: isize,
        include_drive: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .data
            .table_prefs
            .move_visible_column_by(col, delta, include_drive)
        {
            self.persist();
            cx.notify();
        }
    }

    pub fn reset_table_column_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.table_prefs.reset_order();
        self.persist();
        window.push_notification(
            Notification::info("Đã đặt lại thứ tự mặc định cho các cột bảng"),
            cx,
        );
        cx.notify();
    }

    pub fn click_table_sort_header(&mut self, sort: crate::models::SortBy, cx: &mut Context<Self>) {
        if self.data.sort_by == sort {
            self.data.sort_dir = self.data.sort_dir.toggled();
        } else {
            self.data.sort_by = sort;
            self.data.sort_dir = match sort {
                crate::models::SortBy::Alphabet => crate::models::SortDirection::Asc,
                _ => crate::models::SortDirection::Desc,
            };
        }
        self.persist();
        cx.notify();
    }

    // ── In-App Self-Updater (GitHub Releases) ────────────────────────────────

    pub fn is_app_version_skipped(&self, version: &str) -> bool {
        self.data
            .skipped_app_version
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(version))
    }

    pub fn schedule_startup_app_update_check(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            // Wait briefly so initial UI paint & library load stay completely instant
            cx.background_executor()
                .timer(Duration::from_secs(3))
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.data.auto_check_app_updates
                    && matches!(app.app_update_state, AppUpdateUiState::Idle)
                {
                    app.check_app_update(false, window, cx);
                }
            });
        })
        .detach();
    }

    pub fn toggle_auto_check_app_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.data.auto_check_app_updates = enabled;
        self.persist();
        cx.notify();
    }

    pub fn open_app_update_modal(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.app_update_modal_open = true;
        cx.notify();
    }

    pub fn skip_app_update_version(
        &mut self,
        version: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.skipped_app_version = Some(version.clone());
        self.app_update_modal_open = false;
        self.persist();
        window.push_notification(
            Notification::info(format!(
                "Đã bỏ qua thông báo bản v{version}. Bạn vẫn có thể kiểm tra lại trong Cài đặt."
            )),
            cx,
        );
        cx.notify();
    }

    pub fn check_app_update(
        &mut self,
        user_initiated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.app_update_state,
            AppUpdateUiState::Checking
                | AppUpdateUiState::Downloading { .. }
                | AppUpdateUiState::Installing { .. }
        ) {
            if user_initiated
                && matches!(
                    self.app_update_state,
                    AppUpdateUiState::Downloading { .. } | AppUpdateUiState::Installing { .. }
                )
            {
                self.app_update_modal_open = true;
                cx.notify();
            }
            return;
        }

        self.app_update_state = AppUpdateUiState::Checking;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { rt.block_on(app_updater::check_latest_release(&client)) })
                .await;

            let _ = this.update_in(cx, |app, window, cx| match result {
                Ok(AppUpdateCheckOutcome::UpdateAvailable(info)) => {
                    let is_skipped = app.is_app_version_skipped(&info.version);
                    if user_initiated {
                        app.data.skipped_app_version = None;
                        app.persist();
                        app.app_update_modal_open = true;
                    } else if !is_skipped {
                        window.push_notification(
                            Notification::info(format!(
                                "GameVault {} đã sẵn sàng! Bấm nút cập nhật ở thanh tiêu đề để nâng cấp.",
                                info.tag_name
                            )),
                            cx,
                        );
                    }
                    app.app_update_state = AppUpdateUiState::Available(info);
                    cx.notify();
                }
                Ok(AppUpdateCheckOutcome::UpToDate { latest_tag }) => {
                    app.app_update_state = AppUpdateUiState::UpToDate {
                        checked_at: Utc::now(),
                        latest_tag,
                    };
                    if user_initiated {
                        window.push_notification(
                            Notification::success(format!(
                                "GameVault v{} đang là phiên bản mới nhất!",
                                app_updater::CURRENT_VERSION
                            )),
                            cx,
                        );
                    }
                    cx.notify();
                }
                Ok(AppUpdateCheckOutcome::NoReleasesYet) => {
                    app.app_update_state = AppUpdateUiState::NoReleasesYet {
                        checked_at: Utc::now(),
                    };
                    if user_initiated {
                        window.push_notification(
                            Notification::info("Chưa có bản phát hành nào trên GitHub Releases."),
                            cx,
                        );
                    }
                    cx.notify();
                }
                Err(err) => {
                    let msg = err.to_string();
                    app.app_update_state = AppUpdateUiState::Error {
                        message: msg.clone(),
                        release: None,
                    };
                    if user_initiated {
                        window.push_notification(
                            Notification::error(format!("Không thể kiểm tra cập nhật: {msg}")),
                            cx,
                        );
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn start_app_update_install(
        &mut self,
        release: AppReleaseInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.app_update_state,
            AppUpdateUiState::Downloading { .. } | AppUpdateUiState::Installing { .. }
        ) {
            return;
        }

        self.app_update_modal_open = true;
        self.app_update_state = AppUpdateUiState::Downloading {
            release: release.clone(),
            downloaded: 0,
            total: (release.asset_size > 0).then_some(release.asset_size),
            stage_label: "Đang kết nối GitHub Releases...".to_string(),
        };
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let release_dl = release.clone();

        let (tx, rx) =
            std::sync::mpsc::channel::<Result<DownloadStage, anyhow::Result<PathBuf>>>();
        let rx = Arc::new(Mutex::new(rx));

        cx.background_executor()
            .spawn(async move {
                let tx_prog = tx.clone();
                let outcome = rt.block_on(app_updater::download_and_verify_update(
                    &client,
                    &release_dl,
                    move |stage| {
                        let _ = tx_prog.send(Ok(stage));
                    },
                ));
                let _ = tx.send(Err(outcome));
            })
            .detach();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_clone = rx.clone();
                let item = cx
                    .background_executor()
                    .spawn(async move { rx_clone.lock().ok()?.recv().ok() })
                    .await;
                let Some(msg) = item else {
                    break;
                };
                match msg {
                    Ok(stage) => {
                        let rel_for_ui = release.clone();
                        let _ = this.update(cx, |app, cx| {
                            match stage {
                                DownloadStage::Downloading { downloaded, total } => {
                                    app.app_update_state = AppUpdateUiState::Downloading {
                                        release: rel_for_ui,
                                        downloaded,
                                        total,
                                        stage_label: "Đang tải GameVault.exe...".to_string(),
                                    };
                                }
                                DownloadStage::Verifying => {
                                    let prev_total = match &app.app_update_state {
                                        AppUpdateUiState::Downloading { total, downloaded, .. } => {
                                            (*downloaded, *total)
                                        }
                                        _ => (rel_for_ui.asset_size, Some(rel_for_ui.asset_size)),
                                    };
                                    app.app_update_state = AppUpdateUiState::Downloading {
                                        release: rel_for_ui,
                                        downloaded: prev_total.0,
                                        total: prev_total.1,
                                        stage_label: "Đang xác thực SHA-256 & chữ ký PE...".to_string(),
                                    };
                                }
                                DownloadStage::Extracting => {
                                    app.app_update_state = AppUpdateUiState::Downloading {
                                        release: rel_for_ui,
                                        downloaded: 0,
                                        total: None,
                                        stage_label: "Đang giải nén GameVault.exe...".to_string(),
                                    };
                                }
                            }
                            cx.notify();
                        });
                    }
                    Err(outcome) => {
                        let rel_done = release.clone();
                        let _ = this.update_in(cx, |app, window, cx| match outcome {
                            Ok(staged_exe_path) => {
                                app.app_update_state = AppUpdateUiState::Installing {
                                    release: rel_done.clone(),
                                };
                                app.data.skipped_app_version = None;
                                app.persist();
                                // Hide main window (removes Taskbar icon immediately) and synchronously
                                // remove the System Tray icon BEFORE launching the deferred swap helper.
                                app.force_quit = true;
                                if let Some(tray) = app.tray_controller.as_ref() {
                                    tray.hide_main_window();
                                }
                                app.tray_controller = None;
                                cx.notify();

                                match app_updater::apply_update_and_relaunch(&staged_exe_path) {
                                    Ok(()) => {
                                        cx.quit();
                                        // Safety net: ensure process exits cleanly so the detached
                                        // updater helper can swap GameVault.exe without delay.
                                        std::thread::spawn(|| {
                                            std::thread::sleep(std::time::Duration::from_millis(350));
                                            std::process::exit(0);
                                        });
                                    }
                                    Err(err) => {
                                        app.force_quit = false;
                                        app.init_system_tray(window, cx);
                                        if let Some(tray) = app.tray_controller.as_ref() {
                                            tray.restore_main_window();
                                        }
                                        let msg = err.to_string();
                                        app.app_update_state = AppUpdateUiState::Error {
                                            message: msg.clone(),
                                            release: Some(rel_done),
                                        };
                                        window.push_notification(
                                            Notification::error(format!(
                                                "Cài đặt cập nhật thất bại: {msg}"
                                            )),
                                            cx,
                                        );
                                        cx.notify();
                                    }
                                }
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                app.app_update_state = AppUpdateUiState::Error {
                                    message: msg.clone(),
                                    release: Some(rel_done),
                                };
                                window.push_notification(
                                    Notification::error(format!(
                                        "Tải bản cập nhật thất bại: {msg}"
                                    )),
                                    cx,
                                );
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    // ── Việt Hóa Tech Lab, Unity Auto-Translator, AI/Sub Translator & Patch Rollback ──

    pub fn open_viethoa_tech_for_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = ActiveTab::VietHoa;
        self.viethoa_sub_tab = crate::ui::VietHoaSubTab::TechLab;
        self.viethoa_tech_selected_game_id = Some(game_id.clone());
        self.refresh_patches_for_game(&game_id);

        if self.viethoa_tech_report.is_none() && !self.is_scanning_viethoa_tech {
            self.scan_library_viethoa_tech(window, cx);
        } else {
            self.analyze_single_game_tech(game_id, window, cx);
        }
        cx.notify();
    }

    pub fn scan_library_viethoa_tech(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_scanning_viethoa_tech {
            return;
        }
        if self.data.games.is_empty() {
            window.push_notification(
                Notification::warning("Chưa có game nào trong thư viện để phân tích công nghệ"),
                cx,
            );
            return;
        }

        self.is_scanning_viethoa_tech = true;
        self.viethoa_sub_tab = crate::ui::VietHoaSubTab::TechLab;
        cx.notify();

        let games_snapshot = self.data.games.clone();
        cx.spawn_in(window, async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { crate::viethoa_tech::scan_library_tech(&games_snapshot) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_scanning_viethoa_tech = false;
                for p in &report.profiles {
                    app.viethoa_tech_cache.insert(p.game_id.clone(), p.clone());
                }
                let picked_id = app
                    .viethoa_tech_selected_game_id
                    .clone()
                    .filter(|gid| app.viethoa_tech_cache.contains_key(gid))
                    .or_else(|| report.profiles.first().map(|p| p.game_id.clone()));

                let summary = format!(
                    "Đã phân tích {} game: {} tự dịch trực tiếp, {} Unity Auto-VH, {} cần tool ngoài",
                    report.scanned_games,
                    report.direct_count,
                    report.auto_translate_count,
                    report.tool_required_count
                );
                app.viethoa_tech_report = Some(report);
                if let Some(gid) = picked_id {
                    app.select_viethoa_tech_game(gid, cx);
                }
                app.show_toast(crate::ui::ToastTone::Success, summary, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn analyze_single_game_tech(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let prof = cx
                .background_executor()
                .spawn(async move { crate::viethoa_tech::analyze_game_tech(&game) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let gid = prof.game_id.clone();
                app.viethoa_tech_cache.insert(gid.clone(), prof.clone());
                if let Some(rep) = &mut app.viethoa_tech_report {
                    if let Some(slot) = rep.profiles.iter_mut().find(|p| p.game_id == gid) {
                        *slot = prof.clone();
                    } else {
                        rep.profiles.push(prof.clone());
                        rep.scanned_games = rep.profiles.len();
                    }
                    rep.direct_count = rep
                        .profiles
                        .iter()
                        .filter(|p| {
                            p.feasibility == crate::viethoa_tech::FeasibilityLevel::DirectTranslatable
                        })
                        .count();
                    rep.auto_translate_count = rep
                        .profiles
                        .iter()
                        .filter(|p| {
                            p.feasibility == crate::viethoa_tech::FeasibilityLevel::AutoTranslateReady
                        })
                        .count();
                    rep.tool_required_count = rep
                        .profiles
                        .iter()
                        .filter(|p| {
                            p.feasibility == crate::viethoa_tech::FeasibilityLevel::ToolRequired
                        })
                        .count();
                    rep.protected_count = rep
                        .profiles
                        .iter()
                        .filter(|p| {
                            p.feasibility == crate::viethoa_tech::FeasibilityLevel::ProtectedOrHard
                        })
                        .count();
                }
                app.select_viethoa_tech_game(gid, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_viethoa_tech_game(&mut self, game_id: String, cx: &mut Context<Self>) {
        self.viethoa_tech_selected_game_id = Some(game_id.clone());
        self.web_prompt_session = None;
        self.viethoa_selected_files.clear();
        if let Some(prof) = self.viethoa_tech_cache.get(&game_id) {
            if let Some(first_file) = prof.translatable_files.first() {
                self.viethoa_selected_files.insert(first_file.path.clone());
            }
        }
        self.refresh_patches_for_game(&game_id);
        cx.notify();
    }

    fn refresh_patches_for_game(&mut self, game_id: &str) {
        let list = crate::viethoa_patch::list_game_patches(game_id);
        if list.is_empty() {
            self.viethoa_managed_patch_game_ids.remove(game_id);
        } else {
            self.viethoa_managed_patch_game_ids
                .insert(game_id.to_string());
        }
        self.viethoa_game_patches.insert(game_id.to_string(), list);
    }

    pub fn install_unity_autotranslator_for_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_installing_unity_auto {
            return;
        }
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        let Some(prof) = self.viethoa_tech_cache.get(&game_id).cloned() else {
            return;
        };

        self.is_installing_unity_auto = true;
        self.unity_auto_status = Some("Đang chuẩn bị cài BepInEx + XUnity.AutoTranslator...".into());
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let endpoint = self.unity_auto_endpoint;
        let source_lang = self.data.viethoa_ai_config.source_lang.clone();
        let bridge_port = self.data.viethoa_ai_config.bridge_port;

        let (tx, rx) = std::sync::mpsc::channel::<
            Result<String, Result<crate::viethoa_patch::InstalledPatchRecord, String>>,
        >();
        let rx = Arc::new(Mutex::new(rx));

        let tx_prog = tx.clone();
        cx.background_executor()
            .spawn(async move {
                let res = rt.block_on(crate::viethoa_unity::install_unity_autotranslator(
                    &client,
                    &game,
                    &prof,
                    endpoint,
                    &source_lang,
                    bridge_port,
                    move |msg| {
                        let _ = tx_prog.send(Ok(msg));
                    },
                ));
                let _ = tx.send(Err(res.map_err(|e| e.to_string())));
            })
            .detach();

        let gid_done = game_id;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_c = rx.clone();
                let msg = cx
                    .background_executor()
                    .spawn(async move { rx_c.lock().ok()?.recv().ok() })
                    .await;
                let Some(item) = msg else {
                    break;
                };
                match item {
                    Ok(status) => {
                        let _ = this.update(cx, |app, cx| {
                            app.unity_auto_status = Some(status);
                            cx.notify();
                        });
                    }
                    Err(outcome) => {
                        let gid_c = gid_done.clone();
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.is_installing_unity_auto = false;
                            match outcome {
                                Ok(rec) => {
                                    app.unity_auto_status = Some(format!(
                                        "Đã cài thành công ({} file) — có thể gỡ sạch 1-click ở mục Quản lý Patch!",
                                        rec.total_touched()
                                    ));
                                    app.refresh_patches_for_game(&gid_c);
                                    app.mark_game_as_viethoa_silent(&gid_c);
                                    app.analyze_single_game_tech(gid_c, window, cx);
                                    window.push_notification(
                                        Notification::success(
                                            "Đã cài đặt Unity Auto-Translator (BepInEx + XUnity) thành công!",
                                        ),
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    app.unity_auto_status = Some(format!("Lỗi: {err}"));
                                    window.push_notification(
                                        Notification::error(format!(
                                            "Cài Unity Auto-Translator thất bại: {err}"
                                        )),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn update_unity_autotranslator_config_for_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id) else {
            return;
        };
        let has_tmp = self
            .viethoa_tech_cache
            .get(&game_id)
            .map(|p| p.has_textmeshpro)
            .unwrap_or(false);
        match crate::viethoa_unity::update_xunity_config(
            &game.path,
            self.unity_auto_endpoint,
            &self.data.viethoa_ai_config.source_lang,
            self.data.viethoa_ai_config.bridge_port,
            has_tmp,
        ) {
            Ok(p) => {
                window.push_notification(
                    Notification::success(format!(
                        "Đã cập nhật cấu hình {} tại {}",
                        self.unity_auto_endpoint.label(),
                        p.display()
                    )),
                    cx,
                );
            }
            Err(e) => {
                window.push_notification(
                    Notification::error(format!("Lỗi cập nhật config XUnity: {e}")),
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub fn run_direct_translation_for_game(
        &mut self,
        game_id: String,
        max_entries_limit: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_translating_files {
            return;
        }
        self.capture_ai_inputs_into_config(cx);

        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        let Some(prof) = self.viethoa_tech_cache.get(&game_id) else {
            return;
        };

        let files: Vec<(PathBuf, crate::viethoa_tech::TranslatableFormat)> = prof
            .translatable_files
            .iter()
            .filter(|f| self.viethoa_selected_files.contains(&f.path))
            .map(|f| (f.path.clone(), f.format))
            .collect();

        if files.is_empty() {
            window.push_notification(
                Notification::warning("Hãy chọn ít nhất 1 file văn bản để dịch."),
                cx,
            );
            return;
        }

        self.is_translating_files = true;
        self.translation_progress = Some((0, 1, "Đang trích xuất chuỗi văn bản...".to_string()));
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let cfg = self.data.viethoa_ai_config.clone();

        let (tx, rx) = std::sync::mpsc::channel::<
            Result<
                (usize, usize, String),
                Result<crate::viethoa_translator::FileTranslationSummary, String>,
            >,
        >();
        let rx = Arc::new(Mutex::new(rx));

        let tx_prog = tx.clone();
        cx.background_executor()
            .spawn(async move {
                let res = rt.block_on(crate::viethoa_translator::translate_game_files(
                    &client,
                    &cfg,
                    &game,
                    &files,
                    max_entries_limit,
                    move |done, total, msg| {
                        let _ = tx_prog.send(Ok((done, total, msg)));
                    },
                ));
                let _ = tx.send(Err(res.map_err(|e| e.to_string())));
            })
            .detach();

        let gid_done = game_id;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let rx_c = rx.clone();
                let msg = cx
                    .background_executor()
                    .spawn(async move { rx_c.lock().ok()?.recv().ok() })
                    .await;
                let Some(item) = msg else {
                    break;
                };
                match item {
                    Ok((done, total, label)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.translation_progress = Some((done, total, label));
                            cx.notify();
                        });
                    }
                    Err(outcome) => {
                        let gid_c = gid_done.clone();
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.is_translating_files = false;
                            app.translation_progress = None;
                            match outcome {
                                Ok(summary) => {
                                    let note = format!(
                                        "Đã dịch xong {} câu ({} file) và tự sao lưu bản gốc để Rollback!",
                                        summary.entries_translated, summary.files_processed
                                    );
                                    app.last_translation_summary = Some(summary);
                                    app.refresh_patches_for_game(&gid_c);
                                    app.mark_game_as_viethoa_silent(&gid_c);
                                    window.push_notification(Notification::success(note), cx);
                                }
                                Err(err) => {
                                    window.push_notification(
                                        Notification::error(format!("Dịch file thất bại: {err}")),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn pick_and_translate_standalone_file(
        &mut self,
        max_entries_limit: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_translating_files {
            return;
        }
        self.capture_ai_inputs_into_config(cx);

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let cfg = self.data.viethoa_ai_config.clone();

        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("Chọn file ngôn ngữ game để dịch (.locres, .json, .csv, .po, .srt, .rpy, .xml, .ini)")
                        .add_filter(
                            "Game Localization",
                            &["locres", "json", "csv", "po", "srt", "rpy", "xml", "ini", "properties"],
                        )
                        .pick_file()
                })
                .await;

            let Some(file_path) = picked else {
                return;
            };

            let _ = this.update(cx, |app, cx| {
                app.is_translating_files = true;
                app.translation_progress = Some((0, 1, "Đang đọc file...".to_string()));
                cx.notify();
            });

            let (tx, rx) = std::sync::mpsc::channel::<
                Result<
                    (usize, usize, String),
                    Result<crate::viethoa_translator::FileTranslationSummary, String>,
                >,
            >();
            let rx = Arc::new(Mutex::new(rx));
            let tx_prog = tx.clone();

            cx.background_executor()
                .spawn(async move {
                    let res = rt.block_on(crate::viethoa_translator::translate_standalone_file(
                        &client,
                        &cfg,
                        &file_path,
                        max_entries_limit,
                        move |done, total, msg| {
                            let _ = tx_prog.send(Ok((done, total, msg)));
                        },
                    ));
                    let _ = tx.send(Err(res.map_err(|e| e.to_string())));
                })
                .detach();

            loop {
                let rx_c = rx.clone();
                let msg = cx
                    .background_executor()
                    .spawn(async move { rx_c.lock().ok()?.recv().ok() })
                    .await;
                let Some(item) = msg else {
                    break;
                };
                match item {
                    Ok((done, total, label)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.translation_progress = Some((done, total, label));
                            cx.notify();
                        });
                    }
                    Err(outcome) => {
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.is_translating_files = false;
                            app.translation_progress = None;
                            match outcome {
                                Ok(summary) => {
                                    let out_note = summary
                                        .output_path_note
                                        .clone()
                                        .unwrap_or_default();
                                    let msg = format!(
                                        "Đã dịch {} câu và xuất ra: {out_note}",
                                        summary.entries_translated
                                    );
                                    app.last_translation_summary = Some(summary);
                                    window.push_notification(Notification::success(msg), cx);
                                }
                                Err(err) => {
                                    window.push_notification(
                                        Notification::error(format!("Dịch file rời thất bại: {err}")),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn generate_web_prompt_for_selected_file(
        &mut self,
        game_id: String,
        start_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.capture_ai_inputs_into_config(cx);
        let game = self.data.games.iter().find(|g| g.id == game_id);
        let Some(prof) = self.viethoa_tech_cache.get(&game_id) else {
            return;
        };
        let Some(file_info) = prof
            .translatable_files
            .iter()
            .find(|f| self.viethoa_selected_files.contains(&f.path))
        else {
            window.push_notification(
                Notification::warning("Hãy chọn ít nhất 1 file văn bản để tạo gói Web Chat."),
                cx,
            );
            return;
        };

        let batch = self.data.viethoa_ai_config.batch_size.clamp(10, 50);
        match crate::viethoa_translator::create_web_prompt_session(
            &file_info.path,
            file_info.format,
            game,
            &self.data.viethoa_ai_config,
            start_idx,
            batch,
        ) {
            Ok(sess) => {
                let prompt = sess.prompt_text.clone();
                self.web_prompt_session = Some(sess);
                self.copy_text(
                    &prompt,
                    "Prompt JSON (dán vào ChatGPT / Claude / Gemini Web)",
                    window,
                    cx,
                );
                cx.notify();
            }
            Err(e) => {
                window.push_notification(Notification::error(e.to_string()), cx);
            }
        }
    }

    pub fn apply_web_prompt_from_clipboard_or_input(
        &mut self,
        from_clipboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sess) = self.web_prompt_session.clone() else {
            return;
        };
        let raw = if from_clipboard {
            cx.read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default()
        } else {
            self.web_prompt_response_input.read(cx).value().to_string()
        };
        if raw.trim().is_empty() {
            window.push_notification(
                Notification::warning(if from_clipboard {
                    "Clipboard đang trống — hãy copy JSON kết quả từ Web AI trước."
                } else {
                    "Hãy dán JSON kết quả từ Web AI vào ô nhập."
                }),
                cx,
            );
            return;
        }

        match crate::viethoa_translator::apply_web_prompt_response(&sess, &raw) {
            Ok(summary) => {
                if let Some(ref gid) = sess.game_id {
                    self.refresh_patches_for_game(gid);
                    self.mark_game_as_viethoa_silent(gid);
                }
                let msg = format!(
                    "Đã áp dụng {} câu dịch từ Web Chat (có sao lưu bản gốc)!",
                    summary.entries_translated
                );
                self.last_translation_summary = Some(summary);
                self.web_prompt_response_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                window.push_notification(Notification::success(msg), cx);
            }
            Err(e) => {
                window.push_notification(
                    Notification::error(format!("Không thể áp dụng kết quả Web Chat: {e}")),
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub fn apply_font_fix_for_game(
        &mut self,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        let Some(prof) = self.viethoa_tech_cache.get(&game_id) else {
            return;
        };
        match crate::viethoa_translator::apply_vietnamese_font_fix(&game, prof.engine) {
            Ok(rec) => {
                self.refresh_patches_for_game(&game_id);
                window.push_notification(
                    Notification::success(format!(
                        "Đã vá Font Tiếng Việt thành công ({} file, hỗ trợ Rollback 1-click)!",
                        rec.total_touched()
                    )),
                    cx,
                );
            }
            Err(e) => {
                window.push_notification(Notification::error(e.to_string()), cx);
            }
        }
        cx.notify();
    }

    pub fn pick_and_install_patch_for_game(
        &mut self,
        game_id: String,
        pick_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.data.games.iter().find(|g| g.id == game_id).cloned() else {
            return;
        };
        let prof = self.viethoa_tech_cache.get(&game_id).cloned();

        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    if pick_folder {
                        rfd::FileDialog::new()
                            .set_title("Chọn thư mục chứa Patch Việt hóa")
                            .pick_folder()
                    } else {
                        rfd::FileDialog::new()
                            .set_title("Chọn file Patch Việt hóa (.zip, .pak, .utoc, .ucas)")
                            .add_filter("Patch Việt hóa", &["zip", "pak", "utoc", "ucas"])
                            .pick_file()
                    }
                })
                .await;

            let Some(src_path) = picked else {
                return;
            };

            let gid_c = game.id.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::viethoa_patch::install_patch_source(&game, prof.as_ref(), &src_path)
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                match res {
                    Ok(rec) => {
                        app.refresh_patches_for_game(&gid_c);
                        app.mark_game_as_viethoa_silent(&gid_c);
                        app.analyze_single_game_tech(gid_c, window, cx);
                        window.push_notification(
                            Notification::success(format!(
                                "Đã cài '{}' ({} file mới, {} file gốc đã sao lưu)!",
                                rec.label,
                                rec.added_files.len(),
                                rec.overwritten_files.len()
                            )),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("Cài Patch thất bại: {e}")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn rollback_viethoa_patch(
        &mut self,
        game_id: String,
        patch_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::viethoa_patch::rollback_patch(&game_id, &patch_id) {
            Ok(msg) => {
                self.refresh_patches_for_game(&game_id);
                self.analyze_single_game_tech(game_id, window, cx);
                window.push_notification(Notification::success(msg), cx);
            }
            Err(e) => {
                window.push_notification(
                    Notification::error(format!("Gỡ patch / khôi phục thất bại: {e}")),
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn mark_game_as_viethoa_silent(&mut self, game_id: &str) {
        if let Some(game) = self.data.games.iter_mut().find(|g| g.id == game_id) {
            let has_tag = game.tags.iter().any(|t| {
                let lc = t.trim().to_lowercase();
                lc.contains("việt hóa") || lc.contains("viet hoa")
            });
            if !has_tag {
                game.tags.push("Việt hóa".to_string());
                self.persist();
            }
        }
    }

    // ── AI & Subscription CLI Hub Actions ───────────────────────────────────

    pub fn scan_installed_sub_clis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ov_pair = (
            self.data.viethoa_ai_config.provider,
            self.ai_cli_path_input.read(cx).value().to_string(),
        );
        cx.spawn_in(window, async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    crate::viethoa_ai::detect_installed_sub_clis(Some((ov_pair.0, &ov_pair.1)))
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let ready = list.iter().filter(|s| s.installed).count();
                app.detected_sub_clis = list;
                app.show_toast(
                    crate::ui::ToastTone::Info,
                    format!(
                        "Đã kiểm tra tài khoản AI trên máy: {ready}/{} công cụ sẵn sàng",
                        app.detected_sub_clis.len()
                    ),
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_viethoa_ai_provider(
        &mut self,
        provider: crate::models::AiProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.capture_ai_inputs_into_config(cx);
        let prev = self.data.viethoa_ai_config.provider;
        self.data.viethoa_ai_config.provider = provider;

        // Fill smart defaults for endpoint & model when switching providers
        let def_ep = provider.default_endpoint();
        if !def_ep.is_empty()
            && (self.data.viethoa_ai_config.endpoint_url.trim().is_empty()
                || self.data.viethoa_ai_config.endpoint_url.trim() == prev.default_endpoint())
        {
            self.data.viethoa_ai_config.endpoint_url = def_ep.to_string();
            self.ai_endpoint_input
                .update(cx, |s, cx| s.set_value(def_ep, window, cx));
        }

        let def_model = provider.default_model();
        if self.data.viethoa_ai_config.model.trim().is_empty()
            || self.data.viethoa_ai_config.model.trim() == prev.default_model()
        {
            self.data.viethoa_ai_config.model = def_model.to_string();
            self.ai_model_input
                .update(cx, |s, cx| s.set_value(def_model, window, cx));
        }

        self.sync_ai_bridge_config();
        self.persist();
        cx.notify();
    }

    fn capture_ai_inputs_into_config(&mut self, cx: &Context<Self>) {
        self.data.viethoa_ai_config.model = self.ai_model_input.read(cx).value().trim().to_string();
        self.data.viethoa_ai_config.endpoint_url =
            self.ai_endpoint_input.read(cx).value().trim().to_string();
        self.data.viethoa_ai_config.api_key =
            self.ai_api_key_input.read(cx).value().trim().to_string();
        self.data.viethoa_ai_config.cli_path_override =
            self.ai_cli_path_input.read(cx).value().trim().to_string();
        self.data.viethoa_ai_config.glossary = self
            .ai_glossary_input
            .read(cx)
            .value()
            .replace(';', "\n")
            .trim()
            .to_string();
        if let Ok(port) = self.ai_bridge_port_input.read(cx).value().trim().parse::<u16>() {
            if port >= 1024 {
                self.data.viethoa_ai_config.bridge_port = port;
            }
        }
    }

    pub fn save_viethoa_ai_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capture_ai_inputs_into_config(cx);
        self.sync_ai_bridge_config();
        self.persist();
        window.push_notification(
            Notification::success(format!(
                "Đã lưu cấu hình AI ({})",
                self.data.viethoa_ai_config.provider.label()
            )),
            cx,
        );
        cx.notify();
    }

    pub fn sync_ai_bridge_config(&self) {
        if let Some(ref handle) = self.ai_bridge_handle {
            handle.update_config(self.data.viethoa_ai_config.clone());
        }
    }

    pub fn launch_sub_cli_login(
        &mut self,
        provider: crate::models::AiProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::viethoa_ai::launch_sub_cli_login_terminal(provider) {
            Ok(()) => {
                window.push_notification(
                    Notification::info(
                        "Đã mở cửa sổ PowerShell đăng nhập tài khoản Sub — hoàn tất xong hãy bấm 'Quét công cụ Sub'.",
                    ),
                    cx,
                );
            }
            Err(e) => {
                window.push_notification(Notification::error(e.to_string()), cx);
            }
        }
    }

    pub fn test_viethoa_ai_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_testing_ai {
            return;
        }
        self.capture_ai_inputs_into_config(cx);
        self.sync_ai_bridge_config();
        self.persist();

        self.is_testing_ai = true;
        self.ai_test_output = None;
        cx.notify();

        let client = self.http_client.clone();
        let rt = self.runtime.clone();
        let cfg = self.data.viethoa_ai_config.clone();
        let sample = self.ai_test_sample_input.read(cx).value().to_string();

        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(crate::viethoa_ai::test_provider_connection(
                        &client, &cfg, &sample,
                    ))
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_testing_ai = false;
                match res {
                    Ok(translated) => {
                        app.ai_test_output = Some(Ok(translated));
                        window.push_notification(
                            Notification::success("Kết nối & dịch thử thành công!"),
                            cx,
                        );
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        app.ai_test_output = Some(Err(msg.clone()));
                        window.push_notification(
                            Notification::error(format!("Test dịch thất bại: {msg}")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_viethoa_ai_bridge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut handle) = self.ai_bridge_handle.take() {
            handle.stop();
            window.push_notification(
                Notification::info("Đã tắt GameVault Local AI Translation Bridge"),
                cx,
            );
            cx.notify();
            return;
        }

        self.capture_ai_inputs_into_config(cx);
        self.persist();
        let cfg = self.data.viethoa_ai_config.clone();
        match crate::viethoa_ai::LocalBridgeHandle::start(
            &self.runtime,
            self.http_client.clone(),
            cfg,
        ) {
            Ok(handle) => {
                let url = handle.endpoint_url();
                self.ai_bridge_handle = Some(handle);
                window.push_notification(
                    Notification::success(format!("Đã bật Local AI Bridge tại {url}")),
                    cx,
                );
            }
            Err(e) => {
                window.push_notification(
                    Notification::error(format!("Không thể bật Local AI Bridge: {e}")),
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub fn clear_viethoa_ai_bridge_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref handle) = self.ai_bridge_handle {
            handle.clear_cache();
            window.push_notification(
                Notification::info("Đã xóa bộ nhớ đệm (cache) của Local AI Bridge"),
                cx,
            );
        }
        cx.notify();
    }
}
