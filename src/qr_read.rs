use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;

use image::{GrayImage, ImageFormat, Luma};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use crate::d2d_ui::{C_AMBER, C_EMERALD, C_ORANGE, C_PRIMARY};
use crate::win_util::{copy_text_to_clipboard, modern_save_file_dialog, open_url, to_wide};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CF_DIB: u32 = 8;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiConfig {
    pub ssid: String,
    pub password: String,
    pub auth_type: String,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedQrContent {
    Link {
        raw: String,
        url: String,
    },
    Wifi(WifiConfig),
    Phone {
        raw: String,
        number: String,
        tel_uri: String,
    },
    Email {
        raw: String,
        to: String,
        subject: String,
        body: String,
        mailto_uri: String,
    },
    Sms {
        raw: String,
        number: String,
        message: String,
        sms_uri: String,
    },
    Geo {
        raw: String,
        lat: String,
        lon: String,
        label: String,
        maps_url: String,
    },
    Contact {
        raw: String,
        summary: String,
    },
    Event {
        raw: String,
        summary: String,
    },
    Pix {
        raw: String,
        merchant: Option<String>,
        city: Option<String>,
        amount: Option<String>,
    },
    Totp {
        raw: String,
        summary: String,
    },
    Text(String),
}

impl ParsedQrContent {
    pub fn badge(&self) -> (&'static str, u32) {
        match self {
            ParsedQrContent::Link { .. } => ("LINK", C_PRIMARY),
            ParsedQrContent::Wifi(_) => ("WI-FI", C_EMERALD),
            ParsedQrContent::Phone { .. } => ("TELEFONE", 0x06B6D4),
            ParsedQrContent::Email { .. } => ("E-MAIL", 0x3B82F6),
            ParsedQrContent::Sms { .. } => ("SMS", 0x6366F1),
            ParsedQrContent::Geo { .. } => ("MAPA", C_AMBER),
            ParsedQrContent::Contact { .. } => ("CONTATO", 0x8B5CF6),
            ParsedQrContent::Event { .. } => ("EVENTO", 0xEC4899),
            ParsedQrContent::Pix { .. } => ("PIX", 0x14B8A6),
            ParsedQrContent::Totp { .. } => ("2FA", C_ORANGE),
            ParsedQrContent::Text(_) => ("TEXTO", 0xA855F7),
        }
    }

    pub fn heading(&self) -> String {
        match self {
            ParsedQrContent::Link { .. } => "Link encontrado".into(),
            ParsedQrContent::Wifi(w) => format!("Rede Wi-Fi: {}", w.ssid),
            ParsedQrContent::Phone { number, .. } => format!("Telefone: {number}"),
            ParsedQrContent::Email { to, .. } => format!("E-mail: {to}"),
            ParsedQrContent::Sms { number, .. } => format!("SMS para {number}"),
            ParsedQrContent::Geo { lat, lon, .. } => format!("Localização: {lat}, {lon}"),
            ParsedQrContent::Contact { .. } => "Contato encontrado".into(),
            ParsedQrContent::Event { .. } => "Evento encontrado".into(),
            ParsedQrContent::Pix { .. } => "PIX (BR Code) encontrado".into(),
            ParsedQrContent::Totp { .. } => "Token 2FA / TOTP encontrado".into(),
            ParsedQrContent::Text(_) => "Texto lido do QR Code".into(),
        }
    }

    pub fn display_text(&self) -> String {
        match self {
            ParsedQrContent::Link { raw, .. } => raw.clone(),
            ParsedQrContent::Wifi(w) => {
                let pass_display = if w.password.is_empty() {
                    "(sem senha)".to_string()
                } else {
                    w.password.clone()
                };
                let hidden_line = if w.hidden { "\nRede oculta: Sim" } else { "" };
                format!(
                    "Rede (SSID): {}\nSegurança: {}\nSenha: {}{}",
                    w.ssid, w.auth_type, pass_display, hidden_line
                )
            }
            ParsedQrContent::Phone { number, raw, .. } => {
                format!("Número: {number}\nURI: {raw}")
            }
            ParsedQrContent::Email {
                to,
                subject,
                body,
                raw,
                ..
            } => {
                let mut lines = vec![format!("Para: {to}")];
                if !subject.is_empty() {
                    lines.push(format!("Assunto: {subject}"));
                }
                if !body.is_empty() {
                    lines.push(format!("Mensagem:\n{body}"));
                }
                lines.push(format!("\nBruto:\n{raw}"));
                lines.join("\n")
            }
            ParsedQrContent::Sms {
                number,
                message,
                raw,
                ..
            } => {
                if message.is_empty() {
                    format!("Número: {number}\n\nBruto:\n{raw}")
                } else {
                    format!("Número: {number}\nMensagem: {message}\n\nBruto:\n{raw}")
                }
            }
            ParsedQrContent::Geo {
                lat,
                lon,
                label,
                raw,
                ..
            } => {
                if label.is_empty() {
                    format!("Latitude: {lat}\nLongitude: {lon}\n\nBruto:\n{raw}")
                } else {
                    format!("Local: {label}\nLatitude: {lat}\nLongitude: {lon}\n\nBruto:\n{raw}")
                }
            }
            ParsedQrContent::Contact { summary, raw } => {
                if summary.is_empty() {
                    raw.clone()
                } else {
                    format!("{summary}\n\n--- Dados completos ---\n{raw}")
                }
            }
            ParsedQrContent::Event { summary, raw } => {
                if summary.is_empty() {
                    raw.clone()
                } else {
                    format!("{summary}\n\n--- Dados completos ---\n{raw}")
                }
            }
            ParsedQrContent::Pix {
                raw,
                merchant,
                city,
                amount,
            } => {
                let mut lines = Vec::new();
                if let Some(m) = merchant {
                    lines.push(format!("Recebedor: {m}"));
                }
                if let Some(c) = city {
                    lines.push(format!("Cidade: {c}"));
                }
                if let Some(a) = amount {
                    lines.push(format!("Valor: R$ {a}"));
                }
                lines.push(format!("\nCódigo PIX Copia e Cola:\n{raw}"));
                lines.join("\n")
            }
            ParsedQrContent::Totp { summary, raw } => {
                if summary.is_empty() {
                    raw.clone()
                } else {
                    format!("{summary}\n\nURI:\n{raw}")
                }
            }
            ParsedQrContent::Text(t) => t.clone(),
        }
    }

    pub fn raw_text(&self) -> &str {
        match self {
            ParsedQrContent::Link { raw, .. }
            | ParsedQrContent::Phone { raw, .. }
            | ParsedQrContent::Email { raw, .. }
            | ParsedQrContent::Sms { raw, .. }
            | ParsedQrContent::Geo { raw, .. }
            | ParsedQrContent::Contact { raw, .. }
            | ParsedQrContent::Event { raw, .. }
            | ParsedQrContent::Pix { raw, .. }
            | ParsedQrContent::Totp { raw, .. }
            | ParsedQrContent::Text(raw) => raw,
            ParsedQrContent::Wifi(w) => &w.ssid,
        }
    }

    pub fn default_copy_text(&self) -> &str {
        match self {
            ParsedQrContent::Wifi(w) => {
                if w.password.is_empty() {
                    &w.ssid
                } else {
                    &w.password
                }
            }
            ParsedQrContent::Phone { number, .. } => number,
            _ => self.raw_text(),
        }
    }

    pub fn primary_action_label(&self) -> Option<&'static str> {
        match self {
            ParsedQrContent::Link { .. } => Some("Abrir no navegador"),
            ParsedQrContent::Wifi(_) => Some("Adicionar Wi-Fi"),
            ParsedQrContent::Phone { .. } => Some("Ligar"),
            ParsedQrContent::Email { .. } => Some("Enviar e-mail"),
            ParsedQrContent::Sms { .. } => Some("Enviar SMS"),
            ParsedQrContent::Geo { .. } => Some("Abrir no mapa"),
            ParsedQrContent::Contact { .. } => Some("Salvar .vcf"),
            ParsedQrContent::Event { .. } => Some("Salvar .ics"),
            ParsedQrContent::Pix { .. } => Some("Copiar PIX"),
            ParsedQrContent::Totp { .. } | ParsedQrContent::Text(_) => None,
        }
    }
}

pub fn perform_primary_action(owner: HWND, parsed: &ParsedQrContent) -> Result<Option<String>, String> {
    match parsed {
        ParsedQrContent::Link { url, .. } => {
            open_url(url);
            Ok(Some("Abrindo link no navegador...".into()))
        }
        ParsedQrContent::Wifi(wifi) => {
            let msg = add_wifi_profile(wifi)?;
            Ok(Some(msg))
        }
        ParsedQrContent::Phone { tel_uri, .. } => {
            open_url(tel_uri);
            Ok(Some("Abrindo aplicativo de chamadas...".into()))
        }
        ParsedQrContent::Email { mailto_uri, .. } => {
            open_url(mailto_uri);
            Ok(Some("Abrindo aplicativo de e-mail...".into()))
        }
        ParsedQrContent::Sms { sms_uri, .. } => {
            open_url(sms_uri);
            Ok(Some("Abrindo aplicativo de mensagens...".into()))
        }
        ParsedQrContent::Geo { maps_url, .. } => {
            open_url(maps_url);
            Ok(Some("Abrindo localização no mapa...".into()))
        }
        ParsedQrContent::Contact { raw, .. } => {
            if let Some(path) = modern_save_file_dialog(
                owner,
                "Salvar contato (.vcf)",
                "contato.vcf",
                "vcf",
                &[
                    ("Cartão de Contato (*.vcf)", "*.vcf"),
                    ("Todos os arquivos (*.*)", "*.*"),
                ],
            ) {
                std::fs::write(&path, raw.as_bytes())
                    .map_err(|e| format!("Falha ao salvar contato: {e}"))?;
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("contato.vcf");
                return Ok(Some(format!("Contato salvo: {fname}")));
            }
            Ok(None)
        }
        ParsedQrContent::Event { raw, .. } => {
            if let Some(path) = modern_save_file_dialog(
                owner,
                "Salvar evento (.ics)",
                "evento.ics",
                "ics",
                &[
                    ("Evento iCalendar (*.ics)", "*.ics"),
                    ("Todos os arquivos (*.*)", "*.*"),
                ],
            ) {
                std::fs::write(&path, raw.as_bytes())
                    .map_err(|e| format!("Falha ao salvar evento: {e}"))?;
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("evento.ics");
                return Ok(Some(format!("Evento salvo: {fname}")));
            }
            Ok(None)
        }
        ParsedQrContent::Pix { raw, .. } => {
            copy_text_to_clipboard(raw)?;
            Ok(Some("Código PIX Copia e Cola copiado!".into()))
        }
        ParsedQrContent::Totp { .. } | ParsedQrContent::Text(_) => Ok(None),
    }
}

pub fn decode_qr_from_image_file(path: &Path) -> Result<String, String> {
    let img = image::open(path).map_err(|e| format!("Não foi possível abrir a imagem: {e}"))?;
    let gray = img.to_luma8();
    decode_qr_from_gray(&gray)
        .ok_or_else(|| "Nenhum QR Code foi encontrado na imagem selecionada.".into())
}

pub fn decode_qr_from_gray(gray: &GrayImage) -> Option<String> {
    if let Some(text) = try_decode(gray) {
        return Some(text);
    }

    let inverted = invert_gray(gray);
    if let Some(text) = try_decode(&inverted) {
        return Some(text);
    }

    if gray.width() < 600 && gray.height() < 600 {
        let up = upscale_2x(gray);
        if let Some(text) = try_decode(&up) {
            return Some(text);
        }
        let up_inv = invert_gray(&up);
        if let Some(text) = try_decode(&up_inv) {
            return Some(text);
        }
    }

    None
}

fn try_decode(gray: &GrayImage) -> Option<String> {
    let mut prepared = rqrr::PreparedImage::prepare(gray.clone());
    let grids = prepared.detect_grids();
    for grid in grids {
        if let Ok((_meta, content)) = grid.decode() {
            if !content.is_empty() {
                return Some(content);
            }
        }
    }
    None
}

fn invert_gray(gray: &GrayImage) -> GrayImage {
    let mut out = gray.clone();
    for p in out.pixels_mut() {
        p.0[0] = 255 - p.0[0];
    }
    out
}

fn upscale_2x(gray: &GrayImage) -> GrayImage {
    let (w, h) = gray.dimensions();
    let mut out = GrayImage::new(w * 2, h * 2);
    for y in 0..h {
        for x in 0..w {
            let p = *gray.get_pixel(x, y);
            out.put_pixel(x * 2, y * 2, p);
            out.put_pixel(x * 2 + 1, y * 2, p);
            out.put_pixel(x * 2, y * 2 + 1, p);
            out.put_pixel(x * 2 + 1, y * 2 + 1, p);
        }
    }
    out
}

/// Decodes a Windows `CF_DIB` / `CF_DIBV5` buffer (24-bit BGR or 32-bit BGRA) into a `GrayImage`.
pub fn decode_dib_to_gray(bytes: &[u8]) -> Result<GrayImage, String> {
    if bytes.len() < 40 {
        return Err("Dados DIB inválidos na área de transferência.".into());
    }
    let header_size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if header_size < 40 || header_size > bytes.len() {
        return Err("Cabeçalho DIB inválido.".into());
    }
    let width = i32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let height_raw = i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let bpp = u16::from_le_bytes([bytes[14], bytes[15]]);
    let compression = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);

    if width <= 0 || height_raw == 0 || width > 16384 || height_raw.abs() > 16384 {
        return Err("Dimensões inválidas na imagem da área de transferência.".into());
    }
    if bpp != 24 && bpp != 32 {
        return Err(format!("Profundidade de cor não suportada ({bpp} bits)."));
    }

    let top_down = height_raw < 0;
    let w = width as u32;
    let h = height_raw.unsigned_abs();

    // BI_BITFIELDS (3) on a 40-byte BITMAPINFOHEADER appends 3 DWORD color masks (12 bytes)
    let mask_extra = if header_size == 40 && compression == 3 {
        12
    } else {
        0
    };
    let pixel_offset = header_size + mask_extra;
    let bpp_bytes = (bpp as usize) / 8;
    let stride = ((w as usize * bpp_bytes) + 3) & !3;
    let needed = pixel_offset
        .checked_add(stride.checked_mul(h as usize).ok_or("Overflow de dimensões.")?)
        .ok_or("Overflow de buffer.")?;
    if bytes.len() < needed {
        return Err("Buffer de imagem DIB incompleto.".into());
    }

    let pixels = &bytes[pixel_offset..];
    let mut gray = GrayImage::new(w, h);

    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y } as usize;
        let row = &pixels[src_y * stride..][..stride];
        for x in 0..w {
            let off = (x as usize) * bpp_bytes;
            let b = row[off] as u32;
            let g = row[off + 1] as u32;
            let r = row[off + 2] as u32;
            let luma = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
            gray.put_pixel(x, y, Luma([luma]));
        }
    }

    Ok(gray)
}

/// Reads an image from the Windows clipboard (`PNG`, `CF_DIBV5`, `CF_DIB`, or `CF_HDROP`).
pub fn read_clipboard_image_gray() -> Result<GrayImage, String> {
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err("Não foi possível abrir a área de transferência.".into());
        }

        let result = (|| -> Result<GrayImage, String> {
            // 1. Registered "PNG" format
            let png_name = to_wide("PNG");
            let cf_png = RegisterClipboardFormatW(png_name.as_ptr());
            if cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0 {
                let h = GetClipboardData(cf_png);
                if !h.is_null() {
                    let size = GlobalSize(h);
                    let ptr = GlobalLock(h) as *const u8;
                    if !ptr.is_null() && size > 0 {
                        let slice = std::slice::from_raw_parts(ptr, size);
                        let img = image::load_from_memory_with_format(slice, ImageFormat::Png)
                            .map_err(|e| format!("Falha ao ler PNG da área de transferência: {e}"));
                        GlobalUnlock(h);
                        if let Ok(dyn_img) = img {
                            return Ok(dyn_img.to_luma8());
                        }
                    }
                }
            }

            // 2. CF_DIBV5 or CF_DIB
            for fmt in [CF_DIBV5, CF_DIB] {
                if IsClipboardFormatAvailable(fmt) != 0 {
                    let h = GetClipboardData(fmt);
                    if !h.is_null() {
                        let size = GlobalSize(h);
                        let ptr = GlobalLock(h) as *const u8;
                        if !ptr.is_null() && size >= 40 {
                            let slice = std::slice::from_raw_parts(ptr, size);
                            let decoded = decode_dib_to_gray(slice);
                            GlobalUnlock(h);
                            if decoded.is_ok() {
                                return decoded;
                            }
                        } else if !ptr.is_null() {
                            GlobalUnlock(h);
                        }
                    }
                }
            }

            // 3. CF_HDROP (copied image file from Windows Explorer)
            if IsClipboardFormatAvailable(CF_HDROP) != 0 {
                let h = GetClipboardData(CF_HDROP);
                if !h.is_null() {
                    let count = DragQueryFileW(h as _, u32::MAX, null_mut(), 0);
                    if count > 0 {
                        let len = DragQueryFileW(h as _, 0, null_mut(), 0);
                        if len > 0 {
                            let mut buf = vec![0u16; (len + 1) as usize];
                            DragQueryFileW(h as _, 0, buf.as_mut_ptr(), buf.len() as u32);
                            let path_str = String::from_utf16_lossy(&buf[..len as usize]);
                            if let Ok(img) = image::open(Path::new(&path_str)) {
                                return Ok(img.to_luma8());
                            }
                        }
                    }
                }
            }

            Err("Nenhuma imagem encontrada na área de transferência. Copie uma imagem ou arquivo primeiro e pressione Ctrl+V.".into())
        })();

        CloseClipboard();
        result
    }
}

pub fn parse_qr_content(raw: &str) -> ParsedQrContent {
    let trimmed = raw.trim();

    if let Some(wifi) = parse_wifi_qr(trimmed) {
        return ParsedQrContent::Wifi(wifi);
    }

    let lower = trimmed.to_ascii_lowercase();

    if lower.starts_with("http://") || lower.starts_with("https://") {
        return ParsedQrContent::Link {
            raw: trimmed.to_string(),
            url: trimmed.to_string(),
        };
    }
    if lower.starts_with("www.") && !trimmed.contains(char::is_whitespace) {
        return ParsedQrContent::Link {
            raw: trimmed.to_string(),
            url: format!("https://{trimmed}"),
        };
    }

    if lower.starts_with("tel:") {
        let number = trimmed[4..].trim().to_string();
        if !number.is_empty() {
            return ParsedQrContent::Phone {
                raw: trimmed.to_string(),
                tel_uri: format!("tel:{number}"),
                number,
            };
        }
    }

    if let Some(email) = parse_email_qr(trimmed, &lower) {
        return email;
    }

    if let Some(sms) = parse_sms_qr(trimmed, &lower) {
        return sms;
    }

    if let Some(geo) = parse_geo_qr(trimmed, &lower) {
        return geo;
    }

    if lower.starts_with("begin:vcard") || lower.starts_with("mecard:") {
        let summary = summarize_contact(trimmed);
        return ParsedQrContent::Contact {
            raw: trimmed.to_string(),
            summary,
        };
    }

    if lower.contains("begin:vevent") {
        let summary = summarize_event(trimmed);
        return ParsedQrContent::Event {
            raw: trimmed.to_string(),
            summary,
        };
    }

    if let Some(pix) = parse_pix_qr(trimmed) {
        return pix;
    }

    if lower.starts_with("otpauth://") {
        return ParsedQrContent::Totp {
            raw: trimmed.to_string(),
            summary: summarize_totp(trimmed),
        };
    }

    ParsedQrContent::Text(trimmed.to_string())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_email_qr(trimmed: &str, lower: &str) -> Option<ParsedQrContent> {
    if lower.starts_with("mailto:") {
        let rest = &trimmed[7..];
        let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
        let to = percent_decode(addr.trim());
        let mut subject = String::new();
        let mut body = String::new();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k.to_ascii_lowercase().as_str() {
                    "subject" => subject = percent_decode(v),
                    "body" => body = percent_decode(v),
                    _ => {}
                }
            }
        }
        if !to.is_empty() {
            return Some(ParsedQrContent::Email {
                raw: trimmed.to_string(),
                to,
                subject,
                body,
                mailto_uri: trimmed.to_string(),
            });
        }
    } else if lower.starts_with("matmsg:") {
        let body_part = &trimmed[7..];
        let mut to = String::new();
        let mut subject = String::new();
        let mut body = String::new();
        for seg in body_part.split(';') {
            if let Some((k, v)) = seg.split_once(':') {
                match k.to_ascii_uppercase().as_str() {
                    "TO" => to = v.trim().to_string(),
                    "SUB" => subject = v.trim().to_string(),
                    "BODY" => body = v.trim().to_string(),
                    _ => {}
                }
            }
        }
        if !to.is_empty() {
            let mailto_uri = format!("mailto:{to}");
            return Some(ParsedQrContent::Email {
                raw: trimmed.to_string(),
                to,
                subject,
                body,
                mailto_uri,
            });
        }
    }
    None
}

fn parse_sms_qr(trimmed: &str, lower: &str) -> Option<ParsedQrContent> {
    let rest = if lower.starts_with("smsto:") {
        &trimmed[6..]
    } else if lower.starts_with("sms:") {
        &trimmed[4..]
    } else {
        return None;
    };
    let (number_part, msg_part) = rest.split_once(':').unwrap_or((rest, ""));
    let number = number_part.trim().to_string();
    if number.is_empty() {
        return None;
    }
    Some(ParsedQrContent::Sms {
        raw: trimmed.to_string(),
        sms_uri: format!("sms:{number}"),
        number,
        message: msg_part.trim().to_string(),
    })
}

fn parse_geo_qr(trimmed: &str, lower: &str) -> Option<ParsedQrContent> {
    if !lower.starts_with("geo:") {
        return None;
    }
    let rest = &trimmed[4..];
    let (coords, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (lat, lon) = coords.split_once(',')?;
    let lat = lat.trim().to_string();
    let lon_clean = lon.split(',').next().unwrap_or(lon).trim().to_string();
    if lat.is_empty() || lon_clean.is_empty() {
        return None;
    }
    let mut label = String::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k.eq_ignore_ascii_case("q") {
                label = percent_decode(v);
            }
        }
    }
    let maps_url = format!("https://www.google.com/maps?q={lat},{lon_clean}");
    Some(ParsedQrContent::Geo {
        raw: trimmed.to_string(),
        lat,
        lon: lon_clean,
        label,
        maps_url,
    })
}

fn summarize_contact(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let up = line.to_ascii_uppercase();
        if let Some((_, v)) = line.split_once(':') {
            if up.starts_with("FN:") {
                lines.push(format!("Nome: {}", v.trim()));
            } else if up.starts_with("TEL") {
                lines.push(format!("Telefone: {}", v.trim()));
            } else if up.starts_with("EMAIL") {
                lines.push(format!("E-mail: {}", v.trim()));
            } else if up.starts_with("ORG") {
                lines.push(format!("Empresa: {}", v.trim()));
            }
        }
    }
    lines.join("\n")
}

fn summarize_event(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let up = line.to_ascii_uppercase();
        if let Some((_, v)) = line.split_once(':') {
            if up.starts_with("SUMMARY") {
                lines.push(format!("Título: {}", v.trim()));
            } else if up.starts_with("DTSTART") {
                lines.push(format!("Início: {}", v.trim()));
            } else if up.starts_with("DTEND") {
                lines.push(format!("Fim: {}", v.trim()));
            } else if up.starts_with("LOCATION") {
                lines.push(format!("Local: {}", v.trim()));
            }
        }
    }
    lines.join("\n")
}

fn parse_pix_qr(trimmed: &str) -> Option<ParsedQrContent> {
    if !trimmed.starts_with("000201") || !trimmed.to_ascii_lowercase().contains("br.gov.bcb.pix") {
        return None;
    }
    let mut merchant = None;
    let mut city = None;
    let mut amount = None;
    let mut idx = 0usize;
    let bytes = trimmed.as_bytes();
    while idx + 4 <= bytes.len() {
        let tag = std::str::from_utf8(&bytes[idx..idx + 2]).ok()?;
        let len_str = std::str::from_utf8(&bytes[idx + 2..idx + 4]).ok()?;
        let len = len_str.parse::<usize>().ok()?;
        idx += 4;
        if idx + len > bytes.len() {
            break;
        }
        let val = std::str::from_utf8(&bytes[idx..idx + len]).ok()?.to_string();
        match tag {
            "54" => amount = Some(val),
            "59" => merchant = Some(val),
            "60" => city = Some(val),
            _ => {}
        }
        idx += len;
    }
    Some(ParsedQrContent::Pix {
        raw: trimmed.to_string(),
        merchant,
        city,
        amount,
    })
}

fn summarize_totp(raw: &str) -> String {
    let without_scheme = raw.trim_start_matches("otpauth://totp/");
    let (label_enc, query) = without_scheme.split_once('?').unwrap_or((without_scheme, ""));
    let label = percent_decode(label_enc);
    let mut issuer = String::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k.eq_ignore_ascii_case("issuer") {
                issuer = percent_decode(v);
            }
        }
    }
    if issuer.is_empty() {
        format!("Conta: {label}")
    } else {
        format!("Emissor: {issuer}\nConta: {label}")
    }
}

pub fn parse_wifi_qr(input: &str) -> Option<WifiConfig> {
    let body = input
        .strip_prefix("WIFI:")
        .or_else(|| input.strip_prefix("wifi:"))?;

    let mut ssid = String::new();
    let mut password = String::new();
    let mut auth_type = String::new();
    let mut hidden = false;

    let mut chars = body.chars().peekable();
    while chars.peek().is_some() {
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            chars.next();
            if c == ':' {
                break;
            }
            if c == ';' {
                key.clear();
                break;
            }
            key.push(c);
        }

        if key.is_empty() {
            continue;
        }

        let mut val = String::new();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(escaped) = chars.next() {
                    val.push(escaped);
                }
            } else if c == ';' {
                break;
            } else {
                val.push(c);
            }
        }

        match key.to_ascii_uppercase().as_str() {
            "S" => ssid = val,
            "P" => password = val,
            "T" => auth_type = val,
            "H" => hidden = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if ssid.is_empty() {
        return None;
    }

    if auth_type.is_empty() {
        auth_type = if password.is_empty() {
            "nopass".to_string()
        } else {
            "WPA".to_string()
        };
    }

    Some(WifiConfig {
        ssid,
        password,
        auth_type,
        hidden,
    })
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub fn build_wlan_profile_xml(wifi: &WifiConfig) -> String {
    let ssid_xml = xml_escape(&wifi.ssid);
    let ssid_hex = hex_encode(wifi.ssid.as_bytes());
    let non_broadcast = if wifi.hidden {
        "\n    <nonBroadcast>true</nonBroadcast>"
    } else {
        ""
    };

    let auth_upper = wifi.auth_type.to_ascii_uppercase();
    let (auth, encryption, key_xml) = if auth_upper == "NOPASS" || wifi.password.is_empty() {
        ("open", "none", String::new())
    } else if auth_upper == "WEP" {
        (
            "open",
            "WEP",
            format!(
                "\n      <sharedKey>\n        <keyType>networkKey</keyType>\n        <protected>false</protected>\n        <keyMaterial>{}</keyMaterial>\n      </sharedKey>",
                xml_escape(&wifi.password)
            ),
        )
    } else if auth_upper.contains("WPA3") || auth_upper.contains("SAE") {
        (
            "WPA3SAE",
            "AES",
            format!(
                "\n      <sharedKey>\n        <keyType>passPhrase</keyType>\n        <protected>false</protected>\n        <keyMaterial>{}</keyMaterial>\n      </sharedKey>",
                xml_escape(&wifi.password)
            ),
        )
    } else {
        (
            "WPA2PSK",
            "AES",
            format!(
                "\n      <sharedKey>\n        <keyType>passPhrase</keyType>\n        <protected>false</protected>\n        <keyMaterial>{}</keyMaterial>\n      </sharedKey>",
                xml_escape(&wifi.password)
            ),
        )
    };

    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{ssid_xml}</name>
  <SSIDConfig>
    <SSID>
      <hex>{ssid_hex}</hex>
      <name>{ssid_xml}</name>
    </SSID>{non_broadcast}
  </SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM>
    <security>
      <authEncryption>
        <authentication>{auth}</authentication>
        <encryption>{encryption}</encryption>
        <useOneX>false</useOneX>
      </authEncryption>{key_xml}
    </security>
  </MSM>
</WLANProfile>
"#
    )
}

fn add_wifi_profile(wifi: &WifiConfig) -> Result<String, String> {
    let xml = build_wlan_profile_xml(wifi);
    let temp_path = std::env::temp_dir().join(format!("qr-gen-wifi-{}.xml", std::process::id()));

    std::fs::write(&temp_path, xml.as_bytes())
        .map_err(|e| format!("Falha ao criar arquivo temporário de perfil Wi-Fi: {e}"))?;

    let add_arg = format!("filename={}", temp_path.display());
    let output = Command::new("netsh")
        .args(["wlan", "add", "profile", &add_arg, "user=current"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let _ = std::fs::remove_file(&temp_path);

    let output = output.map_err(|e| format!("Falha ao executar netsh: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "Erro ao adicionar o perfil Wi-Fi:\n{}{}",
            stdout.trim(),
            if stderr.trim().is_empty() {
                String::new()
            } else {
                format!("\n{}", stderr.trim())
            }
        ));
    }

    let name_arg = format!("name={}", wifi.ssid);
    let _ = Command::new("netsh")
        .args(["wlan", "connect", &name_arg])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    Ok(format!("A rede \"{}\" foi adicionada ao Windows.", wifi.ssid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcode::{Color, QrCode};

    fn render_qr_gray(payload: &str, module_px: u32, quiet_zone: u32, inverted: bool) -> GrayImage {
        let code = QrCode::new(payload.as_bytes()).unwrap();
        let qr_w = code.width() as u32;
        let total = (qr_w + quiet_zone * 2) * module_px;
        let (dark_val, light_val) = if inverted { (245u8, 15u8) } else { (10u8, 250u8) };
        let mut img = GrayImage::from_pixel(total, total, Luma([light_val]));
        for y in 0..qr_w {
            for x in 0..qr_w {
                if code[(x as usize, y as usize)] == Color::Dark {
                    let px_x = (x + quiet_zone) * module_px;
                    let px_y = (y + quiet_zone) * module_px;
                    for dy in 0..module_px {
                        for dx in 0..module_px {
                            img.put_pixel(px_x + dx, px_y + dy, Luma([dark_val]));
                        }
                    }
                }
            }
        }
        img
    }

    #[test]
    fn decodes_normal_inverted_and_small_qr_codes() {
        let payload = "https://github.com/vluzrmos/qr-gen";
        assert_eq!(
            decode_qr_from_gray(&render_qr_gray(payload, 6, 4, false)).as_deref(),
            Some(payload)
        );
        assert_eq!(
            decode_qr_from_gray(&render_qr_gray(payload, 6, 4, true)).as_deref(),
            Some(payload)
        );
        assert_eq!(
            decode_qr_from_gray(&render_qr_gray("tel:+5511999998888", 2, 2, false)).as_deref(),
            Some("tel:+5511999998888")
        );
        let blank = GrayImage::from_pixel(120, 120, Luma([250u8]));
        assert_eq!(decode_qr_from_gray(&blank), None);
    }

    #[test]
    fn parses_all_smart_qr_content_types() {
        assert!(matches!(
            parse_qr_content("www.rust-lang.org"),
            ParsedQrContent::Link { ref url, .. } if url == "https://www.rust-lang.org"
        ));

        assert!(matches!(
            parse_qr_content(r"WIFI:T:WPA3;S:Cafe\;5G;P:s3nha\:123;H:true;;"),
            ParsedQrContent::Wifi(ref w) if w.ssid == "Cafe;5G" && w.password == "s3nha:123" && w.hidden
        ));

        assert!(matches!(
            parse_qr_content("tel:+5511999998888"),
            ParsedQrContent::Phone { ref number, .. } if number == "+5511999998888"
        ));

        assert!(matches!(
            parse_qr_content("mailto:oi@exemplo.com?subject=Teste&body=Ol%C3%A1"),
            ParsedQrContent::Email { ref to, ref subject, ref body, .. }
            if to == "oi@exemplo.com" && subject == "Teste" && body == "Olá"
        ));

        assert!(matches!(
            parse_qr_content("MATMSG:TO:suporte@ex.com;SUB:Ajuda;BODY:Oi;;"),
            ParsedQrContent::Email { ref to, ref subject, .. }
            if to == "suporte@ex.com" && subject == "Ajuda"
        ));

        assert!(matches!(
            parse_qr_content("SMSTO:+5511988887777:Oi"),
            ParsedQrContent::Sms { ref number, ref message, .. }
            if number == "+5511988887777" && message == "Oi"
        ));

        assert!(matches!(
            parse_qr_content("geo:-23.550520,-46.633308?q=Praca%20da%20Se"),
            ParsedQrContent::Geo { ref lat, ref lon, ref label, .. }
            if lat == "-23.550520" && lon == "-46.633308" && label == "Praca da Se"
        ));

        assert!(matches!(
            parse_qr_content("BEGIN:VCARD\nVERSION:3.0\nFN:Maria\nEND:VCARD"),
            ParsedQrContent::Contact { .. }
        ));

        assert!(matches!(
            parse_qr_content("BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Reuniao\nEND:VEVENT\nEND:VCALENDAR"),
            ParsedQrContent::Event { .. }
        ));

        let pix = "00020126360014br.gov.bcb.pix0114+5511999998888520400005303986540510.005802BR5913Fulano de Tal6009Sao Paulo62070503***6304A468";
        assert!(matches!(
            parse_qr_content(pix),
            ParsedQrContent::Pix { merchant: Some(ref m), city: Some(ref c), amount: Some(ref a), .. }
            if m == "Fulano de Tal" && c == "Sao Paulo" && a == "10.00"
        ));

        assert!(matches!(
            parse_qr_content("otpauth://totp/GitHub:vluzrmos?secret=JBSWY3DPEHP3PKPX&issuer=GitHub"),
            ParsedQrContent::Totp { .. }
        ));
    }

    #[test]
    fn builds_wlan_xml_for_wifi_profiles() {
        let xml = build_wlan_profile_xml(&WifiConfig {
            ssid: "Cafe & WiFi".into(),
            password: "pass<123>".into(),
            auth_type: "WPA3".into(),
            hidden: true,
        });
        assert!(xml.contains("<authentication>WPA3SAE</authentication>"));
        assert!(xml.contains("<nonBroadcast>true</nonBroadcast>"));
        assert!(xml.contains("<keyMaterial>pass&lt;123&gt;</keyMaterial>"));
    }

    #[test]
    fn decodes_24bit_and_32bit_dib_and_roundtrips_qr() {
        let payload = "https://github.com/vluzrmos/qr-gen";
        let qr_gray = render_qr_gray(payload, 5, 4, false);
        let (w, h) = qr_gray.dimensions();

        // Build bottom-up 32-bit CF_DIB
        let mut dib = vec![0u8; 40 + (w as usize) * (h as usize) * 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        dib[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        let stride = (w as usize) * 4;
        for y in 0..h {
            let dst_y = (h - 1 - y) as usize;
            for x in 0..w {
                let v = qr_gray.get_pixel(x, y).0[0];
                let off = 40 + dst_y * stride + (x as usize) * 4;
                dib[off] = v;
                dib[off + 1] = v;
                dib[off + 2] = v;
                dib[off + 3] = 255;
            }
        }
        let decoded_img = decode_dib_to_gray(&dib).unwrap();
        assert_eq!(decode_qr_from_gray(&decoded_img).as_deref(), Some(payload));

        // Build top-down 24-bit DIB with row padding + BI_BITFIELDS 12-byte offset test (24-bit BI_RGB)
        let row24_stride = ((w as usize * 3) + 3) & !3;
        let mut dib24 = vec![0u8; 40 + row24_stride * (h as usize)];
        dib24[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib24[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        dib24[8..12].copy_from_slice(&(-(h as i32)).to_le_bytes());
        dib24[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib24[14..16].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..h {
            for x in 0..w {
                let v = qr_gray.get_pixel(x, y).0[0];
                let off = 40 + (y as usize) * row24_stride + (x as usize) * 3;
                dib24[off] = v;
                dib24[off + 1] = v;
                dib24[off + 2] = v;
            }
        }
        let decoded24 = decode_dib_to_gray(&dib24).unwrap();
        assert_eq!(decode_qr_from_gray(&decoded24).as_deref(), Some(payload));
    }
}
