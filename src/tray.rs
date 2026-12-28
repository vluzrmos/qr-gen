use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GA_ROOT, GetAncestor, GetCursorPos, GetMessageW,
    GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadIconW,
    LoadImageW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON,
    SetForegroundWindow, SetTimer, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, TrackPopupMenu, TranslateMessage, SendMessageW, WM_APP, WM_COMMAND,
    WM_DESTROY, WM_KEYDOWN, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
    WS_OVERLAPPED,
};

use crate::app_window;
use crate::dialog::{
    DialogResult, install_mode_label, show_about_dialog, show_manual_update_dialog,
};
use crate::updater::{self, CURRENT_VERSION, CheckOutcome, REPO_URL, UpdateInfo};
use crate::win_util::{
    create_badged_tray_icon, create_qr_gen_icon, open_url, show_error_message, to_wide,
};

pub const TRAY_CLASS_NAME: &str = "QrGenTrayWindowClass";
pub const WM_SHOW_MAIN_WINDOW: u32 = WM_APP + 2;

const WM_TRAYICON: u32 = WM_APP + 1;
const WM_UPDATE_RESULT: u32 = WM_APP + 3;
const TRAY_UID: u32 = 1;

const TIMER_UPDATE_CHECK: usize = 1;
const TIMER_INITIAL_CHECK: usize = 2;
const UPDATE_POLL_TICK_MS: u32 = 60 * 60 * 1000;

pub const IDM_OPEN_APP: usize = 1001;
pub const IDM_HIDE_TO_TRAY: usize = 1002;
pub const IDM_EXIT: usize = 1003;
pub const IDM_CHECK_UPDATE_NOW: usize = 1004;
pub const IDM_TOGGLE_AUTO_UPDATE: usize = 1005;
pub const IDM_APPLY_UPDATE: usize = 1006;
pub const IDM_ABOUT: usize = 1007;
pub const IDM_TOGGLE_MINIMIZE_TO_TRAY: usize = 1008;
pub const IDM_TOGGLE_STARTUP: usize = 1009;

static DIALOG_BUSY: AtomicBool = AtomicBool::new(false);
static AUTO_UPDATE_ENABLED: AtomicBool = AtomicBool::new(false);
static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static START_WITH_WINDOWS: AtomicBool = AtomicBool::new(false);
static UPDATE_CHECK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

static TRAY_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static MAIN_HWND_RAW: AtomicIsize = AtomicIsize::new(0);

static UPDATE_AVAILABLE: Mutex<Option<UpdateInfo>> = Mutex::new(None);
static PENDING_CHECK_OUTCOME: Mutex<Option<CheckOutcome>> = Mutex::new(None);

static mut TASKBAR_CREATED_MSG: u32 = 0;
static mut TRAY_ICON_NORMAL: HICON = null_mut();
static mut TRAY_ICON_BADGED: HICON = null_mut();

pub fn is_auto_update_enabled_flag() -> bool {
    AUTO_UPDATE_ENABLED.load(Ordering::SeqCst)
}

pub fn is_minimize_to_tray_flag() -> bool {
    MINIMIZE_TO_TRAY.load(Ordering::SeqCst)
}

pub fn get_available_update_version() -> Option<String> {
    UPDATE_AVAILABLE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|u| u.version.clone()))
}

pub fn notify_minimized_to_tray() {
    let tray = TRAY_HWND_RAW.load(Ordering::SeqCst) as HWND;
    if !tray.is_null() {
        show_balloon(
            tray,
            "QR Gen na bandeja do sistema",
            "O aplicativo continua ativo em segundo plano. Clique no ícone para abrir novamente.",
        );
    }
}

pub fn run_app(start_in_tray: bool) {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide(TRAY_CLASS_NAME);

        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        let mut hicon = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        ) as HICON;
        if hicon.is_null() {
            hicon = create_qr_gen_icon();
        }
        if hicon.is_null() {
            hicon = LoadIconW(null_mut(), IDI_APPLICATION);
        }

        let badged = create_badged_tray_icon(hicon);

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: hicon,
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: hicon,
        };

        if RegisterClassExW(&wc) == 0 {
            if !badged.is_null() {
                DestroyIcon(badged);
            }
            return;
        }

        let taskbar_msg_name = to_wide("TaskbarCreated");
        TASKBAR_CREATED_MSG = RegisterWindowMessageW(taskbar_msg_name.as_ptr());

        let title = to_wide("QR Gen Tray");
        let tray_hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );

        if tray_hwnd.is_null() {
            if !badged.is_null() {
                DestroyIcon(badged);
            }
            return;
        }

        TRAY_HWND_RAW.store(tray_hwnd as isize, Ordering::SeqCst);
        TRAY_ICON_NORMAL = hicon;
        TRAY_ICON_BADGED = if badged.is_null() { hicon } else { badged };

        let _ = add_tray_icon(tray_hwnd);

        // Load persisted preferences (auto-update disabled by default -> 100% offline)
        let auto_enabled = updater::is_auto_update_enabled();
        AUTO_UPDATE_ENABLED.store(auto_enabled, Ordering::SeqCst);
        MINIMIZE_TO_TRAY.store(updater::is_minimize_to_tray_enabled(), Ordering::SeqCst);
        START_WITH_WINDOWS.store(updater::is_start_with_windows_enabled(), Ordering::SeqCst);

        if auto_enabled {
            let initial_delay = updater::startup_check_delay_ms(std::process::id());
            SetTimer(tray_hwnd, TIMER_UPDATE_CHECK, UPDATE_POLL_TICK_MS, None);
            SetTimer(tray_hwnd, TIMER_INITIAL_CHECK, initial_delay, None);
        }

        let main_hwnd = match app_window::create_main_window(tray_hwnd, start_in_tray) {
            Ok(hwnd) => hwnd,
            Err(err) => {
                show_error_message("QR Gen", &format!("Não foi possível abrir a janela.\n\n{err}"));
                null_mut()
            }
        };
        MAIN_HWND_RAW.store(main_hwnd as isize, Ordering::SeqCst);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && !main_hwnd.is_null() {
                let root = GetAncestor(msg.hwnd, GA_ROOT);
                if root == main_hwnd {
                    let vk = msg.wParam as u16;
                    if vk == VK_TAB {
                        let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                        if app_window::handle_tab_key(main_hwnd, shift) {
                            continue;
                        }
                    } else if vk == b'A' as u16
                        && (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0
                        && msg.hwnd != main_hwnd
                    {
                        SendMessageW(msg.hwnd, EM_SETSEL, 0, -1);
                        continue;
                    } else if vk == b'V' as u16
                        && (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0
                    {
                        if app_window::handle_ctrl_v(main_hwnd) {
                            continue;
                        }
                    } else if (vk == VK_RETURN || vk == VK_SPACE) && msg.hwnd == main_hwnd {
                        if app_window::activate_focused_control(main_hwnd) {
                            continue;
                        }
                    } else if vk == VK_ESCAPE {
                        if app_window::handle_escape_key(main_hwnd) {
                            continue;
                        }
                    }
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !main_hwnd.is_null() {
            DestroyWindow(main_hwnd);
        }
        KillTimer(tray_hwnd, TIMER_UPDATE_CHECK);
        KillTimer(tray_hwnd, TIMER_INITIAL_CHECK);
        remove_tray_icon(tray_hwnd);
        cleanup_icons();
    }
}

unsafe fn cleanup_icons() {
    unsafe {
        if !TRAY_ICON_BADGED.is_null() && TRAY_ICON_BADGED != TRAY_ICON_NORMAL {
            DestroyIcon(TRAY_ICON_BADGED);
        }
        TRAY_ICON_BADGED = null_mut();
        if !TRAY_ICON_NORMAL.is_null() {
            DestroyIcon(TRAY_ICON_NORMAL);
            TRAY_ICON_NORMAL = null_mut();
        }
    }
}

fn current_tray_icon_and_tip() -> (HICON, String) {
    let update_ver = get_available_update_version();
    unsafe {
        if let Some(ver) = update_ver {
            (
                TRAY_ICON_BADGED,
                format!("QR Gen — Atualização v{ver} disponível!\nClique direito para atualizar"),
            )
        } else {
            (
                TRAY_ICON_NORMAL,
                "QR Gen — Gerador de QR Code\nClique esquerdo: abrir janela\nClique direito: menu"
                    .to_string(),
            )
        }
    }
}

unsafe fn add_tray_icon(hwnd: HWND) -> bool {
    let (hicon, tip_str) = current_tray_icon_and_tip();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = hicon;

    let tip = to_wide(&tip_str);
    let max_len = nid.szTip.len().saturating_sub(1).min(tip.len());
    nid.szTip[..max_len].copy_from_slice(&tip[..max_len]);

    for attempt in 0..5 {
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } != 0 {
            return true;
        }
        if attempt < 4 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    false
}

unsafe fn refresh_tray_icon(hwnd: HWND) {
    let (hicon, tip_str) = current_tray_icon_and_tip();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_ICON | NIF_TIP;
    nid.hIcon = hicon;

    let tip = to_wide(&tip_str);
    let max_len = nid.szTip.len().saturating_sub(1).min(tip.len());
    nid.szTip[..max_len].copy_from_slice(&tip[..max_len]);

    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn show_balloon(hwnd: HWND, title: &str, message: &str) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;

        let title_w = to_wide(title);
        let tlen = nid.szInfoTitle.len().saturating_sub(1).min(title_w.len());
        nid.szInfoTitle[..tlen].copy_from_slice(&title_w[..tlen]);

        let msg_w = to_wide(message);
        let mlen = nid.szInfo.len().saturating_sub(1).min(msg_w.len());
        nid.szInfo[..mlen].copy_from_slice(&msg_w[..mlen]);

        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// Shows the shared application menu (called both from the main window `Menu` button and systray right-click).
pub fn show_app_menu(tray_hwnd: HWND, anchor_x: i32, anchor_y: i32, from_window: bool) {
    unsafe {
        let hmenu = CreatePopupMenu();
        if hmenu.is_null() {
            return;
        }

        if let Some(ver) = get_available_update_version() {
            let item_update = to_wide(&format!("Atualização disponível (v{ver})..."));
            AppendMenuW(hmenu, MF_STRING, IDM_APPLY_UPDATE, item_update.as_ptr());
            AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
        }

        if from_window {
            let item_hide = to_wide("Ocultar para a bandeja");
            AppendMenuW(hmenu, MF_STRING, IDM_HIDE_TO_TRAY, item_hide.as_ptr());
        } else {
            let item_open = to_wide("Abrir QR Gen");
            AppendMenuW(hmenu, MF_STRING, IDM_OPEN_APP, item_open.as_ptr());
        }
        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());

        let item_min_tray = to_wide("Manter na bandeja ao fechar");
        let min_flags = MF_STRING
            | if MINIMIZE_TO_TRAY.load(Ordering::SeqCst) {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        AppendMenuW(hmenu, min_flags, IDM_TOGGLE_MINIMIZE_TO_TRAY, item_min_tray.as_ptr());

        let item_startup = to_wide("Iniciar com o Windows (bandeja)");
        let startup_flags = MF_STRING
            | if START_WITH_WINDOWS.load(Ordering::SeqCst) {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        AppendMenuW(hmenu, startup_flags, IDM_TOGGLE_STARTUP, item_startup.as_ptr());

        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());

        // Submenu Atualizações
        let hsub = CreatePopupMenu();
        let item_updates_sub = to_wide("Atualizações");
        let item_check_now = to_wide("Verificar atualizações agora");
        let item_auto = to_wide("Verificar atualizações automaticamente");
        if !hsub.is_null() {
            AppendMenuW(hsub, MF_STRING, IDM_CHECK_UPDATE_NOW, item_check_now.as_ptr());
            let auto_flags = MF_STRING
                | if AUTO_UPDATE_ENABLED.load(Ordering::SeqCst) {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            AppendMenuW(hsub, auto_flags, IDM_TOGGLE_AUTO_UPDATE, item_auto.as_ptr());
            AppendMenuW(hmenu, MF_POPUP, hsub as usize, item_updates_sub.as_ptr());
        } else {
            AppendMenuW(hmenu, MF_STRING, IDM_CHECK_UPDATE_NOW, item_check_now.as_ptr());
        }

        let item_about = to_wide("Sobre o QR Gen");
        let item_exit = to_wide("Sair");
        AppendMenuW(hmenu, MF_STRING, IDM_ABOUT, item_about.as_ptr());
        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
        AppendMenuW(hmenu, MF_STRING, IDM_EXIT, item_exit.as_ptr());

        let flags = if from_window {
            TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON
        } else {
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON
        };

        crate::fluent::apply_menu_theme();
        SetForegroundWindow(tray_hwnd);
        TrackPopupMenu(
            hmenu,
            flags,
            anchor_x,
            anchor_y,
            0,
            tray_hwnd,
            null(),
        );
        PostMessageW(tray_hwnd, WM_NULL, 0, 0);
        DestroyMenu(hmenu);
    }
}

fn spawn_background_update_check(hwnd: HWND) {
    if !updater::is_scheduled_check_due() {
        return;
    }

    if UPDATE_CHECK_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let hwnd_raw = hwnd as isize;

    std::thread::spawn(move || {
        let outcome = updater::check_for_update(false);
        if let Ok(mut pending) = PENDING_CHECK_OUTCOME.lock() {
            *pending = Some(outcome);
        }
        UPDATE_CHECK_IN_FLIGHT.store(false, Ordering::SeqCst);
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_UPDATE_RESULT, 0, 0);
        }
    });
}

fn handle_background_update_result(hwnd: HWND) {
    let Some(outcome) = PENDING_CHECK_OUTCOME
        .lock()
        .ok()
        .and_then(|mut g| g.take())
    else {
        return;
    };

    match outcome {
        CheckOutcome::UpdateAvailable { info } => {
            let is_new = UPDATE_AVAILABLE
                .lock()
                .ok()
                .map(|g| g.as_ref().map(|u| u.version.as_str()) != Some(info.version.as_str()))
                .unwrap_or(true);

            let ver = info.version.clone();
            if let Ok(mut guard) = UPDATE_AVAILABLE.lock() {
                *guard = Some(info);
            }

            unsafe {
                refresh_tray_icon(hwnd);
            }
            let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
            app_window::refresh_main_window(main_hwnd);

            if is_new {
                show_balloon(
                    hwnd,
                    "QR Gen — Atualização disponível",
                    &format!(
                        "Nova versão v{ver} disponível. Clique para atualizar."
                    ),
                );
            }
        }
        CheckOutcome::UpToDate | CheckOutcome::Skipped | CheckOutcome::Error(_) => {}
    }
}

fn handle_update_dialog(hwnd: HWND, prefound: Option<UpdateInfo>) {
    if DIALOG_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let outcome = show_manual_update_dialog(prefound);

    if let Some(info) = outcome.found_update {
        if let Ok(mut guard) = UPDATE_AVAILABLE.lock() {
            *guard = Some(info);
        }
        unsafe {
            refresh_tray_icon(hwnd);
        }
        let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
        app_window::refresh_main_window(main_hwnd);
    }

    DIALOG_BUSY.store(false, Ordering::SeqCst);

    if outcome.should_exit_for_update {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

fn handle_about_dialog() {
    if DIALOG_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let mode = install_mode_label();
    let auto_status = if AUTO_UPDATE_ENABLED.load(Ordering::SeqCst) {
        "Ativada (a cada 12 horas)"
    } else {
        "Desativada (100% offline)"
    };
    let details = format!(
        "QR Gen v{CURRENT_VERSION}\nInstalação: {mode}\nAtualização automática: {auto_status}\nBuild: {} ({}, {})\nMantenedor: Vagner Luz do Carmo (@vluzrmos)\nRepositório: {REPO_URL}",
        env!("BUILD_GIT_HASH"),
        env!("BUILD_PROFILE"),
        env!("BUILD_TARGET"),
    );
    let rows = vec![
        ("Versão", CURRENT_VERSION.to_string()),
        ("Instalação", mode.to_string()),
        ("Atualização automática", auto_status.to_string()),
        ("Mantenedor", "Vagner Luz do Carmo".to_string()),
    ];

    let res = show_about_dialog(rows, &details);

    if res == DialogResult::PrimaryAction {
        open_url(REPO_URL);
    }

    DIALOG_BUSY.store(false, Ordering::SeqCst);
}

fn handle_toggle_auto_update(hwnd: HWND) {
    let next = !AUTO_UPDATE_ENABLED.load(Ordering::SeqCst);
    AUTO_UPDATE_ENABLED.store(next, Ordering::SeqCst);
    updater::set_auto_update_enabled(next);

    unsafe {
        if next {
            SetTimer(hwnd, TIMER_UPDATE_CHECK, UPDATE_POLL_TICK_MS, None);
            show_balloon(
                hwnd,
                "Atualizações automáticas ativadas",
                "O QR Gen verificará novas versões no GitHub a cada 12 horas.",
            );
            spawn_background_update_check(hwnd);
        } else {
            KillTimer(hwnd, TIMER_UPDATE_CHECK);
            KillTimer(hwnd, TIMER_INITIAL_CHECK);
            show_balloon(
                hwnd,
                "Atualizações automáticas desativadas",
                "O QR Gen permanecerá 100% offline até você verificar manualmente.",
            );
        }
    }

    let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
    app_window::refresh_main_window(main_hwnd);
}

fn handle_toggle_minimize_to_tray(hwnd: HWND) {
    let next = !MINIMIZE_TO_TRAY.load(Ordering::SeqCst);
    MINIMIZE_TO_TRAY.store(next, Ordering::SeqCst);
    updater::set_minimize_to_tray_enabled(next);
    if next {
        show_balloon(
            hwnd,
            "Manter na bandeja ativado",
            "Ao fechar a janela principal, o QR Gen continuará ativo na bandeja.",
        );
    } else {
        show_balloon(
            hwnd,
            "Manter na bandeja desativado",
            "Ao fechar a janela principal, o QR Gen será encerrado.",
        );
    }
}

fn handle_toggle_startup(hwnd: HWND) {
    let next = !START_WITH_WINDOWS.load(Ordering::SeqCst);
    START_WITH_WINDOWS.store(next, Ordering::SeqCst);
    updater::set_start_with_windows_enabled(next);
    if next {
        show_balloon(
            hwnd,
            "Iniciar com o Windows ativado",
            "O QR Gen iniciará oculto na bandeja ao ligar o Windows.",
        );
    } else {
        show_balloon(
            hwnd,
            "Iniciar com o Windows desativado",
            "O QR Gen não iniciará automaticamente com o Windows.",
        );
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if TASKBAR_CREATED_MSG != 0 && msg == TASKBAR_CREATED_MSG {
            add_tray_icon(hwnd);
            return 0;
        }

        match msg {
            WM_TRAYICON => {
                let event = (lparam & 0xFFFF) as u32;
                match event {
                    WM_LBUTTONUP => {
                        let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
                        app_window::show_or_focus_main_window(main_hwnd);
                    }
                    WM_RBUTTONUP => {
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        show_app_menu(hwnd, pt.x, pt.y, false);
                    }
                    _ => {}
                }
                0
            }
            WM_SHOW_MAIN_WINDOW => {
                let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
                app_window::show_or_focus_main_window(main_hwnd);
                0
            }
            WM_TIMER => {
                if wparam == TIMER_INITIAL_CHECK {
                    KillTimer(hwnd, TIMER_INITIAL_CHECK);
                    if AUTO_UPDATE_ENABLED.load(Ordering::SeqCst) {
                        spawn_background_update_check(hwnd);
                    }
                } else if wparam == TIMER_UPDATE_CHECK {
                    if AUTO_UPDATE_ENABLED.load(Ordering::SeqCst) {
                        spawn_background_update_check(hwnd);
                    }
                }
                0
            }
            WM_UPDATE_RESULT => {
                handle_background_update_result(hwnd);
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xFFFF;
                match cmd {
                    IDM_OPEN_APP => {
                        let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
                        app_window::show_or_focus_main_window(main_hwnd);
                    }
                    IDM_HIDE_TO_TRAY => {
                        let main_hwnd = MAIN_HWND_RAW.load(Ordering::SeqCst) as HWND;
                        app_window::hide_main_window(main_hwnd);
                    }
                    IDM_TOGGLE_MINIMIZE_TO_TRAY => handle_toggle_minimize_to_tray(hwnd),
                    IDM_TOGGLE_STARTUP => handle_toggle_startup(hwnd),
                    IDM_APPLY_UPDATE => {
                        let prefound = UPDATE_AVAILABLE.lock().ok().and_then(|g| g.clone());
                        handle_update_dialog(hwnd, prefound);
                    }
                    IDM_CHECK_UPDATE_NOW => handle_update_dialog(hwnd, None),
                    IDM_TOGGLE_AUTO_UPDATE => handle_toggle_auto_update(hwnd),
                    IDM_ABOUT => handle_about_dialog(),
                    IDM_EXIT => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
