use std::io::Cursor;
use std::path::PathBuf;
use std::ptr::null_mut;

use image::{DynamicImage, ImageFormat, RgbaImage};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

use crate::qr_render::GeneratedQr;
use crate::win_util::{copy_text_to_clipboard, modern_save_file_dialog, to_wide};

const CF_DIB: u32 = 8;

pub fn encode_png_bytes(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("Falha ao codificar PNG: {e}"))?;
    Ok(out.into_inner())
}

pub fn save_svg_with_dialog(
    owner: HWND,
    qr: &GeneratedQr,
    default_stem: &str,
    transparent_bg: bool,
) -> Result<Option<PathBuf>, String> {
    let default_name = format!("{default_stem}.svg");
    let Some(path) = modern_save_file_dialog(
        owner,
        "QR Gen — Salvar SVG",
        &default_name,
        "svg",
        &[
            ("SVG vetorial (*.svg)", "*.svg"),
            ("Todos os arquivos (*.*)", "*.*"),
        ],
    ) else {
        return Ok(None);
    };

    let svg = qr.to_svg(transparent_bg);
    std::fs::write(&path, svg.as_bytes())
        .map_err(|e| format!("Falha ao salvar arquivo SVG: {e}"))?;
    Ok(Some(path))
}

pub fn save_png_with_dialog(
    owner: HWND,
    qr: &GeneratedQr,
    size_px: u32,
    transparent_bg: bool,
    default_stem: &str,
) -> Result<Option<PathBuf>, String> {
    let img = qr.render_rgba(size_px, transparent_bg)?;
    let default_name = format!("{default_stem}-{size_px}px.png");
    let Some(path) = modern_save_file_dialog(
        owner,
        "QR Gen — Salvar PNG",
        &default_name,
        "png",
        &[
            ("Imagem PNG (*.png)", "*.png"),
            ("Todos os arquivos (*.*)", "*.*"),
        ],
    ) else {
        return Ok(None);
    };

    img.save_with_format(&path, ImageFormat::Png)
        .map_err(|e| format!("Falha ao salvar imagem PNG: {e}"))?;
    Ok(Some(path))
}

pub fn save_jpg_with_dialog(
    owner: HWND,
    qr: &GeneratedQr,
    size_px: u32,
    default_stem: &str,
) -> Result<Option<PathBuf>, String> {
    // JPEG does not support alpha transparency; always render opaque background.
    let img = qr.render_rgba(size_px, false)?;
    let default_name = format!("{default_stem}-{size_px}px.jpg");
    let Some(path) = modern_save_file_dialog(
        owner,
        "QR Gen — Salvar JPG",
        &default_name,
        "jpg",
        &[
            ("Imagem JPEG (*.jpg;*.jpeg)", "*.jpg;*.jpeg"),
            ("Todos os arquivos (*.*)", "*.*"),
        ],
    ) else {
        return Ok(None);
    };

    let rgb = DynamicImage::ImageRgba8(img).to_rgb8();
    let mut file = std::fs::File::create(&path)
        .map_err(|e| format!("Falha ao criar arquivo JPEG: {e}"))?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 95);
    enc.encode_image(&rgb)
        .map_err(|e| format!("Falha ao salvar imagem JPEG: {e}"))?;
    Ok(Some(path))
}

/// Copies the QR Code image at `size_px × size_px` to the Windows clipboard
/// in both `CF_DIB` (opaque composite) and registered `"PNG"` (preserving optional alpha).
pub fn copy_qr_image_to_clipboard(
    qr: &GeneratedQr,
    size_px: u32,
    transparent_bg: bool,
) -> Result<(), String> {
    let png_rgba = qr.render_rgba(size_px, transparent_bg)?;
    let png_bytes = encode_png_bytes(&png_rgba)?;

    // CF_DIB requires opaque pixels for maximum compatibility across Paint/Word/legacy apps
    let dib_bgra = qr.render_bgra(size_px, false)?;
    let stride = (size_px as usize) * 4;
    let pixel_bytes = stride * (size_px as usize);
    let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let dib_size = hdr_size + pixel_bytes;

    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err("Não foi possível abrir a área de transferência.".into());
        }
        EmptyClipboard();

        let h_dib = GlobalAlloc(GMEM_MOVEABLE, dib_size);
        if h_dib.is_null() {
            CloseClipboard();
            return Err("Falha ao alocar memória para CF_DIB.".into());
        }
        let dib_ptr = GlobalLock(h_dib) as *mut u8;
        if dib_ptr.is_null() {
            CloseClipboard();
            return Err("Falha ao bloquear memória para CF_DIB.".into());
        }

        let mut hdr: BITMAPINFOHEADER = std::mem::zeroed();
        hdr.biSize = hdr_size as u32;
        hdr.biWidth = size_px as i32;
        hdr.biHeight = size_px as i32; // bottom-up DIB
        hdr.biPlanes = 1;
        hdr.biBitCount = 32;
        hdr.biCompression = BI_RGB;
        hdr.biSizeImage = pixel_bytes as u32;

        std::ptr::copy_nonoverlapping(
            &hdr as *const BITMAPINFOHEADER as *const u8,
            dib_ptr,
            hdr_size,
        );

        let dst_pixels = dib_ptr.add(hdr_size);
        for y in 0..(size_px as usize) {
            let src_row = &dib_bgra[(size_px as usize - 1 - y) * stride..][..stride];
            std::ptr::copy_nonoverlapping(src_row.as_ptr(), dst_pixels.add(y * stride), stride);
        }
        GlobalUnlock(h_dib);
        SetClipboardData(CF_DIB, h_dib);

        let png_fmt_name = to_wide("PNG");
        let cf_png = RegisterClipboardFormatW(png_fmt_name.as_ptr());
        if cf_png != 0 {
            let h_png = GlobalAlloc(GMEM_MOVEABLE, png_bytes.len());
            if !h_png.is_null() {
                let png_ptr = GlobalLock(h_png) as *mut u8;
                if !png_ptr.is_null() {
                    std::ptr::copy_nonoverlapping(png_bytes.as_ptr(), png_ptr, png_bytes.len());
                    GlobalUnlock(h_png);
                    SetClipboardData(cf_png, h_png);
                }
            }
        }

        CloseClipboard();
    }

    Ok(())
}

pub fn copy_svg_code_to_clipboard(qr: &GeneratedQr, transparent_bg: bool) -> Result<(), String> {
    let svg = qr.to_svg(transparent_bg);
    copy_text_to_clipboard(&svg)
}
