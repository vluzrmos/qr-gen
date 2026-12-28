//! "Sobre" and "Atualizações" windows.

use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, Once};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DT_CALCRECT, DT_EDITCONTROL, DT_LEFT, DT_NOPREFIX, DT_WORDBREAK,
    DeleteObject, DrawTextW, GetDC, HBRUSH, HDC, HFONT, HGDIOBJ, ReleaseDC, SelectObject,
    SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{EM_SETMARGINS, EM_SETSEL, ShowScrollBar};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
    GWLP_USERDATA, GetWindowLongPtrW, KillTimer, MoveWindow, PostMessageW, SB_VERT, SW_HIDE,
    SW_SHOW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow, WM_APP,
    WM_CLOSE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETFONT, WM_SETTINGCHANGE, WM_TIMER, WS_CHILD,
    WS_TABSTOP, WS_VSCROLL,
};

use crate::d2d_ui::RectF;
use crate::fluent::{
    self, Align, BODY, BODY_STRONG, BUTTON_GAP, BUTTON_HEIGHT, ButtonStyle, Color, Controls, PAD,
    Painter, Renderer, Surface, TITLE, Theme, WM_MOUSELEAVE, glyph,
};
use crate::updater::{self, CURRENT_VERSION, CheckOutcome, REPO_URL, UpdateInfo};
use crate::win_util::{
    copy_text_to_clipboard, normalize_crlf, open_url, selected_edit_text, set_edit_text,
    show_error_message, to_wide,
};

static REGISTER_DIALOG_CLASS: Once = Once::new();
const DIALOG_CLASS_NAME: &str = "QrGenDialogClass";

const TIMER_FEEDBACK_RESET: usize = 1;
const TIMER_SPINNER: usize = 2;
const SPINNER_INTERVAL_MS: u32 = 33;
const EC_LEFTMARGIN: usize = 1;
const EC_RIGHTMARGIN: usize = 2;
const WM_DIALOG_CHECK_DONE: u32 = WM_APP + 20;
const WM_DIALOG_APPLY_DONE: u32 = WM_APP + 21;

// Layout metrics in DIPs
const TOP: f32 = 12.0;
const ICON_SIZE: f32 = 28.0;
const APP_ICON_SIZE: f32 = 56.0;
const HEADER_GAP: f32 = 14.0;
const SECTION_GAP: f32 = 18.0;
const ROW_HEIGHT: f32 = 44.0;
const CARD_PAD_X: f32 = 16.0;
const CARD_PAD_Y: f32 = 12.0;
const CARD_TITLE_HEIGHT: f32 = 26.0;
const MIN_WIDTH: f32 = 460.0;
const MAX_TEXT_HEIGHT: f32 = 380.0;
const SUBTITLE_HEIGHT: f32 = 20.0;
const MIN_TEXT_HEIGHT: f32 = 20.0;
/// Absorbs rounding differences between the measured text and the EDIT control.
const WRAP_SLACK: f32 = 2.0;

pub struct ManualUpdateOutcome {
    pub found_update: Option<UpdateInfo>,
    pub should_exit_for_update: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogResult {
    PrimaryAction,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Accent,
    Success,
    Warning,
}

impl Tone {
    fn color(self, theme: &Theme) -> Color {
        match self {
            Tone::Accent => theme.accent,
            Tone::Success => theme.success,
            Tone::Warning => theme.warning,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Badge {
    AppIcon,
    Icon(&'static str, Tone),
    Spinner,
}

impl Badge {
    fn size(self) -> f32 {
        match self {
            Badge::AppIcon => APP_ICON_SIZE,
            _ => ICON_SIZE,
        }
    }
}

enum Body {
    None,
    /// Label and value pairs.
    Rows(Vec<(&'static str, String)>),
    /// Selectable text in a native EDIT control.
    Text {
        title: Option<&'static str>,
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionId {
    Primary,
    Copy,
    OpenRelease,
    Close,
}

struct Action {
    id: ActionId,
    label: String,
    icon: Option<&'static str>,
    style: ButtonStyle,
}

impl Action {
    fn new(id: ActionId, label: &str, icon: Option<&'static str>, style: ButtonStyle) -> Self {
        Self {
            id,
            label: label.to_string(),
            icon,
            style,
        }
    }

    fn primary(label: &str, icon: Option<&'static str>) -> Self {
        Self::new(ActionId::Primary, label, icon, ButtonStyle::Accent)
    }

    fn copy(label: &str) -> Self {
        Self::new(
            ActionId::Copy,
            label,
            Some(glyph::COPY),
            ButtonStyle::Standard,
        )
    }

    fn close(label: &str) -> Self {
        Self::new(ActionId::Close, label, None, ButtonStyle::Subtle)
    }
}

/// What the dialog shows at a given moment. The update dialog goes through several views.
struct View {
    badge: Badge,
    heading: String,
    subtitle: String,
    body: Body,
    /// Copied when nothing is selected.
    copy_text: String,
    /// Left to right. [`ActionId::Close`] is aligned to the right edge.
    actions: Vec<Action>,
}

#[derive(Default)]
struct Layout {
    badge: Option<RectF>,
    heading: Option<RectF>,
    subtitle: Option<RectF>,
    card: Option<RectF>,
    edit: Option<RectF>,
}

struct UpdateFlow {
    found: Option<UpdateInfo>,
    should_exit: bool,
    pending_check: Arc<Mutex<Option<CheckOutcome>>>,
    pending_apply: Arc<Mutex<Option<Result<bool, String>>>>,
}

struct DialogState {
    surface: Surface,
    view: View,
    layout: Layout,
    controls: Controls<ActionId>,
    edit: HWND,
    edit_font: HFONT,
    card_brush: HBRUSH,
    feedback: Option<ActionId>,
    spinner_turn: f32,
    /// Present only in the update dialog.
    update: Option<UpdateFlow>,
    result: DialogResult,
    done: bool,
}

impl Drop for DialogState {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.edit_font);
            DeleteObject(self.card_brush);
        }
    }
}

/// Shows the app identity, `rows` of details and a button that copies `details`.
pub fn show_about_dialog(rows: Vec<(&'static str, String)>, details: &str) -> DialogResult {
    let view = View {
        badge: Badge::AppIcon,
        heading: "QR Gen".to_string(),
        subtitle: "Gerador e leitor de QR Code".to_string(),
        body: Body::Rows(rows),
        copy_text: details.to_string(),
        actions: vec![
            Action::primary("Abrir no GitHub", Some(glyph::OPEN)),
            Action::copy("Copiar detalhes"),
        ],
    };
    run_dialog("Sobre", view, None).0
}

/// Opens the update dialog. Without a `prefound` update it checks GitHub in a background thread
/// and shows the result (up to date, update available, or error). Downloads and installs the
/// update if the user accepts.
pub fn show_manual_update_dialog(prefound: Option<UpdateInfo>) -> ManualUpdateOutcome {
    let view = match &prefound {
        Some(info) => update_available_view(info),
        None => busy_view("Verificando atualizações", "Consultando o GitHub"),
    };
    let flow = UpdateFlow {
        found: prefound,
        should_exit: false,
        pending_check: Arc::new(Mutex::new(None)),
        pending_apply: Arc::new(Mutex::new(None)),
    };
    let (_, flow) = run_dialog("Atualizações", view, Some(flow));
    ManualUpdateOutcome {
        should_exit_for_update: flow.as_ref().is_some_and(|f| f.should_exit),
        found_update: flow.and_then(|f| f.found),
    }
}

fn busy_view(heading: &str, subtitle: &str) -> View {
    View {
        badge: Badge::Spinner,
        heading: heading.to_string(),
        subtitle: subtitle.to_string(),
        body: Body::None,
        copy_text: String::new(),
        actions: vec![Action::close("Fechar")],
    }
}

fn update_available_view(info: &UpdateInfo) -> View {
    let notes = plain_release_notes(&info.release_notes);
    // The card already has this title
    let notes = notes.strip_prefix("Novidades\n").unwrap_or(&notes).trim();
    View {
        badge: Badge::Icon(glyph::DOWNLOAD, Tone::Accent),
        heading: format!("Versão {} disponível", info.version),
        subtitle: format!("Você usa a {CURRENT_VERSION}"),
        body: Body::Text {
            title: Some("Novidades"),
            text: if notes.is_empty() {
                "Veja no GitHub o que mudou nesta versão.".to_string()
            } else {
                notes.to_string()
            },
        },
        copy_text: info.html_url.clone(),
        actions: vec![
            Action::primary("Baixar e instalar", None),
            Action::new(
                ActionId::OpenRelease,
                "Ver no GitHub",
                None,
                ButtonStyle::Standard,
            ),
            Action::close("Depois"),
        ],
    }
}

fn up_to_date_view() -> View {
    let mode = install_mode_label();
    let build = concat!(
        env!("BUILD_GIT_HASH"),
        " (",
        env!("BUILD_PROFILE"),
        ", ",
        env!("BUILD_TARGET"),
        ")"
    );
    View {
        badge: Badge::Icon(glyph::DONE, Tone::Success),
        heading: "Você já está na versão mais recente".to_string(),
        subtitle: format!("QR Gen {CURRENT_VERSION}"),
        body: Body::Rows(vec![
            ("Instalação", mode.to_string()),
            ("Build", env!("BUILD_GIT_HASH").to_string()),
        ]),
        copy_text: format!(
            "QR Gen v{CURRENT_VERSION}\nInstalação: {mode}\nBuild: {build}\nRepositório: {REPO_URL}"
        ),
        actions: vec![Action::copy("Copiar detalhes"), Action::close("Fechar")],
    }
}

fn update_error_view(heading: &str, subtitle: &str, error: String) -> View {
    View {
        badge: Badge::Icon(glyph::WARNING, Tone::Warning),
        heading: heading.to_string(),
        subtitle: subtitle.to_string(),
        copy_text: error.clone(),
        body: Body::Text {
            title: None,
            text: error,
        },
        actions: vec![Action::copy("Copiar"), Action::close("Fechar")],
    }
}

pub fn install_mode_label() -> &'static str {
    if updater::is_installed_mode() {
        "Instalado"
    } else {
        "Portátil"
    }
}

/// Removes the Markdown marks that GitHub release notes commonly use.
fn plain_release_notes(notes: &str) -> String {
    let lines: Vec<String> = notes
        .lines()
        .map(|line| {
            let line = line.trim_end();
            let text = line.trim_start();
            let indent = &line[..line.len() - text.len()];
            let line = if let Some(item) = text.strip_prefix("- ").or(text.strip_prefix("* ")) {
                format!("{indent}• {item}")
            } else {
                let title = text.trim_start_matches('#');
                if title.len() < text.len() && title.starts_with(' ') {
                    title.trim_start().to_string()
                } else {
                    line.to_string()
                }
            };
            line.replace("**", "").replace('`', "")
        })
        .collect();
    lines.join("\n").trim().to_string()
}

fn run_dialog(
    window_title: &str,
    view: View,
    update: Option<UpdateFlow>,
) -> (DialogResult, Option<UpdateFlow>) {
    let Some(hwnd) = fluent::create_dialog_window(
        DIALOG_CLASS_NAME,
        &REGISTER_DIALOG_CLASS,
        Some(dialog_wnd_proc),
        window_title,
        null_mut(),
    ) else {
        return (DialogResult::Closed, update);
    };
    let surface = match Surface::new(hwnd, Renderer::Cpu) {
        Ok(surface) => surface,
        Err(err) => {
            // This dialog also reports Direct2D failures, so it cannot depend on Direct2D
            unsafe { DestroyWindow(hwnd) };
            show_plain_message(window_title, &view, &err);
            return (DialogResult::Closed, update);
        }
    };

    unsafe {
        let check_now = update.as_ref().is_some_and(|u| u.found.is_none());
        let state = Box::into_raw(Box::new(DialogState {
            card_brush: CreateSolidBrush(fluent::to_colorref(surface.theme.card)),
            surface,
            view,
            layout: Layout::default(),
            controls: Controls::new(),
            edit: null_mut(),
            edit_font: null_mut(),
            feedback: None,
            spinner_turn: 0.0,
            update,
            result: DialogResult::Closed,
            done: false,
        }));
        (*state).show_view();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);

        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if check_now {
            (*state).start_check();
        }

        // The window procedure changes the state through the same pointer
        fluent::run_dialog_loop(hwnd, || (*state).done, |vk| (*state).on_key(vk));

        KillTimer(hwnd, TIMER_FEEDBACK_RESET);
        KillTimer(hwnd, TIMER_SPINNER);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);

        let mut state = Box::from_raw(state);
        (state.result, state.update.take())
    }
}

fn show_plain_message(window_title: &str, view: &View, error: &str) {
    let body = match &view.body {
        Body::Text { text, .. } => text.as_str(),
        Body::Rows(_) => view.copy_text.as_str(),
        Body::None => view.subtitle.as_str(),
    };
    show_error_message(
        window_title,
        &format!("{}\n\n{body}\n\n{error}", view.heading),
    );
}

impl DialogState {
    fn hwnd(&self) -> HWND {
        self.surface.hwnd
    }

    fn set_view(&mut self, view: View) {
        self.view = view;
        self.feedback = None;
        self.show_view();
    }

    /// Applies the current view: selectable text, spinner, size and buttons.
    fn show_view(&mut self) {
        unsafe {
            if self.view.badge == Badge::Spinner {
                SetTimer(self.hwnd(), TIMER_SPINNER, SPINNER_INTERVAL_MS, None);
            } else {
                KillTimer(self.hwnd(), TIMER_SPINNER);
            }
        }
        if let Body::Text { text, .. } = &self.view.body {
            if self.edit.is_null() {
                self.edit = create_edit(self.hwnd());
            }
            set_edit_text(self.edit, &normalize_crlf(text));
            unsafe { SendMessageW(self.edit, EM_SETSEL, 0, 0) };
        }
        self.apply_edit_theme();
        self.relayout();
    }

    fn apply_edit_theme(&mut self) {
        unsafe {
            DeleteObject(self.card_brush);
            self.card_brush = CreateSolidBrush(fluent::to_colorref(self.surface.theme.card));
        }
        self.surface.apply_edit_theme(self.edit);
    }

    /// Recomputes every position for the current view and DPI and resizes the window to fit.
    fn relayout(&mut self) {
        let surface = &self.surface;
        let view = &self.view;
        let (max_w, max_h) = surface.max_client_size();

        if matches!(view.body, Body::Text { .. }) {
            unsafe {
                let font = surface.create_edit_font();
                SendMessageW(self.edit, WM_SETFONT, font as WPARAM, 1);
                // The card already has padding, and a new font brings its own margins back
                SendMessageW(self.edit, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, 0);
                DeleteObject(self.edit_font);
                self.edit_font = font;
            }
        }

        // Width: the minimum, grown for the buttons
        let widths: Vec<f32> = view
            .actions
            .iter()
            .map(|a| {
                let label = surface.button_width(&a.label, a.icon.is_some());
                // Room for the feedback, so the button does not change size after a click
                feedback_label(a.id).map_or(label, |f| label.max(surface.button_width(f, true)))
            })
            .collect();
        let buttons_w =
            widths.iter().sum::<f32>() + BUTTON_GAP * widths.len().saturating_sub(1) as f32;
        let width = MIN_WIDTH.max(buttons_w + PAD * 2.0).min(max_w);
        let right = width - PAD;

        // Header
        let badge = view.badge.size();
        let text_left = PAD + badge + HEADER_GAP;
        let text_w = right - text_left;
        let heading_h = surface.measure(&view.heading, TITLE, Some(text_w)).1;
        let subtitle_h = if view.subtitle.is_empty() {
            0.0
        } else {
            SUBTITLE_HEIGHT
        };
        let header_h = (heading_h + subtitle_h).max(badge);
        let text_top = TOP + (header_h - heading_h - subtitle_h) / 2.0;
        let mut layout = Layout {
            badge: Some(RectF::xywh(
                PAD,
                TOP + (header_h - badge) / 2.0,
                badge,
                badge,
            )),
            heading: Some(RectF::xywh(text_left, text_top, text_w, heading_h)),
            subtitle: (subtitle_h > 0.0)
                .then(|| RectF::xywh(text_left, text_top + heading_h, text_w, subtitle_h)),
            ..Layout::default()
        };

        // Body
        let mut y = TOP + header_h;
        let footer_h = SECTION_GAP + BUTTON_HEIGHT + PAD;
        let mut scrolls = false;
        match &view.body {
            Body::None => {}
            Body::Rows(rows) => {
                let h = ROW_HEIGHT * rows.len() as f32;
                layout.card = Some(RectF::xywh(PAD, y + SECTION_GAP, right - PAD, h));
                y += SECTION_GAP + h;
            }
            Body::Text { title, text } => {
                let title_h = if title.is_some() {
                    CARD_TITLE_HEIGHT
                } else {
                    0.0
                };
                let inner_w = right - PAD - CARD_PAD_X * 2.0;
                let chrome = SECTION_GAP + title_h + CARD_PAD_Y * 2.0;
                let limit = MAX_TEXT_HEIGHT.min(max_h - y - chrome - footer_h);
                let wrap = surface.px(inner_w - WRAP_SLACK);
                let text_h =
                    measure_height(self.edit, self.edit_font, text, wrap) as f32 / surface.scale();
                scrolls = text_h > limit;
                let edit_h = if scrolls {
                    // Whole lines only, so the last visible one is not cut in half
                    let line_h = fluent::edit_line_height(self.edit) as f32 / surface.scale();
                    (limit / line_h).floor() * line_h
                } else {
                    text_h
                }
                .max(MIN_TEXT_HEIGHT);
                let card = RectF::xywh(
                    PAD,
                    y + SECTION_GAP,
                    right - PAD,
                    title_h + edit_h + CARD_PAD_Y * 2.0,
                );
                layout.edit = Some(RectF::xywh(
                    card.left + CARD_PAD_X,
                    card.top + CARD_PAD_Y + title_h,
                    inner_w,
                    edit_h,
                ));
                y = card.bottom;
                layout.card = Some(card);
            }
        }

        // Footer
        let button_top = y + SECTION_GAP;
        let mut x = PAD;
        let single = view.actions.len() == 1;
        self.controls.clear();
        if layout.edit.is_some() {
            self.controls.add_edit(self.edit, false);
        }
        for (action, &w) in view.actions.iter().zip(&widths) {
            let left = if action.id == ActionId::Close || single {
                right - w
            } else {
                x
            };
            x += w + BUTTON_GAP;
            self.controls
                .add(action.id, RectF::xywh(left, button_top, w, BUTTON_HEIGHT));
        }
        self.controls.finish();

        surface.resize_client(width, y + footer_h);
        surface.set_opaque_area(layout.edit);
        if !self.edit.is_null() {
            unsafe {
                if let Some(r) = layout.edit {
                    let (left, top) = (surface.px(r.left), surface.px(r.top));
                    MoveWindow(
                        self.edit,
                        left,
                        top,
                        surface.px(r.right) - left,
                        surface.px(r.bottom) - top,
                        1,
                    );
                    ShowScrollBar(self.edit, SB_VERT, i32::from(scrolls));
                    ShowWindow(self.edit, SW_SHOW);
                } else {
                    ShowWindow(self.edit, SW_HIDE);
                }
            }
        }
        self.layout = layout;
        self.surface.invalidate();
    }

    fn draw(&self, painter: &Painter) {
        let theme = painter.theme();
        let view = &self.view;
        if let Some(r) = self.layout.badge {
            match view.badge {
                Badge::AppIcon => painter.app_icon(r),
                Badge::Icon(icon, tone) => painter.icon(icon, r, ICON_SIZE, tone.color(theme)),
                Badge::Spinner => painter.progress_ring(r, self.spinner_turn),
            }
        }
        if let Some(r) = self.layout.heading {
            painter.paragraph(&view.heading, r, TITLE, theme.text, Align::Left);
        }
        if let Some(r) = self.layout.subtitle {
            painter.text(&view.subtitle, r, BODY, theme.muted, Align::Left);
        }
        if let Some(card) = self.layout.card {
            painter.card(card);
            let inner_left = card.left + CARD_PAD_X;
            let inner_w = card.width() - CARD_PAD_X * 2.0;
            match &view.body {
                Body::Rows(rows) => {
                    for (i, (label, value)) in rows.iter().enumerate() {
                        let top = card.top + ROW_HEIGHT * i as f32;
                        if i > 0 {
                            painter.divider(card.left, card.right, top);
                        }
                        let label_w = self.surface.measure(label, BODY, None).0;
                        let row = RectF::xywh(inner_left, top, inner_w, ROW_HEIGHT);
                        let value_rect = RectF {
                            left: row.left + label_w + CARD_PAD_X,
                            ..row
                        };
                        painter.text(label, row, BODY, theme.text, Align::Left);
                        painter.text(value, value_rect, BODY, theme.muted, Align::Right);
                    }
                }
                Body::Text {
                    title: Some(title), ..
                } => {
                    let r = RectF::xywh(inner_left, card.top + CARD_PAD_Y - 2.0, inner_w, 20.0);
                    painter.text(title, r, BODY_STRONG, theme.text, Align::Left);
                }
                _ => {}
            }
        }
        for action in &view.actions {
            let Some(r) = self.controls.rect(action.id) else {
                continue;
            };
            let look = self.controls.look(action.id);
            match feedback_label(action.id).filter(|_| self.feedback == Some(action.id)) {
                Some(done) => painter.button(r, done, Some(glyph::CHECK), action.style, look),
                None => painter.button(r, &action.label, action.icon, action.style, look),
            }
        }
    }

    /// Returns whether the key was consumed.
    fn on_key(&mut self, vk: u16) -> bool {
        let has_primary = self.view.actions.iter().any(|a| a.id == ActionId::Primary);
        match (vk, self.controls.focused()) {
            (VK_ESCAPE, _) => self.close(DialogResult::Closed),
            (VK_RETURN | VK_SPACE, Some(action)) => self.run_action(action),
            (VK_RETURN, None) if has_primary => self.run_action(ActionId::Primary),
            (VK_RETURN, None) => self.close(DialogResult::Closed),
            _ if vk == u16::from(b'A')
                && !self.edit.is_null()
                && unsafe { GetKeyState(VK_CONTROL as i32) } < 0 =>
            unsafe {
                SendMessageW(self.edit, EM_SETSEL, 0, -1);
            },
            _ => return fluent::handle_tab(&mut self.controls, &self.surface, vk),
        }
        true
    }

    fn close(&mut self, result: DialogResult) {
        self.result = result;
        self.done = true;
    }

    fn run_action(&mut self, action: ActionId) {
        match action {
            ActionId::Primary if self.update.is_some() => self.start_download(),
            ActionId::Primary => self.close(DialogResult::PrimaryAction),
            ActionId::Close => self.close(DialogResult::Closed),
            ActionId::OpenRelease => {
                if let Some(info) = self.update.as_ref().and_then(|u| u.found.as_ref()) {
                    open_url(&info.html_url);
                }
            }
            ActionId::Copy => {
                let text = self
                    .selected_text()
                    .unwrap_or_else(|| self.view.copy_text.clone());
                if copy_text_to_clipboard(&text).is_ok() {
                    self.show_feedback(ActionId::Copy);
                }
            }
        }
    }

    fn selected_text(&self) -> Option<String> {
        self.layout.edit?;
        selected_edit_text(self.edit)
    }

    fn show_feedback(&mut self, action: ActionId) {
        self.feedback = Some(action);
        unsafe { SetTimer(self.hwnd(), TIMER_FEEDBACK_RESET, 1800, None) };
        self.surface.invalidate();
    }

    fn start_check(&mut self) {
        let Some(update) = &self.update else { return };
        let slot = Arc::clone(&update.pending_check);
        let hwnd = self.hwnd() as isize;
        std::thread::spawn(move || {
            let outcome = updater::check_for_update(true);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
            unsafe { PostMessageW(hwnd as HWND, WM_DIALOG_CHECK_DONE, 0, 0) };
        });
    }

    fn finish_check(&mut self) {
        let Some(update) = &mut self.update else {
            return;
        };
        let outcome = update.pending_check.lock().ok().and_then(|mut g| g.take());
        let view = match outcome {
            Some(CheckOutcome::UpdateAvailable { info }) => {
                let view = update_available_view(&info);
                update.found = Some(info);
                view
            }
            Some(CheckOutcome::UpToDate | CheckOutcome::Skipped) => up_to_date_view(),
            Some(CheckOutcome::Error(err)) => update_error_view(
                "Não foi possível verificar atualizações",
                "Confira a conexão e tente novamente",
                err,
            ),
            None => return,
        };
        self.set_view(view);
    }

    fn start_download(&mut self) {
        let Some((info, slot)) = self.update.as_ref().and_then(|u| {
            let info = u.found.clone()?;
            Some((info, Arc::clone(&u.pending_apply)))
        }) else {
            return;
        };
        self.set_view(busy_view(
            &format!("Baixando a versão {}", info.version),
            "O arquivo é verificado antes de instalar",
        ));
        let hwnd = self.hwnd() as isize;
        std::thread::spawn(move || {
            let result = updater::apply_update(&info);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
            unsafe { PostMessageW(hwnd as HWND, WM_DIALOG_APPLY_DONE, 0, 0) };
        });
    }

    fn finish_download(&mut self) {
        let Some(update) = &mut self.update else {
            return;
        };
        let result = update.pending_apply.lock().ok().and_then(|mut g| g.take());
        match result {
            Some(Ok(should_exit)) => {
                update.should_exit = should_exit;
                self.done = true;
            }
            Some(Err(err)) => self.set_view(update_error_view(
                "Falha ao atualizar",
                "A versão atual continua funcionando",
                err,
            )),
            None => {}
        }
    }
}

/// Label shown for a moment after the action succeeds.
fn feedback_label(action: ActionId) -> Option<&'static str> {
    match action {
        ActionId::Copy => Some("Copiado"),
        _ => None,
    }
}

/// Read-only multiline EDIT, hidden until it is positioned.
fn create_edit(parent: HWND) -> HWND {
    let style =
        WS_CHILD | WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
    let class = to_wide("EDIT");
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            style,
            0,
            0,
            0,
            0,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    }
}

/// Text height in pixels for a GDI `font`, wrapping at `width` the way an EDIT control does.
fn measure_height(hwnd: HWND, font: HFONT, text: &str, width: i32) -> i32 {
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    let flags = DT_CALCRECT | DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL;
    let text = to_wide(text);
    unsafe {
        let hdc = GetDC(hwnd);
        let old_font = SelectObject(hdc, font as HGDIOBJ);
        DrawTextW(hdc, text.as_ptr(), -1, &mut bounds, flags);
        SelectObject(hdc, old_font);
        ReleaseDC(hwnd, hdc);
    }
    bounds.bottom - bounds.top
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_CLOSE => {
                state.close(DialogResult::Closed);
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let hdc = wparam as HDC;
                let theme = &state.surface.theme;
                let text = fluent::blend(theme.text, theme.card);
                SetTextColor(hdc, fluent::to_colorref(text));
                SetBkColor(hdc, fluent::to_colorref(theme.card));
                state.card_brush as LRESULT
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                if let Some(action) = state.controls.on_mouse(&state.surface, msg, lparam) {
                    state.run_action(action);
                }
                0
            }
            WM_TIMER if wparam == TIMER_FEEDBACK_RESET => {
                KillTimer(hwnd, TIMER_FEEDBACK_RESET);
                state.feedback = None;
                state.surface.invalidate();
                0
            }
            WM_TIMER if wparam == TIMER_SPINNER => {
                state.spinner_turn = (state.spinner_turn + 0.03) % 1.0;
                state.surface.invalidate();
                0
            }
            WM_DIALOG_CHECK_DONE => {
                state.finish_check();
                0
            }
            WM_DIALOG_APPLY_DONE => {
                state.finish_download();
                0
            }
            WM_SETTINGCHANGE => {
                if state.surface.refresh_theme() {
                    state.apply_edit_theme();
                    state.surface.invalidate();
                }
                0
            }
            WM_DPICHANGED => {
                state.surface.set_dpi_from_message(wparam, lparam);
                state.relayout();
                0
            }
            WM_PAINT => {
                state.surface.paint(|painter| state.draw(painter));
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_lose_markdown_marks() {
        assert_eq!(
            plain_release_notes("## Novidades\n\n- **Ícone** restaurado\n* `Sobre` maior\n"),
            "Novidades\n\n• Ícone restaurado\n• Sobre maior"
        );
        assert_eq!(plain_release_notes("Corrige #12"), "Corrige #12");
        assert_eq!(plain_release_notes("  \n"), "");
    }
}
