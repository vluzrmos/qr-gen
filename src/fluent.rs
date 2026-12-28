//! Windows 11 (Fluent) look shared by every window: system theme and accent color, Mica backdrop,
//! Direct2D/DirectWrite drawing and the mouse and keyboard state of the controls.
//! All coordinates are in DIPs (1/96 inch).

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows::Win32::Foundation::RECT as WinRect;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC as WinHdc;
use windows::core::{HSTRING, w};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_NOPREFIX, DeleteDC, DeleteObject, DrawTextW,
    EndPaint, GetDC, GetMonitorInfoW, GetTextMetricsW, HBITMAP, HDC, HFONT, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    PAINTSTRUCT, ReleaseDC, SRCCOPY, ScreenToClient, SelectObject, SetBkMode, SetTextColor,
    TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Controls::{
    EM_GETLINECOUNT, EM_SETSEL, MARGINS, SetWindowTheme, ShowScrollBar,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DI_NORMAL, DestroyIcon, DispatchMessageW, DrawIconEx,
    GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClientRect, GetCursorPos, GetMessageW,
    GetWindowLongW, GetWindowRect, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW,
    SB_VERT, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos, TranslateMessage,
    WM_GETFONT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSEXW, WNDPROC,
    WS_CAPTION, WS_CLIPCHILDREN, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_VSCROLL, WindowFromPoint,
};

use crate::d2d_ui::{RectF, d2d_rect};
use crate::win_util::{load_app_icon, to_wide, window_class_icons};

pub const WM_MOUSELEAVE: u32 = 0x02A3;
/// `SetWindowPos` flags to place a child window.
pub const MOVE_ONLY: u32 = SWP_NOZORDER | SWP_NOACTIVATE;

/// Window padding shared by every window.
pub const PAD: f32 = 24.0;
pub const BUTTON_HEIGHT: f32 = 32.0;
pub const COMPACT_HEIGHT: f32 = 28.0;
pub const BUTTON_GAP: f32 = 8.0;
pub const CARD_RADIUS: f32 = 7.0;
pub const CONTROL_RADIUS: f32 = 4.0;
const DISABLED_OPACITY: f32 = 0.4;

/// Segoe Fluent Icons codepoints, also present in the Windows 10 Segoe MDL2 Assets font.
pub mod glyph {
    pub const BACK: &str = "\u{E72B}";
    pub const MENU: &str = "\u{E700}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const COPY: &str = "\u{E8C8}";
    pub const SAVE: &str = "\u{E74E}";
    pub const CODE: &str = "\u{E943}";
    pub const CHECK: &str = "\u{E73E}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const DONE: &str = "\u{E930}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const SHOW: &str = "\u{E7B3}";
    pub const HIDE: &str = "\u{ED1A}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const READER: &str = "\u{ED14}";
    pub const AREA: &str = "\u{F407}";
    pub const CAMERA: &str = "\u{E722}";
    pub const FOLDER: &str = "\u{E838}";
    pub const PASTE: &str = "\u{E77F}";
    pub const PICTURE: &str = "\u{E91B}";
    pub const LINK: &str = "\u{E71B}";
    pub const WIFI: &str = "\u{E701}";
    pub const CONTACT: &str = "\u{E77B}";
    pub const TEXT: &str = "\u{E8D2}";
    pub const PAYMENT: &str = "\u{E8C7}";
    pub const CHAT: &str = "\u{E8BD}";
    pub const MORE: &str = "\u{E71D}";
    pub const MAIL: &str = "\u{E715}";
    pub const PHONE: &str = "\u{E717}";
    pub const MESSAGE: &str = "\u{E8F2}";
    pub const LOCATION: &str = "\u{E707}";
    pub const CALENDAR: &str = "\u{E787}";
    pub const KEY: &str = "\u{E8D7}";
}

pub type Color = D2D1_COLOR_F;

pub const fn rgba(rgb: u32, a: f32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

pub fn from_rgb((r, g, b): (u8, u8, u8)) -> Color {
    rgba(
        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
        1.0,
    )
}

/// Multiplies the opacity of `color`.
pub fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity,
        ..color
    }
}

/// `0x00BBGGRR`, ignoring alpha.
pub fn to_colorref(c: Color) -> u32 {
    let byte = |v: f32| (v * 255.0).round() as u32;
    byte(c.r) | (byte(c.g) << 8) | (byte(c.b) << 16)
}

/// Opaque color seen when `top` is painted on the opaque `base`.
pub fn blend(top: Color, base: Color) -> Color {
    let mix = |t: f32, b: f32| t * top.a + b * (1.0 - top.a);
    Color {
        r: mix(top.r, base.r),
        g: mix(top.g, base.g),
        b: mix(top.b, base.b),
        a: 1.0,
    }
}

/// Black or white, whichever is more readable over `background` (WCAG contrast).
fn readable_over(background: Color) -> Color {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(background.r)
        + 0.7152 * linear(background.g)
        + 0.0722 * linear(background.b);
    // Both contrasts are equal at this luminance
    if luminance > 0.179 {
        rgba(0x000000, 1.0)
    } else {
        rgba(0xFFFFFF, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// Window background where Mica is unavailable.
    pub background: Color,
    pub text: Color,
    pub muted: Color,
    /// Opaque, so the native EDIT controls placed on a card can match what is around them.
    pub card: Color,
    /// Tooltips and other surfaces that float over cards.
    pub flyout: Color,
    pub stroke: Color,
    pub control: Color,
    pub control_hover: Color,
    control_pressed: Color,
    /// Text box while it has the keyboard focus. Opaque.
    input_focused: Color,
    key: Color,
    pub key_edge: Color,
    pub accent: Color,
    on_accent: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
}

impl Theme {
    pub fn new(dark: bool, accent: Color) -> Self {
        let common = Self {
            dark,
            background: rgba(0x202020, 1.0),
            text: rgba(0xFFFFFF, 1.0),
            muted: rgba(0xFFFFFF, 0.70),
            card: rgba(0x2D2D2D, 1.0),
            flyout: rgba(0x272727, 1.0),
            stroke: rgba(0xFFFFFF, 0.09),
            control: rgba(0xFFFFFF, 0.07),
            control_hover: rgba(0xFFFFFF, 0.11),
            control_pressed: rgba(0xFFFFFF, 0.04),
            input_focused: rgba(0x1E1E1E, 1.0),
            key: rgba(0x3B3B3B, 1.0),
            key_edge: rgba(0x555555, 1.0),
            accent,
            on_accent: readable_over(accent),
            success: rgba(0x6CCB5F, 1.0),
            warning: rgba(0xFCE100, 1.0),
            danger: rgba(0xFF99A4, 1.0),
        };
        if dark {
            return common;
        }
        Self {
            background: rgba(0xF3F3F3, 1.0),
            text: rgba(0x000000, 0.90),
            muted: rgba(0x000000, 0.61),
            card: rgba(0xFBFBFB, 1.0),
            flyout: rgba(0xF9F9F9, 1.0),
            stroke: rgba(0x000000, 0.10),
            control: rgba(0xFFFFFF, 0.80),
            control_hover: rgba(0x000000, 0.04),
            control_pressed: rgba(0x000000, 0.08),
            input_focused: rgba(0xFFFFFF, 1.0),
            key: rgba(0xFFFFFF, 1.0),
            key_edge: rgba(0xC8C8C8, 1.0),
            success: rgba(0x0F7B0F, 1.0),
            warning: rgba(0x9D5D00, 1.0),
            danger: rgba(0xC42B1C, 1.0),
            ..common
        }
    }

    /// Theme and accent color currently selected in the Windows settings.
    pub fn from_system() -> Self {
        let dark = prefers_dark();
        Self::new(dark, system_accent(dark))
    }

    /// Opaque text box background, also given to the native EDIT placed over it.
    pub fn input(&self, focused: bool) -> Color {
        if focused {
            self.input_focused
        } else {
            blend(self.control, self.card)
        }
    }
}

/// Lets a debug build be checked in the other theme, scale or without Mica.
fn debug_override(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok()
    } else {
        None
    }
}

fn prefers_dark() -> bool {
    match debug_override("QRGEN_THEME").as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => !apps_use_light_theme(),
    }
}

/// Makes the native popup menus follow the theme: Windows keeps them light otherwise. There is no
/// documented API for it, so nothing happens where these uxtheme entries do not exist.
/// Call before showing a menu.
pub fn apply_menu_theme() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;

    unsafe {
        let uxtheme = GetModuleHandleW(to_wide("uxtheme.dll").as_ptr());
        if uxtheme.is_null() {
            return;
        }
        let set_mode = GetProcAddress(uxtheme, SET_PREFERRED_APP_MODE as *const u8);
        let flush = GetProcAddress(uxtheme, FLUSH_MENU_THEMES as *const u8);
        if let (Some(set_mode), Some(flush)) = (set_mode, flush) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            set_mode(if prefers_dark() { FORCE_DARK } else { FORCE_LIGHT });
            flush();
        }
    }
}

fn apps_use_light_theme() -> bool {
    let key = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = to_wide("AppsUseLightTheme");
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut size,
        ) != 0
            || value != 0
    }
}

/// The accent shade Windows itself uses for controls on each theme.
fn system_accent(dark: bool) -> Color {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let shade = if dark {
        UIColorType::AccentLight2
    } else {
        UIColorType::AccentDark1
    };
    match UISettings::new().and_then(|s| s.GetColorValue(shade)) {
        Ok(c) => from_rgb((c.R, c.G, c.B)),
        Err(_) if dark => rgba(0x4CC2FF, 1.0),
        Err(_) => rgba(0x0067C0, 1.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Text,
    Display,
    Mono,
    Icons,
}

#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    size: f32,
    strong: bool,
    family: Family,
}

pub const TITLE: TextStyle = TextStyle {
    size: 20.0,
    strong: true,
    family: Family::Display,
};
pub const BODY: TextStyle = TextStyle {
    size: 14.0,
    strong: false,
    family: Family::Text,
};
pub const BODY_STRONG: TextStyle = TextStyle {
    strong: true,
    ..BODY
};
const KEY_LABEL: TextStyle = TextStyle {
    strong: true,
    ..CAPTION
};
pub const CAPTION: TextStyle = TextStyle { size: 12.0, ..BODY };
pub const MONO: TextStyle = TextStyle {
    family: Family::Mono,
    ..CAPTION
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

struct Fonts {
    text: HSTRING,
    display: HSTRING,
    mono: HSTRING,
    icons: HSTRING,
}

/// GDI surface that Direct2D draws into before it is copied to the window.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: *mut c_void,
    bits: *mut c_void,
    size: (i32, i32),
}

impl Dib {
    fn new(width: i32, height: i32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                previous: SelectObject(dc, bitmap),
                bits,
                size: (width, height),
            })
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    /// For windows that animate or show video.
    Gpu,
    /// Opens faster: creating a GPU device would delay every dialog.
    Cpu,
}

impl Renderer {
    fn target_type(self) -> D2D1_RENDER_TARGET_TYPE {
        match self {
            Renderer::Gpu => D2D1_RENDER_TARGET_TYPE_DEFAULT,
            Renderer::Cpu => D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        }
    }
}

/// Everything a window needs to size and draw itself: theme, scale, Direct2D and fonts.
pub struct Surface {
    pub hwnd: HWND,
    pub theme: Theme,
    dpi: u32,
    mica: bool,
    renderer: Renderer,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: RefCell<Option<ID2D1DCRenderTarget>>,
    buffer: RefCell<Option<Dib>>,
    fonts: Fonts,
}

impl Surface {
    pub fn new(hwnd: HWND, renderer: Renderer) -> Result<Self, String> {
        let (d2d, dwrite) = unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| format!("Falha ao inicializar Direct2D: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("Falha ao inicializar DirectWrite: {e}"))?;
            (d2d, dwrite)
        };
        let target = create_target(&d2d, renderer)
            .map_err(|e| format!("Falha ao criar a superfície Direct2D: {e}"))?;
        let fonts = Fonts {
            text: pick_font(&dwrite, "Segoe UI Variable Text", "Segoe UI"),
            display: pick_font(&dwrite, "Segoe UI Variable Display", "Segoe UI"),
            mono: HSTRING::from("Consolas"),
            icons: pick_font(&dwrite, "Segoe Fluent Icons", "Segoe MDL2 Assets"),
        };
        let mut surface = Self {
            hwnd,
            theme: Theme::from_system(),
            dpi: window_dpi(hwnd),
            mica: false,
            renderer,
            d2d,
            dwrite,
            target: RefCell::new(Some(target)),
            buffer: RefCell::new(None),
            fonts,
        };
        surface.apply_frame_theme();
        Ok(surface)
    }

    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    /// DIPs to physical pixels.
    pub fn px(&self, dips: f32) -> i32 {
        (dips * self.scale()).round() as i32
    }

    /// Mouse position of a client-area message, in DIPs.
    pub fn point(&self, lparam: LPARAM) -> (f32, f32) {
        (
            (lparam & 0xFFFF) as i16 as f32 / self.scale(),
            ((lparam >> 16) & 0xFFFF) as i16 as f32 / self.scale(),
        )
    }

    /// Client area size in DIPs.
    pub fn client_size(&self) -> (f32, f32) {
        let mut client = empty_rect();
        unsafe { GetClientRect(self.hwnd, &mut client) };
        (
            client.right as f32 / self.scale(),
            client.bottom as f32 / self.scale(),
        )
    }

    /// Picks up a theme or accent change made in the Windows settings. Returns whether it changed.
    pub fn refresh_theme(&mut self) -> bool {
        let theme = Theme::from_system();
        if theme == self.theme {
            return false;
        }
        self.theme = theme;
        self.apply_frame_theme();
        true
    }

    /// Follows the window to a monitor with another scale (`WM_DPICHANGED`).
    pub fn set_dpi_from_message(&mut self, wparam: WPARAM, lparam: LPARAM) {
        self.dpi = ((wparam & 0xFFFF) as u32).max(96);
        let suggested = lparam as *const RECT;
        if let Some(r) = unsafe { suggested.as_ref() } {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn apply_frame_theme(&mut self) {
        set_dwm_attribute(
            self.hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            u32::from(self.theme.dark),
        );
        set_dwm_attribute(
            self.hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND as u32,
        );
        // Windows 11 22H2+. Older versions keep a solid background.
        self.mica = debug_override("QRGEN_NO_MICA").is_none()
            && set_dwm_attribute(
                self.hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                DWMSBT_MAINWINDOW as u32,
            );
        if !self.mica {
            set_dwm_attribute(
                self.hwnd,
                DWMWA_CAPTION_COLOR,
                to_colorref(self.theme.background),
            );
        }
    }

    /// Lets Mica show through the client area, except over `opaque`: GDI controls write no alpha,
    /// so every visible native EDIT must stay outside the glass.
    pub fn set_opaque_area(&self, opaque: Option<RectF>) {
        if !self.mica {
            return;
        }
        let mut client = empty_rect();
        unsafe { GetClientRect(self.hwnd, &mut client) };
        let margins = match opaque {
            Some(r) => MARGINS {
                cxLeftWidth: self.px(r.left),
                cxRightWidth: (client.right - self.px(r.right)).max(0),
                cyTopHeight: self.px(r.top),
                cyBottomHeight: (client.bottom - self.px(r.bottom)).max(0),
            },
            None => MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            },
        };
        unsafe { DwmExtendFrameIntoClientArea(self.hwnd, &margins) };
    }

    fn frame_size(&self) -> (i32, i32) {
        let mut r = empty_rect();
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, self.dpi);
        }
        (r.right - r.left, r.bottom - r.top)
    }

    /// Largest client area, in DIPs, that fits the monitor the window is on.
    pub fn max_client_size(&self) -> (f32, f32) {
        let work = work_area(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) });
        let (frame_w, frame_h) = self.frame_size();
        (
            (work.right - work.left - frame_w) as f32 / self.scale(),
            (work.bottom - work.top - frame_h) as f32 / self.scale(),
        )
    }

    /// Resizes the client area around the current window center, inside the monitor.
    pub fn resize_client(&self, width: f32, height: f32) {
        let (frame_w, frame_h) = self.frame_size();
        self.resize_window(self.px(width) + frame_w, self.px(height) + frame_h);
    }

    /// Same as [`Surface::resize_client`] for the whole window, in physical pixels.
    pub fn resize_window(&self, width: i32, height: i32) {
        let work = work_area(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) });
        let w = width.min(work.right - work.left);
        let h = height.min(work.bottom - work.top);
        let mut current = empty_rect();
        unsafe {
            GetWindowRect(self.hwnd, &mut current);
            SetWindowPos(
                self.hwnd,
                null_mut(),
                ((current.left + current.right - w) / 2).clamp(work.left, work.right - w),
                ((current.top + current.bottom - h) / 2).clamp(work.top, work.bottom - h),
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn invalidate(&self) {
        unsafe { InvalidateRect(self.hwnd, null(), 0) };
    }

    fn text_format(&self, style: TextStyle, wrap: bool) -> Option<IDWriteTextFormat> {
        let family = match style.family {
            Family::Text => &self.fonts.text,
            Family::Display => &self.fonts.display,
            Family::Mono => &self.fonts.mono,
            Family::Icons => &self.fonts.icons,
        };
        let weight = if style.strong {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        unsafe {
            let format = self
                .dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    style.size,
                    w!("pt-BR"),
                )
                .ok()?;
            let _ = format.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&format) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                let _ = format.SetTrimming(&trimming, &sign);
            }
            Some(format)
        }
    }

    /// Width and height of `text`, wrapping at `max_width` when given.
    pub fn measure(&self, text: &str, style: TextStyle, max_width: Option<f32>) -> (f32, f32) {
        let Some(format) = self.text_format(style, max_width.is_some()) else {
            return (0.0, 0.0);
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(
                &utf16,
                &format,
                max_width.unwrap_or(10_000.0),
                10_000.0,
            ) {
                let _ = layout.GetMetrics(&mut metrics);
            }
        }
        (
            metrics.widthIncludingTrailingWhitespace.ceil(),
            metrics.height.ceil(),
        )
    }

    /// GDI version of a body text font, for native EDIT controls. The caller deletes it.
    pub fn create_edit_font(&self) -> HFONT {
        const CLEARTYPE_QUALITY: u32 = 5;
        let name = to_wide(&self.fonts.text.to_string_lossy());
        unsafe {
            CreateFontW(
                -self.px(BODY.size),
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
                CLEARTYPE_QUALITY,
                0,
                name.as_ptr(),
            )
        }
    }

    /// Makes the scroll bar of a native EDIT follow the theme.
    pub fn apply_edit_theme(&self, edit: HWND) {
        if edit.is_null() {
            return;
        }
        let name = to_wide(if self.theme.dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        });
        unsafe {
            SetWindowTheme(edit, name.as_ptr(), null());
            InvalidateRect(edit, null(), 1);
        }
    }

    /// Draws `text` over an empty native EDIT, after it painted itself. The hint of the control
    /// has a fixed gray that is hard to read on the dark theme.
    pub fn draw_edit_hint(&self, edit: HWND, font: HFONT, text: &str) {
        let focused = unsafe { GetFocus() } == edit;
        let color = blend(fade(self.theme.muted, 0.8), self.theme.input(focused));
        let text = to_wide(text);
        let mut bounds = empty_rect();
        unsafe {
            GetClientRect(edit, &mut bounds);
            let hdc = GetDC(edit);
            let previous = SelectObject(hdc, font);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, to_colorref(color));
            let flags = DT_NOPREFIX | DT_END_ELLIPSIS;
            DrawTextW(hdc, text.as_ptr(), -1, &mut bounds, flags);
            SelectObject(hdc, previous);
            ReleaseDC(edit, hdc);
        }
    }

    pub fn button_width(&self, label: &str, icon: bool) -> f32 {
        let icon_w = if icon { 22.0 } else { 0.0 };
        self.measure(label, BODY_STRONG, None).0 + icon_w + 28.0
    }

    fn keys_width(&self, keys: &[&str]) -> f32 {
        let widths: f32 = keys.iter().map(|k| self.key_width(k)).sum();
        widths + KEY_GAP * keys.len().saturating_sub(1) as f32
    }

    fn key_width(&self, key: &str) -> f32 {
        (self.measure(key, KEY_LABEL, None).0 + 18.0).max(KEY_HEIGHT)
    }

    /// Handles `WM_PAINT`.
    pub fn paint(&self, draw: impl FnOnce(&Painter)) {
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            let mut client = empty_rect();
            GetClientRect(self.hwnd, &mut client);
            let (w, h) = (client.right, client.bottom);
            if w > 0 && h > 0 {
                let mut buffer = self.buffer.borrow_mut();
                if buffer.as_ref().is_none_or(|dib| dib.size != (w, h)) {
                    *buffer = None;
                    *buffer = Dib::new(w, h);
                }
                if let Some(dib) = buffer.as_ref() {
                    if self.render(dib, draw) {
                        BitBlt(hdc, 0, 0, w, h, dib.dc, 0, 0, SRCCOPY);
                    } else {
                        // Lost device: the target was dropped and the next paint creates a new one
                        self.invalidate();
                    }
                }
            }
            EndPaint(self.hwnd, &ps);
        }
    }

    fn render(&self, dib: &Dib, draw: impl FnOnce(&Painter)) -> bool {
        let mut slot = self.target.borrow_mut();
        if slot.is_none() {
            *slot = create_target(&self.d2d, self.renderer).ok();
        }
        let Some(target) = slot.as_ref() else {
            // Nothing to retry with: keep the bitmap as it is instead of repainting forever
            return true;
        };
        let bounds = WinRect {
            left: 0,
            top: 0,
            right: dib.size.0,
            bottom: dib.size.1,
        };
        let ok = unsafe {
            target.BindDC(WinHdc(dib.dc), &bounds).is_ok() && {
                target.SetDpi(self.dpi as f32, self.dpi as f32);
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                target.BeginDraw();
                let clear = if self.mica {
                    rgba(0, 0.0)
                } else {
                    self.theme.background
                };
                target.Clear(Some(&clear));
                draw(&Painter {
                    surface: self,
                    target,
                });
                target.EndDraw(None, None).is_ok()
            }
        };
        if !ok {
            *slot = None;
        }
        ok
    }
}

/// Height in pixels of a text line in a native EDIT control.
pub fn edit_line_height(edit: HWND) -> i32 {
    unsafe {
        let font = SendMessageW(edit, WM_GETFONT, 0, 0);
        let hdc = GetDC(edit);
        let previous = SelectObject(hdc, font as HGDIOBJ);
        let mut metrics: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(hdc, &mut metrics);
        SelectObject(hdc, previous);
        ReleaseDC(edit, hdc);
        metrics.tmHeight.max(1)
    }
}

/// Shows the vertical scroll bar of a multiline EDIT only while its text does not fit.
pub fn fit_scroll_bar(edit: HWND) {
    if edit.is_null() {
        return;
    }
    let mut client = empty_rect();
    unsafe {
        GetClientRect(edit, &mut client);
        let lines = SendMessageW(edit, EM_GETLINECOUNT, 0, 0) as i32;
        let overflows = lines * edit_line_height(edit) > client.bottom;
        let shown = GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL != 0;
        if overflows != shown {
            ShowScrollBar(edit, SB_VERT, i32::from(overflows));
        }
    }
}

fn window_dpi(hwnd: HWND) -> u32 {
    debug_override("QRGEN_DPI")
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| unsafe { GetDpiForWindow(hwnd) })
        .max(96)
}

fn create_target(
    d2d: &ID2D1Factory,
    renderer: Renderer,
) -> windows::core::Result<ID2D1DCRenderTarget> {
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: renderer.target_type(),
        pixelFormat: premultiplied_bgra(),
        ..Default::default()
    };
    unsafe { d2d.CreateDCRenderTarget(&props) }
}

fn premultiplied_bgra() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    }
}

fn pick_font(dwrite: &IDWriteFactory, preferred: &str, fallback: &str) -> HSTRING {
    let preferred = HSTRING::from(preferred);
    let found = unsafe {
        let mut fonts = None;
        let (mut index, mut exists) = (0, false.into());
        dwrite.GetSystemFontCollection(&mut fonts, false).is_ok()
            && fonts.is_some_and(|f| {
                f.FindFamilyName(&preferred, &mut index, &mut exists)
                    .is_ok()
            })
            && exists.as_bool()
    };
    if found {
        preferred
    } else {
        HSTRING::from(fallback)
    }
}

fn set_dwm_attribute(hwnd: HWND, attribute: i32, value: u32) -> bool {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute as u32,
            &value as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        ) >= 0
    }
}

fn empty_rect() -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }
}

fn work_area(monitor: *mut c_void) -> RECT {
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 720,
            }
        }
    }
}

/// Registers `class` once and creates a hidden window. It starts small and centered over `owner`,
/// or on the monitor with the mouse cursor, so it already has the right DPI when its content is
/// measured.
pub fn create_window(
    class: &str,
    register: &'static Once,
    wnd_proc: WNDPROC,
    title: &str,
    style: u32,
    ex_style: u32,
    owner: HWND,
) -> Option<HWND> {
    let class = to_wide(class);
    let title = to_wide(title);
    unsafe {
        let instance = GetModuleHandleW(null());
        register.call_once(|| {
            let (icon, icon_small) = window_class_icons();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: wnd_proc,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class.as_ptr(),
                hIconSm: icon_small,
            };
            RegisterClassExW(&wc);
        });

        let mut area = empty_rect();
        if owner.is_null() || GetWindowRect(owner, &mut area) == 0 {
            let mut cursor = POINT { x: 0, y: 0 };
            GetCursorPos(&mut cursor);
            area = work_area(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST));
        }
        const INITIAL: i32 = 200;
        let hwnd = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            (area.left + area.right - INITIAL) / 2,
            (area.top + area.bottom - INITIAL) / 2,
            INITIAL,
            INITIAL,
            owner,
            null_mut(),
            instance,
            null(),
        );
        (!hwnd.is_null()).then_some(hwnd)
    }
}

/// Dialog version of [`create_window`]. Without an owner it stays on top of other windows.
pub fn create_dialog_window(
    class: &str,
    register: &'static Once,
    wnd_proc: WNDPROC,
    title: &str,
    owner: HWND,
) -> Option<HWND> {
    let ex_style = if owner.is_null() { WS_EX_TOPMOST } else { 0 };
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    create_window(class, register, wnd_proc, title, style, ex_style, owner)
}

/// Runs the message loop of a dialog until `is_done`. `on_key` gets the keys pressed in it and
/// returns whether it consumed them.
pub fn run_dialog_loop(
    dialog: HWND,
    is_done: impl Fn() -> bool,
    mut on_key: impl FnMut(u16) -> bool,
) {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while !is_done() {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                0 => {
                    // This loop consumed WM_QUIT: hand it back so the main loop also exits
                    PostQuitMessage(msg.wParam as i32);
                    break;
                }
                -1 => break,
                _ => {}
            }
            if msg.message == WM_KEYDOWN
                && GetAncestor(msg.hwnd, GA_ROOT) == dialog
                && on_key(msg.wParam as u16)
            {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Moves the focus if `vk` is Tab. Returns whether it was.
pub fn handle_tab<Id: Copy + PartialEq>(
    controls: &mut Controls<Id>,
    surface: &Surface,
    vk: u16,
) -> bool {
    if vk == VK_TAB {
        controls.move_focus(surface, unsafe { GetKeyState(VK_SHIFT as i32) } < 0);
    }
    vk == VK_TAB
}

/// How a control must look right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub hovered: bool,
    pub pressed: bool,
    /// Reached with the keyboard.
    pub focused: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stop<Id> {
    Control(Id),
    Edit { hwnd: HWND, select_all: bool },
}

struct Control<Id> {
    stop: Stop<Id>,
    rect: RectF,
    enabled: bool,
}

/// Clickable areas of a window plus their mouse and keyboard state.
pub struct Controls<Id> {
    items: Vec<Control<Id>>,
    hovered: Option<Id>,
    pressed: Option<Id>,
    focused: Option<Id>,
    /// Last control used with the mouse: Tab continues from it.
    clicked: Option<Id>,
    tracking: bool,
}

impl<Id: Copy + PartialEq> Controls<Id> {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            hovered: None,
            pressed: None,
            focused: None,
            clicked: None,
            tracking: false,
        }
    }

    /// Starts a new layout. Call [`Controls::finish`] after adding every control.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Adds a control over the previous ones, which is also the next one reached with Tab.
    pub fn add(&mut self, id: Id, rect: RectF) {
        self.items.push(Control {
            stop: Stop::Control(id),
            rect,
            enabled: true,
        });
    }

    /// Adds a native EDIT control to the Tab order.
    pub fn add_edit(&mut self, hwnd: HWND, select_all: bool) {
        self.items.push(Control {
            stop: Stop::Edit { hwnd, select_all },
            rect: RectF::new(-1.0, -1.0, -1.0, -1.0),
            enabled: true,
        });
    }

    /// Forgets the state of controls that no longer exist.
    pub fn finish(&mut self) {
        let items = &self.items;
        let usable = |id: &Id| {
            items
                .iter()
                .any(|c| c.stop == Stop::Control(*id) && c.enabled)
        };
        self.hovered = self.hovered.filter(usable);
        self.pressed = self.pressed.filter(usable);
        self.focused = self.focused.filter(usable);
    }

    pub fn set_enabled(&mut self, id: Id, enabled: bool) {
        for control in &mut self.items {
            if control.stop == Stop::Control(id) {
                control.enabled = enabled;
            }
        }
        self.finish();
    }

    pub fn rect(&self, id: Id) -> Option<RectF> {
        self.find(id).map(|c| c.rect)
    }

    fn find(&self, id: Id) -> Option<&Control<Id>> {
        self.items.iter().find(|c| c.stop == Stop::Control(id))
    }

    pub fn look(&self, id: Id) -> Look {
        Look {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused == Some(id),
            enabled: self.find(id).is_some_and(|c| c.enabled),
        }
    }

    pub fn hovered(&self) -> Option<Id> {
        self.hovered
    }

    pub fn focused(&self) -> Option<Id> {
        self.focused
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Id> {
        self.items
            .iter()
            .rev()
            .find(|c| c.rect.contains(x, y))
            .filter(|c| c.enabled)
            .and_then(|c| match c.stop {
                Stop::Control(id) => Some(id),
                Stop::Edit { .. } => None,
            })
    }

    /// Finds again what is under the mouse, after a layout change.
    pub fn refresh_hover(&mut self, surface: &Surface) {
        let mut cursor = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut cursor);
            if WindowFromPoint(cursor) != surface.hwnd {
                self.hovered = None;
                return;
            }
            ScreenToClient(surface.hwnd, &mut cursor);
        }
        let scale = surface.scale();
        self.hovered = self.hit(cursor.x as f32 / scale, cursor.y as f32 / scale);
    }

    /// Drops the hover and pressed states, for example when a drag starts.
    pub fn release(&mut self) {
        self.hovered = None;
        self.pressed = None;
    }

    pub fn clear_focus(&mut self) {
        self.focused = None;
    }

    /// Feeds a mouse message (including `WM_MOUSELEAVE`) and returns the clicked control, if any.
    pub fn on_mouse(&mut self, surface: &Surface, msg: u32, lparam: LPARAM) -> Option<Id> {
        let before = (self.hovered, self.pressed, self.focused);
        let mut clicked = None;
        if msg == WM_MOUSELEAVE {
            self.tracking = false;
            self.release();
        } else {
            let (x, y) = surface.point(lparam);
            self.hovered = self.hit(x, y);
        }
        match msg {
            WM_MOUSEMOVE if !self.tracking => {
                let mut event = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: surface.hwnd,
                    dwHoverTime: 0,
                };
                self.tracking = unsafe { TrackMouseEvent(&mut event) } != 0;
            }
            WM_LBUTTONDOWN => {
                self.pressed = self.hovered;
                self.clicked = self.hovered;
                self.focused = None;
            }
            WM_LBUTTONUP => {
                let pressed = self.pressed.take();
                clicked = self.hovered.filter(|id| pressed == Some(*id));
            }
            _ => {}
        }
        if before != (self.hovered, self.pressed, self.focused) {
            surface.invalidate();
        }
        clicked
    }

    /// Moves the keyboard focus to the next control or native EDIT.
    pub fn move_focus(&mut self, surface: &Surface, reverse: bool) {
        let native = unsafe { GetFocus() };
        let current = self.items.iter().position(|c| match c.stop {
            Stop::Control(id) => self.focused == Some(id),
            Stop::Edit { hwnd, .. } => hwnd == native,
        });
        let current = current.or_else(|| {
            let clicked = self.clicked?;
            self.items
                .iter()
                .position(|c| c.stop == Stop::Control(clicked))
        });
        let len = self.items.len();
        let step = if reverse { len.saturating_sub(1) } else { 1 };
        let mut index = current.unwrap_or(if reverse { 0 } else { len.saturating_sub(1) });
        for _ in 0..len {
            index = (index + step) % len;
            if !self.items[index].enabled {
                continue;
            }
            match self.items[index].stop {
                Stop::Control(id) => {
                    unsafe { SetFocus(surface.hwnd) };
                    self.focused = Some(id);
                }
                Stop::Edit { hwnd, select_all } => {
                    self.focused = None;
                    unsafe {
                        SetFocus(hwnd);
                        if select_all {
                            SendMessageW(hwnd, EM_SETSEL, 0, -1);
                        }
                    }
                }
            }
            break;
        }
        surface.invalidate();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Accent,
    Standard,
    /// No frame until hovered.
    Subtle,
    /// [`ButtonStyle::Subtle`] with the accent color on its label.
    Link,
}

const KEY_HEIGHT: f32 = 26.0;
const KEY_GAP: f32 = 4.0;
const SEGMENT_PAD: f32 = 2.0;
pub const SWITCH_WIDTH: f32 = 40.0;
const SWITCH_HEIGHT: f32 = 20.0;

/// Cells of a segmented control that fills `r`.
pub fn segments(r: RectF, count: usize) -> Vec<RectF> {
    let inner = r.inset(SEGMENT_PAD, SEGMENT_PAD);
    let w = (inner.width() - SEGMENT_PAD * (count - 1) as f32) / count as f32;
    (0..count)
        .map(|i| {
            RectF::xywh(
                inner.left + (w + SEGMENT_PAD) * i as f32,
                inner.top,
                w,
                inner.height(),
            )
        })
        .collect()
}

pub struct Painter<'a> {
    surface: &'a Surface,
    pub target: &'a ID2D1DCRenderTarget,
}

impl Painter<'_> {
    pub fn theme(&self) -> &Theme {
        &self.surface.theme
    }

    fn brush(&self, color: Color) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.target.CreateSolidColorBrush(&color, None).ok() }
    }

    /// Aligns to physical pixels so 1px borders stay sharp at 125% and 150%.
    pub fn snap(&self, r: RectF) -> RectF {
        let scale = self.surface.scale();
        let snap = |v: f32| (v * scale).round() / scale;
        RectF::new(snap(r.left), snap(r.top), snap(r.right), snap(r.bottom))
    }

    fn hairline(&self) -> f32 {
        1.0 / self.surface.scale()
    }

    pub fn fill(&self, r: RectF, radius: f32, color: Color) {
        if let Some(brush) = self.brush(color) {
            let shape = rounded(self.snap(r), radius);
            unsafe { self.target.FillRoundedRectangle(&shape, &brush) };
        }
    }

    pub fn outline(&self, r: RectF, radius: f32, color: Color) {
        self.outline_width(r, radius, color, self.hairline());
    }

    /// Border drawn inside `r`.
    fn outline_width(&self, r: RectF, radius: f32, color: Color, width: f32) {
        if let Some(brush) = self.brush(color) {
            let shape = rounded(self.snap(r).inset(width / 2.0, width / 2.0), radius);
            unsafe {
                self.target
                    .DrawRoundedRectangle(&shape, &brush, width, None)
            };
        }
    }

    /// Two-pixel ring around a control reached with the keyboard.
    pub fn focus_ring(&self, r: RectF, radius: f32) {
        self.outline_width(r.inset(-3.0, -3.0), radius + 3.0, self.theme().text, 2.0);
    }

    pub fn card(&self, r: RectF) {
        self.fill(r, CARD_RADIUS, self.theme().card);
        self.outline(r, CARD_RADIUS, self.theme().stroke);
    }

    /// A whole card that reacts to the mouse and keyboard. `active` highlights its border.
    pub fn card_button(&self, r: RectF, look: Look, active: bool) {
        let theme = self.theme();
        self.fill(r, CARD_RADIUS, theme.card);
        if look.pressed {
            self.fill(r, CARD_RADIUS, theme.control_pressed);
        } else if look.hovered {
            self.fill(r, CARD_RADIUS, theme.control_hover);
        }
        let border = if active { theme.accent } else { theme.stroke };
        self.outline(r, CARD_RADIUS, border);
        if look.focused {
            self.focus_ring(r, CARD_RADIUS);
        }
    }

    pub fn divider(&self, left: f32, right: f32, y: f32) {
        let r = RectF::xywh(left, y, right - left, self.hairline());
        self.fill(r, 0.0, self.theme().stroke);
    }

    /// Single line, vertically centered in `r`, with an ellipsis when it does not fit.
    pub fn text(&self, text: &str, r: RectF, style: TextStyle, color: Color, align: Align) {
        if let Some(format) = self.surface.text_format(style, false) {
            self.draw_text(text, r, &format, color, align);
        }
    }

    /// Wrapped text, vertically centered in `r`.
    pub fn paragraph(&self, text: &str, r: RectF, style: TextStyle, color: Color, align: Align) {
        if let Some(format) = self.surface.text_format(style, true) {
            self.draw_text(text, r, &format, color, align);
        }
    }

    pub fn icon(&self, glyph: &str, r: RectF, size: f32, color: Color) {
        let style = TextStyle {
            size,
            strong: false,
            family: Family::Icons,
        };
        self.text(glyph, r, style, color, Align::Center);
    }

    fn draw_text(
        &self,
        text: &str,
        r: RectF,
        format: &IDWriteTextFormat,
        color: Color,
        align: Align,
    ) {
        let Some(brush) = self.brush(color) else {
            return;
        };
        let alignment: DWRITE_TEXT_ALIGNMENT = match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let bounds = d2d_rect(r);
        unsafe {
            let _ = format.SetTextAlignment(alignment);
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            self.target.DrawText(
                &utf16,
                format,
                &bounds,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn app_icon(&self, r: RectF) {
        let size = self.surface.px(r.width());
        let Some(dib) = Dib::new(size, size) else {
            return;
        };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: premultiplied_bgra(),
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let pixels = D2D_SIZE_U {
            width: size as u32,
            height: size as u32,
        };
        let bounds = d2d_rect(self.snap(r));
        unsafe {
            let icon = load_app_icon(size, size);
            DrawIconEx(dib.dc, 0, 0, icon, size, size, 0, null_mut(), DI_NORMAL);
            DestroyIcon(icon);
            if let Ok(bitmap) =
                self.target
                    .CreateBitmap(pixels, Some(dib.bits), pixels.width * 4, &props)
            {
                self.target.DrawBitmap(
                    &bitmap,
                    Some(&bounds),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    /// Indeterminate progress ring; `turn` goes from 0 to 1.
    pub fn progress_ring(&self, r: RectF, turn: f32) {
        const STROKE: f32 = 3.0;
        let radius = r.width() / 2.0 - STROKE;
        let (cx, cy) = r.center();
        let at = |turn: f32| {
            let angle = turn * std::f32::consts::TAU;
            D2D_POINT_2F {
                x: cx + radius * angle.sin(),
                y: cy - radius * angle.cos(),
            }
        };
        let (Some(track), Some(accent)) = (
            self.brush(self.theme().stroke),
            self.brush(self.theme().accent),
        ) else {
            return;
        };
        unsafe {
            self.target
                .DrawEllipse(&circle(cx, cy, radius), &track, STROKE, None);
            if let Ok(path) = self.surface.d2d.CreatePathGeometry()
                && let Ok(sink) = path.Open()
            {
                sink.BeginFigure(at(turn), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: at(turn + 0.3),
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    self.target.DrawGeometry(&path, &accent, STROKE, None);
                }
            }
        }
    }

    /// Circle split along the diagonal, used to preview a pair of colors.
    pub fn color_pair(&self, r: RectF, first: Color, second: Color, selected: bool) {
        let (cx, cy) = r.center();
        let radius = r.width() / 2.0;
        let stops = [(0.5, first), (0.5, second)]
            .map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
        let d = radius * std::f32::consts::FRAC_1_SQRT_2;
        let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: cx - d,
                y: cy - d,
            },
            endPoint: D2D_POINT_2F {
                x: cx + d,
                y: cy + d,
            },
        };
        unsafe {
            if let Ok(stops) = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) && let Ok(brush) = self.target.CreateLinearGradientBrush(&axis, None, &stops)
            {
                self.target.FillEllipse(&circle(cx, cy, radius), &brush);
            }
        }
        self.outline(r, radius, self.theme().key_edge);
        if selected {
            self.outline_width(r.inset(-4.0, -4.0), radius + 3.0, self.theme().accent, 2.0);
        }
    }

    /// Key caps ending at `right`, vertically centered on `center_y`.
    pub fn keys(&self, keys: &[&str], right: f32, center_y: f32) {
        let mut x = right - self.surface.keys_width(keys);
        for key in keys {
            let r = self.snap(RectF::xywh(
                x,
                center_y - KEY_HEIGHT / 2.0,
                self.surface.key_width(key),
                KEY_HEIGHT,
            ));
            let px = self.hairline();
            let face = RectF::new(r.left + px, r.top + px, r.right - px, r.bottom - 2.0);
            self.fill(r, CONTROL_RADIUS, self.theme().key_edge);
            self.fill(face, CONTROL_RADIUS - 1.0, self.theme().key);
            self.text(key, face, KEY_LABEL, self.theme().text, Align::Center);
            x = r.right + KEY_GAP;
        }
    }

    /// Paints the frame of a button and returns the color and text style for its content.
    pub fn button_frame(&self, r: RectF, style: ButtonStyle, look: Look) -> (Color, TextStyle) {
        let theme = self.theme();
        let opacity = if look.enabled { 1.0 } else { DISABLED_OPACITY };
        if look.focused {
            self.focus_ring(r, CONTROL_RADIUS);
        }
        if style == ButtonStyle::Accent {
            let alpha = if look.pressed {
                0.8
            } else if look.hovered {
                0.9
            } else {
                opacity
            };
            self.fill(r, CONTROL_RADIUS, fade(theme.accent, alpha));
            // On a faded accent only the regular text color stays readable
            let content = if look.enabled {
                theme.on_accent
            } else {
                fade(theme.text, 0.55)
            };
            return (content, BODY_STRONG);
        }
        let fill = if look.pressed {
            Some(theme.control_pressed)
        } else if look.hovered {
            Some(theme.control_hover)
        } else if style == ButtonStyle::Standard {
            Some(fade(theme.control, opacity))
        } else {
            None
        };
        if let Some(fill) = fill {
            self.fill(r, CONTROL_RADIUS, fill);
        }
        if style == ButtonStyle::Standard {
            self.outline(r, CONTROL_RADIUS, fade(theme.stroke, opacity));
        }
        let content = if style == ButtonStyle::Link {
            theme.accent
        } else {
            theme.text
        };
        (fade(content, opacity), BODY)
    }

    pub fn button(
        &self,
        r: RectF,
        label: &str,
        icon: Option<&str>,
        style: ButtonStyle,
        look: Look,
    ) {
        let (content, label_style) = self.button_frame(r, style, look);
        let Some(icon) = icon else {
            self.text(label, r, label_style, content, Align::Center);
            return;
        };
        if label.is_empty() {
            self.icon(icon, r, 14.0, content);
            return;
        }
        let label_w = self.surface.measure(label, label_style, None).0;
        let left = r.left + ((r.width() - label_w - 22.0) / 2.0).max(8.0);
        let icon_rect = RectF::xywh(left, r.top, 14.0, r.height());
        self.icon(icon, icon_rect, 14.0, content);
        let label_rect = RectF::new(left + 22.0, r.top, r.right, r.bottom);
        self.text(label, label_rect, label_style, content, Align::Left);
    }

    /// Switch centered on `center_y` and ending at `right`.
    pub fn switch(&self, right: f32, center_y: f32, on: bool, look: Look) {
        let theme = self.theme();
        let r = self.snap(RectF::xywh(
            right - SWITCH_WIDTH,
            center_y - SWITCH_HEIGHT / 2.0,
            SWITCH_WIDTH,
            SWITCH_HEIGHT,
        ));
        let radius = SWITCH_HEIGHT / 2.0;
        let knob_radius = if look.hovered { 7.0 } else { 6.0 };
        let (knob_x, knob) = if on {
            let alpha = if look.hovered { 0.9 } else { 1.0 };
            self.fill(r, radius, fade(theme.accent, alpha));
            (r.right - radius, theme.on_accent)
        } else {
            self.fill(r, radius, theme.control_pressed);
            self.outline(r, radius, theme.muted);
            (r.left + radius, theme.muted)
        };
        if let Some(brush) = self.brush(knob) {
            let shape = circle(knob_x, r.center().1, knob_radius);
            unsafe { self.target.FillEllipse(&shape, &brush) };
        }
        if look.focused {
            self.focus_ring(r, radius);
        }
    }

    /// Choice among a few options; see [`segments`] for the cells.
    pub fn segmented<'t>(&self, r: RectF, options: impl Iterator<Item = (&'t str, bool, Look)>) {
        let theme = self.theme();
        self.fill(r, CONTROL_RADIUS, theme.control);
        self.outline(r, CONTROL_RADIUS, theme.stroke);
        let options: Vec<_> = options.collect();
        for (cell, (label, selected, look)) in segments(r, options.len()).into_iter().zip(options) {
            if selected || look.hovered {
                let fill = if selected {
                    theme.control_hover
                } else {
                    theme.control_pressed
                };
                self.fill(cell, CONTROL_RADIUS - 1.0, fill);
            }
            let (style, color) = if selected {
                (BODY_STRONG, theme.text)
            } else {
                (BODY, theme.muted)
            };
            self.text(label, cell, style, color, Align::Center);
            if selected {
                let mark = RectF::xywh(cell.center().0 - 8.0, cell.bottom - 3.0, 16.0, 3.0);
                self.fill(mark, 1.5, theme.accent);
            }
            if look.focused {
                self.focus_ring(cell, CONTROL_RADIUS - 1.0);
            }
        }
    }

    /// Frame behind a native EDIT control. `error` paints the lower edge with the danger color.
    pub fn input(&self, r: RectF, focused: bool, error: bool) {
        let theme = self.theme();
        let r = self.snap(r);
        self.fill(r, CONTROL_RADIUS, theme.input(focused));
        self.outline(r, CONTROL_RADIUS, theme.stroke);
        let (edge, height) = if error {
            (theme.danger, 2.0)
        } else if focused {
            (theme.accent, 2.0)
        } else {
            (fade(theme.muted, 0.75), self.hairline())
        };
        // Short of the corners, so it follows the rounded frame
        let line = RectF::new(r.left + 1.0, r.bottom - height, r.right - 1.0, r.bottom);
        self.fill(line, 1.0, edge);
    }

    pub fn radio(&self, center: (f32, f32), selected: bool, look: Look) {
        let theme = self.theme();
        let (x, y) = center;
        let r = RectF::new(x - 9.0, y - 9.0, x + 9.0, y + 9.0);
        if selected {
            self.fill(r, 9.0, theme.accent);
            let dot = if look.hovered { 5.0 } else { 4.0 };
            let inner = RectF::new(x - dot, y - dot, x + dot, y + dot);
            self.fill(inner, dot, theme.on_accent);
        } else {
            self.fill(r, 9.0, theme.control_pressed);
            self.outline(r, 9.0, theme.muted);
        }
    }

    /// Small label next to `anchor`, kept between `left` and `right`.
    pub fn tooltip(&self, text: &str, anchor: RectF, left: f32, right: f32) {
        const HEIGHT: f32 = 28.0;
        let w = self.surface.measure(text, CAPTION, None).0 + 18.0;
        let x = (anchor.center().0 - w / 2.0).clamp(left, (right - w).max(left));
        let above = anchor.top - HEIGHT - 6.0;
        let y = if above >= 4.0 {
            above
        } else {
            anchor.bottom + 6.0
        };
        self.flyout(RectF::xywh(x, y, w, HEIGHT));
        let label = RectF::xywh(x, y, w, HEIGHT);
        self.text(text, label, CAPTION, self.theme().text, Align::Center);
    }

    /// Opaque surface that floats over the cards, with a soft shadow.
    pub fn flyout(&self, r: RectF) {
        self.shadow(r, CONTROL_RADIUS);
        self.fill(r, CONTROL_RADIUS, self.theme().flyout);
        self.outline(r, CONTROL_RADIUS, self.theme().key_edge);
    }

    pub fn shadow(&self, r: RectF, radius: f32) {
        for spread in [1.0, 2.5, 4.5, 7.0] {
            let layer = RectF::new(
                r.left - spread,
                r.top - spread + 3.0,
                r.right + spread,
                r.bottom + spread + 3.0,
            );
            self.fill(layer, radius + spread, rgba(0x000000, 0.06));
        }
    }
}

fn rounded(r: RectF, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: d2d_rect(r),
        radiusX: radius,
        radiusY: radius,
    }
}

fn circle(x: f32, y: f32, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: D2D_POINT_2F { x, y },
        radiusX: radius,
        radiusY: radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_text_is_readable_on_light_and_dark_accents() {
        let black = rgba(0x000000, 1.0);
        let white = rgba(0xFFFFFF, 1.0);
        assert_eq!(readable_over(rgba(0x4CC2FF, 1.0)), black);
        assert_eq!(readable_over(rgba(0xFFD700, 1.0)), black);
        assert_eq!(readable_over(rgba(0x0067C0, 1.0)), white);
        assert_eq!(readable_over(rgba(0x5B1E7A, 1.0)), white);
    }

    #[test]
    fn converts_color_to_gdi_byte_order() {
        assert_eq!(to_colorref(rgba(0x112233, 1.0)), 0x0033_2211);
    }

    #[test]
    fn surfaces_behind_native_edits_are_opaque_in_both_themes() {
        for dark in [true, false] {
            let theme = Theme::new(dark, rgba(0x0067C0, 1.0));
            assert_eq!(theme.card.a, 1.0);
            assert_eq!(theme.input(false).a, 1.0);
            assert_eq!(theme.input(true).a, 1.0);
        }
    }

    #[test]
    fn segments_fill_the_control_without_overlapping() {
        let cells = segments(RectF::xywh(10.0, 0.0, 150.0, 32.0), 4);
        assert_eq!(cells.len(), 4);
        assert!((cells[0].left - 12.0).abs() < 0.01);
        assert!((cells[3].right - 158.0).abs() < 0.01);
        assert!(cells.windows(2).all(|w| w[0].right < w[1].left));
    }

    #[test]
    fn last_control_added_wins_the_hit_test_and_disabled_ones_block_it() {
        let mut controls = Controls::new();
        controls.add(1, RectF::xywh(0.0, 0.0, 100.0, 100.0));
        controls.add(2, RectF::xywh(60.0, 0.0, 40.0, 40.0));
        assert_eq!(controls.hit(80.0, 20.0), Some(2));
        assert_eq!(controls.hit(20.0, 20.0), Some(1));
        controls.set_enabled(2, false);
        assert_eq!(controls.hit(80.0, 20.0), None);
        assert_eq!(controls.hit(200.0, 20.0), None);
    }
}
