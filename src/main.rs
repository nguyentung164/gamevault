#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analytics;
mod app_updater;
mod automation;
mod cleaner;
mod disk;
mod icons;
mod link_tools;
mod models;
mod move_game;
mod pcgw;
mod release_feed;
mod save_manager;
mod scanner;
mod scraper_engine;
#[cfg(debug_assertions)]
mod shot_tour;
mod steam_art;
mod steam_news;
mod storage;
mod store_updates;
mod themes;
mod tray;
mod ui;
mod ui_actions;
mod ui_dashboard;
mod ui_disk_usage;
mod ui_inspector_tabs;
mod ui_overlays;
mod ui_sections;
mod ui_uninstaller;
mod ui_viethoa;
mod ui_viethoa_lab;
mod uninstaller;
mod version;
mod viethoa;
mod viethoa_ai;
mod viethoa_patch;
mod viethoa_tech;
mod viethoa_translator;
mod viethoa_unity;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext as _, Bounds, KeyBinding, WindowBounds, WindowOptions, px, size,
};
use std::sync::Arc;

fn main() {
    // Enforce single live instance on Windows (skip during debug screenshot tour):
    // double-clicking the desktop/taskbar icon when minimized to System Tray wakes the existing window
    // instead of spawning a duplicate process that locks GameVault.exe during self-updates.
    let shot_tour_env = cfg!(debug_assertions) && std::env::var_os("GAMEVAULT_SHOT_TOUR").is_some();
    let _single_instance_guard = if shot_tour_env {
        None
    } else {
        match tray::SingleInstanceGuard::acquire_or_activate_existing() {
            Some(guard) => Some(guard),
            None => return,
        }
    };

    // Clean up any leftover `.exe.old` / `.exe.new` / cached files from a previous self-update.
    app_updater::cleanup_stale_files();

    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .build()
            .expect("failed to initialize Tokio runtime"),
    );

    let mut initial_data = storage::load_app_data();
    // Keep legacy dark_mode flag synchronized with theme_preset on upgrade
    if !initial_data.dark_mode && initial_data.theme_preset == models::ThemePreset::DefaultDark {
        initial_data.theme_preset = models::ThemePreset::DefaultLight;
    }
    let initial_preset = initial_data.theme_preset;
    let initial_accent = initial_data.studio_accent;
    let initial_font = initial_data.ui_font;
    let initial_font_size = models::clamp_ui_font_size(initial_data.ui_font_size_px);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            themes::register_bundled_fonts(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-f", ui::FocusSearch, None),
                KeyBinding::new("ctrl-k", ui::OpenCommandPalette, None),
                KeyBinding::new("escape", ui::CloseOverlay, None),
                KeyBinding::new("f5", ui::ScanFolders, None),
                KeyBinding::new("ctrl-u", ui::CheckUpdates, None),
                KeyBinding::new("up", ui::SelectPrevGame, Some("GameVault")),
                KeyBinding::new("down", ui::SelectNextGame, Some("GameVault")),
                KeyBinding::new("enter", ui::LaunchSelectedGame, Some("GameVault")),
            ]);

            themes::apply_theme_preset(
                initial_preset,
                initial_accent,
                initial_font,
                initial_font_size,
                None,
                cx,
            );

            let bounds = if cfg!(debug_assertions) && std::env::var_os("GAMEVAULT_SHOT_TOUR").is_some() {
                Bounds::centered(None, size(px(1440.), px(900.)), cx)
            } else {
                Bounds::centered(None, size(px(1320.), px(820.)), cx)
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(760.), px(540.))),
                ..TitleBar::window_options()
            };

            let rt = runtime.clone();
            let data = initial_data.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| ui::GameVaultApp::new(data, rt, window, cx))
            })
            .expect("failed to open GameVault window");
        });
}
