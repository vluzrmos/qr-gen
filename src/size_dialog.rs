//! Asks the size, and background transparency, of an exported image.

use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, InvalidateRect, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, VK_ESCAPE, VK_RETURN, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS,
    ES_AUTOHSCROLL, ES_CENTER, ES_NUMBER, GWLP_USERDATA, GetWindowLongPtrW, SW_SHOW, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_SETFONT, WM_SETTINGCHANGE, WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};

use crate::d2d_ui::RectF;
use crate::fluent::{
    self, Align, BODY, BODY_STRONG, BUTTON_GAP, BUTTON_HEIGHT, ButtonStyle, CAPTION, Controls, PAD,
    Painter, Renderer, Surface, TITLE, WM_MOUSELEAVE, glyph,
};
use crate::qr_render::{GeneratedQr, MAX_EXPORT_SIZE_PX, SizePreset};
use crate::win_util::{edit_text, set_edit_text};

static REGISTER_SIZE_CLASS: Once = Once::new();
const SIZE_DIALOG_CLASS: &str = "QrGenSizeDialogClass";

const WIDTH: f32 = 520.0;
const CONTENT: f32 = WIDTH - PAD * 2.0;
const TOP: f32 = 12.0;
const ICON_SIZE: f32 = 28.0;
const PRESETS_TOP: f32 = TOP + 46.0 + 18.0;
const PRESET_COLUMNS: usize = 3;
const PRESET_HEIGHT: f32 = 56.0;
const PRESET_GAP: f32 = 8.0;
const CARD_PAD: f32 = 16.0;
const SIZE_ROW: f32 = 62.0;
const TRANSPARENT_ROW: f32 = 48.0;
const EDIT_WIDTH: f32 = 96.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportActionKind {
    SavePng,
    SaveJpg,
    CopyImage,
}

impl ExportActionKind {
    fn title(self) -> &'static str {
        match self {
            ExportActionKind::SavePng => "Exportar como PNG",
            ExportActionKind::SaveJpg => "Exportar como JPG",
            ExportActionKind::CopyImage => "Copiar imagem",
        }
    }

    fn confirm_label(self) -> &'static str {
        match self {
            ExportActionKind::SavePng => "Salvar PNG",
            ExportActionKind::SaveJpg => "Salvar JPG",
            ExportActionKind::CopyImage => "Copiar",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            ExportActionKind::CopyImage => glyph::COPY,
            _ => glyph::SAVE,
        }
    }

    fn supports_transparency(self) -> bool {
        self != ExportActionKind::SaveJpg
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeChoice {
    pub size_px: u32,
    pub transparent_bg: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlId {
    Preset(usize),
    UseMinimum,
    Transparent,
    Confirm,
    Cancel,
}

struct Layout {
    card: RectF,
    edit_frame: RectF,
    message: RectF,
    height: f32,
}

struct SizeDialog {
    surface: Surface,
    controls: Controls<ControlId>,
    layout: Layout,
    action: ExportActionKind,
    summary: String,
    min_px: u32,
    total_modules: u32,
    presets: Vec<SizePreset>,
    size: Option<u32>,
    transparent_bg: bool,
    edit: HWND,
    edit_font: HFONT,
    /// Text box background without and with the keyboard focus.
    edit_brushes: [HBRUSH; 2],
    confirmed: bool,
    done: bool,
}

impl Drop for SizeDialog {
    fn drop(&mut self) {
        self.delete_edit_resources();
    }
}

fn compute_layout(presets: usize, transparency: bool) -> Layout {
    let rows = presets.div_ceil(PRESET_COLUMNS) as f32;
    let card_top = PRESETS_TOP + rows * (PRESET_HEIGHT + PRESET_GAP) - PRESET_GAP + 12.0;
    let transparent_h = if transparency { TRANSPARENT_ROW } else { 0.0 };
    let card = RectF::xywh(PAD, card_top, CONTENT, SIZE_ROW + transparent_h);
    let message = RectF::xywh(PAD, card.bottom + 10.0, CONTENT, 18.0);
    Layout {
        card,
        edit_frame: RectF::xywh(
            card.right - CARD_PAD - EDIT_WIDTH,
            card.top + (SIZE_ROW - BUTTON_HEIGHT) / 2.0,
            EDIT_WIDTH,
            BUTTON_HEIGHT,
        ),
        message,
        height: message.bottom + 18.0 + BUTTON_HEIGHT + PAD,
    }
}

fn preset_rect(index: usize) -> RectF {
    let w = (CONTENT - PRESET_GAP * (PRESET_COLUMNS - 1) as f32) / PRESET_COLUMNS as f32;
    RectF::xywh(
        PAD + (w + PRESET_GAP) * (index % PRESET_COLUMNS) as f32,
        PRESETS_TOP + (PRESET_HEIGHT + PRESET_GAP) * (index / PRESET_COLUMNS) as f32,
        w,
        PRESET_HEIGHT,
    )
}

pub fn show_size_dialog(
    owner: HWND,
    qr: &GeneratedQr,
    action: ExportActionKind,
    initial_transparent: bool,
) -> Option<SizeChoice> {
    let hwnd = fluent::create_dialog_window(
        SIZE_DIALOG_CLASS,
        &REGISTER_SIZE_CLASS,
        Some(size_dialog_wnd_proc),
        "Exportar",
        owner,
    )?;
    let surface = match Surface::new(hwnd, Renderer::Cpu) {
        Ok(surface) => surface,
        Err(_) => {
            unsafe { DestroyWindow(hwnd) };
            return None;
        }
    };

    let presets = qr.suggested_sizes();
    let size = qr.default_export_size_px();
    let min_px = qr.min_raster_size_px();
    let state = Box::into_raw(Box::new(SizeDialog {
        surface,
        controls: Controls::new(),
        layout: compute_layout(presets.len(), action.supports_transparency()),
        action,
        summary: format!(
            "QR versão {} · {m}×{m} módulos · mínimo {min_px} × {min_px} px",
            qr.version_num,
            m = qr.module_count,
        ),
        min_px,
        total_modules: qr.total_modules(),
        presets,
        size: Some(size),
        transparent_bg: action.supports_transparency() && initial_transparent,
        edit: create_edit(hwnd),
        edit_font: null_mut(),
        edit_brushes: [null_mut(); 2],
        confirmed: false,
        done: false,
    }));
    unsafe {
        (*state).style_edit();
        set_edit_text((*state).edit, &size.to_string());
        (*state).relayout();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);

        if !owner.is_null() {
            EnableWindow(owner, 0);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus((*state).edit);
        SendMessageW((*state).edit, EM_SETSEL, 0, -1);

        fluent::run_dialog_loop(hwnd, || (*state).done, |vk| (*state).on_key(vk));

        // Before hiding the dialog, or Windows would activate another application
        if !owner.is_null() {
            EnableWindow(owner, 1);
            SetForegroundWindow(owner);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        let state = Box::from_raw(state);
        state.choice().filter(|_| state.confirmed)
    }
}

fn create_edit(parent: HWND) -> HWND {
    let class = crate::win_util::to_wide("EDIT");
    let style =
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_AUTOHSCROLL | ES_CENTER | ES_NUMBER) as u32;
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            style,
            0,
            0,
            10,
            10,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    }
}

impl SizeDialog {
    fn choice(&self) -> Option<SizeChoice> {
        self.size
            .filter(|size| (self.min_px..=MAX_EXPORT_SIZE_PX).contains(size))
            .map(|size_px| SizeChoice {
                size_px,
                transparent_bg: self.transparent_bg,
            })
    }

    fn message(&self) -> String {
        let min = self.min_px;
        match self.size {
            None => format!("Digite um tamanho a partir de {min} px."),
            Some(size) if size < min => {
                format!("O mínimo para este conteúdo é {min} × {min} px.")
            }
            Some(size) if size > MAX_EXPORT_SIZE_PX => {
                format!("O máximo é {MAX_EXPORT_SIZE_PX} × {MAX_EXPORT_SIZE_PX} px.")
            }
            Some(size) => format!(
                "Leitura garantida: {} px por módulo.",
                size / self.total_modules
            ),
        }
    }

    fn delete_edit_resources(&self) {
        unsafe {
            DeleteObject(self.edit_font);
            for brush in self.edit_brushes {
                DeleteObject(brush);
            }
        }
    }

    fn style_edit(&mut self) {
        self.delete_edit_resources();
        self.edit_font = self.surface.create_edit_font();
        self.edit_brushes = [false, true].map(|focused| unsafe {
            CreateSolidBrush(fluent::to_colorref(self.surface.theme.input(focused)))
        });
        unsafe {
            SendMessageW(self.edit, WM_SETFONT, self.edit_font as WPARAM, 1);
        }
        self.surface.apply_edit_theme(self.edit);
    }

    fn relayout(&mut self) {
        let surface = &self.surface;
        surface.resize_client(WIDTH, self.layout.height);

        let line = fluent::edit_line_height(self.edit) as f32 / surface.scale();
        let frame = self.layout.edit_frame;
        let area = frame.inset(8.0, (BUTTON_HEIGHT - line) / 2.0);
        let (left, top) = (surface.px(area.left), surface.px(area.top));
        unsafe {
            SetWindowPos(
                self.edit,
                null_mut(),
                left,
                top,
                surface.px(area.right) - left,
                surface.px(area.bottom) - top,
                fluent::MOVE_ONLY,
            );
        }
        surface.set_opaque_area(Some(area));
        self.update_controls();
    }

    fn update_controls(&mut self) {
        let Layout {
            card, edit_frame, ..
        } = self.layout;
        self.controls.clear();
        for i in 0..self.presets.len() {
            self.controls.add(ControlId::Preset(i), preset_rect(i));
        }
        if self.size.is_none_or(|size| size < self.min_px) {
            let w = self.surface.button_width(&self.minimum_label(), false);
            self.controls.add(
                ControlId::UseMinimum,
                RectF::xywh(
                    edit_frame.left - BUTTON_GAP - w,
                    edit_frame.top,
                    w,
                    BUTTON_HEIGHT,
                ),
            );
        }
        self.controls.add_edit(self.edit, true);
        if self.action.supports_transparency() {
            let row = RectF::new(card.left, card.top + SIZE_ROW, card.right, card.bottom);
            self.controls.add(ControlId::Transparent, row);
        }
        let top = self.layout.height - PAD - BUTTON_HEIGHT;
        let confirm_w = self.surface.button_width(self.action.confirm_label(), true);
        self.controls.add(
            ControlId::Confirm,
            RectF::xywh(PAD, top, confirm_w, BUTTON_HEIGHT),
        );
        let cancel_w = self.surface.button_width("Cancelar", false);
        self.controls.add(
            ControlId::Cancel,
            RectF::xywh(WIDTH - PAD - cancel_w, top, cancel_w, BUTTON_HEIGHT),
        );
        self.controls
            .set_enabled(ControlId::Confirm, self.choice().is_some());
        self.surface.invalidate();
    }

    fn minimum_label(&self) -> String {
        format!("Usar mínimo ({})", self.min_px)
    }

    fn set_size(&self, size: u32) {
        // Comes back as EN_CHANGE
        set_edit_text(self.edit, &size.to_string());
        unsafe {
            // Selected, so typing replaces it
            SendMessageW(self.edit, EM_SETSEL, 0, -1);
        }
    }

    /// Returns whether the key was consumed.
    fn on_key(&mut self, vk: u16) -> bool {
        match (vk, self.controls.focused()) {
            (VK_ESCAPE, _) => self.done = true,
            (VK_RETURN | VK_SPACE, Some(id)) => self.on_click(id),
            (VK_RETURN, None) => self.on_click(ControlId::Confirm),
            _ => return fluent::handle_tab(&mut self.controls, &self.surface, vk),
        }
        true
    }

    fn on_click(&mut self, id: ControlId) {
        match id {
            ControlId::Preset(i) => self.set_size(self.presets[i].size_px),
            ControlId::UseMinimum => self.set_size(self.min_px),
            ControlId::Transparent => {
                self.transparent_bg = !self.transparent_bg;
                self.surface.invalidate();
            }
            ControlId::Confirm => {
                if self.choice().is_some() {
                    self.confirmed = true;
                    self.done = true;
                }
            }
            ControlId::Cancel => self.done = true,
        }
    }

    fn draw(&self, p: &Painter) {
        let theme = p.theme();
        let icon = RectF::xywh(PAD, TOP + 9.0, ICON_SIZE, ICON_SIZE);
        p.icon(glyph::PICTURE, icon, ICON_SIZE, theme.accent);
        let left = icon.right + 14.0;
        let title = RectF::xywh(left, TOP, WIDTH - PAD - left, 27.0);
        p.text(self.action.title(), title, TITLE, theme.text, Align::Left);
        let summary = RectF::xywh(left, title.bottom + 1.0, title.width(), 18.0);
        p.text(&self.summary, summary, CAPTION, theme.muted, Align::Left);

        for (i, preset) in self.presets.iter().enumerate() {
            let r = preset_rect(i);
            let look = self.controls.look(ControlId::Preset(i));
            let selected = self.size == Some(preset.size_px);
            p.card_button(r, look, selected);
            p.radio((r.left + 23.0, r.center().1), selected, look);
            let left = r.left + 42.0;
            let label = RectF::new(left, r.top + 9.0, r.right - 6.0, r.top + 28.0);
            let hint = RectF::new(left, r.top + 29.0, r.right - 6.0, r.top + 46.0);
            p.text(&preset.label, label, BODY_STRONG, theme.text, Align::Left);
            p.text(preset.hint, hint, CAPTION, theme.muted, Align::Left);
        }

        let card = self.layout.card;
        p.card(card);
        let left = card.left + CARD_PAD;
        let label = RectF::xywh(left, card.top + 11.0, 220.0, 20.0);
        p.text(
            "Tamanho personalizado",
            label,
            BODY,
            theme.text,
            Align::Left,
        );
        let hint = RectF::xywh(left, card.top + 33.0, 220.0, 17.0);
        p.text(
            "Largura e altura, em pixels",
            hint,
            CAPTION,
            theme.muted,
            Align::Left,
        );
        if let Some(r) = self.controls.rect(ControlId::UseMinimum) {
            let look = self.controls.look(ControlId::UseMinimum);
            p.button(r, &self.minimum_label(), None, ButtonStyle::Standard, look);
        }
        let valid = self.choice().is_some();
        let focused = unsafe { GetFocus() } == self.edit;
        p.input(self.layout.edit_frame, focused, !valid);
        if let Some(r) = self.controls.rect(ControlId::Transparent) {
            p.divider(card.left + 1.0, card.right - 1.0, r.top);
            let text = r.inset(CARD_PAD, 0.0);
            p.text("Fundo transparente", text, BODY, theme.text, Align::Left);
            let look = self.controls.look(ControlId::Transparent);
            p.switch(text.right, r.center().1, self.transparent_bg, look);
        }

        let (icon, color) = if valid {
            (glyph::CHECK, theme.success)
        } else {
            (glyph::WARNING, theme.danger)
        };
        let message = self.layout.message;
        let icon_rect = RectF::xywh(message.left, message.top, 14.0, message.height());
        p.icon(icon, icon_rect, 13.0, color);
        let text = RectF::new(
            icon_rect.right + 8.0,
            message.top,
            message.right,
            message.bottom,
        );
        let color = if valid { theme.muted } else { theme.danger };
        p.text(&self.message(), text, CAPTION, color, Align::Left);

        for (id, label, icon, style) in [
            (
                ControlId::Confirm,
                self.action.confirm_label(),
                Some(self.action.icon()),
                ButtonStyle::Accent,
            ),
            (ControlId::Cancel, "Cancelar", None, ButtonStyle::Subtle),
        ] {
            if let Some(r) = self.controls.rect(id) {
                p.button(r, label, icon, style, self.controls.look(id));
            }
        }
    }
}

unsafe extern "system" fn size_dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SizeDialog;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_CLOSE => {
                state.done = true;
                0
            }
            WM_COMMAND => {
                match (wparam >> 16) as u32 & 0xFFFF {
                    EN_CHANGE => {
                        state.size = edit_text(state.edit).trim().parse().ok();
                        state.update_controls();
                    }
                    code @ (EN_SETFOCUS | EN_KILLFOCUS) => {
                        if code == EN_SETFOCUS {
                            state.controls.clear_focus();
                        }
                        InvalidateRect(state.edit, null(), 1);
                        state.surface.invalidate();
                    }
                    _ => {}
                }
                0
            }
            WM_CTLCOLOREDIT => {
                let hdc = wparam as HDC;
                let theme = &state.surface.theme;
                let focused = GetFocus() == state.edit;
                let background = theme.input(focused);
                let text = fluent::blend(theme.text, background);
                SetTextColor(hdc, fluent::to_colorref(text));
                SetBkColor(hdc, fluent::to_colorref(background));
                state.edit_brushes[usize::from(focused)] as LRESULT
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                if let Some(id) = state.controls.on_mouse(&state.surface, msg, lparam) {
                    state.on_click(id);
                }
                if msg == WM_LBUTTONDOWN {
                    let (x, y) = state.surface.point(lparam);
                    if state.layout.edit_frame.contains(x, y) {
                        SetFocus(state.edit);
                    }
                }
                0
            }
            WM_SETTINGCHANGE => {
                if state.surface.refresh_theme() {
                    state.style_edit();
                    state.surface.invalidate();
                }
                0
            }
            WM_DPICHANGED => {
                state.surface.set_dpi_from_message(wparam, lparam);
                state.style_edit();
                state.relayout();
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
