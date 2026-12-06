//! Debug-only automated UI screenshot tour runner (`GAMEVAULT_SHOT_TOUR=<output_dir>`).
//! Never compiled into release binaries (`#[cfg(debug_assertions)]`).

use crate::models::ViewMode;
use crate::ui::{ActiveTab, GameVaultApp, InspectorTab, VietHoaSubTab};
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
    log_line(&out_dir, &format!("starting shot tour pid={pid}"));

    cx.spawn_in(window, async move |this, cx| {
        // Give GPUI plenty of time to create, map, and present the DirectComposition window
        cx.background_executor()
            .timer(Duration::from_millis(1800))
            .await;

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
