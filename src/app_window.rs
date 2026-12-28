//! Main window: state, native text boxes, mouse and keyboard. See `view` for layout and drawing.

mod view;

use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, InvalidateRect,
    ScreenToClient, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{EM_SETMARGINS, EM_SETPASSWORDCHAR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, ReleaseCapture, SetCapture, SetFocus,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_READONLY, GWLP_USERDATA, GetCursorPos, GetParent, GetWindowLongPtrW, GetWindowTextLengthW,
    IDC_IBEAM, IDC_SIZEALL, KillTimer, LoadCursorW, MF_CHECKED, MF_STRING, MINMAXINFO,
    PostMessageW, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenu, WM_APP,
    WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_SETCURSOR, WM_SETFONT, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_TIMER,
    WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VSCROLL,
};

use crate::camera::{
    CameraDevice, CameraError, CameraEvent, CameraFrame, CameraSession, WM_CAMERA_EVENT,
};
use crate::capture;
use crate::d2d_ui::{RectF, draw_camera_frame, draw_qr_modules};
use crate::export;
use crate::fluent::{self, Controls, Renderer, Surface, WM_MOUSELEAVE};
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
    copy_text_to_clipboard, edit_text, hide_window_immediately, normalize_crlf,
    open_image_file_dialog, open_url, pick_color_dialog, save_text_file_dialog, selected_edit_text,
    set_edit_text, set_window_transitions, strip_cr, to_wide,
};

static REGISTER_MAIN_CLASS: Once = Once::new();
const MAIN_CLASS_NAME: &str = "QrGenMainWindowClass";

const WINDOW_SIZE: (f32, f32) = (1040.0, 700.0);
const MIN_WINDOW_SIZE: (f32, f32) = (860.0, 600.0);

const EC_LEFTMARGIN: usize = 1;
const EC_RIGHTMARGIN: usize = 2;

/// Opens the camera picker outside of any `&mut AppState` borrow (the menu runs its own message loop).
const WM_PICK_CAMERA: u32 = WM_APP + 11;
const CAMERA_PRIVACY_SETTINGS_URI: &str = "ms-settings:privacy-webcam";

const TIMER_TOAST_CLEAR: usize = 10;
const TIMER_ANIM: usize = 11;

const DRAG_THRESHOLD: f32 = 6.0;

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
    ReaderPaste,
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
    active_fields: Vec<ActiveField>,
    hwnd_to_target: HashMap<isize, FieldTarget>,
    suppress_edit_events: bool,
    toast: Option<Toast>,
    input_brush: HBRUSH,
    input_focused_brush: HBRUSH,
    edit_font: HFONT,
    controls: Controls<HitId>,
    surface: Surface,
}

const COLOR_PRESETS: &[(&str, (u8, u8, u8), (u8, u8, u8))] = &[
    ("Clássico", (0x0F, 0x17, 0x2A), (0xFF, 0xFF, 0xFF)),
    ("Azul", (0x03, 0x69, 0xA1), (0xF8, 0xFA, 0xFC)),
    ("Esmeralda", (0x04, 0x78, 0x57), (0xF8, 0xFA, 0xFC)),
    ("Invertido", (0xF8, 0xFA, 0xFC), (0x0F, 0x17, 0x2A)),
];

impl AppState {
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
        self.preview_qr = None;
        self.preview_error = None;
        self.preview_empty_hint = None;
        if let Screen::Editor(kind) = self.screen {
            match self.form.build_payload(kind) {
                Ok(payload) => match GeneratedQr::generate(&payload, self.style) {
                    Ok(qr) => self.preview_qr = Some(qr),
                    Err(err) => self.preview_error = Some(err),
                },
                Err(PayloadHint::Empty(msg)) => self.preview_empty_hint = Some(msg.to_string()),
                Err(PayloadHint::Invalid(err)) => self.preview_error = Some(err),
            }
        }
        self.sync_enabled();
    }

    fn show_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
        });
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST_CLEAR, 2600, None);
        }
        self.surface.invalidate();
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

    /// Applies the font, colors and scroll bars of the current scale and theme to the text boxes.
    fn style_edits(&mut self) {
        self.delete_edit_resources();
        let theme = &self.surface.theme;
        self.input_brush = solid_brush(theme.input(false));
        self.input_focused_brush = solid_brush(theme.input(true));
        self.edit_font = self.surface.create_edit_font();
        for edit in self.all_edits().filter(|h| !h.is_null()) {
            unsafe {
                SendMessageW(edit, WM_SETFONT, self.edit_font as WPARAM, 1);
                // The font change brings back the default margins
                SendMessageW(edit, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, 0);
            }
            self.surface.apply_edit_theme(edit);
        }
    }

    fn delete_edit_resources(&self) {
        unsafe {
            DeleteObject(self.input_brush);
            DeleteObject(self.input_focused_brush);
            DeleteObject(self.edit_font);
        }
    }

    /// Text box whose frame is under the given point.
    fn field_at(&self, x: f32, y: f32) -> Option<HWND> {
        self.active_fields
            .iter()
            .find(|f| f.frame_rect.contains(x, y))
            .map(|f| f.control_hwnd)
    }

    fn paste_image(&mut self) {
        self.stop_camera();
        let result = qr_read::read_clipboard_image_gray().and_then(|gray| {
            qr_read::decode_qr_from_gray(&gray)
                .ok_or_else(|| "Nenhum QR Code foi encontrado na imagem colada.".to_string())
        });
        apply_decoded_qr(self, result, "Imagem colada");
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
                .filter(
                    |item| matches!(item, CardItem::Kind(k) if !k.is_in_main(self.main_cards_mask)),
                )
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
}

/// Adds the placeholder to the empty text boxes of the form.
unsafe extern "system" fn field_subclass_proc(
    edit: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        let result = DefSubclassProc(edit, msg, wparam, lparam);
        if msg == WM_PAINT
            && GetWindowTextLengthW(edit) == 0
            && let Some(state) = app_state(GetParent(edit))
            && let Some(field) = state.active_fields.iter().find(|f| f.control_hwnd == edit)
        {
            let hint = field.spec.placeholder;
            state.surface.draw_edit_hint(edit, state.edit_font, hint);
        }
        result
    }
}

fn solid_brush(color: fluent::Color) -> HBRUSH {
    unsafe { CreateSolidBrush(fluent::to_colorref(color)) }
}

fn apply_decoded_qr(state: &mut AppState, result: Result<String, String>, source_hint: &str) {
    state.reader_source_hint = source_hint.to_string();
    (state.reader_result, state.reader_error) = match result {
        Ok(raw) => (Some(qr_read::parse_qr_content(&raw)), None),
        Err(err) => (None, Some(err)),
    };
    state.sync_layout(true);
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

fn create_edit(parent: HWND, id: isize, style: u32) -> HWND {
    let class = to_wide("EDIT");
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_CHILD | style,
            0,
            0,
            10,
            10,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        )
    }
}

pub fn create_main_window(tray_hwnd: HWND, start_hidden: bool) -> Result<HWND, String> {
    let hwnd = fluent::create_window(
        MAIN_CLASS_NAME,
        &REGISTER_MAIN_CLASS,
        Some(main_wnd_proc),
        "QR Gen",
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        0,
        null_mut(),
    )
    .ok_or("O Windows não permitiu criar a janela.")?;
    let surface = Surface::new(hwnd, Renderer::Gpu).inspect_err(|_| unsafe {
        DestroyWindow(hwnd);
    })?;
    surface.resize_window(surface.px(WINDOW_SIZE.0), surface.px(WINDOW_SIZE.1));

    let single_edits = std::array::from_fn(|i| {
        let style = WS_TABSTOP | ES_AUTOHSCROLL as u32;
        create_edit(hwnd, IDC_SINGLE_BASE + i as isize, style)
    });
    let multiline = WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL) as u32;
    let multi_edit = create_edit(hwnd, IDC_MULTI_EDIT, WS_TABSTOP | multiline);
    let reader_edit = create_edit(hwnd, IDC_READER_EDIT, ES_READONLY as u32 | multiline);

    for edit in single_edits.into_iter().chain([multi_edit]) {
        unsafe { SetWindowSubclass(edit, Some(field_subclass_proc), 0, 0) };
    }

    let mut state = Box::new(AppState {
        tray_hwnd,
        hwnd,
        screen: Screen::Gallery,
        return_screen: Screen::Gallery,
        main_cards_mask: updater::load_main_cards_mask(),
        card_order: updater::load_card_order(),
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
        active_fields: Vec::new(),
        hwnd_to_target: HashMap::new(),
        suppress_edit_events: false,
        toast: None,
        input_brush: null_mut(),
        input_focused_brush: null_mut(),
        edit_font: null_mut(),
        controls: Controls::new(),
        surface,
    });
    state.style_edits();
    state.sync_layout(false);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        if !start_hidden {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
    Ok(hwnd)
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

/// Moves the keyboard focus through the text boxes and the controls.
pub fn handle_tab_key(hwnd: HWND, reverse: bool) -> bool {
    let Some(state) = (unsafe { app_state(hwnd) }) else {
        return false;
    };
    state.controls.move_focus(&state.surface, reverse);
    true
}

/// Clicks the control reached with the keyboard.
pub fn activate_focused_control(hwnd: HWND) -> bool {
    let Some(state) = (unsafe { app_state(hwnd) }) else {
        return false;
    };
    let Some(id) = state.controls.focused() else {
        return false;
    };
    handle_click(state, id);
    state.surface.invalidate();
    true
}

unsafe fn app_state<'a>(hwnd: HWND) -> Option<&'a mut AppState> {
    if hwnd.is_null() {
        return None;
    }
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState).as_mut() }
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
            state
                .card_anim_pos
                .insert(drag.item, (drag.cur_x, drag.cur_y));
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
        state.paste_image();
        InvalidateRect(hwnd, null(), 0);
        true
    }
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
                mmi.ptMinTrackSize.x = state.surface.px(MIN_WINDOW_SIZE.0);
                mmi.ptMinTrackSize.y = state.surface.px(MIN_WINDOW_SIZE.1);
                0
            }
            WM_DPICHANGED => {
                state.surface.set_dpi_from_message(wparam, lparam);
                state.style_edits();
                state.sync_layout(false);
                state.surface.invalidate();
                0
            }
            WM_SETTINGCHANGE => {
                if state.surface.refresh_theme() {
                    state.style_edits();
                    state.sync_layout(false);
                    state.surface.invalidate();
                }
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
                let names: Vec<String> = state
                    .camera_devices
                    .iter()
                    .map(|d| d.name.clone())
                    .collect();
                let active = state.camera_active;
                let anchor = state.controls.rect(HitId::ReaderCameraPick).map(|r| POINT {
                    x: state.surface.px(r.left),
                    y: state.surface.px(r.bottom),
                });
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
                Box::from_raw(ptr).delete_edit_resources();
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let hdc = wparam as HDC;
                let theme = &state.surface.theme;
                let focused = msg == WM_CTLCOLOREDIT && GetFocus() == lparam as HWND;
                let background = theme.input(focused);
                SetTextColor(
                    hdc,
                    fluent::to_colorref(fluent::blend(theme.text, background)),
                );
                SetBkColor(hdc, fluent::to_colorref(background));
                if focused {
                    state.input_focused_brush as LRESULT
                } else {
                    state.input_brush as LRESULT
                }
            }
            WM_SETCURSOR => {
                if state.active_drag.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                    return 1;
                }
                let mut cursor = POINT { x: 0, y: 0 };
                GetCursorPos(&mut cursor);
                ScreenToClient(hwnd, &mut cursor);
                let scale = state.surface.scale();
                let (x, y) = (cursor.x as f32 / scale, cursor.y as f32 / scale);
                if state.controls.hit(x, y).is_none() && state.field_at(x, y).is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_IBEAM));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_COMMAND => {
                let code = ((wparam >> 16) & 0xFFFF) as u32;
                let edit = lparam as HWND;
                if code == EN_SETFOCUS || code == EN_KILLFOCUS {
                    if code == EN_SETFOCUS {
                        state.controls.clear_focus();
                    }
                    // The background changes with the focus
                    InvalidateRect(edit, null(), 1);
                    state.surface.invalidate();
                } else if code == EN_CHANGE
                    && !state.suppress_edit_events
                    && let Some(&target) = state.hwnd_to_target.get(&(edit as isize))
                {
                    let text = strip_cr(&edit_text(edit));
                    if text.is_empty() != state.read_field(target).is_empty() {
                        // The EDIT only repaints what changed, not the whole placeholder
                        InvalidateRect(edit, null(), 1);
                    }
                    state.write_field(target, text);
                    state.regenerate_qr();
                    if edit == state.multi_edit {
                        fluent::fit_scroll_bar(edit);
                    }
                    state.surface.invalidate();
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
                let (x, y) = state.surface.point(lparam);
                if let Some(cand) = state.drag_candidate
                    && (x - cand.down_x).hypot(y - cand.down_y) > DRAG_THRESHOLD
                {
                    state.drag_candidate = None;
                    state.controls.release();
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

                if let Some(ref mut drag) = state.active_drag {
                    drag.cur_x = x - drag.offset_x;
                    drag.cur_y = y - drag.offset_y;
                    let dragged_item = drag.item;
                    let cx = drag.cur_x + drag.w * 0.5;
                    let cy = drag.cur_y + drag.h * 0.5;

                    let from_slot = state
                        .card_slots
                        .iter()
                        .position(|(it, _)| *it == dragged_item);
                    let to_slot = state
                        .card_slots
                        .iter()
                        .position(|(_, rc)| rc.contains(cx, cy));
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

                state.controls.on_mouse(&state.surface, msg, lparam);
                0
            }
            WM_MOUSELEAVE => {
                state.controls.on_mouse(&state.surface, msg, lparam);
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = state.surface.point(lparam);
                state.controls.on_mouse(&state.surface, msg, lparam);
                state.drag_candidate = None;
                let hit = state.controls.hit(x, y);
                if let Some(HitId::Card(item)) = hit
                    && item != CardItem::Others
                    && let Some(&(_, slot)) = state.card_slots.iter().find(|(it, _)| *it == item)
                {
                    let (card_x, card_y) = state
                        .card_anim_pos
                        .get(&item)
                        .copied()
                        .unwrap_or((slot.left, slot.top));
                    state.drag_candidate = Some(DragCandidate {
                        item,
                        down_x: x,
                        down_y: y,
                        offset_x: x - card_x,
                        offset_y: y - card_y,
                        w: slot.width(),
                        h: slot.height(),
                    });
                }
                if hit.is_some() {
                    SetFocus(hwnd);
                } else if let Some(edit) = state.field_at(x, y) {
                    SetFocus(edit);
                }
                0
            }
            WM_LBUTTONUP => {
                state.drag_candidate = None;
                if let Some(drag) = state.active_drag.take() {
                    ReleaseCapture();
                    state
                        .card_anim_pos
                        .insert(drag.item, (drag.cur_x, drag.cur_y));
                    updater::save_card_order(&state.card_order);
                    state.sync_layout_anim(false, false);
                    state.controls.refresh_hover(&state.surface);
                } else if let Some(id) = state.controls.on_mouse(&state.surface, msg, lparam) {
                    handle_click(state, id);
                    // The layout may have changed under a mouse that did not move
                    state.controls.refresh_hover(&state.surface);
                }
                state.surface.invalidate();
                0
            }
            WM_CAPTURECHANGED => {
                state.drag_candidate = None;
                if let Some(drag) = state.active_drag.take() {
                    state
                        .card_anim_pos
                        .insert(drag.item, (drag.cur_x, drag.cur_y));
                    updater::save_card_order(&state.card_order);
                    state.sync_layout_anim(false, false);
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_PAINT => {
                state.surface.paint(|p| state.draw(p));
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Shows the camera list below `anchor` (client coordinates) and returns the chosen index.
fn show_camera_menu(hwnd: HWND, anchor: POINT, names: &[String], active: usize) -> Option<usize> {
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
        let mut pos = anchor;
        ClientToScreen(hwnd, &mut pos);
        fluent::apply_menu_theme();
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
            PostMessageW(state.tray_hwnd, WM_COMMAND, IDM_APPLY_UPDATE, 0);
        },
        HitId::HeaderMenu => {
            if let Some(r) = state.controls.rect(HitId::HeaderMenu) {
                let mut pt = POINT {
                    x: state.surface.px(r.right),
                    y: state.surface.px(r.bottom),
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
                state.show_toast(
                    format!("{} exibido na tela principal.", kind.title()),
                    false,
                );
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
                let res = qr_read::decode_qr_from_gray(&gray).ok_or_else(|| {
                    "Nenhum QR Code foi encontrado na área selecionada.".to_string()
                });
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
        HitId::ReaderPaste => state.paste_image(),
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
                let selected_text = selected_edit_text(state.reader_edit);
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
                    Ok(()) => {
                        state.show_toast("Conteúdo copiado para a área de transferência!", false)
                    }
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
                if let Some(choice) = show_size_dialog(
                    state.hwnd,
                    &qr,
                    ExportActionKind::SavePng,
                    state.svg_transparent_bg,
                ) {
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
                                format!(
                                    "PNG ({}×{} px) salvo: {name}",
                                    choice.size_px, choice.size_px
                                ),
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
                                format!(
                                    "JPG ({}×{} px) salvo: {name}",
                                    choice.size_px, choice.size_px
                                ),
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
                            format!(
                                "QR ({}×{} px) copiado para a área de transferência!",
                                choice.size_px, choice.size_px
                            ),
                            false,
                        ),
                        Err(e) => state.show_toast(e, true),
                    }
                }
            }
        }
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
