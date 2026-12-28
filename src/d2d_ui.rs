//! Geometry and the drawings that are not common controls: the QR Code itself and the camera image.

use std::ffi::c_void;

use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_PROPERTIES,
    D2D1_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, ID2D1RenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::camera::CameraFrame;
use crate::fluent::from_rgb;
use crate::qr_render::GeneratedQr;

#[derive(Debug, Clone, Copy, PartialEq)]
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

    pub fn center(self) -> (f32, f32) {
        (
            (self.left + self.right) * 0.5,
            (self.top + self.bottom) * 0.5,
        )
    }

    /// Moves every edge inwards, or outwards when negative.
    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: (self.right - dx).max(self.left + dx),
            bottom: (self.bottom - dy).max(self.top + dy),
        }
    }
}

pub fn d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// Draws the dark modules of a QR Code, with its quiet zone, inside the square `area`.
/// Uses `D2D1_ANTIALIAS_MODE_ALIASED` so adjacent modules join seamlessly without subpixel gaps.
pub unsafe fn draw_qr_modules(rt: &ID2D1RenderTarget, qr: &GeneratedQr, area: RectF) {
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&from_rgb(qr.fg_rgb), None) }) else {
        return;
    };
    let cell = area.width() / qr.total_modules() as f32;
    unsafe {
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
                let run = RectF::xywh(
                    area.left + (start_x + qr.quiet_zone) as f32 * cell,
                    area.top + (y + qr.quiet_zone) as f32 * cell,
                    (x - start_x) as f32 * cell,
                    cell,
                );
                rt.FillRectangle(&d2d_rect(run), &brush);
            }
        }
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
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
