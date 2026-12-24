use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT as WinRect};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_PROPERTIES,
    D2D1_BRUSH_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1DCRenderTarget,
    ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC as WinHdc;
use windows::core::HSTRING;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
};

use crate::camera::CameraFrame;
use crate::payload::QrKind;
use crate::qr_render::GeneratedQr;

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: (self.right - dx).max(self.left + dx),
            bottom: (self.bottom - dy).max(self.top + dy),
        }
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

pub fn hex_color(hex: u32, a: f32) -> D2D1_COLOR_F {
    rgba(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
        a,
    )
}

pub fn d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

pub fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

// Theme palette
pub const C_BG: u32 = 0x0F172A;
pub const C_SURFACE: u32 = 0x1E293B;
pub const C_SURFACE_HOVER: u32 = 0x273549;
pub const C_INPUT_BG: u32 = 0x0B1220;
pub const C_BORDER: u32 = 0x334155;
pub const C_BORDER_BRIGHT: u32 = 0x475569;
pub const C_TEXT: u32 = 0xF8FAFC;
pub const C_MUTED: u32 = 0x94A3B8;
pub const C_PRIMARY: u32 = 0x0EA5E9;
pub const C_PRIMARY_HOVER: u32 = 0x38BDF8;
pub const C_EMERALD: u32 = 0x10B981;
pub const C_EMERALD_HOVER: u32 = 0x34D399;
pub const C_ORANGE: u32 = 0xF97316;
pub const C_AMBER: u32 = 0xF59E0B;
pub const C_DANGER: u32 = 0xEF4444;

/// Offscreen Direct2D + DirectWrite renderer backed by a DIBSection (`BitBlt` to `PAINTSTRUCT` HDC)
/// so native child Win32 `EDIT` controls never flicker or get overdrawn.
pub struct D2dCanvas {
    d2d_factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    mem_dc: HDC,
    hbm: HBITMAP,
    old_obj: HGDIOBJ,
    buf_w: i32,
    buf_h: i32,
}

impl D2dCanvas {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("Falha ao criar D2D1Factory: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("Falha ao criar DWriteFactory: {e}"))?;
            let target = Self::create_dc_target(&d2d_factory)?;
            Ok(Self {
                d2d_factory,
                dwrite,
                target,
                mem_dc: null_mut(),
                hbm: null_mut(),
                old_obj: null_mut(),
                buf_w: 0,
                buf_h: 0,
            })
        }
    }

    unsafe fn create_dc_target(factory: &ID2D1Factory) -> Result<ID2D1DCRenderTarget, String> {
        let mut props = D2D1_RENDER_TARGET_PROPERTIES::default();
        props.pixelFormat = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        };
        props.dpiX = 96.0;
        props.dpiY = 96.0;
        let target = unsafe {
            factory
                .CreateDCRenderTarget(&props)
                .map_err(|e| format!("Falha ao criar ID2D1DCRenderTarget: {e}"))?
        };
        unsafe {
            target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        Ok(target)
    }

    unsafe fn ensure_backbuffer(&mut self, w: i32, h: i32) -> bool {
        let w = w.max(1);
        let h = h.max(1);
        if self.mem_dc.is_null() || self.buf_w != w || self.buf_h != h {
            unsafe {
                self.release_backbuffer();
                let mem_dc = CreateCompatibleDC(null_mut());
                if mem_dc.is_null() {
                    return false;
                }

                let mut bmi: BITMAPINFO = std::mem::zeroed();
                bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = w;
                bmi.bmiHeader.biHeight = -h;
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB;

                let mut bits: *mut c_void = null_mut();
                let hbm = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if hbm.is_null() {
                    DeleteDC(mem_dc);
                    return false;
                }
                let old_obj = SelectObject(mem_dc, hbm as HGDIOBJ);
                self.mem_dc = mem_dc;
                self.hbm = hbm;
                self.old_obj = old_obj;
                self.buf_w = w;
                self.buf_h = h;
            }
        }
        true
    }

    unsafe fn release_backbuffer(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() {
                if !self.old_obj.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                    self.old_obj = null_mut();
                }
                if !self.hbm.is_null() {
                    DeleteObject(self.hbm);
                    self.hbm = null_mut();
                }
                DeleteDC(self.mem_dc);
                self.mem_dc = null_mut();
            }
            self.buf_w = 0;
            self.buf_h = 0;
        }
    }

    pub fn begin_frame(&mut self, w: i32, h: i32) -> Option<ID2D1RenderTarget> {
        let w = w.max(1);
        let h = h.max(1);
        unsafe {
            if !self.ensure_backbuffer(w, h) {
                return None;
            }
            let rc = WinRect {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            if self.target.BindDC(WinHdc(self.mem_dc), &rc).is_err() {
                if let Ok(recreated) = Self::create_dc_target(&self.d2d_factory) {
                    self.target = recreated;
                    self.target.BindDC(WinHdc(self.mem_dc), &rc).ok()?;
                } else {
                    return None;
                }
            }
            self.target.BeginDraw();
            let rt: ID2D1RenderTarget = windows::core::Interface::cast(&self.target).ok()?;
            Some(rt)
        }
    }

    pub fn end_frame(&mut self, dest_hdc: HDC, w: i32, h: i32) {
        let w = w.max(1);
        let h = h.max(1);
        unsafe {
            if let Err(e) = self.target.EndDraw(None, None) {
                if e.code() == D2DERR_RECREATE_TARGET {
                    if let Ok(recreated) = Self::create_dc_target(&self.d2d_factory) {
                        self.target = recreated;
                    }
                }
            }
            if !self.mem_dc.is_null() {
                BitBlt(dest_hdc, 0, 0, w, h, self.mem_dc, 0, 0, SRCCOPY);
            }
        }
    }
}

impl Drop for D2dCanvas {
    fn drop(&mut self) {
        unsafe {
            self.release_backbuffer();
        }
    }
}

pub unsafe fn fill_round_rect(
    rt: &ID2D1RenderTarget,
    rect: RectF,
    radius: f32,
    color: D2D1_COLOR_F,
) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&color, None) }) else {
        return;
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: d2d_rect(rect),
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        rt.FillRoundedRectangle(&rr, &brush);
    }
}

pub unsafe fn draw_round_rect(
    rt: &ID2D1RenderTarget,
    rect: RectF,
    radius: f32,
    color: D2D1_COLOR_F,
    stroke: f32,
) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&color, None) }) else {
        return;
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: d2d_rect(rect),
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        rt.DrawRoundedRectangle(&rr, &brush, stroke, None);
    }
}

pub unsafe fn fill_and_stroke_round_rect(
    rt: &ID2D1RenderTarget,
    rect: RectF,
    radius: f32,
    fill: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    stroke: f32,
) {
    unsafe {
        fill_round_rect(rt, rect, radius, fill);
        if stroke > 0.0 {
            draw_round_rect(rt, rect, radius, border, stroke);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWeight {
    Normal,
    SemiBold,
    Bold,
}

pub unsafe fn make_text_format(
    dwrite: &IDWriteFactory,
    font_family: &str,
    size: f32,
    weight: TextWeight,
    align: TextAlign,
    vcenter: bool,
    wrap: bool,
) -> Option<IDWriteTextFormat> {
    let w: DWRITE_FONT_WEIGHT = match weight {
        TextWeight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
        TextWeight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        TextWeight::Bold => DWRITE_FONT_WEIGHT_BOLD,
    };
    let fmt = unsafe {
        dwrite
            .CreateTextFormat(
                &HSTRING::from(font_family),
                None,
                w,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &HSTRING::from("pt-BR"),
            )
            .ok()?
    };
    unsafe {
        let _ = fmt.SetTextAlignment(match align {
            TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        });
        let _ = fmt.SetParagraphAlignment(if vcenter {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        });
        let _ = fmt.SetWordWrapping(if wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        });
        if !wrap {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let _ = fmt.SetTrimming(&trimming, &ellipsis);
            }
        }
    }
    Some(fmt)
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_text(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    text: &str,
    bounds: RectF,
    font_family: &str,
    size: f32,
    weight: TextWeight,
    color: D2D1_COLOR_F,
    align: TextAlign,
    vcenter: bool,
    wrap: bool,
) {
    let Some(fmt) =
        (unsafe { make_text_format(dwrite, font_family, size, weight, align, vcenter, wrap) })
    else {
        return;
    };
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&color, None) }) else {
        return;
    };
    let wide: Vec<u16> = text.encode_utf16().collect();
    let opts = if wrap {
        D2D1_DRAW_TEXT_OPTIONS_CLIP
    } else {
        D2D1_DRAW_TEXT_OPTIONS_NONE
    };
    unsafe {
        rt.DrawText(
            &wide,
            &fmt,
            &d2d_rect(bounds),
            &brush,
            opts,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// Renders a crisp vector QR Code directly from module data inside `target_rect`.
/// Uses `D2D1_ANTIALIAS_MODE_ALIASED` so adjacent modules join seamlessly without subpixel gaps.
pub unsafe fn draw_qr_vector(rt: &ID2D1RenderTarget, qr: &GeneratedQr, target_rect: RectF) {
    let side = target_rect.width().min(target_rect.height()).max(16.0);
    let left = target_rect.left + (target_rect.width() - side) * 0.5;
    let top = target_rect.top + (target_rect.height() - side) * 0.5;

    let bg_col = rgb(qr.bg_rgb.0, qr.bg_rgb.1, qr.bg_rgb.2);
    let fg_col = rgb(qr.fg_rgb.0, qr.fg_rgb.1, qr.fg_rgb.2);
    let Ok(bg_brush) = (unsafe { rt.CreateSolidColorBrush(&bg_col, None) }) else {
        return;
    };
    let Ok(fg_brush) = (unsafe { rt.CreateSolidColorBrush(&fg_col, None) }) else {
        return;
    };

    let total = qr.total_modules() as f32;
    let cell = side / total;

    unsafe {
        let outer = RectF::xywh(left, top, side, side);
        rt.FillRectangle(&d2d_rect(outer), &bg_brush);

        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        for y in 0..qr.module_count {
            let mut x = 0;
            while x < qr.module_count {
                if !qr.is_dark(x, y) {
                    x += 1;
                    continue;
                }
                let start_x = x;
                while x < qr.module_count && qr.is_dark(x, y) {
                    x += 1;
                }
                let rx = left + (start_x + qr.quiet_zone) as f32 * cell;
                let ry = top + (y + qr.quiet_zone) as f32 * cell;
                let rw = (x - start_x) as f32 * cell;
                let rect = D2D_RECT_F {
                    left: rx,
                    top: ry,
                    right: rx + rw,
                    bottom: ry + cell,
                };
                rt.FillRectangle(&rect, &fg_brush);
            }
        }
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}

/// Draws a custom crisp Direct2D vector icon for each of the 12 QR card types.
pub unsafe fn draw_card_icon(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    kind: QrKind,
    bounds: RectF,
    accent: D2D1_COLOR_F,
) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let sw = (r * 0.16).clamp(1.5, 2.6);

    unsafe {
        match kind {
            QrKind::Url => {
                // Globe circle + meridian + equator
                let ell = D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r,
                    radiusY: r,
                };
                let inner_ell = D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r * 0.45,
                    radiusY: r,
                };
                rt.DrawEllipse(&ell, &brush, sw, None);
                rt.DrawEllipse(&inner_ell, &brush, sw * 0.85, None);
                rt.DrawLine(pt(cx - r, cy), pt(cx + r, cy), &brush, sw * 0.85, None);
            }
            QrKind::Wifi => {
                // Concentric chevron-like Wi-Fi arcs + dot
                let dot = D2D1_ELLIPSE {
                    point: pt(cx, cy + r * 0.55),
                    radiusX: sw * 0.9,
                    radiusY: sw * 0.9,
                };
                rt.FillEllipse(&dot, &brush);
                for (scale, y_off) in [(0.42, 0.22), (0.72, -0.04), (1.02, -0.30)] {
                    let w = r * scale;
                    let y0 = cy + r * (y_off + 0.22);
                    let ym = cy + r * y_off;
                    rt.DrawLine(pt(cx - w, y0), pt(cx, ym), &brush, sw, None);
                    rt.DrawLine(pt(cx, ym), pt(cx + w, y0), &brush, sw, None);
                }
            }
            QrKind::Contact => {
                // Person head + shoulders inside badge
                let head = D2D1_ELLIPSE {
                    point: pt(cx, cy - r * 0.32),
                    radiusX: r * 0.34,
                    radiusY: r * 0.34,
                };
                rt.DrawEllipse(&head, &brush, sw, None);
                let shoulders = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r * 0.72,
                        top: cy + r * 0.20,
                        right: cx + r * 0.72,
                        bottom: cy + r * 0.88,
                    },
                    radiusX: r * 0.36,
                    radiusY: r * 0.36,
                };
                rt.DrawRoundedRectangle(&shoulders, &brush, sw, None);
            }
            QrKind::Text => {
                // Document lines
                for (i, w_fac) in [0.85_f32, 0.85, 0.58].iter().enumerate() {
                    let y = cy - r * 0.48 + (i as f32) * r * 0.48;
                    rt.DrawLine(
                        pt(cx - r * 0.78, y),
                        pt(cx - r * 0.78 + r * 1.56 * w_fac, y),
                        &brush,
                        sw * 1.05,
                        None,
                    );
                }
            }
            QrKind::Pix => {
                // Rotated diamond symbol inspired by PIX
                let top = pt(cx, cy - r * 0.88);
                let right = pt(cx + r * 0.88, cy);
                let bot = pt(cx, cy + r * 0.88);
                let left = pt(cx - r * 0.88, cy);
                rt.DrawLine(top, right, &brush, sw, None);
                rt.DrawLine(right, bot, &brush, sw, None);
                rt.DrawLine(bot, left, &brush, sw, None);
                rt.DrawLine(left, top, &brush, sw, None);
                let inner = D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r * 0.26,
                    radiusY: r * 0.26,
                };
                rt.FillEllipse(&inner, &brush);
            }
            QrKind::WhatsApp => {
                // Speech bubble circle + tail + handset dot
                let bubble = D2D1_ELLIPSE {
                    point: pt(cx, cy - r * 0.05),
                    radiusX: r * 0.82,
                    radiusY: r * 0.82,
                };
                rt.DrawEllipse(&bubble, &brush, sw, None);
                rt.DrawLine(
                    pt(cx - r * 0.45, cy + r * 0.55),
                    pt(cx - r * 0.82, cy + r * 0.88),
                    &brush,
                    sw,
                    None,
                );
                rt.DrawLine(
                    pt(cx - r * 0.25, cy - r * 0.25),
                    pt(cx + r * 0.25, cy + r * 0.25),
                    &brush,
                    sw,
                    None,
                );
            }
            QrKind::Email => {
                let env = D2D_RECT_F {
                    left: cx - r * 0.92,
                    top: cy - r * 0.62,
                    right: cx + r * 0.92,
                    bottom: cy + r * 0.62,
                };
                rt.DrawRectangle(&env, &brush, sw, None);
                rt.DrawLine(
                    pt(env.left, env.top),
                    pt(cx, cy + r * 0.12),
                    &brush,
                    sw,
                    None,
                );
                rt.DrawLine(
                    pt(env.right, env.top),
                    pt(cx, cy + r * 0.12),
                    &brush,
                    sw,
                    None,
                );
            }
            QrKind::Phone => {
                // Smartphone outline + home bar
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r * 0.55,
                        top: cy - r * 0.88,
                        right: cx + r * 0.55,
                        bottom: cy + r * 0.88,
                    },
                    radiusX: r * 0.18,
                    radiusY: r * 0.18,
                };
                rt.DrawRoundedRectangle(&rr, &brush, sw, None);
                rt.DrawLine(
                    pt(cx - r * 0.20, cy + r * 0.62),
                    pt(cx + r * 0.20, cy + r * 0.62),
                    &brush,
                    sw,
                    None,
                );
            }
            QrKind::Sms => {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r * 0.88,
                        top: cy - r * 0.62,
                        right: cx + r * 0.88,
                        bottom: cy + r * 0.48,
                    },
                    radiusX: r * 0.24,
                    radiusY: r * 0.24,
                };
                rt.DrawRoundedRectangle(&rr, &brush, sw, None);
                for dx in [-r * 0.36, 0.0, r * 0.36] {
                    let dot = D2D1_ELLIPSE {
                        point: pt(cx + dx, cy - r * 0.07),
                        radiusX: sw * 0.68,
                        radiusY: sw * 0.68,
                    };
                    rt.FillEllipse(&dot, &brush);
                }
            }
            QrKind::Geo => {
                // Map pin
                let head = D2D1_ELLIPSE {
                    point: pt(cx, cy - r * 0.24),
                    radiusX: r * 0.58,
                    radiusY: r * 0.58,
                };
                rt.DrawEllipse(&head, &brush, sw, None);
                let inner = D2D1_ELLIPSE {
                    point: pt(cx, cy - r * 0.24),
                    radiusX: r * 0.20,
                    radiusY: r * 0.20,
                };
                rt.FillEllipse(&inner, &brush);
                rt.DrawLine(
                    pt(cx - r * 0.48, cy + r * 0.12),
                    pt(cx, cy + r * 0.88),
                    &brush,
                    sw,
                    None,
                );
                rt.DrawLine(
                    pt(cx + r * 0.48, cy + r * 0.12),
                    pt(cx, cy + r * 0.88),
                    &brush,
                    sw,
                    None,
                );
            }
            QrKind::Event => {
                // Calendar box + top bar + rings
                let cal = D2D_RECT_F {
                    left: cx - r * 0.84,
                    top: cy - r * 0.62,
                    right: cx + r * 0.84,
                    bottom: cy + r * 0.84,
                };
                rt.DrawRectangle(&cal, &brush, sw, None);
                rt.DrawLine(
                    pt(cal.left, cy - r * 0.18),
                    pt(cal.right, cy - r * 0.18),
                    &brush,
                    sw,
                    None,
                );
                rt.DrawLine(
                    pt(cx - r * 0.42, cal.top - r * 0.24),
                    pt(cx - r * 0.42, cal.top + r * 0.14),
                    &brush,
                    sw,
                    None,
                );
                rt.DrawLine(
                    pt(cx + r * 0.42, cal.top - r * 0.24),
                    pt(cx + r * 0.42, cal.top + r * 0.14),
                    &brush,
                    sw,
                    None,
                );
            }
            QrKind::Totp => {
                // Shield / Lock glyph
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r * 0.68,
                        top: cy - r * 0.12,
                        right: cx + r * 0.68,
                        bottom: cy + r * 0.84,
                    },
                    radiusX: r * 0.18,
                    radiusY: r * 0.18,
                };
                rt.DrawRoundedRectangle(&body, &brush, sw, None);
                let shackle = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r * 0.42,
                        top: cy - r * 0.82,
                        right: cx + r * 0.42,
                        bottom: cy - r * 0.12,
                    },
                    radiusX: r * 0.36,
                    radiusY: r * 0.36,
                };
                rt.DrawRoundedRectangle(&shackle, &brush, sw, None);
                draw_text(
                    rt,
                    dwrite,
                    "*",
                    RectF::xywh(cx - r * 0.5, cy, r, r * 0.8),
                    "Segoe UI",
                    r * 0.9,
                    TextWeight::Bold,
                    accent,
                    TextAlign::Center,
                    true,
                    false,
                );
            }
        }
    }
}

/// Draws a viewfinder scanner icon for the "Ler QR Code" card.
pub unsafe fn draw_reader_icon(rt: &ID2D1RenderTarget, bounds: RectF, accent: D2D1_COLOR_F) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let arm = r * 0.56;
    let sw = (r * 0.17).clamp(1.6, 2.8);

    unsafe {
        // 4 corner brackets
        let l = cx - r * 0.85;
        let t = cy - r * 0.85;
        let ri = cx + r * 0.85;
        let b = cy + r * 0.85;
        rt.DrawLine(pt(l, t), pt(l + arm, t), &brush, sw, None);
        rt.DrawLine(pt(l, t), pt(l, t + arm), &brush, sw, None);
        rt.DrawLine(pt(ri, t), pt(ri - arm, t), &brush, sw, None);
        rt.DrawLine(pt(ri, t), pt(ri, t + arm), &brush, sw, None);
        rt.DrawLine(pt(l, b), pt(l + arm, b), &brush, sw, None);
        rt.DrawLine(pt(l, b), pt(l, b - arm), &brush, sw, None);
        rt.DrawLine(pt(ri, b), pt(ri - arm, b), &brush, sw, None);
        rt.DrawLine(pt(ri, b), pt(ri, b - arm), &brush, sw, None);
        // Horizontal laser scan line
        rt.DrawLine(pt(l + sw, cy), pt(ri - sw, cy), &brush, sw * 1.1, None);
    }
}

/// Draws a 2x2 rounded grid icon for the "Outros" card.
pub unsafe fn draw_others_icon(rt: &ID2D1RenderTarget, bounds: RectF, accent: D2D1_COLOR_F) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.32;
    let box_s = r * 0.68;
    let gap = r * 0.24;
    let sw = (r * 0.15).clamp(1.4, 2.4);
    let x0 = cx - box_s - gap * 0.5;
    let y0 = cy - box_s - gap * 0.5;

    unsafe {
        for gy in 0..2 {
            for gx in 0..2 {
                let bx = x0 + (gx as f32) * (box_s + gap);
                let by = y0 + (gy as f32) * (box_s + gap);
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bx,
                        top: by,
                        right: bx + box_s,
                        bottom: by + box_s,
                    },
                    radiusX: box_s * 0.25,
                    radiusY: box_s * 0.25,
                };
                if gx == 1 && gy == 1 {
                    rt.FillRoundedRectangle(&rr, &brush);
                } else {
                    rt.DrawRoundedRectangle(&rr, &brush, sw, None);
                }
            }
        }
    }
}

/// Draws a dashed selection box icon for "Selecionar Área".
pub unsafe fn draw_area_capture_icon(
    rt: &ID2D1RenderTarget,
    bounds: RectF,
    accent: D2D1_COLOR_F,
) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let sw = (r * 0.16).clamp(1.6, 2.5);

    unsafe {
        let l = cx - r * 0.85;
        let t = cy - r * 0.72;
        let ri = cx + r * 0.85;
        let b = cy + r * 0.72;
        let arm = r * 0.45;
        rt.DrawLine(pt(l, t), pt(l + arm, t), &brush, sw, None);
        rt.DrawLine(pt(l, t), pt(l, t + arm), &brush, sw, None);
        rt.DrawLine(pt(ri, t), pt(ri - arm, t), &brush, sw, None);
        rt.DrawLine(pt(ri, t), pt(ri, t + arm), &brush, sw, None);
        rt.DrawLine(pt(l, b), pt(l + arm, b), &brush, sw, None);
        rt.DrawLine(pt(l, b), pt(l, b - arm), &brush, sw, None);
        rt.DrawLine(pt(ri, b), pt(ri - arm, b), &brush, sw, None);
        rt.DrawLine(pt(ri, b), pt(ri, b - arm), &brush, sw, None);

        // Crosshair center
        rt.DrawLine(pt(cx - r * 0.28, cy), pt(cx + r * 0.28, cy), &brush, sw, None);
        rt.DrawLine(pt(cx, cy - r * 0.28), pt(cx, cy + r * 0.28), &brush, sw, None);
    }
}

/// Draws a video camera icon for "Usar Câmera".
pub unsafe fn draw_camera_icon(rt: &ID2D1RenderTarget, bounds: RectF, accent: D2D1_COLOR_F) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let sw = (r * 0.16).clamp(1.6, 2.5);

    unsafe {
        let body = RectF::new(cx - r * 0.95, cy - r * 0.6, cx + r * 0.35, cy + r * 0.6);
        draw_round_rect(rt, body, r * 0.2, accent, sw);
        // Lens
        let (x0, x1) = (body.right, cx + r * 0.95);
        rt.DrawLine(pt(x0, cy - r * 0.15), pt(x1, cy - r * 0.5), &brush, sw, None);
        rt.DrawLine(pt(x1, cy - r * 0.5), pt(x1, cy + r * 0.5), &brush, sw, None);
        rt.DrawLine(pt(x1, cy + r * 0.5), pt(x0, cy + r * 0.15), &brush, sw, None);
    }
}

/// Draws a camera frame mirrored (like a selfie preview), cropped to fill `rect`.
pub unsafe fn draw_camera_frame(
    rt: &ID2D1RenderTarget,
    frame: &CameraFrame,
    rect: RectF,
    radius: f32,
) {
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U {
        width: frame.width,
        height: frame.height,
    };
    let Ok(bitmap) = (unsafe {
        rt.CreateBitmap(
            size,
            Some(frame.bgrx.as_ptr() as *const c_void),
            frame.width * 4,
            &props,
        )
    }) else {
        return;
    };

    let scale = (rect.width() / fw).max(rect.height() / fh);
    let brush_props = D2D1_BRUSH_PROPERTIES {
        opacity: 1.0,
        transform: Matrix3x2 {
            M11: -scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: (rect.left + rect.right + fw * scale) * 0.5,
            M32: (rect.top + rect.bottom - fh * scale) * 0.5,
        },
    };
    let Ok(brush) = (unsafe { rt.CreateBitmapBrush(&bitmap, None, Some(&brush_props)) }) else {
        return;
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: d2d_rect(rect),
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        rt.FillRoundedRectangle(&rr, &brush);
    }
}

/// Draws a folder/image icon for "Abrir Arquivo".
pub unsafe fn draw_open_file_icon(rt: &ID2D1RenderTarget, bounds: RectF, accent: D2D1_COLOR_F) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let sw = (r * 0.16).clamp(1.6, 2.5);

    unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - r * 0.88,
                top: cy - r * 0.55,
                right: cx + r * 0.88,
                bottom: cy + r * 0.72,
            },
            radiusX: r * 0.18,
            radiusY: r * 0.18,
        };
        rt.DrawRoundedRectangle(&rr, &brush, sw, None);
        rt.DrawLine(
            pt(cx - r * 0.85, cy - r * 0.55),
            pt(cx - r * 0.55, cy - r * 0.82),
            &brush,
            sw,
            None,
        );
        rt.DrawLine(
            pt(cx - r * 0.55, cy - r * 0.82),
            pt(cx - r * 0.05, cy - r * 0.82),
            &brush,
            sw,
            None,
        );
        rt.DrawLine(
            pt(cx - r * 0.05, cy - r * 0.82),
            pt(cx + r * 0.15, cy - r * 0.55),
            &brush,
            sw,
            None,
        );
    }
}

/// Draws an eye (`show_icon = true`) or slashed eye (`show_icon = false`) icon.
pub unsafe fn draw_visibility_icon(
    rt: &ID2D1RenderTarget,
    bounds: RectF,
    color: D2D1_COLOR_F,
    show_icon: bool,
) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&color, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.31;
    let sw = (r * 0.18).clamp(1.1, 1.5);

    unsafe {
        let eye = D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: r * 0.92,
            radiusY: r * 0.54,
        };
        rt.DrawEllipse(&eye, &brush, sw, None);

        let pupil = D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: r * 0.27,
            radiusY: r * 0.27,
        };
        rt.FillEllipse(&pupil, &brush);

        if !show_icon {
            rt.DrawLine(
                pt(cx - r * 0.85, cy + r * 0.72),
                pt(cx + r * 0.85, cy - r * 0.72),
                &brush,
                sw * 1.15,
                None,
            );
        }
    }
}

/// Draws a clipboard icon for the Ctrl+V hint card.
pub unsafe fn draw_clipboard_icon(rt: &ID2D1RenderTarget, bounds: RectF, accent: D2D1_COLOR_F) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&accent, None) }) else {
        return;
    };
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    let r = bounds.width().min(bounds.height()) * 0.34;
    let sw = (r * 0.16).clamp(1.5, 2.4);

    unsafe {
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - r * 0.68,
                top: cy - r * 0.66,
                right: cx + r * 0.68,
                bottom: cy + r * 0.88,
            },
            radiusX: r * 0.18,
            radiusY: r * 0.18,
        };
        rt.DrawRoundedRectangle(&body, &brush, sw, None);

        let clip = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - r * 0.34,
                top: cy - r * 0.88,
                right: cx + r * 0.34,
                bottom: cy - r * 0.52,
            },
            radiusX: r * 0.12,
            radiusY: r * 0.12,
        };
        rt.FillRoundedRectangle(&clip, &brush);

        rt.DrawLine(
            pt(cx - r * 0.36, cy - r * 0.05),
            pt(cx + r * 0.36, cy - r * 0.05),
            &brush,
            sw,
            None,
        );
        rt.DrawLine(
            pt(cx - r * 0.36, cy + r * 0.35),
            pt(cx + r * 0.20, cy + r * 0.35),
            &brush,
            sw,
            None,
        );
    }
}
