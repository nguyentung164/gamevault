//! Native Windows System Tray integration (pure Win32 FFI, zero extra dependencies).
//! Provides a persistent tray icon with left-click restore and a Vietnamese context menu:
//! - Mở GameVault
//! - Quét ổ đĩa ngay
//! - Kiểm tra bản cập nhật
//! - Thoát hoàn toàn

#![allow(dead_code)]

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Scan,
    CheckUpdates,
    Quit,
}

/// Owned handle to the Windows System Tray thread. Dropping it removes the tray icon cleanly.
pub struct TrayController {
    #[cfg(windows)]
    tray_hwnd: isize,
}

impl TrayController {
    /// Spawn the Windows System Tray icon and return a controller + event receiver channel.
    pub fn start() -> Option<(Self, mpsc::Receiver<TrayEvent>)> {
        #[cfg(windows)]
        {
            win32::start_tray()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Capture the main GameVault window HWND while it is visible so it can be restored reliably later.
    pub fn remember_main_window(&self) {
        #[cfg(windows)]
        win32::capture_main_window();
    }

    /// Hide the main GameVault window into the system tray.
    pub fn hide_main_window(&self) -> bool {
        #[cfg(windows)]
        {
            win32::hide_main_window()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Show and bring the main GameVault window to the foreground.
    pub fn restore_main_window(&self) {
        #[cfg(windows)]
        win32::restore_main_window();
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            win32::shutdown_tray(self.tray_hwnd);
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_APP_TRAY: u32 = 0x8000 + 42;
    const WM_LBUTTONUP: isize = 0x0202;
    const WM_LBUTTONDBLCLK: isize = 0x0203;
    const WM_RBUTTONUP: isize = 0x0205;
    const WM_CONTEXTMENU: isize = 0x007B;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_BOTTOMALIGN: u32 = 0x0020;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0x0000_0000;
    const IDI_APPLICATION: usize = 32512;

    const GW_OWNER: u32 = 4;

    const IDM_SHOW: usize = 1001;
    const IDM_SCAN: usize = 1002;
    const IDM_CHECK: usize = 1003;
    const IDM_QUIT: usize = 1004;

    static TRAY_SENDER: OnceLock<Mutex<Option<mpsc::Sender<TrayEvent>>>> = OnceLock::new();
    static TRAY_HWND_GLOBAL: AtomicIsize = AtomicIsize::new(0);
    static MAIN_HWND_GLOBAL: AtomicIsize = AtomicIsize::new(0);

    type WndProc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;
    type EnumWindowsProc = unsafe extern "system" fn(isize, isize) -> i32;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *mut c_void,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(
            lp_msg: *mut Msg,
            h_wnd: isize,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn DestroyWindow(h_wnd: isize) -> i32;
        fn LoadImageW(
            h_inst: isize,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> isize;
        fn LoadIconW(h_instance: isize, lp_icon_name: *const u16) -> isize;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(
            h_menu: isize,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn SetMenuDefaultItem(h_menu: isize, u_item: u32, f_by_pos: u32) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
        fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
        fn IsWindow(h_wnd: isize) -> i32;
        fn IsWindowVisible(h_wnd: isize) -> i32;
        fn GetWindow(h_wnd: isize, u_cmd: u32) -> isize;
        fn GetWindowThreadProcessId(h_wnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn EnumWindows(lp_enum_func: EnumWindowsProc, l_param: isize) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn emit_event(ev: TrayEvent) {
        if let Some(lock) = TRAY_SENDER.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(ev);
                }
            }
        }
    }

    unsafe extern "system" fn enum_main_window_proc(hwnd: isize, l_param: isize) -> i32 {
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        let my_pid = unsafe { GetCurrentProcessId() };
        let tray_hwnd = TRAY_HWND_GLOBAL.load(Ordering::Relaxed);
        if pid == my_pid
            && hwnd != tray_hwnd
            && unsafe { GetWindow(hwnd, GW_OWNER) } == 0
            && unsafe { IsWindowVisible(hwnd) } != 0
        {
            let out_ptr = l_param as *mut isize;
            if !out_ptr.is_null() {
                unsafe {
                    *out_ptr = hwnd;
                }
            }
            return 0; // stop enumerating
        }
        1
    }

    pub fn capture_main_window() -> isize {
        let mut found: isize = 0;
        unsafe {
            EnumWindows(enum_main_window_proc, (&mut found as *mut isize) as isize);
        }
        if found != 0 {
            MAIN_HWND_GLOBAL.store(found, Ordering::Relaxed);
            found
        } else {
            MAIN_HWND_GLOBAL.load(Ordering::Relaxed)
        }
    }

    pub fn hide_main_window() -> bool {
        let hwnd = capture_main_window();
        if hwnd != 0 && unsafe { IsWindow(hwnd) } != 0 {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            true
        } else {
            false
        }
    }

    pub fn restore_main_window() {
        let mut hwnd = MAIN_HWND_GLOBAL.load(Ordering::Relaxed);
        if hwnd == 0 || unsafe { IsWindow(hwnd) } == 0 {
            hwnd = capture_main_window();
        }
        if hwnd != 0 && unsafe { IsWindow(hwnd) } != 0 {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    unsafe fn show_context_menu(hwnd: isize) {
        let menu = unsafe { CreatePopupMenu() };
        if menu == 0 {
            return;
        }
        let lbl_show = to_wide("Mở GameVault");
        let lbl_scan = to_wide("Quét ổ đĩa ngay");
        let lbl_check = to_wide("Kiểm tra bản cập nhật");
        let lbl_quit = to_wide("Thoát hoàn toàn");

        unsafe {
            AppendMenuW(menu, MF_STRING, IDM_SHOW, lbl_show.as_ptr());
            SetMenuDefaultItem(menu, IDM_SHOW as u32, 0);
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, IDM_SCAN, lbl_scan.as_ptr());
            AppendMenuW(menu, MF_STRING, IDM_CHECK, lbl_check.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, IDM_QUIT, lbl_quit.as_ptr());

            let mut pt = Point { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, 0, 0, 0);
            DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: isize,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_APP_TRAY => {
                let ev = l_param & 0xFFFF;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    restore_main_window();
                    emit_event(TrayEvent::Show);
                } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                    unsafe {
                        show_context_menu(hwnd);
                    }
                }
                0
            }
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    IDM_SHOW => {
                        restore_main_window();
                        emit_event(TrayEvent::Show);
                    }
                    IDM_SCAN => {
                        restore_main_window();
                        emit_event(TrayEvent::Scan);
                    }
                    IDM_CHECK => {
                        emit_event(TrayEvent::CheckUpdates);
                    }
                    IDM_QUIT => {
                        emit_event(TrayEvent::Quit);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                unsafe {
                    let mut nid: NotifyIconDataW = zeroed();
                    nid.cb_size = size_of::<NotifyIconDataW>() as u32;
                    nid.h_wnd = hwnd;
                    nid.u_id = 1;
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
        }
    }

    pub fn start_tray() -> Option<(TrayController, mpsc::Receiver<TrayEvent>)> {
        let (tx, rx) = mpsc::channel::<TrayEvent>();
        let lock = TRAY_SENDER.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(tx);
        }

        let (ready_tx, ready_rx) = mpsc::channel::<isize>();

        thread::Builder::new()
            .name("gamevault-tray".into())
            .spawn(move || unsafe {
                let h_instance = GetModuleHandleW(null());
                let class_name = to_wide("GameVaultTrayWindowClass");
                let win_title = to_wide("GameVaultTray");

                let wc = WndClassW {
                    style: 0,
                    lpfn_wnd_proc: tray_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance,
                    h_icon: 0,
                    h_cursor: 0,
                    hbr_background: 0,
                    lpsz_menu_name: null(),
                    lpsz_class_name: class_name.as_ptr(),
                };
                RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    win_title.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    h_instance,
                    null_mut(),
                );
                if hwnd == 0 {
                    let _ = ready_tx.send(0);
                    return;
                }

                TRAY_HWND_GLOBAL.store(hwnd, Ordering::Relaxed);

                // Prefer embedded native GameVault EXE icon resource #1; fall back to default app icon
                let mut h_icon =
                    LoadImageW(h_instance, 1usize as *const u16, IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR);
                if h_icon == 0 {
                    h_icon = LoadIconW(0, IDI_APPLICATION as *const u16);
                }

                let mut nid: NotifyIconDataW = zeroed();
                nid.cb_size = size_of::<NotifyIconDataW>() as u32;
                nid.h_wnd = hwnd;
                nid.u_id = 1;
                nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                nid.u_callback_message = WM_APP_TRAY;
                nid.h_icon = h_icon;
                let tip = "GameVault — Quản lý thư viện & cập nhật game";
                for (i, ch) in tip.encode_utf16().take(127).enumerate() {
                    nid.sz_tip[i] = ch;
                }

                let added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
                if !added {
                    DestroyWindow(hwnd);
                    let _ = ready_tx.send(0);
                    return;
                }

                let _ = ready_tx.send(hwnd);

                let mut msg: Msg = zeroed();
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok()?;

        let hwnd = ready_rx.recv().ok()?;
        if hwnd == 0 {
            return None;
        }
        Some((TrayController { tray_hwnd: hwnd }, rx))
    }

    pub fn shutdown_tray(tray_hwnd: isize) {
        if tray_hwnd != 0 {
            unsafe {
                PostMessageW(tray_hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}
