use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, HBRUSH, HDC, HFONT,
    InvalidateRect, PAINTSTRUCT, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETMARGINS;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EN_CHANGE, ES_AUTOHSCROLL, ES_NUMBER, GWLP_USERDATA, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, IDC_ARROW, IDC_HAND, LoadCursorW, MSG,
    PM_NOREMOVE, PeekMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageW,
    SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETFONT, WNDCLASSEXW,
    WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::d2d_ui::{
    C_AMBER, C_BG, C_BORDER, C_BORDER_BRIGHT, C_DANGER, C_EMERALD, C_EMERALD_HOVER, C_INPUT_BG,
    C_MUTED, C_PRIMARY, C_PRIMARY_HOVER, C_SURFACE, C_SURFACE_HOVER, C_TEXT, D2dCanvas, RectF,
    TextAlign, TextWeight, draw_text, fill_and_stroke_round_rect, fill_round_rect, hex_color,
};
use crate::qr_render::{GeneratedQr, MAX_EXPORT_SIZE_PX, SizePreset};
use crate::win_util::{apply_dark_titlebar, to_wide};

static REGISTER_SIZE_CLASS: Once = Once::new();
const SIZE_DIALOG_CLASS: &str = "QrGenSizeDialogClass";

const EC_LEFTMARGIN: usize = 1;
const EC_RIGHTMARGIN: usize = 2;
const IDC_CUSTOM_SIZE_EDIT: isize = 201;

const COLREF_INPUT_BG: u32 = 0x0020_120B; // #0B1220 in 0x00BBGGRR
const COLREF_TEXT: u32 = 0x00FC_FAF8; // #F8FAFC

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportActionKind {
    SavePng,
    SaveJpg,
    CopyImage,
}

impl ExportActionKind {
    fn badge(self) -> (&'static str, u32) {
        match self {
            ExportActionKind::SavePng => ("PNG", C_PRIMARY),
            ExportActionKind::SaveJpg => ("JPG", C_AMBER),
            ExportActionKind::CopyImage => ("COPIAR", C_EMERALD),
        }
    }

    fn title(self) -> &'static str {
        match self {
            ExportActionKind::SavePng => "Exportar como PNG",
            ExportActionKind::SaveJpg => "Exportar como JPG",
            ExportActionKind::CopyImage => "Copiar imagem do QR Code",
        }
    }

    fn confirm_label(self) -> &'static str {
        match self {
            ExportActionKind::SavePng => "Salvar PNG...",
            ExportActionKind::SaveJpg => "Salvar JPG...",
            ExportActionKind::CopyImage => "Copiar imagem",
        }
    }

    fn supports_transparency(self) -> bool {
        !matches!(self, ExportActionKind::SaveJpg)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeChoice {
    pub size_px: u32,
    pub transparent_bg: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    Preset(usize),
    UseMinimum,
    TransparentToggle,
    Cancel,
    Confirm,
}

struct SizeDialogState {
    action: ExportActionKind,
    version_num: i16,
    module_count: u32,
    quiet_zone: u32,
    min_px: u32,
    presets: Vec<SizePreset>,
    preset_rects: Vec<RectF>,
    use_min_rect: RectF,
    transparent_rect: RectF,
    cancel_rect: RectF,
    confirm_rect: RectF,
    edit_frame_rect: RectF,
    edit_hwnd: HWND,
    input_brush: HBRUSH,
    edit_font: HFONT,
    custom_text: String,
    parsed_size: Option<u32>,
    transparent_bg: bool,
    hovered: Option<HitZone>,
    pressed: Option<HitZone>,
    suppress_change: bool,
    confirmed: Option<SizeChoice>,
    done: bool,
    dpi: i32,
    canvas: D2dCanvas,
}

impl SizeDialogState {
    fn s(&self, px: f32) -> f32 {
        px * (self.dpi as f32 / 96.0)
    }

    fn is_valid(&self) -> bool {
        matches!(self.parsed_size, Some(sz) if sz >= self.min_px && sz <= MAX_EXPORT_SIZE_PX)
    }

    fn validation_message(&self) -> (bool, String) {
        match self.parsed_size {
            None => (
                false,
                format!(
                    "Digite um valor numérico (mínimo obrigatório: {} × {} px).",
                    self.min_px, self.min_px
                ),
            ),
            Some(sz) if sz < self.min_px => (
                false,
                format!(
                    "Tamanho insuficiente: mínimo necessário para este conteúdo é {} × {} px.",
                    self.min_px, self.min_px
                ),
            ),
            Some(sz) if sz > MAX_EXPORT_SIZE_PX => (
                false,
                format!(
                    "Tamanho acima do limite máximo permitido ({MAX_EXPORT_SIZE_PX} × {MAX_EXPORT_SIZE_PX} px)."
                ),
            ),
            Some(sz) => {
                let total = self.module_count + self.quiet_zone * 2;
                let px_per_mod = sz / total;
                (
                    true,
                    format!(
                        "Pronto: {sz} × {sz} px ({px_per_mod} px/módulo • leitura garantida)"
                    ),
                )
            }
        }
    }

    fn set_edit_value(&mut self, value: u32) {
        let s = value.to_string();
        self.custom_text = s.clone();
        self.parsed_size = Some(value);
        self.suppress_change = true;
        let w = to_wide(&s);
        unsafe {
            SetWindowTextW(self.edit_hwnd, w.as_ptr());
        }
        self.suppress_change = false;
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitZone> {
        for (i, r) in self.preset_rects.iter().enumerate() {
            if r.contains(x, y) {
                return Some(HitZone::Preset(i));
            }
        }
        if matches!(self.parsed_size, Some(sz) if sz < self.min_px) || self.parsed_size.is_none() {
            if self.use_min_rect.contains(x, y) {
                return Some(HitZone::UseMinimum);
            }
        }
        if self.action.supports_transparency() && self.transparent_rect.contains(x, y) {
            return Some(HitZone::TransparentToggle);
        }
        if self.cancel_rect.contains(x, y) {
            return Some(HitZone::Cancel);
        }
        if self.confirm_rect.contains(x, y) && self.is_valid() {
            return Some(HitZone::Confirm);
        }
        None
    }
}

pub fn show_size_dialog(
    owner: HWND,
    qr: &GeneratedQr,
    action: ExportActionKind,
    initial_transparent: bool,
) -> Option<SizeChoice> {
    let Ok(canvas) = D2dCanvas::new() else {
        return None;
    };

    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide(SIZE_DIALOG_CLASS);

        REGISTER_SIZE_CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(size_dialog_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);
        });

        let title = to_wide(&format!("QR Gen — {}", action.title()));
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
            0,
            0,
            520,
            450,
            owner,
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return None;
        }

        apply_dark_titlebar(hwnd);

        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let si = |px: i32| (px * dpi + 48) / 96;
        let sf = |px: f32| px * (dpi as f32 / 96.0);

        let win_w = si(520);
        let win_h = si(if action.supports_transparency() {
            500
        } else {
            462
        });

        let mut owner_rc = RECT {
            left: 100,
            top: 100,
            right: 900,
            bottom: 700,
        };
        if !owner.is_null() {
            GetWindowRect(owner, &mut owner_rc);
        }
        let pos_x = owner_rc.left + ((owner_rc.right - owner_rc.left) - win_w) / 2;
        let pos_y = owner_rc.top + ((owner_rc.bottom - owner_rc.top) - win_h) / 2;

        SetWindowPos(hwnd, null_mut(), pos_x, pos_y, win_w, win_h, SWP_NOZORDER);
        let _ = SWP_NOSIZE;

        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut client);
        let cw = (client.right - client.left) as f32;
        let ch = (client.bottom - client.top) as f32;

        let pad = sf(22.0);
        let presets = qr.suggested_sizes();
        let cols = 3usize;
        let gap = sf(10.0);
        let card_w = (cw - pad * 2.0 - gap * ((cols - 1) as f32)) / (cols as f32);
        let card_h = sf(54.0);
        let grid_top = sf(112.0);

        let mut preset_rects = Vec::with_capacity(presets.len());
        for (i, _) in presets.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let x = pad + (col as f32) * (card_w + gap);
            let y = grid_top + (row as f32) * (card_h + gap);
            preset_rects.push(RectF::xywh(x, y, card_w, card_h));
        }

        let rows = (presets.len() + cols - 1) / cols;
        let custom_label_y = grid_top + (rows as f32) * (card_h + gap) + sf(12.0);
        let edit_top = custom_label_y + sf(26.0);
        let edit_h = sf(38.0);
        let edit_w = sf(170.0);

        let edit_frame_rect = RectF::xywh(pad, edit_top, edit_w, edit_h);
        let use_min_rect = RectF::xywh(
            pad + edit_w + sf(110.0),
            edit_top + sf(4.0),
            sf(128.0),
            sf(30.0),
        );

        let status_y = edit_top + edit_h + sf(10.0);
        let transparent_rect = RectF::xywh(pad, status_y + sf(32.0), sf(230.0), sf(28.0));

        let btn_h = sf(38.0);
        let btn_y = ch - pad - btn_h;
        let confirm_w = sf(152.0);
        let cancel_w = sf(116.0);
        let confirm_rect = RectF::xywh(cw - pad - confirm_w, btn_y, confirm_w, btn_h);
        let cancel_rect = RectF::xywh(confirm_rect.left - gap - cancel_w, btn_y, cancel_w, btn_h);

        let default_sz = qr.default_export_size_px();
        let default_str = default_sz.to_string();
        let edit_wstr = to_wide(&default_str);
        let edit_class = to_wide("EDIT");
        let inset = si(6);
        let edit_hwnd = CreateWindowExW(
            0,
            edit_class.as_ptr(),
            edit_wstr.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_NUMBER as u32) | (ES_AUTOHSCROLL as u32),
            (edit_frame_rect.left as i32) + inset,
            (edit_frame_rect.top as i32) + inset,
            (edit_frame_rect.width() as i32) - inset * 2,
            (edit_frame_rect.height() as i32) - inset * 2,
            hwnd,
            IDC_CUSTOM_SIZE_EDIT as _,
            hinstance,
            null(),
        );

        let font_name = to_wide("Segoe UI");
        let edit_font = CreateFontW(
            -si(16),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            0,
            0,
            0,
            5,
            0,
            font_name.as_ptr(),
        );
        if !edit_hwnd.is_null() {
            SendMessageW(edit_hwnd, WM_SETFONT, edit_font as WPARAM, 1);
            let m = si(4) as usize;
            SendMessageW(
                edit_hwnd,
                EM_SETMARGINS,
                EC_LEFTMARGIN | EC_RIGHTMARGIN,
                ((m << 16) | m) as LPARAM,
            );
        }

        let input_brush = CreateSolidBrush(COLREF_INPUT_BG);

        let mut state = Box::new(SizeDialogState {
            action,
            version_num: qr.version_num,
            module_count: qr.module_count,
            quiet_zone: qr.quiet_zone,
            min_px: qr.min_raster_size_px(),
            presets,
            preset_rects,
            use_min_rect,
            transparent_rect,
            cancel_rect,
            confirm_rect,
            edit_frame_rect,
            edit_hwnd,
            input_brush,
            edit_font,
            custom_text: default_str,
            parsed_size: Some(default_sz),
            transparent_bg: action.supports_transparency() && initial_transparent,
            hovered: None,
            pressed: None,
            suppress_change: false,
            confirmed: None,
            done: false,
            dpi,
            canvas,
        });

        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut SizeDialogState) as isize,
        );

        if !owner.is_null() {
            EnableWindow(owner, 0);
        }

        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if !edit_hwnd.is_null() {
            SetFocus(edit_hwnd);
        }
        InvalidateRect(hwnd, null(), 0);

        let mut msg: MSG = std::mem::zeroed();
        let mut quit_code: Option<i32> = None;
        while !state.done {
            let got = GetMessageW(&mut msg, null_mut(), 0, 0);
            if got <= 0 {
                if got == 0 {
                    quit_code = Some(msg.wParam as i32);
                }
                break;
            }
            if msg.message == WM_KEYDOWN {
                let vk = msg.wParam as u16;
                if vk == VK_ESCAPE {
                    state.confirmed = None;
                    state.done = true;
                    continue;
                }
                if vk == VK_RETURN && state.is_valid() {
                    if let Some(sz) = state.parsed_size {
                        state.confirmed = Some(SizeChoice {
                            size_px: sz,
                            transparent_bg: state.action.supports_transparency()
                                && state.transparent_bg,
                        });
                        state.done = true;
                        continue;
                    }
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !owner.is_null() {
            EnableWindow(owner, 1);
            SetForegroundWindow(owner);
        }

        let result = state.confirmed;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        while PeekMessageW(&mut msg, hwnd, 0, 0, PM_NOREMOVE) != 0 {
            if GetMessageW(&mut msg, hwnd, 0, 0) <= 0 {
                break;
            }
        }

        // This nested loop consumed WM_QUIT: hand it back so the main loop also exits.
        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }

        DeleteObject(state.input_brush);
        DeleteObject(state.edit_font);
        result
    }
}

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam & 0xFFFF) as i16 as f32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

unsafe extern "system" fn size_dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SizeDialogState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_CLOSE => {
                state.confirmed = None;
                state.done = true;
                0
            }
            WM_CTLCOLOREDIT => {
                let hdc = wparam as HDC;
                SetTextColor(hdc, COLREF_TEXT);
                SetBkColor(hdc, COLREF_INPUT_BG);
                state.input_brush as LRESULT
            }
            WM_SETCURSOR => {
                if state.hovered.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as isize;
                let code = ((wparam >> 16) & 0xFFFF) as u32;
                if id == IDC_CUSTOM_SIZE_EDIT && code == EN_CHANGE && !state.suppress_change {
                    let mut buf = vec![0u16; 32];
                    let len = GetWindowTextW(state.edit_hwnd, buf.as_mut_ptr(), buf.len() as i32)
                        as usize;
                    let text = String::from_utf16_lossy(&buf[..len]);
                    state.parsed_size = text.trim().parse::<u32>().ok();
                    state.custom_text = text;
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_xy(lparam);
                let hit = state.hit_test(x, y);
                if hit != state.hovered {
                    state.hovered = hit;
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                state.pressed = state.hit_test(x, y);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_xy(lparam);
                let hit = state.hit_test(x, y);
                let pressed = state.pressed.take();
                if let Some(zone) = hit {
                    if pressed == Some(zone) {
                        match zone {
                            HitZone::Preset(idx) => {
                                if let Some(preset) = state.presets.get(idx) {
                                    let sz = preset.size_px;
                                    state.set_edit_value(sz);
                                }
                            }
                            HitZone::UseMinimum => {
                                state.set_edit_value(state.min_px);
                            }
                            HitZone::TransparentToggle => {
                                state.transparent_bg = !state.transparent_bg;
                            }
                            HitZone::Cancel => {
                                state.confirmed = None;
                                state.done = true;
                            }
                            HitZone::Confirm => {
                                if let Some(sz) = state.parsed_size {
                                    if state.is_valid() {
                                        state.confirmed = Some(SizeChoice {
                                            size_px: sz,
                                            transparent_bg: state.action.supports_transparency()
                                                && state.transparent_bg,
                                        });
                                        state.done = true;
                                    }
                                }
                            }
                        }
                    }
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dest_hdc = BeginPaint(hwnd, &mut ps);
                let mut client = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetClientRect(hwnd, &mut client);
                let cw = (client.right - client.left).max(1);
                let ch = (client.bottom - client.top).max(1);

                if let Some(rt) = state.canvas.begin_frame(cw, ch) {
                    let s = |px: f32| state.s(px);
                    let w = cw as f32;
                    let pad = s(22.0);
                    let dwrite = state.canvas.dwrite.clone();

                    rt.Clear(Some(&hex_color(C_BG, 1.0)));

                    // Header badge + title
                    let (badge_txt, badge_hex) = state.action.badge();
                    let badge_rc = RectF::xywh(pad, s(18.0), s(64.0), s(22.0));
                    fill_round_rect(&rt, badge_rc, s(8.0), hex_color(badge_hex, 1.0));
                    draw_text(
                        &rt,
                        &dwrite,
                        badge_txt,
                        badge_rc,
                        "Segoe UI",
                        s(11.0),
                        TextWeight::Bold,
                        hex_color(0x0B1220, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );

                    draw_text(
                        &rt,
                        &dwrite,
                        state.action.title(),
                        RectF::new(badge_rc.right + s(10.0), s(14.0), w - pad, s(42.0)),
                        "Segoe UI",
                        s(19.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    let info_line = format!(
                        "Versão QR v{} ({}×{} módulos) • Tamanho mínimo obrigatório: {} × {} px",
                        state.version_num,
                        state.module_count,
                        state.module_count,
                        state.min_px,
                        state.min_px
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        &info_line,
                        RectF::new(pad, s(48.0), w - pad, s(70.0)),
                        "Segoe UI",
                        s(12.5),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    draw_text(
                        &rt,
                        &dwrite,
                        "Tamanhos sugeridos",
                        RectF::new(pad, s(82.0), w - pad, s(104.0)),
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    // Preset cards
                    for (idx, preset) in state.presets.iter().enumerate() {
                        let rc = state.preset_rects[idx];
                        let is_selected = state.parsed_size == Some(preset.size_px);
                        let is_hovered = state.hovered == Some(HitZone::Preset(idx));
                        let (fill, border, border_w) = if is_selected {
                            (
                                hex_color(C_PRIMARY, 0.16),
                                hex_color(C_PRIMARY_HOVER, 1.0),
                                1.8,
                            )
                        } else if is_hovered {
                            (
                                hex_color(C_SURFACE_HOVER, 1.0),
                                hex_color(C_BORDER_BRIGHT, 1.0),
                                1.2,
                            )
                        } else {
                            (hex_color(C_SURFACE, 1.0), hex_color(C_BORDER, 1.0), 1.0)
                        };

                        fill_and_stroke_round_rect(&rt, rc, s(10.0), fill, border, border_w);
                        draw_text(
                            &rt,
                            &dwrite,
                            &preset.label,
                            RectF::new(rc.left + s(10.0), rc.top + s(6.0), rc.right - s(10.0), rc.top + s(28.0)),
                            "Segoe UI",
                            s(14.0),
                            TextWeight::SemiBold,
                            hex_color(if is_selected { C_PRIMARY_HOVER } else { C_TEXT }, 1.0),
                            TextAlign::Left,
                            true,
                            false,
                        );
                        draw_text(
                            &rt,
                            &dwrite,
                            preset.hint,
                            RectF::new(rc.left + s(10.0), rc.top + s(28.0), rc.right - s(10.0), rc.bottom - s(6.0)),
                            "Segoe UI",
                            s(11.5),
                            TextWeight::Normal,
                            hex_color(if preset.is_minimum { C_EMERALD_HOVER } else { C_MUTED }, 1.0),
                            TextAlign::Left,
                            true,
                            false,
                        );
                    }

                    // Custom size section
                    let custom_y = state.edit_frame_rect.top - s(26.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        "Tamanho personalizado (largura e altura em px)",
                        RectF::new(pad, custom_y, w - pad, custom_y + s(22.0)),
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    let (valid, status_msg) = state.validation_message();
                    let edit_border = if valid {
                        hex_color(C_BORDER_BRIGHT, 1.0)
                    } else {
                        hex_color(C_AMBER, 1.0)
                    };
                    fill_and_stroke_round_rect(
                        &rt,
                        state.edit_frame_rect,
                        s(8.0),
                        hex_color(C_INPUT_BG, 1.0),
                        edit_border,
                        1.4,
                    );

                    let suffix = match state.parsed_size {
                        Some(sz) => format!("× {sz} px"),
                        None => "px".to_string(),
                    };
                    draw_text(
                        &rt,
                        &dwrite,
                        &suffix,
                        RectF::new(
                            state.edit_frame_rect.right + s(10.0),
                            state.edit_frame_rect.top,
                            state.use_min_rect.left - s(6.0),
                            state.edit_frame_rect.bottom,
                        ),
                        "Segoe UI",
                        s(13.5),
                        TextWeight::SemiBold,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    if !valid {
                        let hov = state.hovered == Some(HitZone::UseMinimum);
                        fill_and_stroke_round_rect(
                            &rt,
                            state.use_min_rect,
                            s(8.0),
                            hex_color(if hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                            hex_color(C_AMBER, 0.9),
                            1.2,
                        );
                        draw_text(
                            &rt,
                            &dwrite,
                            &format!("Usar mínimo ({})", state.min_px),
                            state.use_min_rect,
                            "Segoe UI",
                            s(11.5),
                            TextWeight::SemiBold,
                            hex_color(C_AMBER, 1.0),
                            TextAlign::Center,
                            true,
                            false,
                        );
                    }

                    let status_col = if valid {
                        hex_color(C_EMERALD_HOVER, 1.0)
                    } else if matches!(state.parsed_size, Some(sz) if sz > MAX_EXPORT_SIZE_PX) {
                        hex_color(C_DANGER, 1.0)
                    } else {
                        hex_color(C_AMBER, 1.0)
                    };
                    let status_top = state.edit_frame_rect.bottom + s(8.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        &status_msg,
                        RectF::new(pad, status_top, w - pad, status_top + s(24.0)),
                        "Segoe UI",
                        s(12.0),
                        TextWeight::SemiBold,
                        status_col,
                        TextAlign::Left,
                        true,
                        false,
                    );

                    // Transparent background toggle
                    if state.action.supports_transparency() {
                        let cb_size = s(18.0);
                        let cb_y = state.transparent_rect.top
                            + (state.transparent_rect.height() - cb_size) * 0.5;
                        let cb_rc = RectF::xywh(state.transparent_rect.left, cb_y, cb_size, cb_size);
                        let (cb_fill, cb_border) = if state.transparent_bg {
                            (hex_color(C_EMERALD, 1.0), hex_color(C_EMERALD_HOVER, 1.0))
                        } else {
                            (hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER_BRIGHT, 1.0))
                        };
                        fill_and_stroke_round_rect(&rt, cb_rc, s(5.0), cb_fill, cb_border, 1.3);
                        if state.transparent_bg {
                            draw_text(
                                &rt,
                                &dwrite,
                                "✓",
                                cb_rc,
                                "Segoe UI",
                                s(12.0),
                                TextWeight::Bold,
                                hex_color(0x0B1220, 1.0),
                                TextAlign::Center,
                                true,
                                false,
                            );
                        }
                        draw_text(
                            &rt,
                            &dwrite,
                            "Fundo transparente (canal alfa)",
                            RectF::new(
                                cb_rc.right + s(10.0),
                                state.transparent_rect.top,
                                w - pad,
                                state.transparent_rect.bottom,
                            ),
                            "Segoe UI",
                            s(13.0),
                            TextWeight::Normal,
                            hex_color(C_TEXT, 1.0),
                            TextAlign::Left,
                            true,
                            false,
                        );
                    }

                    // Bottom buttons
                    let cancel_hov = state.hovered == Some(HitZone::Cancel);
                    fill_and_stroke_round_rect(
                        &rt,
                        state.cancel_rect,
                        s(9.0),
                        hex_color(if cancel_hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Cancelar",
                        state.cancel_rect,
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );

                    let confirm_hov = state.hovered == Some(HitZone::Confirm);
                    let (conf_fill, conf_border, conf_text) = if !valid {
                        (
                            hex_color(C_SURFACE, 0.7),
                            hex_color(C_BORDER, 0.7),
                            hex_color(C_MUTED, 0.6),
                        )
                    } else if confirm_hov {
                        (
                            hex_color(C_PRIMARY_HOVER, 1.0),
                            hex_color(C_PRIMARY_HOVER, 1.0),
                            hex_color(0x0B1220, 1.0),
                        )
                    } else {
                        (
                            hex_color(C_PRIMARY, 1.0),
                            hex_color(C_PRIMARY_HOVER, 1.0),
                            hex_color(0x0B1220, 1.0),
                        )
                    };
                    fill_and_stroke_round_rect(
                        &rt,
                        state.confirm_rect,
                        s(9.0),
                        conf_fill,
                        conf_border,
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        state.action.confirm_label(),
                        state.confirm_rect,
                        "Segoe UI",
                        s(13.0),
                        TextWeight::Bold,
                        conf_text,
                        TextAlign::Center,
                        true,
                        false,
                    );

                    state.canvas.end_frame(dest_hdc, cw, ch);
                }

                EndPaint(hwnd, &mut ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
