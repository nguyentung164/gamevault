//! Debug-only automated UI screenshot tour runner (`GAMEVAULT_SHOT_TOUR=<output_dir>`).
//! Never compiled into release binaries (`#[cfg(debug_assertions)]`).

use crate::app_updater::AppReleaseInfo;
use crate::models::ViewMode;
use crate::ui::{
    ActiveTab, AppUpdateUiState, FeedSubTab, GameVaultApp, InspectorTab, SettingsSection,
    UpdatesSubTab, VietHoaSubTab,
};
use crate::ui_uninstaller::UninstallModalState;
use gpui_kit::{Context, Window};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub fn is_shot_tour_active() -> bool {
    std::env::var("GAMEVAULT_SHOT_TOUR")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

fn log_line(out_dir: &PathBuf, msg: &str) {
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_dir.join("tour.log"))
    {
        let _ = writeln!(f, "{msg}");
    }
}

async fn run_capture_bg(
    cx: &gpui_kit::AsyncWindowContext,
    script_path: String,
    out_dir: PathBuf,
    pid: u32,
    file_name: &'static str,
) {
    let out_file = out_dir.join(file_name);
    let out_dir_log = out_dir.clone();
    let res = cx
        .background_executor()
        .spawn(async move {
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                &script_path,
                "-TargetPid",
                &pid.to_string(),
                "-OutFile",
                &out_file.to_string_lossy(),
            ]);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            cmd.output()
        })
        .await;

    match res {
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            log_line(
                &out_dir_log,
                &format!("capture {file_name}: status={} err={err}", out.status),
            );
        }
        Err(e) => {
            log_line(&out_dir_log, &format!("capture {file_name}: spawn err={e}"));
        }
    }
}

pub fn maybe_start_shot_tour(
    app: &mut GameVaultApp,
    window: &mut Window,
    cx: &mut Context<GameVaultApp>,
) {
    let Ok(out_dir_str) = std::env::var("GAMEVAULT_SHOT_TOUR") else {
        return;
    };
    if out_dir_str.trim().is_empty() {
        return;
    }
    let script_path = std::env::var("GAMEVAULT_SHOT_SCRIPT").unwrap_or_default();
    if script_path.trim().is_empty() {
        return;
    }

    let out_dir = PathBuf::from(out_dir_str);
    let _ = std::fs::create_dir_all(&out_dir);
    let pid = std::process::id();
    let orig_view_mode = app.data.view_mode;
    let mut override_changed = false;
    if let Ok(theme_override) = std::env::var("GAMEVAULT_SHOT_THEME") {
        let preset_opt = match theme_override.trim().to_ascii_lowercase().as_str() {
            "obsidian" | "dark" => Some(crate::models::ThemePreset::DefaultDark),
            "porcelain" | "light" => Some(crate::models::ThemePreset::DefaultLight),
            _ => None,
        };
        if let Some(preset) = preset_opt {
            app.data.theme_preset = preset;
            app.data.dark_mode = preset.is_dark();
            app.data.studio_accent = crate::models::StudioAccent::Emerald;
            override_changed = true;
        }
    }
    if let Ok(font_override) = std::env::var("GAMEVAULT_SHOT_FONT") {
        let font_opt = match font_override.trim().to_ascii_lowercase().as_str() {
            "jakarta" | "plusjakartasans" | "studio" => Some(crate::models::UiFont::PlusJakartaSans),
            "inter" => Some(crate::models::UiFont::Inter),
            "system" | "segoe" => Some(crate::models::UiFont::System),
            _ => None,
        };
        if let Some(font) = font_opt {
            app.data.ui_font = font;
            override_changed = true;
        }
    }
    if override_changed {
        crate::themes::apply_theme_preset(
            app.data.theme_preset,
            app.data.studio_accent,
            app.data.ui_font,
            app.data.ui_font_size_px,
            Some(window),
            cx,
        );
    }
    log_line(&out_dir, &format!("starting shot tour pid={pid}"));

    cx.spawn_in(window, async move |this, cx| {
        // Give GPUI plenty of time to create, map, and present the DirectComposition window
        cx.background_executor()
            .timer(Duration::from_millis(1800))
            .await;

        let logo_preview_only = std::env::var("GAMEVAULT_SHOT_LOGO_PREVIEW")
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
        let update_preview_only = !logo_preview_only
            && std::env::var("GAMEVAULT_SHOT_UPDATE_PREVIEW")
                .map(|v| v.trim() == "1")
                .unwrap_or(false);
        let extra_only = !logo_preview_only
            && std::env::var("GAMEVAULT_SHOT_EXTRA_ONLY")
                .map(|v| v.trim() == "1")
                .unwrap_or(false);
        let include_extra = !logo_preview_only
            && !update_preview_only
            && (extra_only
                || std::env::var("GAMEVAULT_SHOT_EXTRA")
                    .map(|v| v.trim() == "1")
                    .unwrap_or(false));

        if logo_preview_only {
            let _ = this.update(cx, |app, cx| {
                app.active_tab = ActiveTab::Dashboard;
                app.sidebar_collapsed_override = Some(false);
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(550)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "logo_01_dashboard.png").await;

            let _ = this.update(cx, |app, cx| {
                app.sidebar_collapsed_override = Some(true);
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "logo_02_compact_rail.png").await;

            let _ = this.update(cx, |app, cx| {
                app.sidebar_collapsed_override = Some(false);
                app.active_tab = ActiveTab::Settings;
                app.settings_section = SettingsSection::About;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "logo_03_about.png").await;
        }

        if update_preview_only {
            let demo_release = AppReleaseInfo {
                version: "1.4.0".to_string(),
                tag_name: "v1.4.0".to_string(),
                name: "GameVault v1.4.0".to_string(),
                notes: "## Có gì mới\n- Giao diện FM27 Studio không viền (Studio Obsidian & Studio Porcelain + 4 màu nhấn)\n- Bộ font tích hợp Plus Jakarta Sans + Inter + JetBrains Mono chuẩn tiếng Việt\n- Cải thiện Bác sĩ Thư viện & Deep Uninstaller quét tàn dư Registry / AppData\n\n## Sửa lỗi\n- Sửa chặn phím tắt nền khi đang mở hộp thoại\n- Tối ưu hiển thị phiên bản trên tab Có bản mới & Cần đối chiếu"
                    .to_string(),
                html_url: crate::app_updater::RELEASES_PAGE_URL.to_string(),
                published_at: Some(chrono::Utc::now()),
                asset_name: "GameVault.exe".to_string(),
                download_url: "https://github.com/nguyentung164/gamevault/releases/latest/download/GameVault.exe"
                    .to_string(),
                asset_size: 19_415_040,
                sha256_url: Some(
                    "https://github.com/nguyentung164/gamevault/releases/latest/download/GameVault.exe.sha256"
                        .to_string(),
                ),
                is_zip: false,
            };

            // 1. Settings -> Cập nhật app (with Available release + Titlebar pill)
            let rel1 = demo_release.clone();
            let _ = this.update_in(cx, |app, window, cx| {
                app.close_overlays(window, cx);
                app.active_tab = ActiveTab::Settings;
                app.settings_section = SettingsSection::Updates;
                app.app_update_state = AppUpdateUiState::Available(rel1);
                app.app_update_modal_open = false;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(550)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "upd_01_settings.png").await;

            // 2. App Update Modal (Available + Changelog + 1-click install)
            let _ = this.update(cx, |app, cx| {
                app.active_tab = ActiveTab::Dashboard;
                app.app_update_modal_open = true;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(500)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "upd_02_modal_available.png").await;

            // 3. App Update Modal (Downloading live progress + SHA-256)
            let rel2 = demo_release.clone();
            let _ = this.update(cx, |app, cx| {
                app.app_update_state = AppUpdateUiState::Downloading {
                    release: rel2,
                    downloaded: 13_202_227,
                    total: Some(19_415_040),
                    stage_label: "Đang tải GameVault.exe từ GitHub Releases...".to_string(),
                };
                app.app_update_modal_open = true;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(500)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "upd_03_modal_downloading.png").await;
        }

        if !extra_only && !update_preview_only && !logo_preview_only {
        // 1. Dashboard
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Dashboard;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(650)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "01_dashboard.png").await;

        // 2. Library List + Inspector (Overview)
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Library;
            app.data.view_mode = ViewMode::List;
            app.inspector_open = true;
            app.inspector_tab = InspectorTab::Overview;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(650)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "02_library_list.png").await;

        // 3. Library Grid + Inspector (Fix & Patch tab)
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Library;
            app.data.view_mode = ViewMode::Grid;
            app.inspector_open = true;
            app.inspector_tab = InspectorTab::PatchNotes;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(650)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "03_library_grid.png").await;

        // 4. Library Table (Full Width)
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Library;
            app.data.view_mode = ViewMode::Table;
            app.inspector_open = false;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(650)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "04_library_table.png").await;

        // 5. Updates tab
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Updates;
            app.data.view_mode = ViewMode::List;
            app.inspector_open = true;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "05_updates.png").await;

        // 6. History / Release Radar
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::History;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "06_history_feed.png").await;

        // 7. VietHoa - Search
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::VietHoa;
            app.viethoa_sub_tab = VietHoaSubTab::Search;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "07_viethoa_search.png").await;

        // 8. VietHoa - Library Scan
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::VietHoa;
            app.viethoa_sub_tab = VietHoaSubTab::LibraryScan;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "08_viethoa_libscan.png").await;

        // 9. VietHoa - Tech Lab (run real local tech scan)
        let _ = this.update_in(cx, |app, window, cx| {
            app.active_tab = ActiveTab::VietHoa;
            app.viethoa_sub_tab = VietHoaSubTab::TechLab;
            app.viethoa_ai_drawer_open = false;
            if app.viethoa_tech_report.is_none() && !app.data.games.is_empty() {
                app.scan_library_viethoa_tech(window, cx);
            }
            cx.notify();
        });
        for _ in 0..20 {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let done = this
                .read_with(cx, |app, _| !app.is_scanning_viethoa_tech)
                .unwrap_or(true);
            if done {
                break;
            }
        }
        cx.background_executor().timer(Duration::from_millis(500)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "09_viethoa_techlab.png").await;

        // 10. VietHoa - Slide-over AI & Sub Drawer on top of Studio
        let _ = this.update_in(cx, |app, window, cx| {
            app.active_tab = ActiveTab::VietHoa;
            app.viethoa_sub_tab = VietHoaSubTab::TechLab;
            app.viethoa_ai_drawer_open = true;
            if app.detected_sub_clis.is_empty() {
                app.scan_installed_sub_clis(window, cx);
            }
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(1600)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "10_viethoa_ai_drawer.png").await;

        // 11. Cleaner (close drawer & clear transient toast)
        let _ = this.update(cx, |app, cx| {
            app.viethoa_ai_drawer_open = false;
            app.clear_toast(cx);
            app.active_tab = ActiveTab::Cleaner;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "11_cleaner.png").await;

        // 12. Folders
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Folders;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "12_folders.png").await;

        // 13. Sites
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Sites;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "13_sites.png").await;

        // 14. Settings
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Settings;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(550)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "14_settings.png").await;

        // 15. Dashboard with Studio Theme & Accent Popover open
        let _ = this.update(cx, |app, cx| {
            app.active_tab = ActiveTab::Dashboard;
            app.theme_menu_open = true;
            cx.notify();
        });
        cx.background_executor().timer(Duration::from_millis(450)).await;
        run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "15_theme_popover.png").await;
        }

        if include_extra {
            let sample_game_id: Option<String> = this
                .read_with(cx, |app, _| {
                    app.selected_game_id
                        .clone()
                        .or_else(|| app.data.games.first().map(|g| g.id.clone()))
                })
                .ok()
                .flatten();

            // 16. Command Palette (Ctrl+K)
            let _ = this.update_in(cx, |app, window, cx| {
                app.close_overlays(window, cx);
                app.active_tab = ActiveTab::Dashboard;
                app.open_command_palette(window, cx);
            });
            cx.background_executor().timer(Duration::from_millis(500)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "16_command_palette.png").await;

            // 17. Inspector Save & Move tab
            let _ = this.update_in(cx, |app, window, cx| {
                app.close_overlays(window, cx);
                app.active_tab = ActiveTab::Library;
                app.data.view_mode = ViewMode::List;
                app.inspector_open = true;
                app.inspector_tab = InspectorTab::SaveAndMove;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(550)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "17_inspector_save_move.png").await;

            // 18. Inspector Manage / History tab
            let _ = this.update(cx, |app, cx| {
                app.inspector_tab = InspectorTab::History;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "18_inspector_manage.png").await;

            // 19. Quick Version Edit popover
            if let Some(gid) = sample_game_id.clone() {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.open_quick_version_edit(gid, window, cx);
                });
                cx.background_executor().timer(Duration::from_millis(450)).await;
                run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "19_quick_version_popover.png").await;
            }

            // 20. Steam Picker & Custom Artwork modal
            if let Some(gid) = sample_game_id.clone() {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.close_overlays(window, cx);
                    app.open_steam_picker(gid, window, cx);
                });
                cx.background_executor().timer(Duration::from_millis(650)).await;
                run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "20_steam_picker_modal.png").await;
            }

            // 21. Deep Uninstaller review modal (100% read-only artifact scan)
            if let Some(gid) = sample_game_id.clone() {
                let _ = this.update_in(cx, |app, window, cx| {
                    app.close_overlays(window, cx);
                    app.open_deep_uninstall(gid, window, cx);
                });
                for _ in 0..24 {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    let ready = this
                        .read_with(cx, |app, _| {
                            matches!(app.uninstall_modal, Some(UninstallModalState::Review { .. }))
                        })
                        .unwrap_or(true);
                    if ready {
                        break;
                    }
                }
                cx.background_executor().timer(Duration::from_millis(450)).await;
                run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "21_deep_uninstaller_review.png").await;
            }

            // 22. Library with Filter Drawer + Bulk Select Bar
            let _ = this.update_in(cx, |app, window, cx| {
                app.close_overlays(window, cx);
                app.active_tab = ActiveTab::Library;
                app.data.view_mode = ViewMode::List;
                app.inspector_open = false;
                app.show_filter_drawer = true;
                app.bulk_select_mode = true;
                app.selected_bulk_ids.clear();
                for g in app.data.games.iter().take(2) {
                    app.selected_bulk_ids.insert(g.id.clone());
                }
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(500)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "22_library_bulk_filter.png").await;

            // 23. Library Table Columns Drawer
            let _ = this.update(cx, |app, cx| {
                app.show_filter_drawer = false;
                app.bulk_select_mode = false;
                app.selected_bulk_ids.clear();
                app.data.view_mode = ViewMode::Table;
                app.show_table_columns_drawer = true;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "23_library_table_cols.png").await;

            // 24. Updates -> NeedsReview sub-tab
            let _ = this.update(cx, |app, cx| {
                app.show_table_columns_drawer = false;
                app.active_tab = ActiveTab::Updates;
                app.updates_sub_tab = UpdatesSubTab::NeedsReview;
                app.data.view_mode = ViewMode::List;
                app.inspector_open = true;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "24_updates_needs_review.png").await;

            // 25. Feed -> LocalHistory sub-tab
            let _ = this.update(cx, |app, cx| {
                app.active_tab = ActiveTab::History;
                app.feed_sub_tab = FeedSubTab::LocalHistory;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "25_feed_history.png").await;

            // 26. Feed -> Wishlist sub-tab
            let _ = this.update(cx, |app, cx| {
                app.feed_sub_tab = FeedSubTab::Wishlist;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "26_feed_wishlist.png").await;

            // 27. Compact Sidebar Rail on Dashboard
            let _ = this.update(cx, |app, cx| {
                app.active_tab = ActiveTab::Dashboard;
                app.sidebar_collapsed_override = Some(true);
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "27_sidebar_compact.png").await;

            // 28. Settings -> Downloads & Host
            let _ = this.update(cx, |app, cx| {
                app.sidebar_collapsed_override = Some(false);
                app.active_tab = ActiveTab::Settings;
                app.settings_section = SettingsSection::Downloads;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "28_settings_downloads.png").await;

            // 29. Settings -> Scanning
            let _ = this.update(cx, |app, cx| {
                app.settings_section = SettingsSection::Scanning;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "29_settings_scanning.png").await;

            // 30. Settings -> Shortcuts
            let _ = this.update(cx, |app, cx| {
                app.settings_section = SettingsSection::Shortcuts;
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(450)).await;
            run_capture_bg(cx, script_path.clone(), out_dir.clone(), pid, "30_settings_shortcuts.png").await;
        }

        log_line(&out_dir, "shot tour finished cleanly");
        let _ = this.update(cx, |app, _cx| {
            app.data.view_mode = orig_view_mode;
            app.force_quit = true;
            app.tray_controller = None;
        });
        std::process::exit(0);
    })
    .detach();
}
