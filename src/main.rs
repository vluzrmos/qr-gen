#![windows_subsystem = "windows"]

mod app_window;
mod camera;
mod camera_dshow;
mod capture;
mod d2d_ui;
mod dialog;
mod export;
mod fluent;
mod payload;
mod qr_read;
mod qr_render;
mod size_dialog;
mod tray;
mod updater;
mod win_util;

use std::ptr::null;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

use crate::win_util::to_wide;

fn main() {
    unsafe {
        // Crisp Per-Monitor V2 DPI scaling
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Initialize COM STA for Direct2D / DirectWrite / Shell dialogs
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();

        // Clean up leftover .old binary after portable self-update
        updater::cleanup_old_portable_binary();

        // Single-instance guard: if already running, bring the existing window to front
        let mutex_name = to_wide("Local\\QrGenSingleInstanceMutex");
        let mutex = CreateMutexW(null(), 1, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let class_name = to_wide(tray::TRAY_CLASS_NAME);
            let existing = FindWindowW(class_name.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, tray::WM_SHOW_MAIN_WINDOW, 0, 0);
            }
            CloseHandle(mutex);
            if com_ok {
                CoUninitialize();
            }
            return;
        }

        let start_in_tray = std::env::args().any(|a| a.eq_ignore_ascii_case("--tray"));
        tray::run_app(start_in_tray);

        if !mutex.is_null() {
            CloseHandle(mutex);
        }
        if com_ok {
            CoUninitialize();
        }
    }
}
