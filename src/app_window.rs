use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::thread::JoinHandle;

use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint,
    GetMonitorInfoW, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, PAINTSTRUCT, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETCUEBANNER, EM_SETMARGINS, EM_SETSEL};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA,
    GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, HICON,
    IDC_ARROW, IDC_HAND, IDC_SIZEALL, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadCursorW,
    LoadImageW, MF_CHECKED, MF_STRING, MINMAXINFO, PostMessageW, RegisterClassExW,
    SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOZORDER, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TPM_LEFTALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenu, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR,
    WM_SETFONT, WM_SHOWWINDOW, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    WS_TABSTOP, WS_VSCROLL,
};

use crate::camera::{
    CameraDevice, CameraError, CameraEvent, CameraFrame, CameraSession, WM_CAMERA_EVENT,
};
use crate::capture;
use crate::d2d_ui::{
    C_AMBER, C_BG, C_BORDER, C_BORDER_BRIGHT, C_DANGER, C_EMERALD, C_EMERALD_HOVER, C_INPUT_BG,
    C_MUTED, C_ORANGE, C_PRIMARY, C_PRIMARY_HOVER, C_SURFACE, C_SURFACE_HOVER, C_TEXT, D2dCanvas,
    RectF, TextAlign, TextWeight, draw_area_capture_icon, draw_camera_frame, draw_camera_icon,
    draw_card_icon, draw_clipboard_icon,
    draw_open_file_icon, draw_others_icon, draw_qr_vector, draw_reader_icon, draw_round_rect,
    draw_text, draw_visibility_icon, fill_and_stroke_round_rect, fill_round_rect, hex_color, rgb,
};
use crate::export;
use crate::payload::{CardItem, FormData, PayloadHint, QrKind, WifiAuth};
use crate::qr_read::{self, ParsedQrContent};
use crate::qr_render::{GeneratedQr, QrEcc, QrStyle, rgb_hex};
use crate::size_dialog::{ExportActionKind, show_size_dialog};
use crate::tray::{
    self, IDM_APPLY_UPDATE, get_available_update_version, is_auto_update_enabled_flag,
    is_minimize_to_tray_flag, show_app_menu,
};
use crate::updater;
use crate::win_util::{
    apply_dark_titlebar, copy_text_to_clipboard, hide_window_immediately, open_image_file_dialog,
    open_url, pick_color_dialog, save_text_file_dialog, set_window_transitions, to_wide,
};

static REGISTER_MAIN_CLASS: Once = Once::new();
const MAIN_CLASS_NAME: &str = "QrGenMainWindowClass";

const WM_MOUSELEAVE: u32 = 0x02A3;
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const EC_LEFTMARGIN: usize = 1;
const EC_RIGHTMARGIN: usize = 2;

/// Opens the camera picker outside of any `&mut AppState` borrow (the menu runs its own message loop).
const WM_PICK_CAMERA: u32 = WM_APP + 11;
const CAMERA_ACCENT: u32 = 0x8B5CF6;
const CAMERA_PRIVACY_SETTINGS_URI: &str = "ms-settings:privacy-webcam";

const TIMER_TOAST_CLEAR: usize = 10;
const TIMER_ANIM: usize = 11;

const COLREF_INPUT_BG: u32 = 0x0020_120B; // #0B1220
const COLREF_TEXT: u32 = 0x00FC_FAF8; // #F8FAFC

const SINGLE_EDIT_COUNT: usize = 8;
const IDC_SINGLE_BASE: isize = 500;
const IDC_MULTI_EDIT: isize = 510;
const IDC_READER_EDIT: isize = 511;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Gallery,
    Others,
    Reader,
    Editor(QrKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldTarget {
    Url,
    WifiSsid,
    WifiPassword,
    ContactFirst,
    ContactLast,
    ContactPhone,
    ContactEmail,
    ContactOrg,
    ContactTitle,
    ContactUrl,
    Text,
    PixKey,
    PixTxId,
    PixName,
    PixCity,
    PixAmount,
    PixDesc,
    WaPhone,
    WaMessage,
    EmailTo,
    EmailSubject,
    EmailBody,
    PhoneNumber,
    SmsNumber,
    SmsMessage,
    GeoLat,
    GeoLon,
    GeoLabel,
    EventTitle,
    EventStart,
    EventEnd,
    EventLocation,
    EventDesc,
    TotpIssuer,
    TotpAccount,
    TotpSecret,
}

#[derive(Clone, Copy)]
struct FieldSpec {
    target: FieldTarget,
    label: &'static str,
    placeholder: &'static str,
    multiline: bool,
    is_password: bool,
    /// Layout span: `(row, col_start_frac, col_width_frac)`
    row: u8,
    col_x: f32,
    col_w: f32,
}

struct ActiveField {
    spec: FieldSpec,
    control_hwnd: HWND,
    frame_rect: RectF,
    label_rect: RectF,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitId {
    HeaderBack,
    HeaderUpdatePill,
    HeaderMenu,
    ToggleCardVisibility(QrKind),
    Card(CardItem),
    ReaderSelectArea,
    ReaderCamera,
    ReaderCameraPick,
    ReaderCameraStop,
    ReaderCameraHelp,
    ReaderOpenFile,
    ReaderPrimaryAction,
    ReaderCopy,
    ReaderSave,
    ReaderClear,
    ClearForm,
    TogglePasswordVis,
    WifiAuth(usize),
    WifiHidden,
    TotpDigits(u8),
    TotpPeriod(u32),
    Ecc(usize),
    Margin(u32),
    ColorFg,
    ColorBg,
    ColorPreset(usize),
    CopyPayload,
    ExportSvg,
    ExportPng,
    ExportJpg,
    ExportCopyImage,
    SvgTransparentToggle,
    CopySvgCode,
}

struct HitRect {
    id: HitId,
    rect: RectF,
}

struct Toast {
    text: String,
    is_error: bool,
}

#[derive(Clone, Copy)]
struct DragCandidate {
    item: CardItem,
    down_x: f32,
    down_y: f32,
    offset_x: f32,
    offset_y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone, Copy)]
struct ActiveDrag {
    item: CardItem,
    cur_x: f32,
    cur_y: f32,
    offset_x: f32,
    offset_y: f32,
    w: f32,
    h: f32,
}

struct AppState {
    tray_hwnd: HWND,
    hwnd: HWND,
    screen: Screen,
    return_screen: Screen,
    main_cards_mask: u32,
    card_order: Vec<CardItem>,
    card_slots: Vec<(CardItem, RectF)>,
    card_anim_pos: HashMap<CardItem, (f32, f32)>,
    anim_active: bool,
    drag_candidate: Option<DragCandidate>,
    active_drag: Option<ActiveDrag>,
    form: FormData,
    style: QrStyle,
    svg_transparent_bg: bool,
    show_wifi_password: bool,
    preview_qr: Option<GeneratedQr>,
    preview_error: Option<String>,
    preview_empty_hint: Option<String>,
    reader_result: Option<ParsedQrContent>,
    reader_source_hint: String,
    reader_error: Option<String>,
    camera: Option<CameraSession>,
    camera_thread: Option<JoinHandle<()>>,
    camera_frame: Option<CameraFrame>,
    camera_devices: Vec<CameraDevice>,
    camera_active: usize,
    /// Only changed by an explicit choice, so it survives that camera being unplugged for a while.
    camera_preferred: Option<String>,
    camera_error: Option<CameraError>,
    single_edits: [HWND; SINGLE_EDIT_COUNT],
    multi_edit: HWND,
    reader_edit: HWND,
    reader_card_rect: RectF,
    active_fields: Vec<ActiveField>,
    hwnd_to_target: HashMap<isize, FieldTarget>,
    hit_rects: Vec<HitRect>,
    qr_stage_rect: RectF,
    hovered: Option<HitId>,
    pressed: Option<HitId>,
    tracking_mouse: bool,
    suppress_edit_events: bool,
    toast: Option<Toast>,
    dpi: i32,
    input_brush: HBRUSH,
    edit_font: HFONT,
    reader_font: HFONT,
    canvas: D2dCanvas,
}

const COLOR_PRESETS: &[(&str, (u8, u8, u8), (u8, u8, u8))] = &[
    ("Clássico", (0x0F, 0x17, 0x2A), (0xFF, 0xFF, 0xFF)),
    ("Azul", (0x03, 0x69, 0xA1), (0xF8, 0xFA, 0xFC)),
    ("Esmeralda", (0x04, 0x78, 0x57), (0xF8, 0xFA, 0xFC)),
    ("Invertido", (0xF8, 0xFA, 0xFC), (0x0F, 0x17, 0x2A)),
];

impl AppState {
    fn s(&self, px: f32) -> f32 {
        px * (self.dpi as f32 / 96.0)
    }

    fn si(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn read_field(&self, target: FieldTarget) -> &str {
        match target {
            FieldTarget::Url => &self.form.url,
            FieldTarget::WifiSsid => &self.form.wifi_ssid,
            FieldTarget::WifiPassword => &self.form.wifi_password,
            FieldTarget::ContactFirst => &self.form.contact_first,
            FieldTarget::ContactLast => &self.form.contact_last,
            FieldTarget::ContactPhone => &self.form.contact_phone,
            FieldTarget::ContactEmail => &self.form.contact_email,
            FieldTarget::ContactOrg => &self.form.contact_org,
            FieldTarget::ContactTitle => &self.form.contact_title,
            FieldTarget::ContactUrl => &self.form.contact_url,
            FieldTarget::Text => &self.form.text,
            FieldTarget::PixKey => &self.form.pix_key,
            FieldTarget::PixTxId => &self.form.pix_txid,
            FieldTarget::PixName => &self.form.pix_name,
            FieldTarget::PixCity => &self.form.pix_city,
            FieldTarget::PixAmount => &self.form.pix_amount,
            FieldTarget::PixDesc => &self.form.pix_desc,
            FieldTarget::WaPhone => &self.form.wa_phone,
            FieldTarget::WaMessage => &self.form.wa_message,
            FieldTarget::EmailTo => &self.form.email_to,
            FieldTarget::EmailSubject => &self.form.email_subject,
            FieldTarget::EmailBody => &self.form.email_body,
            FieldTarget::PhoneNumber => &self.form.phone_number,
            FieldTarget::SmsNumber => &self.form.sms_number,
            FieldTarget::SmsMessage => &self.form.sms_message,
            FieldTarget::GeoLat => &self.form.geo_lat,
            FieldTarget::GeoLon => &self.form.geo_lon,
            FieldTarget::GeoLabel => &self.form.geo_label,
            FieldTarget::EventTitle => &self.form.event_title,
            FieldTarget::EventStart => &self.form.event_start,
            FieldTarget::EventEnd => &self.form.event_end,
            FieldTarget::EventLocation => &self.form.event_location,
            FieldTarget::EventDesc => &self.form.event_description,
            FieldTarget::TotpIssuer => &self.form.totp_issuer,
            FieldTarget::TotpAccount => &self.form.totp_account,
            FieldTarget::TotpSecret => &self.form.totp_secret,
        }
    }

    fn write_field(&mut self, target: FieldTarget, value: String) {
        match target {
            FieldTarget::Url => self.form.url = value,
            FieldTarget::WifiSsid => self.form.wifi_ssid = value,
            FieldTarget::WifiPassword => self.form.wifi_password = value,
            FieldTarget::ContactFirst => self.form.contact_first = value,
            FieldTarget::ContactLast => self.form.contact_last = value,
            FieldTarget::ContactPhone => self.form.contact_phone = value,
            FieldTarget::ContactEmail => self.form.contact_email = value,
            FieldTarget::ContactOrg => self.form.contact_org = value,
            FieldTarget::ContactTitle => self.form.contact_title = value,
            FieldTarget::ContactUrl => self.form.contact_url = value,
            FieldTarget::Text => self.form.text = value,
            FieldTarget::PixKey => self.form.pix_key = value,
            FieldTarget::PixTxId => self.form.pix_txid = value,
            FieldTarget::PixName => self.form.pix_name = value,
            FieldTarget::PixCity => self.form.pix_city = value,
            FieldTarget::PixAmount => self.form.pix_amount = value,
            FieldTarget::PixDesc => self.form.pix_desc = value,
            FieldTarget::WaPhone => self.form.wa_phone = value,
            FieldTarget::WaMessage => self.form.wa_message = value,
            FieldTarget::EmailTo => self.form.email_to = value,
            FieldTarget::EmailSubject => self.form.email_subject = value,
            FieldTarget::EmailBody => self.form.email_body = value,
            FieldTarget::PhoneNumber => self.form.phone_number = value,
            FieldTarget::SmsNumber => self.form.sms_number = value,
            FieldTarget::SmsMessage => self.form.sms_message = value,
            FieldTarget::GeoLat => self.form.geo_lat = value,
            FieldTarget::GeoLon => self.form.geo_lon = value,
            FieldTarget::GeoLabel => self.form.geo_label = value,
            FieldTarget::EventTitle => self.form.event_title = value,
            FieldTarget::EventStart => self.form.event_start = value,
            FieldTarget::EventEnd => self.form.event_end = value,
            FieldTarget::EventLocation => self.form.event_location = value,
            FieldTarget::EventDesc => self.form.event_description = value,
            FieldTarget::TotpIssuer => self.form.totp_issuer = value,
            FieldTarget::TotpAccount => self.form.totp_account = value,
            FieldTarget::TotpSecret => self.form.totp_secret = value,
        }
    }

    fn regenerate_qr(&mut self) {
        let Screen::Editor(kind) = self.screen else {
            self.preview_qr = None;
            self.preview_error = None;
            self.preview_empty_hint = None;
            return;
        };

        match self.form.build_payload(kind) {
            Ok(payload) => match GeneratedQr::generate(&payload, self.style) {
                Ok(qr) => {
                    self.preview_qr = Some(qr);
                    self.preview_error = None;
                    self.preview_empty_hint = None;
                }
                Err(err) => {
                    self.preview_qr = None;
                    self.preview_error = Some(err);
                    self.preview_empty_hint = None;
                }
            },
            Err(PayloadHint::Empty(msg)) => {
                self.preview_qr = None;
                self.preview_error = None;
                self.preview_empty_hint = Some(msg.to_string());
            }
            Err(PayloadHint::Invalid(err)) => {
                self.preview_qr = None;
                self.preview_error = Some(err);
                self.preview_empty_hint = None;
            }
        }
    }

    fn show_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
        });
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST_CLEAR, 2600, None);
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    /// Turns the camera on (or restarts it with another device) and shows the live view.
    fn start_camera(&mut self) {
        self.stop_camera();
        self.reader_result = None;
        self.reader_error = None;
        self.reader_source_hint.clear();
        self.camera = Some(CameraSession::start(
            self.hwnd,
            self.camera_preferred.clone(),
            self.camera_thread.take(),
        ));
        self.sync_layout(true);
    }

    /// Turns the camera off and discards the last frame. Safe to call when it is already off.
    fn stop_camera(&mut self) {
        if let Some(session) = self.camera.take() {
            self.camera_thread = session.stop();
        }
        self.camera_frame = None;
        self.camera_error = None;
    }

    fn handle_camera_event(&mut self) {
        // Messages from a stopped session find no camera (or an empty queue) and are ignored.
        let Some(session) = self.camera.as_ref() else {
            return;
        };
        let frame = session.take_frame();
        let events = session.take_events();
        if frame.is_some() {
            self.camera_frame = frame;
        }
        for event in events {
            match event {
                CameraEvent::Devices { devices, active } => {
                    self.camera_devices = devices;
                    self.camera_active = active;
                    self.sync_layout(false);
                }
                CameraEvent::Decoded(text) => {
                    let source = match self.camera_devices.get(self.camera_active) {
                        Some(device) => format!("Câmera: {}", device.name),
                        None => "Câmera".to_string(),
                    };
                    self.stop_camera();
                    apply_decoded_qr(self, Ok(text), &source);
                }
                CameraEvent::Failed(err) => {
                    self.stop_camera();
                    self.camera_error = Some(err);
                    self.sync_layout(true);
                }
            }
        }
    }

    fn hide_all_edits(&mut self) {
        unsafe {
            for &h in &self.single_edits {
                if !h.is_null() {
                    ShowWindow(h, SW_HIDE);
                }
            }
            if !self.multi_edit.is_null() {
                ShowWindow(self.multi_edit, SW_HIDE);
            }
            if !self.reader_edit.is_null() {
                ShowWindow(self.reader_edit, SW_HIDE);
            }
        }
        self.active_fields.clear();
        self.hwnd_to_target.clear();
    }

    fn visible_cards(&self, screen: Screen) -> Vec<CardItem> {
        match screen {
            Screen::Gallery => self
                .card_order
                .iter()
                .copied()
                .filter(|item| item.is_in_main(self.main_cards_mask))
                .collect(),
            Screen::Others => self
                .card_order
                .iter()
                .copied()
                .filter(|item| matches!(item, CardItem::Kind(k) if !k.is_in_main(self.main_cards_mask)))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn hidden_kinds(&self) -> Vec<QrKind> {
        self.card_order
            .iter()
            .filter_map(|item| match item {
                CardItem::Kind(k) if !k.is_in_main(self.main_cards_mask) => Some(*k),
                _ => None,
            })
            .collect()
    }

    fn compute_grid_slots(&self, cw: f32, ch: f32, items: &[CardItem]) -> Vec<(CardItem, RectF)> {
        let dpi = self.dpi;
        let s = move |px: f32| px * (dpi as f32 / 96.0);
        let pad = s(22.0);
        let header_h = s(58.0);
        let top_area = header_h + s(76.0);
        let grid_rc = RectF::new(pad, top_area, cw - pad, ch - s(24.0));
        let cols = 4usize;
        let rows = ((items.len().max(1) + cols - 1) / cols).max(2);
        let gap = s(14.0);
        let card_w = (grid_rc.width() - gap * (cols - 1) as f32) / cols as f32;
        let card_h = ((grid_rc.height() - gap * (rows - 1) as f32) / rows as f32).min(s(172.0));

        items
            .iter()
            .enumerate()
            .map(|(i, &item)| {
                let c = i % cols;
                let r = i / cols;
                let x = grid_rc.left + (c as f32) * (card_w + gap);
                let y = grid_rc.top + (r as f32) * (card_h + gap);
                (item, RectF::xywh(x, y, card_w, card_h))
            })
            .collect()
    }

    fn sync_layout(&mut self, sync_text: bool) {
        self.sync_layout_anim(sync_text, true);
    }

    fn sync_layout_anim(&mut self, sync_text: bool, snap_anim: bool) {
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(self.hwnd, &mut client);
        }
        let cw = (client.right - client.left) as f32;
        let ch = (client.bottom - client.top) as f32;
        if cw <= 10.0 || ch <= 10.0 {
            return;
        }

        let dpi = self.dpi;
        let s = move |px: f32| px * (dpi as f32 / 96.0);
        let pad = s(22.0);
        let header_h = s(58.0);

        self.hit_rects.clear();

        // Header right buttons
        let menu_w = s(86.0);
        let btn_h = s(32.0);
        let btn_y = (header_h - btn_h) * 0.5;
        let menu_rc = RectF::xywh(cw - pad - menu_w, btn_y, menu_w, btn_h);
        self.hit_rects.push(HitRect {
            id: HitId::HeaderMenu,
            rect: menu_rc,
        });

        if get_available_update_version().is_some() {
            let upd_w = s(142.0);
            let upd_rc = RectF::xywh(menu_rc.left - s(8.0) - upd_w, btn_y, upd_w, btn_h);
            self.hit_rects.push(HitRect {
                id: HitId::HeaderUpdatePill,
                rect: upd_rc,
            });
        }

        match self.screen {
            Screen::Gallery | Screen::Others => {
                self.hide_all_edits();
                if self.screen == Screen::Others {
                    self.hit_rects.push(HitRect {
                        id: HitId::HeaderBack,
                        rect: RectF::xywh(pad, btn_y, s(90.0), btn_h),
                    });
                }

                let visible = self.visible_cards(self.screen);
                self.card_slots = self.compute_grid_slots(cw, ch, &visible);

                let mut needs_anim = false;
                if snap_anim {
                    for &(item, rect) in &self.card_slots {
                        self.card_anim_pos.insert(item, (rect.left, rect.top));
                    }
                    self.anim_active = false;
                    unsafe {
                        KillTimer(self.hwnd, TIMER_ANIM);
                    }
                } else {
                    for &(item, rect) in &self.card_slots {
                        let cur = self
                            .card_anim_pos
                            .entry(item)
                            .or_insert((rect.left, rect.top));
                        if (cur.0 - rect.left).abs() >= 0.5 || (cur.1 - rect.top).abs() >= 0.5 {
                            needs_anim = true;
                        }
                    }
                    if needs_anim && !self.anim_active {
                        self.anim_active = true;
                        unsafe {
                            SetTimer(self.hwnd, TIMER_ANIM, 16, None);
                        }
                    }
                }

                // Push toggle buttons FIRST so they take hit-test priority over the card behind them
                for &(item, slot) in &self.card_slots {
                    if let CardItem::Kind(kind) = item {
                        self.hit_rects.push(HitRect {
                            id: HitId::ToggleCardVisibility(kind),
                            rect: card_toggle_pill_rect(slot, dpi),
                        });
                    }
                }
                for &(item, slot) in &self.card_slots {
                    self.hit_rects.push(HitRect {
                        id: HitId::Card(item),
                        rect: slot,
                    });
                }
            }
            Screen::Reader => {
                self.drag_candidate = None;
                self.active_drag = None;
                self.anim_active = false;
                unsafe {
                    KillTimer(self.hwnd, TIMER_ANIM);
                    for &h in &self.single_edits {
                        if !h.is_null() {
                            ShowWindow(h, SW_HIDE);
                        }
                    }
                    if !self.multi_edit.is_null() {
                        ShowWindow(self.multi_edit, SW_HIDE);
                    }
                }
                self.active_fields.clear();
                self.hwnd_to_target.clear();

                let back_rc = RectF::xywh(pad, btn_y, s(90.0), btn_h);
                self.hit_rects.push(HitRect {
                    id: HitId::HeaderBack,
                    rect: back_rc,
                });

                let body_top = header_h + s(14.0);
                let body_bottom = ch - s(16.0);
                let col_gap = s(16.0);
                let avail_w = cw - pad * 2.0 - col_gap;
                let left_w = (avail_w * 0.44).max(s(340.0));
                let right_x = pad + left_w + col_gap;
                let right_w = cw - pad - right_x;

                let method_card = RectF::new(pad, body_top, pad + left_w, body_bottom);
                let result_card = RectF::new(right_x, body_top, right_x + right_w, body_bottom);
                self.reader_card_rect = result_card;

                // 3 clickable options on the left: Selecionar Área, Usar Câmera & Abrir Arquivo
                // (4th card below is an informational Ctrl+V hint)
                let opt_pad = s(16.0);
                let opt_x = method_card.left + opt_pad;
                let opt_w = method_card.width() - opt_pad * 2.0;
                let opt_h = s(86.0);
                let opt_gap = s(10.0);
                let opt1_y = method_card.top + s(74.0);
                self.hit_rects.push(HitRect {
                    id: HitId::ReaderSelectArea,
                    rect: RectF::xywh(opt_x, opt1_y, opt_w, opt_h),
                });
                self.hit_rects.push(HitRect {
                    id: HitId::ReaderCamera,
                    rect: RectF::xywh(opt_x, opt1_y + opt_h + opt_gap, opt_w, opt_h),
                });
                self.hit_rects.push(HitRect {
                    id: HitId::ReaderOpenFile,
                    rect: RectF::xywh(opt_x, opt1_y + (opt_h + opt_gap) * 2.0, opt_w, opt_h),
                });

                if self.camera.is_some() {
                    let bar_y = result_card.bottom - s(54.0);
                    let stop_w = s(140.0);
                    let stop_rc = RectF::xywh(
                        result_card.right - s(16.0) - stop_w,
                        bar_y,
                        stop_w,
                        s(38.0),
                    );
                    self.hit_rects.push(HitRect {
                        id: HitId::ReaderCameraStop,
                        rect: stop_rc,
                    });
                    if self.camera_devices.len() > 1 {
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderCameraPick,
                            rect: camera_name_rect(result_card, stop_rc, s(1.0)),
                        });
                    }
                } else if self.camera_error.is_some() {
                    let help_w = s(250.0);
                    self.hit_rects.push(HitRect {
                        id: HitId::ReaderCameraHelp,
                        rect: RectF::xywh(
                            (result_card.left + result_card.right - help_w) * 0.5,
                            (result_card.top + result_card.bottom) * 0.5 + s(66.0),
                            help_w,
                            s(38.0),
                        ),
                    });
                }

                if self.reader_result.is_some() || self.reader_error.is_some() {
                    self.hit_rects.push(HitRect {
                        id: HitId::ReaderClear,
                        rect: RectF::xywh(result_card.right - s(88.0), result_card.top + s(14.0), s(74.0), s(26.0)),
                    });
                }

                if let Some(ref parsed) = self.reader_result {
                    let edit_rc = RectF::new(
                        result_card.left + s(16.0),
                        result_card.top + s(86.0),
                        result_card.right - s(16.0),
                        result_card.bottom - s(76.0),
                    );
                    unsafe {
                        if !self.reader_edit.is_null() {
                            if sync_text {
                                let normalized =
                                    parsed.display_text().replace("\r\n", "\n").replace('\n', "\r\n");
                                let wtext = to_wide(&normalized);
                                SetWindowTextW(self.reader_edit, wtext.as_ptr());
                            }
                            SetWindowPos(
                                self.reader_edit,
                                null_mut(),
                                edit_rc.left as i32,
                                edit_rc.top as i32,
                                edit_rc.width().max(20.0) as i32,
                                edit_rc.height().max(20.0) as i32,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            ShowWindow(self.reader_edit, SW_SHOW);
                        }
                    }

                    let act_y = result_card.bottom - s(54.0);
                    let act_h = s(38.0);
                    let act_pad = s(16.0);
                    let act_gap = s(10.0);
                    let total_w = result_card.width() - act_pad * 2.0;

                    if parsed.primary_action_label().is_some() {
                        let prim_w = (total_w * 0.44).max(s(145.0));
                        let small_w = (total_w - prim_w - act_gap * 2.0) * 0.5;
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderPrimaryAction,
                            rect: RectF::xywh(result_card.left + act_pad, act_y, prim_w, act_h),
                        });
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderCopy,
                            rect: RectF::xywh(
                                result_card.left + act_pad + prim_w + act_gap,
                                act_y,
                                small_w,
                                act_h,
                            ),
                        });
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderSave,
                            rect: RectF::xywh(
                                result_card.left + act_pad + prim_w + act_gap * 2.0 + small_w,
                                act_y,
                                small_w,
                                act_h,
                            ),
                        });
                    } else {
                        let btn_w = (total_w - act_gap) * 0.5;
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderCopy,
                            rect: RectF::xywh(result_card.left + act_pad, act_y, btn_w, act_h),
                        });
                        self.hit_rects.push(HitRect {
                            id: HitId::ReaderSave,
                            rect: RectF::xywh(
                                result_card.left + act_pad + btn_w + act_gap,
                                act_y,
                                btn_w,
                                act_h,
                            ),
                        });
                    }
                } else {
                    unsafe {
                        if !self.reader_edit.is_null() {
                            ShowWindow(self.reader_edit, SW_HIDE);
                        }
                    }
                }
            }
            Screen::Editor(kind) => {
                self.drag_candidate = None;
                self.active_drag = None;
                self.anim_active = false;
                unsafe {
                    KillTimer(self.hwnd, TIMER_ANIM);
                    if !self.reader_edit.is_null() {
                        ShowWindow(self.reader_edit, SW_HIDE);
                    }
                }
                // Header back button
                let back_rc = RectF::xywh(pad, btn_y, s(90.0), btn_h);
                self.hit_rects.push(HitRect {
                    id: HitId::HeaderBack,
                    rect: back_rc,
                });

                let body_top = header_h + s(14.0);
                let body_bottom = ch - s(16.0);
                let col_gap = s(16.0);
                let avail_w = cw - pad * 2.0 - col_gap;
                let left_w = (avail_w * 0.49).max(s(370.0));
                let right_x = pad + left_w + col_gap;
                let right_w = cw - pad - right_x;

                let options_h = s(142.0);
                let form_card = RectF::new(pad, body_top, pad + left_w, body_bottom - options_h - s(12.0));
                let options_card = RectF::new(pad, form_card.bottom + s(12.0), pad + left_w, body_bottom);

                // Clear button inside form card header
                self.hit_rects.push(HitRect {
                    id: HitId::ClearForm,
                    rect: RectF::xywh(form_card.right - s(84.0), form_card.top + s(12.0), s(70.0), s(26.0)),
                });

                // Build active fields inside form_card
                self.layout_editor_fields(kind, form_card, sync_text);

                // Extra interactive controls inside form_card (Wi-Fi auth/hidden, TOTP pills)
                match kind {
                    QrKind::Wifi => {
                        let extra_y = form_card.top + s(172.0);
                        let inner_w = form_card.width() - s(28.0);
                        let pill_gap = s(6.0);
                        let pill_w = (inner_w - pill_gap * 3.0) / 4.0;
                        for i in 0..WifiAuth::ALL.len() {
                            let x = form_card.left + s(14.0) + (i as f32) * (pill_w + pill_gap);
                            self.hit_rects.push(HitRect {
                                id: HitId::WifiAuth(i),
                                rect: RectF::xywh(x, extra_y + s(20.0), pill_w, s(30.0)),
                            });
                        }
                        self.hit_rects.push(HitRect {
                            id: HitId::WifiHidden,
                            rect: RectF::xywh(form_card.left + s(14.0), extra_y + s(62.0), s(185.0), s(26.0)),
                        });
                    }
                    QrKind::Totp => {
                        let extra_y = form_card.top + s(172.0);
                        let lx = form_card.left + s(14.0);
                        self.hit_rects.push(HitRect {
                            id: HitId::TotpDigits(6),
                            rect: RectF::xywh(lx, extra_y + s(20.0), s(64.0), s(30.0)),
                        });
                        self.hit_rects.push(HitRect {
                            id: HitId::TotpDigits(8),
                            rect: RectF::xywh(lx + s(70.0), extra_y + s(20.0), s(64.0), s(30.0)),
                        });
                        let px = lx + s(166.0);
                        self.hit_rects.push(HitRect {
                            id: HitId::TotpPeriod(30),
                            rect: RectF::xywh(px, extra_y + s(20.0), s(64.0), s(30.0)),
                        });
                        self.hit_rects.push(HitRect {
                            id: HitId::TotpPeriod(60),
                            rect: RectF::xywh(px + s(70.0), extra_y + s(20.0), s(64.0), s(30.0)),
                        });
                    }
                    _ => {}
                }

                // Options card hit rects
                let opt_in_x = options_card.left + s(14.0);
                let opt_row1_y = options_card.top + s(58.0);
                let ecc_w = s(36.0);
                for i in 0..QrEcc::ALL.len() {
                    self.hit_rects.push(HitRect {
                        id: HitId::Ecc(i),
                        rect: RectF::xywh(opt_in_x + (i as f32) * (ecc_w + s(5.0)), opt_row1_y, ecc_w, s(26.0)),
                    });
                }

                let margin_x = opt_in_x + s(182.0);
                let marg_w = s(34.0);
                for (i, &m) in [2u32, 4, 6].iter().enumerate() {
                    self.hit_rects.push(HitRect {
                        id: HitId::Margin(m),
                        rect: RectF::xywh(margin_x + (i as f32) * (marg_w + s(5.0)), opt_row1_y, marg_w, s(26.0)),
                    });
                }

                let opt_row2_y = options_card.top + s(104.0);
                self.hit_rects.push(HitRect {
                    id: HitId::ColorFg,
                    rect: RectF::xywh(opt_in_x, opt_row2_y, s(110.0), s(26.0)),
                });
                self.hit_rects.push(HitRect {
                    id: HitId::ColorBg,
                    rect: RectF::xywh(opt_in_x + s(116.0), opt_row2_y, s(116.0), s(26.0)),
                });

                let swatch_start_x = options_card.right - s(14.0) - (COLOR_PRESETS.len() as f32) * s(26.0) + s(4.0);
                for i in 0..COLOR_PRESETS.len() {
                    self.hit_rects.push(HitRect {
                        id: HitId::ColorPreset(i),
                        rect: RectF::xywh(swatch_start_x + (i as f32) * s(26.0), opt_row2_y + s(2.0), s(22.0), s(22.0)),
                    });
                }

                // Right column: preview card + export action bar
                let export_bar_h = s(92.0);
                let preview_card = RectF::new(right_x, body_top, right_x + right_w, body_bottom - export_bar_h - s(10.0));
                let export_card = RectF::new(right_x, preview_card.bottom + s(10.0), right_x + right_w, body_bottom);

                // QR stage inside preview card
                let stage_top = preview_card.top + s(42.0);
                let stage_bottom = preview_card.bottom - s(66.0);
                let stage_h = (stage_bottom - stage_top).max(s(120.0));
                let stage_w = (preview_card.width() - s(36.0)).min(stage_h);
                let stage_x = preview_card.left + (preview_card.width() - stage_w) * 0.5;
                let stage_y = stage_top + (stage_h - stage_w) * 0.5;
                self.qr_stage_rect = RectF::xywh(stage_x, stage_y, stage_w, stage_w);

                // Copy payload pill at bottom of preview card
                self.hit_rects.push(HitRect {
                    id: HitId::CopyPayload,
                    rect: RectF::xywh(preview_card.right - s(104.0), preview_card.bottom - s(34.0), s(90.0), s(24.0)),
                });

                // Export buttons
                let ex_pad = s(12.0);
                let ex_gap = s(8.0);
                let ex_btn_w = (export_card.width() - ex_pad * 2.0 - ex_gap * 3.0) / 4.0;
                let ex_btn_y = export_card.top + s(12.0);
                let ex_btn_h = s(38.0);

                for (i, id) in [
                    HitId::ExportSvg,
                    HitId::ExportPng,
                    HitId::ExportJpg,
                    HitId::ExportCopyImage,
                ]
                .iter()
                .enumerate()
                {
                    let x = export_card.left + ex_pad + (i as f32) * (ex_btn_w + ex_gap);
                    self.hit_rects.push(HitRect {
                        id: *id,
                        rect: RectF::xywh(x, ex_btn_y, ex_btn_w, ex_btn_h),
                    });
                }

                let sub_y = ex_btn_y + ex_btn_h + s(8.0);
                self.hit_rects.push(HitRect {
                    id: HitId::SvgTransparentToggle,
                    rect: RectF::xywh(export_card.left + ex_pad, sub_y, s(210.0), s(24.0)),
                });
                self.hit_rects.push(HitRect {
                    id: HitId::CopySvgCode,
                    rect: RectF::xywh(export_card.right - ex_pad - s(134.0), sub_y, s(134.0), s(24.0)),
                });
            }
        }
    }

    fn layout_editor_fields(&mut self, kind: QrKind, form_card: RectF, sync_text: bool) {
        let specs = field_specs_for_kind(kind);
        let dpi = self.dpi;
        let s = move |px: f32| px * (dpi as f32 / 96.0);
        let pad_x = s(14.0);
        let inner_w = form_card.width() - pad_x * 2.0;
        let top_y = form_card.top + s(48.0);
        let row_pitch = s(56.0);
        let label_h = s(18.0);
        let edit_h = s(32.0);

        self.active_fields.clear();
        self.hwnd_to_target.clear();

        let mut single_idx = 0usize;
        let mut used_multi = false;

        if sync_text {
            self.suppress_edit_events = true;
        }

        for spec in specs {
            let ctrl_hwnd = if spec.multiline {
                used_multi = true;
                self.multi_edit
            } else {
                let h = self.single_edits[single_idx];
                single_idx += 1;
                h
            };

            if ctrl_hwnd.is_null() {
                continue;
            }

            let y = top_y + (spec.row as f32) * row_pitch;
            let x = form_card.left + pad_x + spec.col_x * inner_w;
            let w = spec.col_w * inner_w - if spec.col_x + spec.col_w < 0.99 { s(8.0) } else { 0.0 };

            let actual_w = if spec.target == FieldTarget::WifiPassword {
                let toggle_w = s(76.0);
                let toggle_x = x + w - toggle_w;
                self.hit_rects.push(HitRect {
                    id: HitId::TogglePasswordVis,
                    rect: RectF::xywh(toggle_x, y + label_h, toggle_w, edit_h),
                });
                (w - toggle_w - s(6.0)).max(s(80.0))
            } else {
                w
            };

            let actual_edit_h = if spec.multiline {
                (form_card.bottom - s(14.0) - (y + label_h)).max(s(76.0))
            } else {
                edit_h
            };

            let label_rect = RectF::xywh(x, y, actual_w, label_h);
            let frame_rect = RectF::xywh(x, y + label_h, actual_w, actual_edit_h);
            let inset = self.si(if spec.multiline { 6 } else { 5 });

            unsafe {
                if !spec.multiline {
                    let mask_char: WPARAM = if spec.is_password && !self.show_wifi_password {
                        '•' as WPARAM
                    } else {
                        0
                    };
                    SendMessageW(ctrl_hwnd, EM_SETPASSWORDCHAR, mask_char, 0);
                    InvalidateRect(ctrl_hwnd, null(), 1);
                    let cue_w = to_wide(spec.placeholder);
                    SendMessageW(ctrl_hwnd, EM_SETCUEBANNER, 1, cue_w.as_ptr() as LPARAM);
                }

                if sync_text {
                    let val = normalize_crlf(self.read_field(spec.target));
                    let val_w = to_wide(&val);
                    SetWindowTextW(ctrl_hwnd, val_w.as_ptr());
                }

                SetWindowPos(
                    ctrl_hwnd,
                    null_mut(),
                    (frame_rect.left as i32) + inset,
                    (frame_rect.top as i32) + inset,
                    ((frame_rect.width() as i32) - inset * 2).max(20),
                    ((frame_rect.height() as i32) - inset * 2).max(16),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                ShowWindow(ctrl_hwnd, SW_SHOW);
            }

            self.hwnd_to_target.insert(ctrl_hwnd as isize, spec.target);
            self.active_fields.push(ActiveField {
                spec,
                control_hwnd: ctrl_hwnd,
                frame_rect,
                label_rect,
            });
        }

        // Hide unused controls
        unsafe {
            for i in single_idx..SINGLE_EDIT_COUNT {
                if !self.single_edits[i].is_null() {
                    ShowWindow(self.single_edits[i], SW_HIDE);
                }
            }
            if !used_multi && !self.multi_edit.is_null() {
                ShowWindow(self.multi_edit, SW_HIDE);
            }
        }

        if sync_text {
            self.suppress_edit_events = false;
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitId> {
        for hr in &self.hit_rects {
            if hr.rect.contains(x, y) {
                return Some(hr.id);
            }
        }
        None
    }
}

fn card_toggle_pill_rect(card_rc: RectF, dpi: i32) -> RectF {
    let s = |px: f32| px * (dpi as f32 / 96.0);
    RectF::xywh(
        card_rc.right - s(12.0) - s(20.0),
        card_rc.top + s(14.0),
        s(20.0),
        s(20.0),
    )
}

/// Area with the active camera name, beside the stop button. `unit` is one DPI-scaled pixel.
fn camera_name_rect(card: RectF, stop_rc: RectF, unit: f32) -> RectF {
    RectF::new(
        card.left + 16.0 * unit,
        stop_rc.top,
        stop_rc.left - 10.0 * unit,
        stop_rc.bottom,
    )
}

fn apply_decoded_qr(state: &mut AppState, result: Result<String, String>, source_hint: &str) {
    state.reader_source_hint = source_hint.to_string();
    match result {
        Ok(raw) => {
            let parsed = qr_read::parse_qr_content(&raw);
            state.reader_result = Some(parsed);
            state.reader_error = None;
            state.sync_layout(true);
            state.show_toast("QR Code decodificado com sucesso!", false);
        }
        Err(err) => {
            state.reader_result = None;
            state.reader_error = Some(err.clone());
            state.sync_layout(true);
            state.show_toast(err, true);
        }
    }
}

fn field_specs_for_kind(kind: QrKind) -> Vec<FieldSpec> {
    match kind {
        QrKind::Url => vec![FieldSpec {
            target: FieldTarget::Url,
            label: "URL / Endereço do site",
            placeholder: "https://exemplo.com.br",
            multiline: false,
            is_password: false,
            row: 0,
            col_x: 0.0,
            col_w: 1.0,
        }],
        QrKind::Wifi => vec![
            FieldSpec {
                target: FieldTarget::WifiSsid,
                label: "Nome da rede (SSID)",
                placeholder: "MinhaRede_5G",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::WifiPassword,
                label: "Senha da rede",
                placeholder: "Digite a senha do Wi-Fi",
                multiline: false,
                is_password: true,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Contact => vec![
            FieldSpec {
                target: FieldTarget::ContactFirst,
                label: "Nome",
                placeholder: "João",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactLast,
                label: "Sobrenome",
                placeholder: "Silva",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactPhone,
                label: "Telefone",
                placeholder: "+55 11 99999-8888",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactEmail,
                label: "E-mail",
                placeholder: "joao@exemplo.com",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactOrg,
                label: "Empresa",
                placeholder: "Opcional",
                multiline: false,
                is_password: false,
                row: 2,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactTitle,
                label: "Cargo",
                placeholder: "Opcional",
                multiline: false,
                is_password: false,
                row: 2,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::ContactUrl,
                label: "Site (opcional)",
                placeholder: "https://exemplo.com",
                multiline: false,
                is_password: false,
                row: 3,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Text => vec![FieldSpec {
            target: FieldTarget::Text,
            label: "Conteúdo em texto livre",
            placeholder: "Digite o texto aqui...",
            multiline: true,
            is_password: false,
            row: 0,
            col_x: 0.0,
            col_w: 1.0,
        }],
        QrKind::Pix => vec![
            FieldSpec {
                target: FieldTarget::PixKey,
                label: "Chave PIX (CPF/CNPJ, e-mail, celular ou aleatória)",
                placeholder: "chave@exemplo.com ou +5511999998888",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 0.68,
            },
            FieldSpec {
                target: FieldTarget::PixTxId,
                label: "TxID",
                placeholder: "***",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.68,
                col_w: 0.32,
            },
            FieldSpec {
                target: FieldTarget::PixName,
                label: "Nome do recebedor",
                placeholder: "Nome completo",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 0.55,
            },
            FieldSpec {
                target: FieldTarget::PixCity,
                label: "Cidade",
                placeholder: "Sao Paulo",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.55,
                col_w: 0.45,
            },
            FieldSpec {
                target: FieldTarget::PixAmount,
                label: "Valor R$ (opcional)",
                placeholder: "25,00",
                multiline: false,
                is_password: false,
                row: 2,
                col_x: 0.0,
                col_w: 0.38,
            },
            FieldSpec {
                target: FieldTarget::PixDesc,
                label: "Descrição (opcional)",
                placeholder: "Pagamento",
                multiline: false,
                is_password: false,
                row: 2,
                col_x: 0.38,
                col_w: 0.62,
            },
        ],
        QrKind::WhatsApp => vec![
            FieldSpec {
                target: FieldTarget::WaPhone,
                label: "Número com DDI e DDD",
                placeholder: "+55 11 99999-8888",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::WaMessage,
                label: "Mensagem inicial (opcional)",
                placeholder: "Olá! Gostaria de mais informações.",
                multiline: true,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Email => vec![
            FieldSpec {
                target: FieldTarget::EmailTo,
                label: "Destinatário",
                placeholder: "contato@exemplo.com",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::EmailSubject,
                label: "Assunto (opcional)",
                placeholder: "Orçamento",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::EmailBody,
                label: "Mensagem (opcional)",
                placeholder: "Escreva o corpo do e-mail...",
                multiline: true,
                is_password: false,
                row: 2,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Phone => vec![FieldSpec {
            target: FieldTarget::PhoneNumber,
            label: "Número de telefone",
            placeholder: "+55 11 99999-8888",
            multiline: false,
            is_password: false,
            row: 0,
            col_x: 0.0,
            col_w: 1.0,
        }],
        QrKind::Sms => vec![
            FieldSpec {
                target: FieldTarget::SmsNumber,
                label: "Número de destino",
                placeholder: "+55 11 99999-8888",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::SmsMessage,
                label: "Mensagem SMS (opcional)",
                placeholder: "Digite o texto do SMS...",
                multiline: true,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Geo => vec![
            FieldSpec {
                target: FieldTarget::GeoLat,
                label: "Latitude",
                placeholder: "-23.550520",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::GeoLon,
                label: "Longitude",
                placeholder: "-46.633308",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::GeoLabel,
                label: "Nome do local (opcional)",
                placeholder: "Praça da Sé, São Paulo",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Event => vec![
            FieldSpec {
                target: FieldTarget::EventTitle,
                label: "Título do evento",
                placeholder: "Reunião de alinhamento",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::EventStart,
                label: "Início (DD/MM/AAAA HH:MM)",
                placeholder: "10/12/2026 14:00",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::EventEnd,
                label: "Fim (DD/MM/AAAA HH:MM)",
                placeholder: "10/12/2026 15:00",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::EventLocation,
                label: "Local (opcional)",
                placeholder: "Sala 3 ou link da chamada",
                multiline: false,
                is_password: false,
                row: 2,
                col_x: 0.0,
                col_w: 1.0,
            },
            FieldSpec {
                target: FieldTarget::EventDesc,
                label: "Descrição (opcional)",
                placeholder: "Detalhes do compromisso",
                multiline: false,
                is_password: false,
                row: 3,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
        QrKind::Totp => vec![
            FieldSpec {
                target: FieldTarget::TotpIssuer,
                label: "Serviço / Emissor",
                placeholder: "GitHub",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.0,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::TotpAccount,
                label: "Conta / E-mail",
                placeholder: "usuario@exemplo.com",
                multiline: false,
                is_password: false,
                row: 0,
                col_x: 0.5,
                col_w: 0.5,
            },
            FieldSpec {
                target: FieldTarget::TotpSecret,
                label: "Chave secreta Base32",
                placeholder: "JBSWY3DPEHP3PKPX",
                multiline: false,
                is_password: false,
                row: 1,
                col_x: 0.0,
                col_w: 1.0,
            },
        ],
    }
}

fn normalize_crlf(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut prev_cr = false;
    for ch in s.chars() {
        if ch == '\n' && !prev_cr {
            out.push('\r');
        }
        out.push(ch);
        prev_cr = ch == '\r';
    }
    out
}

fn strip_cr(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "")
}

pub fn create_main_window(tray_hwnd: HWND, start_hidden: bool) -> HWND {
    let Ok(canvas) = D2dCanvas::new() else {
        return null_mut();
    };

    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide(MAIN_CLASS_NAME);
        let app_icon = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            32,
            32,
            LR_DEFAULTCOLOR,
        ) as HICON;
        let sm_icon = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            16,
            16,
            LR_DEFAULTCOLOR,
        ) as HICON;

        REGISTER_MAIN_CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(main_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: app_icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: sm_icon,
            };
            RegisterClassExW(&wc);
        });

        let title = to_wide("QR Gen — Gerador de QR Code");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            0,
            0,
            1040,
            700,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );

        if hwnd.is_null() {
            if !app_icon.is_null() {
                DestroyIcon(app_icon);
            }
            if !sm_icon.is_null() {
                DestroyIcon(sm_icon);
            }
            return null_mut();
        }

        apply_dark_titlebar(hwnd);

        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let si = |px: i32| (px * dpi + 48) / 96;
        let win_w = si(1040);
        let win_h = si(700);

        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let hmon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let (pos_x, pos_y) = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let wr = mi.rcWork;
            (
                wr.left + ((wr.right - wr.left) - win_w) / 2,
                wr.top + ((wr.bottom - wr.top) - win_h) / 2,
            )
        } else {
            (120, 80)
        };

        SetWindowPos(hwnd, null_mut(), pos_x, pos_y, win_w, win_h, SWP_NOZORDER);

        let edit_class = to_wide("EDIT");
        let font_name = to_wide("Segoe UI");
        let edit_font = CreateFontW(
            -si(14),
            0,
            0,
            0,
            400,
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
        let reader_font = CreateFontW(
            -si(13),
            0,
            0,
            0,
            400,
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
        let empty_w = to_wide("");
        let margin_px = si(4) as usize;

        let mut single_edits = [null_mut(); SINGLE_EDIT_COUNT];
        for (i, slot) in single_edits.iter_mut().enumerate() {
            let h = CreateWindowExW(
                0,
                edit_class.as_ptr(),
                empty_w.as_ptr(),
                WS_CHILD | WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                0,
                0,
                10,
                10,
                hwnd,
                (IDC_SINGLE_BASE + i as isize) as _,
                hinstance,
                null(),
            );
            if !h.is_null() {
                SendMessageW(h, WM_SETFONT, edit_font as WPARAM, 1);
                SendMessageW(
                    h,
                    EM_SETMARGINS,
                    EC_LEFTMARGIN | EC_RIGHTMARGIN,
                    ((margin_px << 16) | margin_px) as LPARAM,
                );
            }
            *slot = h;
        }

        let multi_edit = CreateWindowExW(
            0,
            edit_class.as_ptr(),
            empty_w.as_ptr(),
            WS_CHILD
                | WS_TABSTOP
                | WS_VSCROLL
                | (ES_MULTILINE as u32)
                | (ES_AUTOVSCROLL as u32),
            0,
            0,
            10,
            10,
            hwnd,
            IDC_MULTI_EDIT as _,
            hinstance,
            null(),
        );
        if !multi_edit.is_null() {
            SendMessageW(multi_edit, WM_SETFONT, edit_font as WPARAM, 1);
            SendMessageW(
                multi_edit,
                EM_SETMARGINS,
                EC_LEFTMARGIN | EC_RIGHTMARGIN,
                ((margin_px << 16) | margin_px) as LPARAM,
            );
        }

        let reader_edit = CreateWindowExW(
            0,
            edit_class.as_ptr(),
            empty_w.as_ptr(),
            WS_CHILD
                | WS_VSCROLL
                | (ES_MULTILINE as u32)
                | (ES_AUTOVSCROLL as u32)
                | (ES_READONLY as u32),
            0,
            0,
            10,
            10,
            hwnd,
            IDC_READER_EDIT as _,
            hinstance,
            null(),
        );
        if !reader_edit.is_null() {
            SendMessageW(reader_edit, WM_SETFONT, reader_font as WPARAM, 1);
            SendMessageW(
                reader_edit,
                EM_SETMARGINS,
                EC_LEFTMARGIN | EC_RIGHTMARGIN,
                ((margin_px << 16) | margin_px) as LPARAM,
            );
        }

        let main_cards_mask = updater::load_main_cards_mask();
        let card_order = updater::load_card_order();

        let mut state = Box::new(AppState {
            tray_hwnd,
            hwnd,
            screen: Screen::Gallery,
            return_screen: Screen::Gallery,
            main_cards_mask,
            card_order,
            card_slots: Vec::new(),
            card_anim_pos: HashMap::new(),
            anim_active: false,
            drag_candidate: None,
            active_drag: None,
            form: FormData::default(),
            style: QrStyle::default(),
            svg_transparent_bg: false,
            show_wifi_password: false,
            preview_qr: None,
            preview_error: None,
            preview_empty_hint: None,
            reader_result: None,
            reader_source_hint: String::new(),
            reader_error: None,
            camera: None,
            camera_thread: None,
            camera_frame: None,
            camera_devices: Vec::new(),
            camera_active: 0,
            camera_preferred: updater::load_preferred_camera(),
            camera_error: None,
            single_edits,
            multi_edit,
            reader_edit,
            reader_card_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            active_fields: Vec::new(),
            hwnd_to_target: HashMap::new(),
            hit_rects: Vec::new(),
            qr_stage_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            hovered: None,
            pressed: None,
            tracking_mouse: false,
            suppress_edit_events: false,
            toast: None,
            dpi,
            input_brush: CreateSolidBrush(COLREF_INPUT_BG),
            edit_font,
            reader_font,
            canvas,
        });

        state.sync_layout(false);
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut AppState) as isize,
        );
        std::mem::forget(state);

        if !start_hidden {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }

        hwnd
    }
}

pub fn show_or_focus_main_window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, null(), 0);
    }
}

pub fn hide_main_window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn refresh_main_window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if !ptr.is_null() {
            (*ptr).sync_layout(false);
        }
        InvalidateRect(hwnd, null(), 0);
    }
}

pub fn handle_tab_key(hwnd: HWND, reverse: bool) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if ptr.is_null() {
            return false;
        }
        let state = &*ptr;
        if state.active_fields.is_empty() {
            return false;
        }
        let focused = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
        let cur_idx = state
            .active_fields
            .iter()
            .position(|f| f.control_hwnd == focused);
        let len = state.active_fields.len();
        let next_idx = match (cur_idx, reverse) {
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        let target_hwnd = state.active_fields[next_idx].control_hwnd;
        SetFocus(target_hwnd);
        if !state.active_fields[next_idx].spec.multiline {
            SendMessageW(target_hwnd, EM_SETSEL, 0, -1);
        }
        true
    }
}

pub fn handle_escape_key(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if ptr.is_null() {
            return false;
        }
        let state = &mut *ptr;
        if let Some(drag) = state.active_drag.take() {
            ReleaseCapture();
            state.card_anim_pos.insert(drag.item, (drag.cur_x, drag.cur_y));
            state.sync_layout_anim(false, false);
            InvalidateRect(hwnd, null(), 0);
            return true;
        }
        match state.screen {
            Screen::Editor(_) => {
                state.screen = state.return_screen;
                state.sync_layout(false);
                InvalidateRect(hwnd, null(), 0);
                true
            }
            Screen::Others | Screen::Reader => {
                state.stop_camera();
                state.screen = Screen::Gallery;
                state.sync_layout(false);
                InvalidateRect(hwnd, null(), 0);
                true
            }
            Screen::Gallery => false,
        }
    }
}

pub fn handle_ctrl_v(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if ptr.is_null() {
            return false;
        }
        let state = &mut *ptr;
        if state.screen != Screen::Reader {
            return false;
        }
        state.stop_camera();
        let res = qr_read::read_clipboard_image_gray().and_then(|gray| {
            qr_read::decode_qr_from_gray(&gray)
                .ok_or_else(|| "Nenhum QR Code foi encontrado na imagem colada.".to_string())
        });
        apply_decoded_qr(state, res, "Colado da área de transferência (Ctrl+V)");
        InvalidateRect(hwnd, null(), 0);
        true
    }
}

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam & 0xFFFF) as i16 as f32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lparam as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = state.si(860);
                mmi.ptMinTrackSize.y = state.si(600);
                0
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam & 0xFFFF) as i32;
                if new_dpi >= 96 {
                    state.dpi = new_dpi;
                    DeleteObject(state.edit_font);
                    DeleteObject(state.reader_font);
                    let font_name = to_wide("Segoe UI");
                    state.edit_font = CreateFontW(
                        -state.si(14),
                        0,
                        0,
                        0,
                        400,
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
                    state.reader_font = CreateFontW(
                        -state.si(13),
                        0,
                        0,
                        0,
                        400,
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
                    for &h in &state.single_edits {
                        if !h.is_null() {
                            SendMessageW(h, WM_SETFONT, state.edit_font as WPARAM, 1);
                        }
                    }
                    if !state.multi_edit.is_null() {
                        SendMessageW(state.multi_edit, WM_SETFONT, state.edit_font as WPARAM, 1);
                    }
                    if !state.reader_edit.is_null() {
                        SendMessageW(state.reader_edit, WM_SETFONT, state.reader_font as WPARAM, 1);
                    }
                }
                let suggested = &*(lparam as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                state.sync_layout(false);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_SHOWWINDOW => {
                // Hiding to the tray must never leave the camera running in the background.
                if wparam == 0 {
                    state.stop_camera();
                    state.sync_layout(false);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CAMERA_EVENT => {
                state.handle_camera_event();
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PICK_CAMERA => {
                let names: Vec<String> =
                    state.camera_devices.iter().map(|d| d.name.clone()).collect();
                let active = state.camera_active;
                let anchor = state
                    .hit_rects
                    .iter()
                    .find(|h| h.id == HitId::ReaderCameraPick)
                    .map(|h| h.rect);
                if let Some(rc) = anchor {
                    // Frames keep arriving while the menu is open, so `state` is only touched
                    // again through a fresh borrow afterwards.
                    if let Some(index) = show_camera_menu(hwnd, rc, &names, active) {
                        let state = &mut *ptr;
                        if state.camera.is_some() && index != state.camera_active {
                            if let Some(device) = state.camera_devices.get(index) {
                                updater::save_preferred_camera(&device.link);
                                state.camera_preferred = Some(device.link.clone());
                            }
                            state.start_camera();
                            InvalidateRect(hwnd, null(), 0);
                        }
                    }
                }
                0
            }
            WM_SIZE => {
                if wparam == SIZE_MINIMIZED as usize {
                    state.stop_camera();
                }
                state.sync_layout(false);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_CLOSE => {
                if is_minimize_to_tray_flag() {
                    hide_main_window(hwnd);
                    tray::notify_minimized_to_tray();
                } else {
                    DestroyWindow(state.tray_hwnd);
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_TOAST_CLEAR);
                KillTimer(hwnd, TIMER_ANIM);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                DeleteObject(boxed.input_brush);
                DeleteObject(boxed.edit_font);
                DeleteObject(boxed.reader_font);
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let hdc = wparam as HDC;
                SetTextColor(hdc, COLREF_TEXT);
                SetBkColor(hdc, COLREF_INPUT_BG);
                state.input_brush as LRESULT
            }
            WM_SETCURSOR => {
                if state.active_drag.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                    return 1;
                }
                if state.hovered.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_COMMAND => {
                let code = ((wparam >> 16) & 0xFFFF) as u32;
                let ctrl_hwnd = lparam as HWND;
                if code == EN_CHANGE && !state.suppress_edit_events && !ctrl_hwnd.is_null() {
                    if let Some(&target) = state.hwnd_to_target.get(&(ctrl_hwnd as isize)) {
                        let len = GetWindowTextLengthW(ctrl_hwnd);
                        let text = if len > 0 {
                            let mut buf = vec![0u16; (len + 1) as usize];
                            let copied =
                                GetWindowTextW(ctrl_hwnd, buf.as_mut_ptr(), buf.len() as i32)
                                    as usize;
                            strip_cr(&String::from_utf16_lossy(&buf[..copied]))
                        } else {
                            String::new()
                        };
                        state.write_field(target, text);
                        state.regenerate_qr();
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_TIMER => {
                if wparam == TIMER_TOAST_CLEAR {
                    KillTimer(hwnd, TIMER_TOAST_CLEAR);
                    state.toast = None;
                    InvalidateRect(hwnd, null(), 0);
                } else if wparam == TIMER_ANIM {
                    let dragged_item = state.active_drag.map(|d| d.item);
                    let mut still_moving = false;
                    for &(item, target) in &state.card_slots {
                        if Some(item) == dragged_item {
                            continue;
                        }
                        let cur = state
                            .card_anim_pos
                            .entry(item)
                            .or_insert((target.left, target.top));
                        let dx = target.left - cur.0;
                        let dy = target.top - cur.1;
                        if dx.abs() > 0.6 || dy.abs() > 0.6 {
                            cur.0 += dx * 0.28;
                            cur.1 += dy * 0.28;
                            still_moving = true;
                        } else {
                            cur.0 = target.left;
                            cur.1 = target.top;
                        }
                    }
                    if !still_moving && state.active_drag.is_none() {
                        state.anim_active = false;
                        KillTimer(hwnd, TIMER_ANIM);
                    }
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_MOUSEMOVE => {
                if !state.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    state.tracking_mouse = true;
                }
                let (x, y) = lparam_xy(lparam);

                if let Some(cand) = state.drag_candidate {
                    if (x - cand.down_x).hypot(y - cand.down_y) > state.s(6.0) {
                        state.drag_candidate = None;
                        state.pressed = None;
                        state.active_drag = Some(ActiveDrag {
                            item: cand.item,
                            cur_x: x - cand.offset_x,
                            cur_y: y - cand.offset_y,
                            offset_x: cand.offset_x,
                            offset_y: cand.offset_y,
                            w: cand.w,
                            h: cand.h,
                        });
                        SetCapture(hwnd);
                        SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                    }
                }

                if let Some(ref mut drag) = state.active_drag {
                    drag.cur_x = x - drag.offset_x;
                    drag.cur_y = y - drag.offset_y;
                    let dragged_item = drag.item;
                    let cx = drag.cur_x + drag.w * 0.5;
                    let cy = drag.cur_y + drag.h * 0.5;

                    let from_slot = state.card_slots.iter().position(|(it, _)| *it == dragged_item);
                    let to_slot = state.card_slots.iter().position(|(_, rc)| rc.contains(cx, cy));
                    if let (Some(from), Some(to)) = (from_slot, to_slot) {
                        if from != to && state.card_slots[to].0 != CardItem::Others {
                            let visible: Vec<CardItem> =
                                state.card_slots.iter().map(|(it, _)| *it).collect();
                            if CardItem::reorder_visible_item(
                                &mut state.card_order,
                                &visible,
                                from,
                                to,
                            ) {
                                state.sync_layout_anim(false, false);
                            }
                        }
                    }
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }

                let hit = state.hit_test(x, y);
                if hit != state.hovered {
                    state.hovered = hit;
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_MOUSELEAVE => {
                state.tracking_mouse = false;
                if state.active_drag.is_none()
                    && (state.hovered.is_some() || state.pressed.is_some())
                {
                    state.hovered = None;
                    state.pressed = None;
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                let hit = state.hit_test(x, y);
                state.pressed = hit;
                state.drag_candidate = None;
                if let Some(HitId::Card(item)) = hit {
                    if item != CardItem::Others
                        && matches!(state.screen, Screen::Gallery | Screen::Others)
                    {
                        if let Some((_, slot_rc)) =
                            state.card_slots.iter().find(|(it, _)| *it == item)
                        {
                            let (ax, ay) = state
                                .card_anim_pos
                                .get(&item)
                                .copied()
                                .unwrap_or((slot_rc.left, slot_rc.top));
                            state.drag_candidate = Some(DragCandidate {
                                item,
                                down_x: x,
                                down_y: y,
                                offset_x: x - ax,
                                offset_y: y - ay,
                                w: slot_rc.width(),
                                h: slot_rc.height(),
                            });
                        }
                    }
                }
                if hit.is_some() {
                    SetFocus(hwnd);
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_xy(lparam);
                state.drag_candidate = None;
                if let Some(drag) = state.active_drag.take() {
                    ReleaseCapture();
                    state.card_anim_pos.insert(drag.item, (drag.cur_x, drag.cur_y));
                    updater::save_card_order(&state.card_order);
                    state.sync_layout_anim(false, false);
                    state.hovered = state.hit_test(x, y);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }

                let hit = state.hit_test(x, y);
                let was_pressed = state.pressed.take();
                if let Some(id) = hit {
                    if was_pressed == Some(id) {
                        handle_click(state, id);
                    }
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_CAPTURECHANGED => {
                state.drag_candidate = None;
                if let Some(drag) = state.active_drag.take() {
                    state.card_anim_pos.insert(drag.item, (drag.cur_x, drag.cur_y));
                    updater::save_card_order(&state.card_order);
                    state.sync_layout_anim(false, false);
                    InvalidateRect(hwnd, null(), 0);
                }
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

                render_main_window(state, cw, ch, dest_hdc);
                EndPaint(hwnd, &mut ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Shows the camera list below `anchor` (client coordinates) and returns the chosen index.
fn show_camera_menu(hwnd: HWND, anchor: RectF, names: &[String], active: usize) -> Option<usize> {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (i, name) in names.iter().enumerate() {
            let flags = MF_STRING | if i == active { MF_CHECKED } else { 0 };
            // `&` would be taken as a keyboard accelerator.
            let label = to_wide(&name.replace('&', "&&"));
            AppendMenuW(menu, flags, i + 1, label.as_ptr());
        }
        let mut pos = POINT {
            x: anchor.left as i32,
            y: anchor.bottom as i32,
        };
        ClientToScreen(hwnd, &mut pos);
        let chosen = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            pos.x,
            pos.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        usize::try_from(chosen).ok()?.checked_sub(1)
    }
}

fn handle_click(state: &mut AppState, id: HitId) {
    match id {
        HitId::HeaderBack => {
            state.screen = match state.screen {
                Screen::Editor(_) => state.return_screen,
                Screen::Others | Screen::Reader | Screen::Gallery => Screen::Gallery,
            };
            state.stop_camera();
            state.sync_layout(false);
        }
        HitId::HeaderUpdatePill => unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                state.tray_hwnd,
                WM_COMMAND,
                IDM_APPLY_UPDATE,
                0,
            );
        },
        HitId::HeaderMenu => {
            if let Some(hr) = state.hit_rects.iter().find(|h| h.id == HitId::HeaderMenu) {
                let mut pt = POINT {
                    x: hr.rect.right as i32,
                    y: hr.rect.bottom as i32,
                };
                unsafe {
                    ClientToScreen(state.hwnd, &mut pt);
                }
                show_app_menu(state.tray_hwnd, pt.x, pt.y, true);
                state.sync_layout(false);
            }
        }
        HitId::ToggleCardVisibility(kind) => {
            if kind.is_in_main(state.main_cards_mask) {
                state.main_cards_mask &= !kind.bit_mask();
                state.show_toast(format!("{} movido para Outros.", kind.title()), false);
            } else {
                state.main_cards_mask |= kind.bit_mask();
                state.show_toast(format!("{} exibido na tela principal.", kind.title()), false);
            }
            updater::save_main_cards_mask(state.main_cards_mask);
            state.sync_layout_anim(false, false);
        }
        HitId::Card(item) => match item {
            CardItem::Reader => {
                state.screen = Screen::Reader;
                state.sync_layout(true);
            }
            CardItem::Others => {
                state.screen = Screen::Others;
                state.sync_layout(false);
            }
            CardItem::Kind(kind) => {
                state.return_screen = if state.screen == Screen::Others {
                    Screen::Others
                } else {
                    Screen::Gallery
                };
                state.screen = Screen::Editor(kind);
                state.sync_layout(true);
                state.regenerate_qr();
                if let Some(first) = state.active_fields.first() {
                    unsafe {
                        SetFocus(first.control_hwnd);
                    }
                }
            }
        },
        HitId::ReaderCamera => {
            if state.camera.is_some() {
                state.stop_camera();
                state.sync_layout(true);
            } else {
                state.start_camera();
            }
        }
        HitId::ReaderCameraStop => {
            state.stop_camera();
            state.sync_layout(true);
        }
        HitId::ReaderCameraPick => unsafe {
            PostMessageW(state.hwnd, WM_PICK_CAMERA, 0, 0);
        },
        HitId::ReaderCameraHelp => match state.camera_error {
            Some(CameraError::Blocked) => open_url(CAMERA_PRIVACY_SETTINGS_URI),
            _ => state.start_camera(),
        },
        HitId::ReaderSelectArea => {
            state.stop_camera();
            hide_window_immediately(state.hwnd);
            let captured = capture::select_screen_region();
            unsafe {
                ShowWindow(state.hwnd, SW_SHOW);
                SetForegroundWindow(state.hwnd);
            }
            set_window_transitions(state.hwnd, true);
            if let Some(gray) = captured {
                let res = qr_read::decode_qr_from_gray(&gray)
                    .ok_or_else(|| "Nenhum QR Code foi encontrado na área selecionada.".to_string());
                apply_decoded_qr(state, res, "Captura de área da tela");
            }
        }
        HitId::ReaderOpenFile => {
            state.stop_camera();
            state.sync_layout(true);
            if let Some(path) = open_image_file_dialog(state.hwnd) {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("imagem")
                    .to_string();
                let res = qr_read::decode_qr_from_image_file(&path);
                apply_decoded_qr(state, res, &format!("Arquivo: {fname}"));
            }
        }
        HitId::ReaderPrimaryAction => {
            if let Some(ref parsed) = state.reader_result {
                match qr_read::perform_primary_action(state.hwnd, parsed) {
                    Ok(Some(msg)) => state.show_toast(msg, false),
                    Ok(None) => {}
                    Err(e) => state.show_toast(e, true),
                }
            }
        }
        HitId::ReaderCopy => {
            if let Some(ref parsed) = state.reader_result {
                let mut selected_text: Option<String> = None;
                if !state.reader_edit.is_null() {
                    let mut sel_start: u32 = 0;
                    let mut sel_end: u32 = 0;
                    unsafe {
                        SendMessageW(
                            state.reader_edit,
                            EM_GETSEL,
                            &mut sel_start as *mut u32 as WPARAM,
                            &mut sel_end as *mut u32 as LPARAM,
                        );
                        if sel_end > sel_start {
                            let len = GetWindowTextLengthW(state.reader_edit);
                            if len > 0 {
                                let mut buf = vec![0u16; (len + 1) as usize];
                                let copied = GetWindowTextW(
                                    state.reader_edit,
                                    buf.as_mut_ptr(),
                                    buf.len() as i32,
                                ) as usize;
                                let s = (sel_start as usize).min(copied);
                                let e = (sel_end as usize).min(copied);
                                if e > s {
                                    selected_text = Some(
                                        String::from_utf16_lossy(&buf[s..e]).replace("\r\n", "\n"),
                                    );
                                }
                            }
                        }
                    }
                }
                let to_copy = selected_text
                    .as_deref()
                    .unwrap_or_else(|| parsed.default_copy_text());
                match copy_text_to_clipboard(to_copy) {
                    Ok(()) => state.show_toast(
                        if selected_text.is_some() {
                            "Trecho selecionado copiado!"
                        } else {
                            "Conteúdo copiado para a área de transferência!"
                        },
                        false,
                    ),
                    Err(e) => state.show_toast(e, true),
                }
            }
        }
        HitId::ReaderSave => {
            if let Some(ref parsed) = state.reader_result {
                if let Some(path) = save_text_file_dialog(state.hwnd, "qrcode-lido.txt") {
                    let content = if matches!(parsed, ParsedQrContent::Wifi(_)) {
                        parsed.display_text()
                    } else {
                        parsed.raw_text().to_string()
                    };
                    match std::fs::write(&path, content.as_bytes()) {
                        Ok(()) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("arquivo");
                            state.show_toast(format!("Conteúdo salvo: {name}"), false);
                        }
                        Err(e) => state.show_toast(format!("Falha ao salvar: {e}"), true),
                    }
                }
            }
        }
        HitId::ReaderClear => {
            state.reader_result = None;
            state.reader_error = None;
            state.reader_source_hint.clear();
            state.sync_layout(true);
        }
        HitId::ClearForm => {
            if let Screen::Editor(kind) = state.screen {
                state.form.clear_kind(kind);
                state.sync_layout(true);
                state.regenerate_qr();
                state.show_toast("Campos limpos.", false);
            }
        }
        HitId::TogglePasswordVis => {
            state.show_wifi_password = !state.show_wifi_password;
            state.sync_layout(false);
        }
        HitId::WifiAuth(idx) => {
            if let Some(&auth) = WifiAuth::ALL.get(idx) {
                state.form.wifi_auth = auth;
                state.regenerate_qr();
            }
        }
        HitId::WifiHidden => {
            state.form.wifi_hidden = !state.form.wifi_hidden;
            state.regenerate_qr();
        }
        HitId::TotpDigits(d) => {
            state.form.totp_digits = d;
            state.regenerate_qr();
        }
        HitId::TotpPeriod(p) => {
            state.form.totp_period = p;
            state.regenerate_qr();
        }
        HitId::Ecc(idx) => {
            if let Some(&ecc) = QrEcc::ALL.get(idx) {
                state.style.ecc = ecc;
                state.regenerate_qr();
            }
        }
        HitId::Margin(m) => {
            state.style.quiet_zone = m;
            state.regenerate_qr();
        }
        HitId::ColorFg => {
            if let Some(c) = pick_color_dialog(state.hwnd, state.style.fg_rgb) {
                state.style.fg_rgb = c;
                state.regenerate_qr();
            }
        }
        HitId::ColorBg => {
            if let Some(c) = pick_color_dialog(state.hwnd, state.style.bg_rgb) {
                state.style.bg_rgb = c;
                state.regenerate_qr();
            }
        }
        HitId::ColorPreset(idx) => {
            if let Some(&(_, fg, bg)) = COLOR_PRESETS.get(idx) {
                state.style.fg_rgb = fg;
                state.style.bg_rgb = bg;
                state.regenerate_qr();
            }
        }
        HitId::CopyPayload => {
            if let Some(ref qr) = state.preview_qr {
                match copy_text_to_clipboard(&qr.payload) {
                    Ok(()) => state.show_toast("Conteúdo copiado para a área de transferência!", false),
                    Err(e) => state.show_toast(e, true),
                }
            }
        }
        HitId::SvgTransparentToggle => {
            state.svg_transparent_bg = !state.svg_transparent_bg;
        }
        HitId::CopySvgCode => {
            if let Some(ref qr) = state.preview_qr {
                match export::copy_svg_code_to_clipboard(qr, state.svg_transparent_bg) {
                    Ok(()) => state.show_toast("Código SVG copiado!", false),
                    Err(e) => state.show_toast(e, true),
                }
            }
        }
        HitId::ExportSvg => {
            let stem = match state.screen {
                Screen::Editor(k) => k.default_file_stem(),
                _ => "qrcode",
            };
            if let Some(ref qr) = state.preview_qr {
                match export::save_svg_with_dialog(state.hwnd, qr, stem, state.svg_transparent_bg) {
                    Ok(Some(p)) => {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("SVG");
                        state.show_toast(format!("SVG salvo: {name}"), false);
                    }
                    Ok(None) => {}
                    Err(e) => state.show_toast(e, true),
                }
            }
        }
        HitId::ExportPng => {
            let stem = match state.screen {
                Screen::Editor(k) => k.default_file_stem(),
                _ => "qrcode",
            };
            if let Some(qr) = state.preview_qr.clone() {
                if let Some(choice) =
                    show_size_dialog(state.hwnd, &qr, ExportActionKind::SavePng, state.svg_transparent_bg)
                {
                    match export::save_png_with_dialog(
                        state.hwnd,
                        &qr,
                        choice.size_px,
                        choice.transparent_bg,
                        stem,
                    ) {
                        Ok(Some(p)) => {
                            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("PNG");
                            state.show_toast(
                                format!("PNG ({}×{} px) salvo: {name}", choice.size_px, choice.size_px),
                                false,
                            );
                        }
                        Ok(None) => {}
                        Err(e) => state.show_toast(e, true),
                    }
                }
            }
        }
        HitId::ExportJpg => {
            let stem = match state.screen {
                Screen::Editor(k) => k.default_file_stem(),
                _ => "qrcode",
            };
            if let Some(qr) = state.preview_qr.clone() {
                if let Some(choice) =
                    show_size_dialog(state.hwnd, &qr, ExportActionKind::SaveJpg, false)
                {
                    match export::save_jpg_with_dialog(state.hwnd, &qr, choice.size_px, stem) {
                        Ok(Some(p)) => {
                            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("JPG");
                            state.show_toast(
                                format!("JPG ({}×{} px) salvo: {name}", choice.size_px, choice.size_px),
                                false,
                            );
                        }
                        Ok(None) => {}
                        Err(e) => state.show_toast(e, true),
                    }
                }
            }
        }
        HitId::ExportCopyImage => {
            if let Some(qr) = state.preview_qr.clone() {
                if let Some(choice) = show_size_dialog(
                    state.hwnd,
                    &qr,
                    ExportActionKind::CopyImage,
                    state.svg_transparent_bg,
                ) {
                    match export::copy_qr_image_to_clipboard(
                        &qr,
                        choice.size_px,
                        choice.transparent_bg,
                    ) {
                        Ok(()) => state.show_toast(
                            format!("QR ({}×{} px) copiado para a área de transferência!", choice.size_px, choice.size_px),
                            false,
                        ),
                        Err(e) => state.show_toast(e, true),
                    }
                }
            }
        }
    }
}

fn render_main_window(state: &mut AppState, cw: i32, ch: i32, dest_hdc: HDC) {
    let Some(rt) = state.canvas.begin_frame(cw, ch) else {
        return;
    };
    let dwrite = state.canvas.dwrite.clone();
    let s = |px: f32| state.s(px);
    let w = cw as f32;
    let h = ch as f32;
    let pad = s(22.0);
    let header_h = s(58.0);

    unsafe {
        rt.Clear(Some(&hex_color(C_BG, 1.0)));

        // Top header bar
        let header_bg = RectF::xywh(0.0, 0.0, w, header_h);
        fill_round_rect(&rt, header_bg, 0.0, hex_color(0x0B1220, 1.0));
        let sep = RectF::xywh(0.0, header_h - 1.0, w, 1.0);
        fill_round_rect(&rt, sep, 0.0, hex_color(C_BORDER, 1.0));

        // Left side of header
        let mut cursor_x = pad;
        match state.screen {
            Screen::Gallery => {
                // Mini QR icon badge
                let ico_rc = RectF::xywh(cursor_x, (header_h - s(30.0)) * 0.5, s(30.0), s(30.0));
                fill_and_stroke_round_rect(
                    &rt,
                    ico_rc,
                    s(8.0),
                    hex_color(C_EMERALD, 0.16),
                    hex_color(C_EMERALD, 0.8),
                    1.2,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    "QR",
                    ico_rc,
                    "Segoe UI",
                    s(12.0),
                    TextWeight::Bold,
                    hex_color(C_EMERALD_HOVER, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
                cursor_x = ico_rc.right + s(10.0);
                draw_text(
                    &rt,
                    &dwrite,
                    "QR Gen",
                    RectF::xywh(cursor_x, 0.0, s(100.0), header_h),
                    "Segoe UI",
                    s(18.0),
                    TextWeight::Bold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                cursor_x += s(76.0);
            }
            Screen::Others => {
                if let Some(back_hr) = state.hit_rects.iter().find(|hr| hr.id == HitId::HeaderBack) {
                    let hov = state.hovered == Some(HitId::HeaderBack);
                    fill_and_stroke_round_rect(
                        &rt,
                        back_hr.rect,
                        s(8.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "← Tipos",
                        back_hr.rect,
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                    cursor_x = back_hr.rect.right + s(12.0);
                }

                let badge_rc = RectF::xywh(cursor_x, (header_h - s(24.0)) * 0.5, s(74.0), s(24.0));
                fill_round_rect(&rt, badge_rc, s(8.0), hex_color(C_MUTED, 1.0));
                draw_text(
                    &rt,
                    &dwrite,
                    "OUTROS",
                    badge_rc,
                    "Segoe UI",
                    s(11.0),
                    TextWeight::Bold,
                    hex_color(0x0B1220, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
                cursor_x = badge_rc.right + s(10.0);

                draw_text(
                    &rt,
                    &dwrite,
                    "Outros Tipos",
                    RectF::xywh(cursor_x, 0.0, s(150.0), header_h),
                    "Segoe UI",
                    s(17.0),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                cursor_x += s(126.0);
            }
            Screen::Reader => {
                if let Some(back_hr) = state.hit_rects.iter().find(|hr| hr.id == HitId::HeaderBack) {
                    let hov = state.hovered == Some(HitId::HeaderBack);
                    fill_and_stroke_round_rect(
                        &rt,
                        back_hr.rect,
                        s(8.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "← Tipos",
                        back_hr.rect,
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                    cursor_x = back_hr.rect.right + s(12.0);
                }

                let badge_rc = RectF::xywh(cursor_x, (header_h - s(24.0)) * 0.5, s(74.0), s(24.0));
                fill_round_rect(&rt, badge_rc, s(8.0), hex_color(C_PRIMARY, 1.0));
                draw_text(
                    &rt,
                    &dwrite,
                    "LEITOR",
                    badge_rc,
                    "Segoe UI",
                    s(11.0),
                    TextWeight::Bold,
                    hex_color(0x0B1220, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
                cursor_x = badge_rc.right + s(10.0);

                draw_text(
                    &rt,
                    &dwrite,
                    "Ler QR Code",
                    RectF::xywh(cursor_x, 0.0, s(150.0), header_h),
                    "Segoe UI",
                    s(17.0),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                cursor_x += s(126.0);
            }
            Screen::Editor(kind) => {
                if let Some(back_hr) = state.hit_rects.iter().find(|hr| hr.id == HitId::HeaderBack) {
                    let hov = state.hovered == Some(HitId::HeaderBack);
                    fill_and_stroke_round_rect(
                        &rt,
                        back_hr.rect,
                        s(8.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "← Tipos",
                        back_hr.rect,
                        "Segoe UI",
                        s(13.0),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                    cursor_x = back_hr.rect.right + s(12.0);
                }

                let (ar, ag, ab) = kind.accent_rgb();
                let badge_rc = RectF::xywh(cursor_x, (header_h - s(24.0)) * 0.5, s(74.0), s(24.0));
                fill_round_rect(&rt, badge_rc, s(8.0), rgb(ar, ag, ab));
                draw_text(
                    &rt,
                    &dwrite,
                    kind.badge(),
                    badge_rc,
                    "Segoe UI",
                    s(11.0),
                    TextWeight::Bold,
                    hex_color(0x0B1220, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
                cursor_x = badge_rc.right + s(10.0);

                draw_text(
                    &rt,
                    &dwrite,
                    kind.title(),
                    RectF::xywh(cursor_x, 0.0, s(170.0), header_h),
                    "Segoe UI",
                    s(17.0),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                cursor_x += s(130.0);
            }
        }

        // Offline status pill
        let auto_on = is_auto_update_enabled_flag();
        let pill_txt = if auto_on {
            "OFFLINE • AUTO-CHECK"
        } else {
            "100% OFFLINE"
        };
        let pill_w = s(if auto_on { 156.0 } else { 104.0 });
        let pill_rc = RectF::xywh(cursor_x, (header_h - s(22.0)) * 0.5, pill_w, s(22.0));
        fill_and_stroke_round_rect(
            &rt,
            pill_rc,
            s(11.0),
            hex_color(C_EMERALD, 0.14),
            hex_color(C_EMERALD, 0.45),
            1.0,
        );
        draw_text(
            &rt,
            &dwrite,
            pill_txt,
            pill_rc,
            "Segoe UI",
            s(10.5),
            TextWeight::Bold,
            hex_color(C_EMERALD_HOVER, 1.0),
            TextAlign::Center,
            true,
            false,
        );

        // Right header buttons
        if let Some(upd_ver) = get_available_update_version() {
            if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::HeaderUpdatePill) {
                let hov = state.hovered == Some(HitId::HeaderUpdatePill);
                fill_and_stroke_round_rect(
                    &rt,
                    hr.rect,
                    s(8.0),
                    hex_color(C_ORANGE, if hov { 0.28 } else { 0.18 }),
                    hex_color(C_ORANGE, 1.0),
                    1.2,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    &format!("Atualizar v{upd_ver}"),
                    hr.rect,
                    "Segoe UI",
                    s(12.0),
                    TextWeight::Bold,
                    hex_color(C_ORANGE, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
            }
        }

        if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::HeaderMenu) {
            let hov = state.hovered == Some(HitId::HeaderMenu);
            fill_and_stroke_round_rect(
                &rt,
                hr.rect,
                s(8.0),
                hex_color(if hov { C_SURFACE_HOVER } else { C_SURFACE }, 1.0),
                hex_color(if hov { C_PRIMARY_HOVER } else { C_BORDER_BRIGHT }, 1.0),
                1.0,
            );
            draw_text(
                &rt,
                &dwrite,
                "☰  Menu",
                hr.rect,
                "Segoe UI",
                s(12.5),
                TextWeight::SemiBold,
                hex_color(C_TEXT, 1.0),
                TextAlign::Center,
                true,
                false,
            );
        }

        // Body content
        match state.screen {
            Screen::Gallery | Screen::Others => {
                let (heading, sub) = if state.screen == Screen::Gallery {
                    (
                        "Escolha o tipo ou leia um QR Code",
                        "Arraste os cards para reordenar ou passe o mouse para ocultar — tudo 100% offline.",
                    )
                } else {
                    (
                        "Outros tipos de QR Code",
                        "Passe o mouse em um card para exibi-lo na tela principal ou arraste para reordenar.",
                    )
                };
                draw_text(
                    &rt,
                    &dwrite,
                    heading,
                    RectF::new(pad, header_h + s(18.0), w - pad, header_h + s(48.0)),
                    "Segoe UI",
                    s(22.0),
                    TextWeight::Bold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    sub,
                    RectF::new(pad, header_h + s(48.0), w - pad, header_h + s(70.0)),
                    "Segoe UI",
                    s(13.0),
                    TextWeight::Normal,
                    hex_color(C_MUTED, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );

                if state.card_slots.is_empty() && state.screen == Screen::Others {
                    let empty_rc = RectF::new(pad, header_h + s(90.0), w - pad, h - s(36.0));
                    fill_and_stroke_round_rect(
                        &rt,
                        empty_rc,
                        s(14.0),
                        hex_color(C_SURFACE, 0.55),
                        hex_color(C_BORDER, 0.7),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Todos os tipos já estão visíveis na tela principal.\nUse Ocultar em qualquer card principal para movê-lo para cá.",
                        empty_rc.inset(s(24.0), s(24.0)),
                        "Segoe UI",
                        s(14.0),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Center,
                        true,
                        true,
                    );
                } else {
                    let hidden_list = state.hidden_kinds();
                    let dragged_item = state.active_drag.map(|d| d.item);

                    // Drop target outline under the dragged item's destination slot
                    if let Some(d_item) = dragged_item {
                        if let Some((_, target_rc)) =
                            state.card_slots.iter().find(|(it, _)| *it == d_item)
                        {
                            fill_and_stroke_round_rect(
                                &rt,
                                *target_rc,
                                s(13.0),
                                hex_color(C_PRIMARY, 0.06),
                                hex_color(C_PRIMARY_HOVER, 0.55),
                                1.5,
                            );
                        }
                    }

                    // First pass: non-dragged cards at their animated positions
                    for &(item, slot_rc) in &state.card_slots {
                        if Some(item) == dragged_item {
                            continue;
                        }
                        let (ax, ay) = state
                            .card_anim_pos
                            .get(&item)
                            .copied()
                            .unwrap_or((slot_rc.left, slot_rc.top));
                        let rc = RectF::xywh(ax, ay, slot_rc.width(), slot_rc.height());
                        draw_single_gallery_card(
                            &rt,
                            &dwrite,
                            state,
                            item,
                            rc,
                            &hidden_list,
                            false,
                        );
                    }

                    // Second pass: dragged card drawn on top with lifted shadow
                    if let Some(drag) = state.active_drag {
                        let rc = RectF::xywh(drag.cur_x, drag.cur_y, drag.w, drag.h);
                        let shadow = RectF::xywh(
                            rc.left + s(4.0),
                            rc.top + s(8.0),
                            rc.width(),
                            rc.height(),
                        );
                        fill_round_rect(&rt, shadow, s(14.0), hex_color(0x000000, 0.42));
                        draw_single_gallery_card(
                            &rt,
                            &dwrite,
                            state,
                            drag.item,
                            rc,
                            &hidden_list,
                            true,
                        );
                    }

                    // Floating tooltip on top when hovering the Ocultar / Exibir icon
                    if state.active_drag.is_none() {
                        if let Some(HitId::ToggleCardVisibility(kind)) = state.hovered {
                            if let Some(btn_hr) = state
                                .hit_rects
                                .iter()
                                .find(|r| r.id == HitId::ToggleCardVisibility(kind))
                            {
                                let in_main = kind.is_in_main(state.main_cards_mask);
                                let tip_text = if in_main {
                                    "Mover para Outros"
                                } else {
                                    "Exibir na lista principal"
                                };
                                let tip_w = s(if in_main { 144.0 } else { 166.0 });
                                let tip_h = s(28.0);
                                let raw_x = (btn_hr.rect.left + btn_hr.rect.right - tip_w) * 0.5;
                                let tip_x = raw_x.clamp(pad, (w - pad - tip_w).max(pad));
                                let above_y = btn_hr.rect.top - tip_h - s(6.0);
                                let tip_y = if above_y >= header_h + s(4.0) {
                                    above_y
                                } else {
                                    btn_hr.rect.bottom + s(6.0)
                                };
                                let tip_rc = RectF::xywh(tip_x, tip_y, tip_w, tip_h);
                                let shadow_rc = RectF::xywh(tip_x + s(2.0), tip_y + s(3.0), tip_w, tip_h);
                                fill_round_rect(&rt, shadow_rc, s(7.0), hex_color(0x000000, 0.45));
                                fill_and_stroke_round_rect(
                                    &rt,
                                    tip_rc,
                                    s(7.0),
                                    hex_color(0x0B1220, 0.98),
                                    hex_color(
                                        if in_main { C_BORDER_BRIGHT } else { C_EMERALD_HOVER },
                                        0.95,
                                    ),
                                    1.1,
                                );
                                draw_text(
                                    &rt,
                                    &dwrite,
                                    tip_text,
                                    tip_rc,
                                    "Segoe UI",
                                    s(11.0),
                                    TextWeight::SemiBold,
                                    hex_color(if in_main { C_TEXT } else { C_EMERALD_HOVER }, 1.0),
                                    TextAlign::Center,
                                    true,
                                    false,
                                );
                            }
                        }
                    }
                }
            }
            Screen::Reader => {
                let body_top = header_h + s(14.0);
                let body_bottom = h - s(16.0);
                let col_gap = s(16.0);
                let avail_w = w - pad * 2.0 - col_gap;
                let left_w = (avail_w * 0.44).max(s(340.0));
                let right_x = pad + left_w + col_gap;
                let right_w = w - pad - right_x;

                let method_card = RectF::new(pad, body_top, pad + left_w, body_bottom);
                let result_card = RectF::new(right_x, body_top, right_x + right_w, body_bottom);

                // Left column: 3 options (Selecionar Área / Usar Câmera / Abrir Arquivo)
                fill_and_stroke_round_rect(
                    &rt,
                    method_card,
                    s(14.0),
                    hex_color(C_SURFACE, 1.0),
                    hex_color(C_BORDER, 1.0),
                    1.0,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    "Como deseja ler o QR Code?",
                    RectF::new(
                        method_card.left + s(16.0),
                        method_card.top + s(14.0),
                        method_card.right - s(16.0),
                        method_card.top + s(42.0),
                    ),
                    "Segoe UI",
                    s(16.0),
                    TextWeight::Bold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    "Use a tela, a câmera ou uma imagem salva.",
                    RectF::new(
                        method_card.left + s(16.0),
                        method_card.top + s(42.0),
                        method_card.right - s(16.0),
                        method_card.top + s(66.0),
                    ),
                    "Segoe UI",
                    s(12.0),
                    TextWeight::Normal,
                    hex_color(C_MUTED, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );

                let camera_on = state.camera.is_some();
                let camera_option = if camera_on {
                    (
                        HitId::ReaderCamera,
                        "Câmera ligada",
                        "Clique para desligar a câmera",
                        CAMERA_ACCENT,
                    )
                } else {
                    (
                        HitId::ReaderCamera,
                        "Usar Câmera",
                        "Aponte o QR Code para a webcam do computador",
                        CAMERA_ACCENT,
                    )
                };
                let reader_opts = [
                    (
                        HitId::ReaderSelectArea,
                        "Selecionar Área",
                        "Capture um trecho de qualquer monitor na tela",
                        C_EMERALD,
                    ),
                    camera_option,
                    (
                        HitId::ReaderOpenFile,
                        "Abrir Arquivo",
                        "Selecione uma imagem PNG, JPG, BMP, WebP ou GIF",
                        C_PRIMARY,
                    ),
                ];

                for (id, title, subtitle, accent_hex) in reader_opts {
                    let Some(hr) = state.hit_rects.iter().find(|r| r.id == id) else {
                        continue;
                    };
                    let rc = hr.rect;
                    let hov = state.hovered == Some(id) || (camera_on && id == HitId::ReaderCamera);
                    let accent = hex_color(accent_hex, 1.0);
                    fill_and_stroke_round_rect(
                        &rt,
                        rc,
                        s(12.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0),
                        if hov { accent } else { hex_color(C_BORDER_BRIGHT, 1.0) },
                        if hov { 1.6 } else { 1.1 },
                    );

                    let ico_rc = RectF::xywh(
                        rc.left + s(16.0),
                        rc.top + (rc.height() - s(48.0)) * 0.5,
                        s(48.0),
                        s(48.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        ico_rc,
                        s(11.0),
                        hex_color(accent_hex, 0.16),
                        hex_color(accent_hex, 0.42),
                        1.0,
                    );
                    match id {
                        HitId::ReaderSelectArea => draw_area_capture_icon(&rt, ico_rc, accent),
                        HitId::ReaderCamera => draw_camera_icon(&rt, ico_rc, accent),
                        _ => draw_open_file_icon(&rt, ico_rc, accent),
                    }

                    let txt_left = ico_rc.right + s(14.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        title,
                        RectF::new(txt_left, rc.top + s(13.0), rc.right - s(16.0), rc.top + s(39.0)),
                        "Segoe UI",
                        s(16.0),
                        TextWeight::Bold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        subtitle,
                        RectF::new(txt_left, rc.top + s(39.0), rc.right - s(16.0), rc.bottom - s(8.0)),
                        "Segoe UI",
                        s(12.0),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        false,
                        true,
                    );
                }

                // 4th "fake" (informational, non-clickable) option card: Ctrl+V hint
                if let Some(open_hr) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderOpenFile) {
                    let hint_rc = RectF::xywh(
                        open_hr.rect.left,
                        open_hr.rect.bottom + s(10.0),
                        open_hr.rect.width(),
                        s(84.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        hint_rc,
                        s(12.0),
                        hex_color(C_INPUT_BG, 0.55),
                        hex_color(C_BORDER, 0.75),
                        1.0,
                    );

                    let ico_rc = RectF::xywh(
                        hint_rc.left + s(16.0),
                        hint_rc.top + (hint_rc.height() - s(46.0)) * 0.5,
                        s(46.0),
                        s(46.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        ico_rc,
                        s(11.0),
                        hex_color(C_MUTED, 0.12),
                        hex_color(C_BORDER, 0.75),
                        1.0,
                    );
                    draw_clipboard_icon(&rt, ico_rc, hex_color(C_MUTED, 0.9));

                    let key_w = s(58.0);
                    let key_rc = RectF::xywh(
                        hint_rc.right - s(14.0) - key_w,
                        hint_rc.top + s(14.0),
                        key_w,
                        s(22.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        key_rc,
                        s(6.0),
                        hex_color(C_SURFACE, 0.9),
                        hex_color(C_BORDER_BRIGHT, 0.8),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Ctrl+V",
                        key_rc,
                        "Segoe UI",
                        s(10.5),
                        TextWeight::Bold,
                        hex_color(C_TEXT, 0.85),
                        TextAlign::Center,
                        true,
                        false,
                    );

                    let txt_left = ico_rc.right + s(14.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        "Colar da área de transferência",
                        RectF::new(txt_left, hint_rc.top + s(14.0), key_rc.left - s(8.0), hint_rc.top + s(38.0)),
                        "Segoe UI",
                        s(14.5),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 0.88),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Já copiou um print ou imagem? Pressione Ctrl+V para ler na hora.",
                        RectF::new(txt_left, hint_rc.top + s(40.0), hint_rc.right - s(16.0), hint_rc.bottom - s(12.0)),
                        "Segoe UI",
                        s(11.5),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 0.9),
                        TextAlign::Left,
                        false,
                        true,
                    );
                }

                // Right column: decoded result + contextual actions
                fill_and_stroke_round_rect(
                    &rt,
                    result_card,
                    s(14.0),
                    hex_color(C_SURFACE, 1.0),
                    hex_color(C_BORDER, 1.0),
                    1.0,
                );

                if let Some(clr) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderClear) {
                    let hov = state.hovered == Some(HitId::ReaderClear);
                    fill_and_stroke_round_rect(
                        &rt,
                        clr.rect,
                        s(7.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0),
                        hex_color(C_BORDER, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Limpar",
                        clr.rect,
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                }

                if camera_on {
                    draw_camera_live(&rt, &dwrite, state, result_card);
                } else if let Some(err) = state.camera_error {
                    draw_camera_notice(&rt, &dwrite, state, result_card, err);
                } else if let Some(ref parsed) = state.reader_result {
                    let (badge_txt, badge_hex) = parsed.badge();
                    let badge_rc = RectF::xywh(
                        result_card.left + s(16.0),
                        result_card.top + s(16.0),
                        s(82.0),
                        s(22.0),
                    );
                    fill_round_rect(&rt, badge_rc, s(7.0), hex_color(badge_hex, 0.22));
                    draw_text(
                        &rt,
                        &dwrite,
                        badge_txt,
                        badge_rc,
                        "Segoe UI",
                        s(10.5),
                        TextWeight::Bold,
                        hex_color(badge_hex, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );

                    draw_text(
                        &rt,
                        &dwrite,
                        &state.reader_source_hint,
                        RectF::new(
                            badge_rc.right + s(10.0),
                            result_card.top + s(16.0),
                            result_card.right - s(100.0),
                            result_card.top + s(38.0),
                        ),
                        "Segoe UI",
                        s(11.5),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    draw_text(
                        &rt,
                        &dwrite,
                        &parsed.heading(),
                        RectF::new(
                            result_card.left + s(16.0),
                            result_card.top + s(44.0),
                            result_card.right - s(16.0),
                            result_card.top + s(74.0),
                        ),
                        "Segoe UI",
                        s(16.0),
                        TextWeight::Bold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );

                    let frame_rc = RectF::new(
                        result_card.left + s(15.0),
                        result_card.top + s(84.0),
                        result_card.right - s(15.0),
                        result_card.bottom - s(74.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        frame_rc,
                        s(9.0),
                        hex_color(C_INPUT_BG, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );

                    if let Some(prim_label) = parsed.primary_action_label() {
                        if let Some(hr) = state
                            .hit_rects
                            .iter()
                            .find(|r| r.id == HitId::ReaderPrimaryAction)
                        {
                            let hov = state.hovered == Some(HitId::ReaderPrimaryAction);
                            fill_and_stroke_round_rect(
                                &rt,
                                hr.rect,
                                s(9.0),
                                hex_color(if hov { C_EMERALD_HOVER } else { C_EMERALD }, 1.0),
                                hex_color(C_EMERALD_HOVER, 1.0),
                                1.1,
                            );
                            draw_text(
                                &rt,
                                &dwrite,
                                prim_label,
                                hr.rect,
                                "Segoe UI",
                                s(12.5),
                                TextWeight::Bold,
                                hex_color(0x0B1220, 1.0),
                                TextAlign::Center,
                                true,
                                false,
                            );
                        }
                    }

                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderCopy) {
                        let hov = state.hovered == Some(HitId::ReaderCopy);
                        fill_and_stroke_round_rect(
                            &rt,
                            hr.rect,
                            s(9.0),
                            hex_color(if hov { C_PRIMARY_HOVER } else { C_PRIMARY }, 1.0),
                            hex_color(C_PRIMARY_HOVER, 1.0),
                            1.1,
                        );
                        draw_text(
                            &rt,
                            &dwrite,
                            "Copiar",
                            hr.rect,
                            "Segoe UI",
                            s(12.5),
                            TextWeight::Bold,
                            hex_color(0x0B1220, 1.0),
                            TextAlign::Center,
                            true,
                            false,
                        );
                    }

                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderSave) {
                        let hov = state.hovered == Some(HitId::ReaderSave);
                        fill_and_stroke_round_rect(
                            &rt,
                            hr.rect,
                            s(9.0),
                            hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0),
                            hex_color(if hov { C_PRIMARY_HOVER } else { C_BORDER_BRIGHT }, 1.0),
                            1.1,
                        );
                        draw_text(
                            &rt,
                            &dwrite,
                            "Salvar",
                            hr.rect,
                            "Segoe UI",
                            s(12.5),
                            TextWeight::Bold,
                            hex_color(C_TEXT, 1.0),
                            TextAlign::Center,
                            true,
                            false,
                        );
                    }
                } else if let Some(ref err) = state.reader_error {
                    let box_rc = RectF::new(
                        result_card.left + s(24.0),
                        result_card.top + s(76.0),
                        result_card.right - s(24.0),
                        result_card.bottom - s(44.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        box_rc,
                        s(12.0),
                        hex_color(0x1E1014, 0.85),
                        hex_color(C_DANGER, 0.6),
                        1.1,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        err,
                        box_rc.inset(s(20.0), s(20.0)),
                        "Segoe UI",
                        s(14.0),
                        TextWeight::SemiBold,
                        hex_color(C_DANGER, 1.0),
                        TextAlign::Center,
                        true,
                        true,
                    );
                } else {
                    draw_text(
                        &rt,
                        &dwrite,
                        "Conteúdo do QR Code",
                        RectF::new(
                            result_card.left + s(16.0),
                            result_card.top + s(14.0),
                            result_card.right - s(16.0),
                            result_card.top + s(42.0),
                        ),
                        "Segoe UI",
                        s(16.0),
                        TextWeight::Bold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    let empty_rc = RectF::new(
                        result_card.left + s(18.0),
                        result_card.top + s(64.0),
                        result_card.right - s(18.0),
                        result_card.bottom - s(24.0),
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        empty_rc,
                        s(12.0),
                        hex_color(C_INPUT_BG, 0.65),
                        hex_color(C_BORDER, 0.65),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "O conteúdo decodificado aparecerá aqui.\nLinks, telefones, Wi-Fi, contatos, eventos, PIX e outros formatos ganham ações diretas.",
                        empty_rc.inset(s(24.0), s(24.0)),
                        "Segoe UI",
                        s(13.5),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Center,
                        true,
                        true,
                    );
                }
            }
            Screen::Editor(kind) => {
                let body_top = header_h + s(14.0);
                let body_bottom = h - s(16.0);
                let col_gap = s(16.0);
                let avail_w = w - pad * 2.0 - col_gap;
                let left_w = (avail_w * 0.49).max(s(370.0));
                let right_x = pad + left_w + col_gap;
                let right_w = w - pad - right_x;

                let options_h = s(142.0);
                let form_card = RectF::new(pad, body_top, pad + left_w, body_bottom - options_h - s(12.0));
                let options_card = RectF::new(pad, form_card.bottom + s(12.0), pad + left_w, body_bottom);

                // Form card
                fill_and_stroke_round_rect(
                    &rt,
                    form_card,
                    s(14.0),
                    hex_color(C_SURFACE, 1.0),
                    hex_color(C_BORDER, 1.0),
                    1.0,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    &format!("Dados — {}", kind.title()),
                    RectF::new(form_card.left + s(14.0), form_card.top + s(12.0), form_card.right - s(96.0), form_card.top + s(38.0)),
                    "Segoe UI",
                    s(15.0),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );

                if let Some(clr) = state.hit_rects.iter().find(|r| r.id == HitId::ClearForm) {
                    let hov = state.hovered == Some(HitId::ClearForm);
                    fill_and_stroke_round_rect(
                        &rt,
                        clr.rect,
                        s(7.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0),
                        hex_color(C_BORDER, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        "Limpar",
                        clr.rect,
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                }

                // Draw labels and input frames
                for af in &state.active_fields {
                    draw_text(
                        &rt,
                        &dwrite,
                        af.spec.label,
                        af.label_rect,
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    fill_and_stroke_round_rect(
                        &rt,
                        af.frame_rect,
                        s(8.0),
                        hex_color(C_INPUT_BG, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                }

                // Show/hide password toggle
                if let Some(vis) = state.hit_rects.iter().find(|r| r.id == HitId::TogglePasswordVis) {
                    let hov = state.hovered == Some(HitId::TogglePasswordVis);
                    fill_and_stroke_round_rect(
                        &rt,
                        vis.rect,
                        s(8.0),
                        hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0),
                        hex_color(C_BORDER_BRIGHT, 1.0),
                        1.0,
                    );
                    draw_text(
                        &rt,
                        &dwrite,
                        if state.show_wifi_password { "Ocultar" } else { "Mostrar" },
                        vis.rect,
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(C_TEXT, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );
                }

                // Wi-Fi extra options
                if kind == QrKind::Wifi {
                    let extra_y = form_card.top + s(172.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        "Segurança",
                        RectF::new(form_card.left + s(14.0), extra_y, form_card.right - s(14.0), extra_y + s(18.0)),
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    for (i, &auth) in WifiAuth::ALL.iter().enumerate() {
                        if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::WifiAuth(i)) {
                            let active = state.form.wifi_auth == auth;
                            let hov = state.hovered == Some(HitId::WifiAuth(i));
                            let (fill, border, txt) = if active {
                                (hex_color(C_EMERALD, 0.2), hex_color(C_EMERALD_HOVER, 1.0), hex_color(C_EMERALD_HOVER, 1.0))
                            } else {
                                (hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0), hex_color(C_BORDER, 1.0), hex_color(C_TEXT, 1.0))
                            };
                            fill_and_stroke_round_rect(&rt, hr.rect, s(8.0), fill, border, 1.1);
                            draw_text(&rt, &dwrite, auth.label(), hr.rect, "Segoe UI", s(11.5), TextWeight::SemiBold, txt, TextAlign::Center, true, false);
                        }
                    }
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::WifiHidden) {
                        let cb = RectF::xywh(hr.rect.left, hr.rect.top + s(4.0), s(18.0), s(18.0));
                        let (fill, border) = if state.form.wifi_hidden {
                            (hex_color(C_EMERALD, 1.0), hex_color(C_EMERALD_HOVER, 1.0))
                        } else {
                            (hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER_BRIGHT, 1.0))
                        };
                        fill_and_stroke_round_rect(&rt, cb, s(5.0), fill, border, 1.2);
                        if state.form.wifi_hidden {
                            draw_text(&rt, &dwrite, "✓", cb, "Segoe UI", s(11.5), TextWeight::Bold, hex_color(0x0B1220, 1.0), TextAlign::Center, true, false);
                        }
                        draw_text(
                            &rt,
                            &dwrite,
                            "Rede oculta (SSID não visível)",
                            RectF::new(cb.right + s(8.0), hr.rect.top, hr.rect.right + s(30.0), hr.rect.bottom),
                            "Segoe UI",
                            s(12.0),
                            TextWeight::Normal,
                            hex_color(C_TEXT, 1.0),
                            TextAlign::Left,
                            true,
                            false,
                        );
                    }
                }

                // TOTP extra options
                if kind == QrKind::Totp {
                    let extra_y = form_card.top + s(172.0);
                    let lx = form_card.left + s(14.0);
                    draw_text(&rt, &dwrite, "Dígitos", RectF::xywh(lx, extra_y, s(120.0), s(18.0)), "Segoe UI", s(11.5), TextWeight::SemiBold, hex_color(C_MUTED, 1.0), TextAlign::Left, true, false);
                    draw_text(&rt, &dwrite, "Período", RectF::xywh(lx + s(166.0), extra_y, s(120.0), s(18.0)), "Segoe UI", s(11.5), TextWeight::SemiBold, hex_color(C_MUTED, 1.0), TextAlign::Left, true, false);
                    for d in [6u8, 8] {
                        if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::TotpDigits(d)) {
                            let active = state.form.totp_digits == d;
                            fill_and_stroke_round_rect(&rt, hr.rect, s(8.0), hex_color(if active { C_PRIMARY } else { C_INPUT_BG }, if active { 0.2 } else { 1.0 }), hex_color(if active { C_PRIMARY_HOVER } else { C_BORDER }, 1.0), 1.1);
                            draw_text(&rt, &dwrite, &format!("{d} díg."), hr.rect, "Segoe UI", s(11.5), TextWeight::SemiBold, hex_color(if active { C_PRIMARY_HOVER } else { C_TEXT }, 1.0), TextAlign::Center, true, false);
                        }
                    }
                    for p in [30u32, 60] {
                        if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::TotpPeriod(p)) {
                            let active = state.form.totp_period == p;
                            fill_and_stroke_round_rect(&rt, hr.rect, s(8.0), hex_color(if active { C_PRIMARY } else { C_INPUT_BG }, if active { 0.2 } else { 1.0 }), hex_color(if active { C_PRIMARY_HOVER } else { C_BORDER }, 1.0), 1.1);
                            draw_text(&rt, &dwrite, &format!("{p}s"), hr.rect, "Segoe UI", s(11.5), TextWeight::SemiBold, hex_color(if active { C_PRIMARY_HOVER } else { C_TEXT }, 1.0), TextAlign::Center, true, false);
                        }
                    }
                }

                // Options card
                fill_and_stroke_round_rect(
                    &rt,
                    options_card,
                    s(14.0),
                    hex_color(C_SURFACE, 1.0),
                    hex_color(C_BORDER, 1.0),
                    1.0,
                );
                draw_text(
                    &rt,
                    &dwrite,
                    "Aparência e Correção de Erro",
                    RectF::new(options_card.left + s(14.0), options_card.top + s(10.0), options_card.right - s(14.0), options_card.top + s(32.0)),
                    "Segoe UI",
                    s(13.5),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );
                let opt_in_x = options_card.left + s(14.0);
                draw_text(&rt, &dwrite, "Correção (EC)", RectF::xywh(opt_in_x, options_card.top + s(38.0), s(140.0), s(18.0)), "Segoe UI", s(11.0), TextWeight::SemiBold, hex_color(C_MUTED, 1.0), TextAlign::Left, true, false);
                draw_text(&rt, &dwrite, "Margem (módulos)", RectF::xywh(opt_in_x + s(182.0), options_card.top + s(38.0), s(140.0), s(18.0)), "Segoe UI", s(11.0), TextWeight::SemiBold, hex_color(C_MUTED, 1.0), TextAlign::Left, true, false);

                for (i, &ecc) in QrEcc::ALL.iter().enumerate() {
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::Ecc(i)) {
                        let active = state.style.ecc == ecc;
                        fill_and_stroke_round_rect(&rt, hr.rect, s(7.0), hex_color(if active { C_PRIMARY } else { C_INPUT_BG }, if active { 0.22 } else { 1.0 }), hex_color(if active { C_PRIMARY_HOVER } else { C_BORDER }, 1.0), 1.1);
                        draw_text(&rt, &dwrite, ecc.code_label(), hr.rect, "Segoe UI", s(11.5), TextWeight::Bold, hex_color(if active { C_PRIMARY_HOVER } else { C_TEXT }, 1.0), TextAlign::Center, true, false);
                    }
                }
                for m in [2u32, 4, 6] {
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::Margin(m)) {
                        let active = state.style.quiet_zone == m;
                        fill_and_stroke_round_rect(&rt, hr.rect, s(7.0), hex_color(if active { C_PRIMARY } else { C_INPUT_BG }, if active { 0.22 } else { 1.0 }), hex_color(if active { C_PRIMARY_HOVER } else { C_BORDER }, 1.0), 1.1);
                        draw_text(&rt, &dwrite, &format!("{m}"), hr.rect, "Segoe UI", s(11.5), TextWeight::Bold, hex_color(if active { C_PRIMARY_HOVER } else { C_TEXT }, 1.0), TextAlign::Center, true, false);
                    }
                }

                // Color buttons + swatches
                if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::ColorFg) {
                    fill_and_stroke_round_rect(&rt, hr.rect, s(7.0), hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER, 1.0), 1.0);
                    let sw = RectF::xywh(hr.rect.left + s(6.0), hr.rect.top + s(5.0), s(16.0), s(16.0));
                    fill_and_stroke_round_rect(&rt, sw, s(4.0), rgb(state.style.fg_rgb.0, state.style.fg_rgb.1, state.style.fg_rgb.2), hex_color(C_BORDER_BRIGHT, 1.0), 1.0);
                    draw_text(&rt, &dwrite, &format!("QR {}", rgb_hex(state.style.fg_rgb)), RectF::new(sw.right + s(6.0), hr.rect.top, hr.rect.right - s(4.0), hr.rect.bottom), "Segoe UI", s(10.5), TextWeight::SemiBold, hex_color(C_TEXT, 1.0), TextAlign::Left, true, false);
                }
                if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::ColorBg) {
                    fill_and_stroke_round_rect(&rt, hr.rect, s(7.0), hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER, 1.0), 1.0);
                    let sw = RectF::xywh(hr.rect.left + s(6.0), hr.rect.top + s(5.0), s(16.0), s(16.0));
                    fill_and_stroke_round_rect(&rt, sw, s(4.0), rgb(state.style.bg_rgb.0, state.style.bg_rgb.1, state.style.bg_rgb.2), hex_color(C_BORDER_BRIGHT, 1.0), 1.0);
                    draw_text(&rt, &dwrite, &format!("Fundo {}", rgb_hex(state.style.bg_rgb)), RectF::new(sw.right + s(6.0), hr.rect.top, hr.rect.right - s(4.0), hr.rect.bottom), "Segoe UI", s(10.0), TextWeight::SemiBold, hex_color(C_TEXT, 1.0), TextAlign::Left, true, false);
                }
                for (i, &(_, fg, bg)) in COLOR_PRESETS.iter().enumerate() {
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::ColorPreset(i)) {
                        fill_and_stroke_round_rect(&rt, hr.rect, s(6.0), rgb(bg.0, bg.1, bg.2), hex_color(C_BORDER_BRIGHT, 1.0), 1.0);
                        let inner = hr.rect.inset(s(5.0), s(5.0));
                        fill_round_rect(&rt, inner, s(3.0), rgb(fg.0, fg.1, fg.2));
                    }
                }

                // Right Column: Preview Card & Export Bar
                let export_bar_h = s(92.0);
                let preview_card = RectF::new(right_x, body_top, right_x + right_w, body_bottom - export_bar_h - s(10.0));
                let export_card = RectF::new(right_x, preview_card.bottom + s(10.0), right_x + right_w, body_bottom);

                fill_and_stroke_round_rect(&rt, preview_card, s(14.0), hex_color(C_SURFACE, 1.0), hex_color(C_BORDER, 1.0), 1.0);
                draw_text(
                    &rt,
                    &dwrite,
                    "Prévia Vetorial (SVG)",
                    RectF::new(preview_card.left + s(14.0), preview_card.top + s(10.0), preview_card.right - s(14.0), preview_card.top + s(34.0)),
                    "Segoe UI",
                    s(14.5),
                    TextWeight::SemiBold,
                    hex_color(C_TEXT, 1.0),
                    TextAlign::Left,
                    true,
                    false,
                );

                // Stage backdrop
                let stage_frame = state.qr_stage_rect.inset(-s(6.0), -s(6.0));
                fill_and_stroke_round_rect(&rt, stage_frame, s(12.0), hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER, 1.0), 1.0);

                if let Some(ref qr) = state.preview_qr {
                    draw_qr_vector(&rt, qr, state.qr_stage_rect);
                    draw_round_rect(&rt, state.qr_stage_rect, s(4.0), hex_color(C_BORDER_BRIGHT, 0.6), 1.0);

                    let meta = format!(
                        "SVG Vetorial • v{} ({}×{}) • EC {} • Mín: {}×{} px",
                        qr.version_num,
                        qr.module_count,
                        qr.module_count,
                        qr.ecc.desc_label(),
                        qr.min_raster_size_px(),
                        qr.min_raster_size_px()
                    );
                    let low_contrast = qr.contrast_ratio() < 3.0;
                    let meta_y = preview_card.bottom - s(58.0);
                    draw_text(
                        &rt,
                        &dwrite,
                        if low_contrast {
                            "⚠ Contraste baixo — aumente a diferença entre cor do QR e fundo"
                        } else {
                            &meta
                        },
                        RectF::new(preview_card.left + s(14.0), meta_y, preview_card.right - s(14.0), meta_y + s(20.0)),
                        "Segoe UI",
                        s(11.5),
                        TextWeight::SemiBold,
                        hex_color(if low_contrast { C_AMBER } else { C_EMERALD_HOVER }, 1.0),
                        TextAlign::Center,
                        true,
                        false,
                    );

                    // Payload strip + Copy payload button
                    let pay_y = preview_card.bottom - s(34.0);
                    let pay_rc = RectF::new(preview_card.left + s(14.0), pay_y, preview_card.right - s(112.0), pay_y + s(24.0));
                    fill_round_rect(&rt, pay_rc, s(6.0), hex_color(C_INPUT_BG, 1.0));
                    draw_text(
                        &rt,
                        &dwrite,
                        &qr.payload.replace('\n', " "),
                        pay_rc.inset(s(8.0), 0.0),
                        "Consolas",
                        s(11.0),
                        TextWeight::Normal,
                        hex_color(C_MUTED, 1.0),
                        TextAlign::Left,
                        true,
                        false,
                    );
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::CopyPayload) {
                        let hov = state.hovered == Some(HitId::CopyPayload);
                        fill_and_stroke_round_rect(&rt, hr.rect, s(6.0), hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0), hex_color(C_BORDER_BRIGHT, 1.0), 1.0);
                        draw_text(&rt, &dwrite, "Copiar texto", hr.rect, "Segoe UI", s(11.0), TextWeight::SemiBold, hex_color(C_TEXT, 1.0), TextAlign::Center, true, false);
                    }
                } else {
                    let (msg, is_err) = if let Some(ref e) = state.preview_error {
                        (e.as_str(), true)
                    } else if let Some(ref hint) = state.preview_empty_hint {
                        (hint.as_str(), false)
                    } else {
                        ("Preencha os campos ao lado para visualizar o QR Code.", false)
                    };
                    draw_text(
                        &rt,
                        &dwrite,
                        msg,
                        state.qr_stage_rect.inset(s(16.0), s(16.0)),
                        "Segoe UI",
                        s(13.5),
                        TextWeight::SemiBold,
                        hex_color(if is_err { C_AMBER } else { C_MUTED }, 1.0),
                        TextAlign::Center,
                        true,
                        true,
                    );
                }

                // Export bar card
                fill_and_stroke_round_rect(&rt, export_card, s(14.0), hex_color(C_SURFACE, 1.0), hex_color(C_BORDER, 1.0), 1.0);
                let has_qr = state.preview_qr.is_some();

                let export_defs = [
                    (HitId::ExportSvg, "Salvar SVG", C_EMERALD, C_EMERALD_HOVER, true),
                    (HitId::ExportPng, "Salvar PNG", C_PRIMARY, C_PRIMARY_HOVER, true),
                    (HitId::ExportJpg, "Salvar JPG", C_SURFACE_HOVER, C_BORDER_BRIGHT, false),
                    (HitId::ExportCopyImage, "Copiar", C_SURFACE_HOVER, C_BORDER_BRIGHT, false),
                ];

                for (id, label, fill_hex, border_hex, filled_accent) in export_defs {
                    if let Some(hr) = state.hit_rects.iter().find(|r| r.id == id) {
                        let hov = state.hovered == Some(id);
                        let (fill, border, txt) = if !has_qr {
                            (hex_color(C_INPUT_BG, 0.7), hex_color(C_BORDER, 0.5), hex_color(C_MUTED, 0.5))
                        } else if filled_accent {
                            (hex_color(if hov { border_hex } else { fill_hex }, 1.0), hex_color(border_hex, 1.0), hex_color(0x0B1220, 1.0))
                        } else {
                            (hex_color(if hov { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0), hex_color(if hov { C_PRIMARY_HOVER } else { border_hex }, 1.0), hex_color(C_TEXT, 1.0))
                        };
                        fill_and_stroke_round_rect(&rt, hr.rect, s(9.0), fill, border, 1.1);
                        draw_text(&rt, &dwrite, label, hr.rect, "Segoe UI", s(12.5), TextWeight::Bold, txt, TextAlign::Center, true, false);
                    }
                }

                if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::SvgTransparentToggle) {
                    let cb = RectF::xywh(hr.rect.left, hr.rect.top + s(3.0), s(16.0), s(16.0));
                    let (fill, border) = if state.svg_transparent_bg {
                        (hex_color(C_EMERALD, 1.0), hex_color(C_EMERALD_HOVER, 1.0))
                    } else {
                        (hex_color(C_INPUT_BG, 1.0), hex_color(C_BORDER_BRIGHT, 1.0))
                    };
                    fill_and_stroke_round_rect(&rt, cb, s(4.0), fill, border, 1.1);
                    if state.svg_transparent_bg {
                        draw_text(&rt, &dwrite, "✓", cb, "Segoe UI", s(10.5), TextWeight::Bold, hex_color(0x0B1220, 1.0), TextAlign::Center, true, false);
                    }
                    draw_text(&rt, &dwrite, "Fundo transparente (SVG/PNG)", RectF::new(cb.right + s(8.0), hr.rect.top, hr.rect.right, hr.rect.bottom), "Segoe UI", s(11.5), TextWeight::Normal, hex_color(C_MUTED, 1.0), TextAlign::Left, true, false);
                }

                if let Some(hr) = state.hit_rects.iter().find(|r| r.id == HitId::CopySvgCode) {
                    let hov = state.hovered == Some(HitId::CopySvgCode);
                    let col = if !has_qr {
                        hex_color(C_MUTED, 0.45)
                    } else if hov {
                        hex_color(C_PRIMARY_HOVER, 1.0)
                    } else {
                        hex_color(C_PRIMARY, 1.0)
                    };
                    draw_text(&rt, &dwrite, "Copiar código <svg>", hr.rect, "Segoe UI", s(11.5), TextWeight::SemiBold, col, TextAlign::Right, true, false);
                }
            }
        }

        // Floating toast notification
        if let Some(ref toast) = state.toast {
            let toast_w = s(360.0);
            let toast_h = s(36.0);
            let toast_rc = RectF::xywh((w - toast_w) * 0.5, header_h + s(10.0), toast_w, toast_h);
            let (fill, border, txt) = if toast.is_error {
                (hex_color(0x1E1014, 0.96), hex_color(C_DANGER, 1.0), hex_color(C_DANGER, 1.0))
            } else {
                (hex_color(0x0B1E1A, 0.96), hex_color(C_EMERALD_HOVER, 1.0), hex_color(C_EMERALD_HOVER, 1.0))
            };
            fill_and_stroke_round_rect(&rt, toast_rc, s(10.0), fill, border, 1.3);
            draw_text(&rt, &dwrite, &toast.text, toast_rc.inset(s(12.0), 0.0), "Segoe UI", s(12.5), TextWeight::SemiBold, txt, TextAlign::Center, true, false);
        }

        state.canvas.end_frame(dest_hdc, cw, ch);
    }
}

/// Right column of the reader while the camera is on: live preview, framing guide and controls.
unsafe fn draw_camera_live(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    state: &AppState,
    card: RectF,
) {
    let s = |px: f32| state.s(px);
    unsafe {
        draw_text(
            rt,
            dwrite,
            "Câmera",
            RectF::new(card.left + s(16.0), card.top + s(14.0), card.right - s(120.0), card.top + s(42.0)),
            "Segoe UI",
            s(16.0),
            TextWeight::Bold,
            hex_color(C_TEXT, 1.0),
            TextAlign::Left,
            true,
            false,
        );
        draw_text(
            rt,
            dwrite,
            "As imagens são processadas só neste computador e não são gravadas.",
            RectF::new(card.left + s(16.0), card.top + s(42.0), card.right - s(16.0), card.top + s(66.0)),
            "Segoe UI",
            s(12.0),
            TextWeight::Normal,
            hex_color(C_MUTED, 1.0),
            TextAlign::Left,
            true,
            false,
        );

        let view = RectF::new(
            card.left + s(16.0),
            card.top + s(76.0),
            card.right - s(16.0),
            card.bottom - s(68.0),
        );
        fill_round_rect(rt, view, s(10.0), hex_color(C_INPUT_BG, 1.0));
        if let Some(ref frame) = state.camera_frame {
            let live_rc = RectF::xywh(card.right - s(102.0), card.top + s(16.0), s(86.0), s(22.0));
            fill_round_rect(rt, live_rc, s(7.0), hex_color(C_DANGER, 0.2));
            let dot = RectF::xywh(live_rc.left + s(10.0), live_rc.top + s(7.5), s(7.0), s(7.0));
            fill_round_rect(rt, dot, s(3.5), hex_color(C_DANGER, 1.0));
            draw_text(
                rt,
                dwrite,
                "AO VIVO",
                RectF::new(live_rc.left + s(22.0), live_rc.top, live_rc.right, live_rc.bottom),
                "Segoe UI",
                s(10.5),
                TextWeight::Bold,
                hex_color(0xFCA5A5, 1.0),
                TextAlign::Left,
                true,
                false,
            );

            draw_camera_frame(rt, frame, view, s(10.0));
            draw_framing_guide(rt, view, s(1.0));
        }
        draw_round_rect(rt, view, s(10.0), hex_color(C_BORDER_BRIGHT, 1.0), 1.0);

        let status = if state.camera_frame.is_some() {
            "Procurando QR Code..."
        } else {
            "Ligando a câmera..."
        };
        let status_rc = RectF::xywh(
            (view.left + view.right) * 0.5 - s(100.0),
            view.bottom - s(42.0),
            s(200.0),
            s(30.0),
        );
        fill_round_rect(rt, status_rc, s(15.0), hex_color(0x0B1220, 0.86));
        draw_text(
            rt,
            dwrite,
            status,
            status_rc,
            "Segoe UI",
            s(12.5),
            TextWeight::SemiBold,
            hex_color(C_TEXT, 1.0),
            TextAlign::Center,
            true,
            false,
        );

        let Some(stop) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderCameraStop) else {
            return;
        };
        let button_fill = |id: HitId| {
            let hovered = state.hovered == Some(id);
            hex_color(if hovered { C_SURFACE_HOVER } else { C_INPUT_BG }, 1.0)
        };
        fill_and_stroke_round_rect(
            rt,
            stop.rect,
            s(9.0),
            button_fill(HitId::ReaderCameraStop),
            hex_color(C_BORDER_BRIGHT, 1.0),
            1.1,
        );
        draw_text(
            rt,
            dwrite,
            "Parar câmera",
            stop.rect,
            "Segoe UI",
            s(12.5),
            TextWeight::Bold,
            hex_color(C_TEXT, 1.0),
            TextAlign::Center,
            true,
            false,
        );

        if let Some(device) = state.camera_devices.get(state.camera_active) {
            let rc = camera_name_rect(card, stop.rect, s(1.0));
            let can_pick = state.camera_devices.len() > 1;
            if can_pick {
                fill_and_stroke_round_rect(
                    rt,
                    rc,
                    s(9.0),
                    button_fill(HitId::ReaderCameraPick),
                    hex_color(C_BORDER_BRIGHT, 1.0),
                    1.1,
                );
                draw_text(
                    rt,
                    dwrite,
                    "▾",
                    RectF::new(rc.right - s(34.0), rc.top, rc.right - s(8.0), rc.bottom),
                    "Segoe UI",
                    s(14.0),
                    TextWeight::Bold,
                    hex_color(C_MUTED, 1.0),
                    TextAlign::Center,
                    true,
                    false,
                );
            }
            let text_rc = if can_pick {
                RectF::new(rc.left + s(14.0), rc.top, rc.right - s(36.0), rc.bottom)
            } else {
                rc
            };
            draw_text(
                rt,
                dwrite,
                &device.name,
                text_rc,
                "Segoe UI",
                s(12.5),
                TextWeight::SemiBold,
                hex_color(if can_pick { C_TEXT } else { C_MUTED }, 1.0),
                TextAlign::Left,
                true,
                false,
            );
        }
    }
}

/// Four corner brackets showing where to hold the QR Code.
unsafe fn draw_framing_guide(rt: &ID2D1RenderTarget, view: RectF, unit: f32) {
    let half = view.width().min(view.height()) * 0.36;
    let cx = (view.left + view.right) * 0.5;
    let cy = (view.top + view.bottom) * 0.5 - 8.0 * unit;
    let arm = 30.0 * unit;
    let t = 2.0 * unit;
    let color = hex_color(C_EMERALD_HOVER, 1.0);
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (x, y) = (cx + sx * half, cy + sy * half);
        let (x2, y2) = (x - sx * arm, y - sy * arm);
        let horizontal = RectF::new(x.min(x2) - t, y - t, x.max(x2) + t, y + t);
        let vertical = RectF::new(x - t, y.min(y2) - t, x + t, y.max(y2) + t);
        unsafe {
            fill_round_rect(rt, horizontal, t, color);
            fill_round_rect(rt, vertical, t, color);
        }
    }
}

/// Right column of the reader when the camera could not be used: reason + next step.
unsafe fn draw_camera_notice(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    state: &AppState,
    card: RectF,
    err: CameraError,
) {
    let s = |px: f32| state.s(px);
    unsafe {
        let area = card.inset(s(24.0), s(24.0));
        fill_and_stroke_round_rect(
            rt,
            area,
            s(12.0),
            hex_color(C_INPUT_BG, 0.65),
            hex_color(C_BORDER, 0.65),
            1.0,
        );
        let mid = (card.top + card.bottom) * 0.5;
        let icon_rc = RectF::xywh(
            (area.left + area.right) * 0.5 - s(32.0),
            mid - s(130.0),
            s(64.0),
            s(64.0),
        );
        fill_and_stroke_round_rect(
            rt,
            icon_rc,
            s(16.0),
            hex_color(C_AMBER, 0.14),
            hex_color(C_AMBER, 0.45),
            1.0,
        );
        draw_camera_icon(rt, icon_rc, hex_color(C_AMBER, 1.0));
        draw_text(
            rt,
            dwrite,
            err.title(),
            RectF::new(area.left, mid - s(52.0), area.right, mid - s(22.0)),
            "Segoe UI",
            s(16.0),
            TextWeight::Bold,
            hex_color(C_TEXT, 1.0),
            TextAlign::Center,
            true,
            false,
        );
        draw_text(
            rt,
            dwrite,
            &err.message(),
            RectF::new(area.left + s(40.0), mid - s(18.0), area.right - s(40.0), mid + s(48.0)),
            "Segoe UI",
            s(13.0),
            TextWeight::Normal,
            hex_color(C_MUTED, 1.0),
            TextAlign::Center,
            true,
            true,
        );

        if let Some(help) = state.hit_rects.iter().find(|r| r.id == HitId::ReaderCameraHelp) {
            let hovered = state.hovered == Some(HitId::ReaderCameraHelp);
            fill_and_stroke_round_rect(
                rt,
                help.rect,
                s(9.0),
                hex_color(if hovered { C_PRIMARY_HOVER } else { C_PRIMARY }, 1.0),
                hex_color(C_PRIMARY_HOVER, 1.0),
                1.1,
            );
            let label = if err == CameraError::Blocked {
                "Abrir configurações da câmera"
            } else {
                "Tentar novamente"
            };
            draw_text(
                rt,
                dwrite,
                label,
                help.rect,
                "Segoe UI",
                s(12.5),
                TextWeight::Bold,
                hex_color(C_TEXT, 1.0),
                TextAlign::Center,
                true,
                false,
            );
        }
    }
}

unsafe fn draw_single_gallery_card(
    rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    dwrite: &windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    state: &AppState,
    item: CardItem,
    rc: RectF,
    hidden_kinds: &[QrKind],
    is_dragged: bool,
) {
    let s = |px: f32| state.s(px);
    let card_hovered = !is_dragged
        && state.active_drag.is_none()
        && (state.hovered == Some(HitId::Card(item))
            || matches!(item, CardItem::Kind(k) if state.hovered == Some(HitId::ToggleCardVisibility(k))));
    let hov = is_dragged || card_hovered;

    let (ar, ag, ab) = match item {
        CardItem::Reader => (0x0E, 0xA5, 0xE9),
        CardItem::Others => (0x94, 0xA3, 0xB8),
        CardItem::Kind(kind) => kind.accent_rgb(),
    };
    let accent = rgb(ar, ag, ab);
    let border = if is_dragged || hov {
        accent
    } else {
        hex_color(C_BORDER, 1.0)
    };
    let fill = hex_color(
        if is_dragged || hov {
            C_SURFACE_HOVER
        } else {
            C_SURFACE
        },
        1.0,
    );
    unsafe {
        fill_and_stroke_round_rect(
            rt,
            rc,
            s(13.0),
            fill,
            border,
            if is_dragged {
                2.0
            } else if hov {
                1.6
            } else {
                1.0
            },
        );

        // Top row: icon container + badge (+ Ocultar/Exibir pill for QrKind cards)
        let icon_box = RectF::xywh(rc.left + s(14.0), rc.top + s(12.0), s(38.0), s(38.0));
        fill_and_stroke_round_rect(
            rt,
            icon_box,
            s(10.0),
            crate::d2d_ui::rgba(ar, ag, ab, 0.14),
            crate::d2d_ui::rgba(ar, ag, ab, 0.35),
            1.0,
        );
        match item {
            CardItem::Reader => draw_reader_icon(rt, icon_box, accent),
            CardItem::Others => draw_others_icon(rt, icon_box, accent),
            CardItem::Kind(kind) => draw_card_icon(rt, dwrite, kind, icon_box, accent),
        }

        let pill_rc = card_toggle_pill_rect(rc, state.dpi);
        if card_hovered {
            if let CardItem::Kind(kind) = item {
                let toggle_hov = state.hovered == Some(HitId::ToggleCardVisibility(kind));
                let in_main = kind.is_in_main(state.main_cards_mask);
                let (p_fill, p_border, p_icon) = if in_main {
                    (
                        hex_color(if toggle_hov { C_BORDER } else { C_INPUT_BG }, 0.94),
                        hex_color(if toggle_hov { C_BORDER_BRIGHT } else { C_BORDER }, 1.0),
                        hex_color(if toggle_hov { C_TEXT } else { C_MUTED }, 1.0),
                    )
                } else {
                    (
                        hex_color(C_EMERALD, if toggle_hov { 0.30 } else { 0.16 }),
                        hex_color(C_EMERALD_HOVER, if toggle_hov { 0.95 } else { 0.50 }),
                        hex_color(C_EMERALD_HOVER, 1.0),
                    )
                };
                fill_and_stroke_round_rect(rt, pill_rc, s(6.0), p_fill, p_border, 1.0);
                draw_visibility_icon(rt, pill_rc, p_icon, !in_main);
            }
        }

        let badge_text: String = match item {
            CardItem::Reader => "LEITOR".into(),
            CardItem::Others => format!("{} ITENS", hidden_kinds.len()),
            CardItem::Kind(kind) => kind.badge().into(),
        };
        let badge_w = s(56.0);
        let badge_right = if card_hovered && matches!(item, CardItem::Kind(_)) {
            pill_rc.left - s(6.0)
        } else {
            rc.right - s(12.0)
        };
        let badge_rc = RectF::xywh(badge_right - badge_w, rc.top + s(14.0), badge_w, s(20.0));
        fill_round_rect(rt, badge_rc, s(7.0), crate::d2d_ui::rgba(ar, ag, ab, 0.18));
        draw_text(
            rt,
            dwrite,
            &badge_text,
            badge_rc,
            "Segoe UI",
            s(9.5),
            TextWeight::Bold,
            accent,
            TextAlign::Center,
            true,
            false,
        );

        let (title, subtitle): (&str, String) = match item {
            CardItem::Reader => (
                "Ler QR Code",
                "Capture da tela ou abra uma imagem".to_string(),
            ),
            CardItem::Others => {
                let preview = if hidden_kinds.is_empty() {
                    "Nenhum card oculto no momento".to_string()
                } else {
                    hidden_kinds
                        .iter()
                        .take(3)
                        .map(|k| k.title())
                        .collect::<Vec<_>>()
                        .join(", ")
                        + if hidden_kinds.len() > 3 { "..." } else { "" }
                };
                ("Outros", preview)
            }
            CardItem::Kind(kind) => (kind.title(), kind.subtitle().to_string()),
        };

        draw_text(
            rt,
            dwrite,
            title,
            RectF::new(
                rc.left + s(14.0),
                rc.top + s(58.0),
                rc.right - s(14.0),
                rc.top + s(82.0),
            ),
            "Segoe UI",
            s(15.5),
            TextWeight::SemiBold,
            hex_color(C_TEXT, 1.0),
            TextAlign::Left,
            true,
            false,
        );
        draw_text(
            rt,
            dwrite,
            &subtitle,
            RectF::new(
                rc.left + s(14.0),
                rc.top + s(82.0),
                rc.right - s(14.0),
                rc.bottom - s(10.0),
            ),
            "Segoe UI",
            s(11.5),
            TextWeight::Normal,
            hex_color(C_MUTED, 1.0),
            TextAlign::Left,
            false,
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_specs_fit_in_edit_control_pool() {
        for kind in QrKind::ALL {
            let specs = field_specs_for_kind(kind);
            let single_count = specs.iter().filter(|s| !s.multiline).count();
            let multi_count = specs.iter().filter(|s| s.multiline).count();
            assert!(
                single_count <= SINGLE_EDIT_COUNT,
                "{kind:?} needs {single_count} single-line edits, pool has {SINGLE_EDIT_COUNT}"
            );
            assert!(
                multi_count <= 1,
                "{kind:?} needs {multi_count} multiline edits, pool has 1"
            );
        }
    }
}
