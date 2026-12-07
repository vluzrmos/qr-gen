use std::fmt::Write as _;

use image::{ImageBuffer, Rgba, RgbaImage};
use qrcode::{Color, EcLevel, QrCode, Version};

pub const MIN_PX_PER_MODULE: u32 = 4;
pub const MAX_EXPORT_SIZE_PX: u32 = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrEcc {
    L,
    M,
    Q,
    H,
}

impl QrEcc {
    pub const ALL: [QrEcc; 4] = [QrEcc::L, QrEcc::M, QrEcc::Q, QrEcc::H];

    pub fn code_label(self) -> &'static str {
        match self {
            QrEcc::L => "L",
            QrEcc::M => "M",
            QrEcc::Q => "Q",
            QrEcc::H => "H",
        }
    }

    pub fn desc_label(self) -> &'static str {
        match self {
            QrEcc::L => "L (7%)",
            QrEcc::M => "M (15%)",
            QrEcc::Q => "Q (25%)",
            QrEcc::H => "H (30%)",
        }
    }

    pub fn to_ec_level(self) -> EcLevel {
        match self {
            QrEcc::L => EcLevel::L,
            QrEcc::M => EcLevel::M,
            QrEcc::Q => EcLevel::Q,
            QrEcc::H => EcLevel::H,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrStyle {
    pub ecc: QrEcc,
    pub quiet_zone: u32,
    pub fg_rgb: (u8, u8, u8),
    pub bg_rgb: (u8, u8, u8),
}

impl Default for QrStyle {
    fn default() -> Self {
        Self {
            ecc: QrEcc::M,
            quiet_zone: 4,
            fg_rgb: (0x0F, 0x17, 0x2A), // #0F172A deep slate
            bg_rgb: (0xFF, 0xFF, 0xFF), // #FFFFFF crisp white
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizePreset {
    pub size_px: u32,
    pub label: String,
    pub hint: &'static str,
    pub is_minimum: bool,
}

#[derive(Debug, Clone)]
pub struct GeneratedQr {
    pub payload: String,
    pub version_num: i16,
    pub module_count: u32,
    pub quiet_zone: u32,
    pub ecc: QrEcc,
    pub modules: Vec<bool>,
    pub fg_rgb: (u8, u8, u8),
    pub bg_rgb: (u8, u8, u8),
}

impl GeneratedQr {
    pub fn generate(payload: &str, style: QrStyle) -> Result<Self, String> {
        let code = QrCode::with_error_correction_level(payload.as_bytes(), style.ecc.to_ec_level())
            .map_err(|_| {
                "Conteúdo excedeu a capacidade máxima de um QR Code (tente reduzir o texto ou o nível de correção)."
                    .to_string()
            })?;

        let version_num = match code.version() {
            Version::Normal(v) => v,
            Version::Micro(v) => v,
        };
        let module_count = code.width() as u32;
        let mut modules = Vec::with_capacity((module_count * module_count) as usize);
        for y in 0..module_count {
            for x in 0..module_count {
                modules.push(code[(x as usize, y as usize)] == Color::Dark);
            }
        }

        Ok(Self {
            payload: payload.to_string(),
            version_num,
            module_count,
            quiet_zone: style.quiet_zone,
            ecc: style.ecc,
            modules,
            fg_rgb: style.fg_rgb,
            bg_rgb: style.bg_rgb,
        })
    }

    pub fn is_dark(&self, x: u32, y: u32) -> bool {
        self.modules[(y * self.module_count + x) as usize]
    }

    pub fn total_modules(&self) -> u32 {
        self.module_count + self.quiet_zone * 2
    }

    /// Minimum raster output size (px × px) required so every module has at least
    /// `MIN_PX_PER_MODULE` (4 px) across the full QR grid including quiet zone.
    pub fn min_raster_size_px(&self) -> u32 {
        self.total_modules() * MIN_PX_PER_MODULE
    }

    pub fn default_export_size_px(&self) -> u32 {
        let min_px = self.min_raster_size_px();
        if 512 >= min_px {
            512
        } else {
            self.suggested_sizes()
                .into_iter()
                .find(|p| !p.is_minimum)
                .map(|p| p.size_px)
                .unwrap_or(min_px)
        }
    }

    pub fn suggested_sizes(&self) -> Vec<SizePreset> {
        let min_px = self.min_raster_size_px();
        let standards: &[(u32, &str, &str)] = &[
            (256, "256 px", "Compacto / web"),
            (512, "512 px", "Uso geral"),
            (1024, "1024 px", "Alta definição"),
            (2048, "2048 px", "Impressão"),
            (4096, "4096 px", "Ultra HD"),
        ];

        let mut presets = Vec::new();
        let min_matches_standard = standards.iter().any(|&(sz, _, _)| sz == min_px);
        if !min_matches_standard {
            presets.push(SizePreset {
                size_px: min_px,
                label: format!("{min_px} px"),
                hint: "Mínimo legível",
                is_minimum: true,
            });
        }

        for &(sz, label, hint) in standards {
            if sz >= min_px {
                presets.push(SizePreset {
                    size_px: sz,
                    label: label.to_string(),
                    hint: if sz == min_px {
                        "Mínimo legível"
                    } else {
                        hint
                    },
                    is_minimum: sz == min_px,
                });
            }
        }

        if presets.is_empty() {
            presets.push(SizePreset {
                size_px: min_px,
                label: format!("{min_px} px"),
                hint: "Mínimo legível",
                is_minimum: true,
            });
        }

        presets
    }

    pub fn validate_export_size(&self, size_px: u32) -> Result<u32, String> {
        let min_px = self.min_raster_size_px();
        if size_px < min_px {
            return Err(format!(
                "Tamanho mínimo necessário para este conteúdo: {min_px} × {min_px} px."
            ));
        }
        if size_px > MAX_EXPORT_SIZE_PX {
            return Err(format!(
                "Tamanho máximo suportado: {MAX_EXPORT_SIZE_PX} × {MAX_EXPORT_SIZE_PX} px."
            ));
        }
        let total = self.total_modules();
        Ok((size_px / total).max(MIN_PX_PER_MODULE))
    }

    /// Generates an optimized SVG string using horizontal run-length `<path>` merging
    /// so adjacent dark modules render cleanly without subpixel seams.
    pub fn to_svg(&self, transparent_bg: bool) -> String {
        let total = self.total_modules();
        let default_px = self.default_export_size_px();
        let fg_hex = rgb_hex(self.fg_rgb);
        let bg_hex = rgb_hex(self.bg_rgb);

        let mut path_data = String::with_capacity(self.modules.len() * 2);
        for y in 0..self.module_count {
            let mut x = 0;
            while x < self.module_count {
                if !self.is_dark(x, y) {
                    x += 1;
                    continue;
                }
                let start_x = x;
                while x < self.module_count && self.is_dark(x, y) {
                    x += 1;
                }
                let run = x - start_x;
                let svg_x = start_x + self.quiet_zone;
                let svg_y = y + self.quiet_zone;
                let _ = write!(path_data, "M{svg_x},{svg_y}h{run}v1h-{run}z");
            }
        }

        let mut svg = String::with_capacity(path_data.len() + 256);
        let _ = write!(
            svg,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" width="{default_px}" height="{default_px}" shape-rendering="crispEdges">
"#
        );
        if !transparent_bg {
            let _ = writeln!(svg, r#"  <rect width="100%" height="100%" fill="{bg_hex}"/>"#);
        }
        let _ = writeln!(svg, r#"  <path fill="{fg_hex}" d="{path_data}"/>"#);
        svg.push_str("</svg>\n");
        svg
    }

    /// Rasterizes the QR code at exact `size_px × size_px` using integer module scaling
    /// (`module_px >= 4`) and centered symmetric margins.
    pub fn render_rgba(&self, size_px: u32, transparent_bg: bool) -> Result<RgbaImage, String> {
        let module_px = self.validate_export_size(size_px)?;
        let qr_px = self.module_count * module_px;
        let offset = (size_px - qr_px) / 2;

        let bg_alpha = if transparent_bg { 0 } else { 255 };
        let bg_px = Rgba([self.bg_rgb.0, self.bg_rgb.1, self.bg_rgb.2, bg_alpha]);
        let fg_px = Rgba([self.fg_rgb.0, self.fg_rgb.1, self.fg_rgb.2, 255]);

        let mut img: RgbaImage = ImageBuffer::from_pixel(size_px, size_px, bg_px);

        for my in 0..self.module_count {
            for mx in 0..self.module_count {
                if !self.is_dark(mx, my) {
                    continue;
                }
                let px0 = offset + mx * module_px;
                let py0 = offset + my * module_px;
                for dy in 0..module_px {
                    for dx in 0..module_px {
                        img.put_pixel(px0 + dx, py0 + dy, fg_px);
                    }
                }
            }
        }

        Ok(img)
    }

    /// Rasterizes into top-down 32-bit BGRA pixels (used for Windows clipboard `CF_DIB`).
    pub fn render_bgra(&self, size_px: u32, transparent_bg: bool) -> Result<Vec<u8>, String> {
        let rgba = self.render_rgba(size_px, transparent_bg)?;
        let raw = rgba.into_raw();
        let mut bgra = vec![0u8; raw.len()];
        for (src, dst) in raw.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
            dst[0] = src[2]; // B
            dst[1] = src[1]; // G
            dst[2] = src[0]; // R
            dst[3] = src[3]; // A
        }
        Ok(bgra)
    }

    pub fn contrast_ratio(&self) -> f32 {
        contrast_ratio(self.fg_rgb, self.bg_rgb)
    }
}

pub fn rgb_hex(rgb: (u8, u8, u8)) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb.0, rgb.1, rgb.2)
}

fn linearize_channel(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.03928 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance(rgb: (u8, u8, u8)) -> f32 {
    0.2126 * linearize_channel(rgb.0)
        + 0.7152 * linearize_channel(rgb.1)
        + 0.0722 * linearize_channel(rgb.2)
}

pub fn contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::{FormData, QrKind, WifiAuth};
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;

    fn decode_rgba_with_rqrr(img: &RgbaImage) -> String {
        let gray = DynamicImage::ImageRgba8(img.clone()).to_luma8();
        let mut prepared = rqrr::PreparedImage::prepare(gray);
        let grids = prepared.detect_grids();
        for grid in grids {
            if let Ok((_meta, content)) = grid.decode() {
                return content;
            }
        }
        panic!("rqrr failed to decode generated QR image ({}x{})", img.width(), img.height());
    }

    #[test]
    fn generates_optimized_svg_with_opaque_and_transparent_bg() {
        let qr = GeneratedQr::generate("https://github.com/vluzrmos/qr-gen", QrStyle::default())
            .unwrap();
        let svg_opaque = qr.to_svg(false);
        assert!(svg_opaque.contains("<svg "));
        assert!(svg_opaque.contains("viewBox=\"0 0 "));
        assert!(svg_opaque.contains("<rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/>"));
        assert!(svg_opaque.contains("<path fill=\"#0F172A\" d=\"M"));
        assert!(svg_opaque.ends_with("</svg>\n"));

        let svg_transp = qr.to_svg(true);
        assert!(!svg_transp.contains("<rect "));
        assert!(svg_transp.contains("<path fill=\"#0F172A\""));
    }

    #[test]
    fn enforces_minimum_size_for_short_and_dense_payloads() {
        let short_qr = GeneratedQr::generate("https://a.co", QrStyle::default()).unwrap();
        let short_min = short_qr.min_raster_size_px();
        assert_eq!(short_min, (21 + 8) * MIN_PX_PER_MODULE);
        assert!(short_qr.validate_export_size(short_min - 1).is_err());
        assert!(short_qr.validate_export_size(short_min).is_ok());
        assert!(short_qr.validate_export_size(MAX_EXPORT_SIZE_PX + 1).is_err());

        // Dense payload (> 450 bytes) raises version and minimum size above 256 px
        let dense = "A".repeat(480);
        let dense_qr = GeneratedQr::generate(&dense, QrStyle::default()).unwrap();
        let dense_min = dense_qr.min_raster_size_px();
        assert!(dense_min > 256, "expected dense QR min > 256, got {dense_min}");
        let suggestions = dense_qr.suggested_sizes();
        assert!(suggestions.iter().all(|s| s.size_px >= dense_min));
        assert!(suggestions.iter().any(|s| s.is_minimum && s.size_px == dense_min));
    }

    #[test]
    fn roundtrips_all_12_qr_types_through_png_and_jpg_at_min_and_custom_sizes() {
        let mut f = FormData::default();
        f.url = "https://github.com/vluzrmos/qr-gen".into();
        f.wifi_ssid = "Casa5G".into();
        f.wifi_password = "SenhaForte!2026".into();
        f.wifi_auth = WifiAuth::Wpa;
        f.contact_first = "Maria".into();
        f.contact_last = "Souza".into();
        f.contact_phone = "+5521987654321".into();
        f.contact_email = "maria@exemplo.com".into();
        f.text = "Atenção: QR Code 100% offline!".into();
        f.pix_key = "chave@pix.com".into();
        f.pix_name = "Maria Souza".into();
        f.pix_city = "Rio de Janeiro".into();
        f.pix_amount = "49.90".into();
        f.wa_phone = "+5521987654321".into();
        f.wa_message = "Oi!".into();
        f.email_to = "contato@exemplo.com".into();
        f.email_subject = "Assunto".into();
        f.phone_number = "+5511999998888".into();
        f.sms_number = "+5511999998888".into();
        f.sms_message = "Olá".into();
        f.geo_lat = "-22.906847".into();
        f.geo_lon = "-43.172896".into();
        f.event_title = "Deploy".into();
        f.event_start = "07/12/2026 10:00".into();
        f.event_end = "07/12/2026 11:00".into();
        f.totp_issuer = "GitHub".into();
        f.totp_account = "vluzrmos".into();
        f.totp_secret = "JBSWY3DPEHP3PKPX".into();

        for kind in QrKind::ALL {
            let payload = f.build_payload(kind).expect("payload should build");
            let qr = GeneratedQr::generate(&payload, QrStyle::default())
                .expect("QR should generate");

            // 1. Decode exact minimum size PNG
            let min_px = qr.min_raster_size_px();
            let min_img = qr.render_rgba(min_px, false).unwrap();
            assert_eq!(min_img.dimensions(), (min_px, min_px));
            assert_eq!(decode_rgba_with_rqrr(&min_img), payload);

            // 2. Decode custom non-multiple size (512 px) encoded as real JPEG bytes
            let custom_px = 512.max(min_px);
            let custom_img = qr.render_rgba(custom_px, false).unwrap();
            let rgb = DynamicImage::ImageRgba8(custom_img).to_rgb8();
            let mut jpg_bytes = Cursor::new(Vec::new());
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_bytes, 95);
            enc.encode_image(&rgb).unwrap();

            let decoded_jpg = image::load_from_memory_with_format(jpg_bytes.get_ref(), ImageFormat::Jpeg)
                .unwrap()
                .to_rgba8();
            assert_eq!(decode_rgba_with_rqrr(&decoded_jpg), payload);
        }
    }

    #[test]
    fn checks_wcag_contrast_ratio() {
        assert!(contrast_ratio((0, 0, 0), (255, 255, 255)) > 20.0);
        assert!(contrast_ratio((200, 200, 200), (220, 220, 220)) < 1.5);
    }
}
