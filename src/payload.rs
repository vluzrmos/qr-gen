use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QrKind {
    Url,
    Wifi,
    Contact,
    Text,
    Pix,
    WhatsApp,
    Email,
    Phone,
    Sms,
    Geo,
    Event,
    Totp,
}

impl QrKind {
    pub const ALL: [QrKind; 12] = [
        QrKind::Url,
        QrKind::Wifi,
        QrKind::Contact,
        QrKind::Text,
        QrKind::Pix,
        QrKind::WhatsApp,
        QrKind::Email,
        QrKind::Phone,
        QrKind::Sms,
        QrKind::Geo,
        QrKind::Event,
        QrKind::Totp,
    ];

    /// Default visible cards in the main gallery: URL, Wi-Fi, Contact, Text, PIX, WhatsApp (bits 0..=5).
    /// Email, Phone, SMS, Geo, Event, Totp (bits 6..=11) start grouped inside "Outros".
    pub const DEFAULT_MAIN_MASK: u32 = 0x003F;

    pub fn index(self) -> usize {
        match self {
            QrKind::Url => 0,
            QrKind::Wifi => 1,
            QrKind::Contact => 2,
            QrKind::Text => 3,
            QrKind::Pix => 4,
            QrKind::WhatsApp => 5,
            QrKind::Email => 6,
            QrKind::Phone => 7,
            QrKind::Sms => 8,
            QrKind::Geo => 9,
            QrKind::Event => 10,
            QrKind::Totp => 11,
        }
    }

    pub fn bit_mask(self) -> u32 {
        1u32 << (self.index() as u32)
    }

    pub fn is_in_main(self, mask: u32) -> bool {
        (mask & self.bit_mask()) != 0
    }

    pub fn title(self) -> &'static str {
        match self {
            QrKind::Url => "URL / Link",
            QrKind::Wifi => "Wi-Fi",
            QrKind::Contact => "Contato",
            QrKind::Text => "Texto",
            QrKind::Pix => "PIX",
            QrKind::WhatsApp => "WhatsApp",
            QrKind::Email => "E-mail",
            QrKind::Phone => "Telefone",
            QrKind::Sms => "SMS",
            QrKind::Geo => "Localização",
            QrKind::Event => "Evento",
            QrKind::Totp => "2FA / TOTP",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            QrKind::Url => "Site, página ou link direto",
            QrKind::Wifi => "Conectar à rede sem digitar senha",
            QrKind::Contact => "Cartão pessoal (vCard 3.0)",
            QrKind::Text => "Qualquer texto ou código livre",
            QrKind::Pix => "Cobrança estática (BR Code)",
            QrKind::WhatsApp => "Abrir conversa com mensagem",
            QrKind::Email => "Destinatário, assunto e corpo",
            QrKind::Phone => "Discagem rápida de número",
            QrKind::Sms => "Mensagem de texto pronta",
            QrKind::Geo => "Coordenadas no mapa (GPS)",
            QrKind::Event => "Compromisso para agenda",
            QrKind::Totp => "Token autenticador Base32",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            QrKind::Url => "HTTPS",
            QrKind::Wifi => "WIFI",
            QrKind::Contact => "VCARD",
            QrKind::Text => "TEXTO",
            QrKind::Pix => "BR CODE",
            QrKind::WhatsApp => "WA.ME",
            QrKind::Email => "MAILTO",
            QrKind::Phone => "TEL",
            QrKind::Sms => "SMSTO",
            QrKind::Geo => "GEO",
            QrKind::Event => "VEVENT",
            QrKind::Totp => "OTPAUTH",
        }
    }

    /// Accent color in `0xRRGGBB`.
    pub fn accent_rgb(self) -> (u8, u8, u8) {
        match self {
            QrKind::Url => (0x0E, 0xA5, 0xE9),      // sky-500
            QrKind::Wifi => (0x10, 0xB9, 0x81),     // emerald-500
            QrKind::Contact => (0x8B, 0x5C, 0xF6),  // violet-500
            QrKind::Text => (0xA8, 0x55, 0xF7),     // purple-500
            QrKind::Pix => (0x14, 0xB8, 0xA6),      // teal-500
            QrKind::WhatsApp => (0x22, 0xC5, 0x5E), // green-500
            QrKind::Email => (0x3B, 0x82, 0xF6),    // blue-500
            QrKind::Phone => (0x06, 0xB6, 0xD4),    // cyan-500
            QrKind::Sms => (0x63, 0x66, 0xF1),      // indigo-500
            QrKind::Geo => (0xF5, 0x9E, 0x0B),      // amber-500
            QrKind::Event => (0xEC, 0x48, 0x99),    // pink-500
            QrKind::Totp => (0xF9, 0x73, 0x16),     // orange-500
        }
    }

    pub fn default_file_stem(self) -> &'static str {
        match self {
            QrKind::Url => "qrcode-url",
            QrKind::Wifi => "qrcode-wifi",
            QrKind::Contact => "qrcode-contato",
            QrKind::Text => "qrcode-texto",
            QrKind::Pix => "qrcode-pix",
            QrKind::WhatsApp => "qrcode-whatsapp",
            QrKind::Email => "qrcode-email",
            QrKind::Phone => "qrcode-telefone",
            QrKind::Sms => "qrcode-sms",
            QrKind::Geo => "qrcode-localizacao",
            QrKind::Event => "qrcode-evento",
            QrKind::Totp => "qrcode-2fa",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardItem {
    Reader,
    Kind(QrKind),
    Others,
}

impl CardItem {
    pub fn id(self) -> u8 {
        match self {
            CardItem::Kind(k) => k.index() as u8,
            CardItem::Reader => 12,
            CardItem::Others => 13,
        }
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0..=11 => QrKind::ALL.get(id as usize).copied().map(CardItem::Kind),
            12 => Some(CardItem::Reader),
            13 => Some(CardItem::Others),
            _ => None,
        }
    }

    pub fn default_order() -> Vec<CardItem> {
        vec![
            CardItem::Reader,
            CardItem::Kind(QrKind::Url),
            CardItem::Kind(QrKind::Wifi),
            CardItem::Kind(QrKind::Contact),
            CardItem::Kind(QrKind::Text),
            CardItem::Kind(QrKind::Pix),
            CardItem::Kind(QrKind::WhatsApp),
            CardItem::Kind(QrKind::Email),
            CardItem::Kind(QrKind::Phone),
            CardItem::Kind(QrKind::Sms),
            CardItem::Kind(QrKind::Geo),
            CardItem::Kind(QrKind::Event),
            CardItem::Kind(QrKind::Totp),
            CardItem::Others,
        ]
    }

    pub fn is_in_main(self, mask: u32) -> bool {
        match self {
            CardItem::Reader | CardItem::Others => true,
            CardItem::Kind(k) => k.is_in_main(mask),
        }
    }

    pub fn normalize_order(raw_ids: &[u8]) -> Vec<CardItem> {
        let mut out = Vec::with_capacity(14);
        for &id in raw_ids {
            if let Some(item) = Self::from_id(id) {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
        for item in Self::default_order() {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out.retain(|&x| x != CardItem::Others);
        out.push(CardItem::Others);
        out
    }

    pub fn reorder_visible_item(
        order: &mut Vec<CardItem>,
        visible: &[CardItem],
        from_slot: usize,
        to_slot: usize,
    ) -> bool {
        if from_slot == to_slot || from_slot >= visible.len() || to_slot >= visible.len() {
            return false;
        }
        let from_item = visible[from_slot];
        let to_item = visible[to_slot];
        if from_item == CardItem::Others || to_item == CardItem::Others {
            return false;
        }
        let Some(from_idx) = order.iter().position(|&x| x == from_item) else {
            return false;
        };
        let Some(to_idx) = order.iter().position(|&x| x == to_item) else {
            return false;
        };
        let removed = order.remove(from_idx);
        order.insert(to_idx, removed);
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiAuth {
    Wpa,
    Wpa3,
    Wep,
    NoPass,
}

impl WifiAuth {
    pub const ALL: [WifiAuth; 4] = [WifiAuth::Wpa, WifiAuth::Wpa3, WifiAuth::Wep, WifiAuth::NoPass];

    pub fn label(self) -> &'static str {
        match self {
            WifiAuth::Wpa => "WPA/WPA2",
            WifiAuth::Wpa3 => "WPA3",
            WifiAuth::Wep => "WEP",
            WifiAuth::NoPass => "Aberta",
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            WifiAuth::Wpa => "WPA",
            WifiAuth::Wpa3 => "WPA3",
            WifiAuth::Wep => "WEP",
            WifiAuth::NoPass => "nopass",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadHint {
    Empty(&'static str),
    Invalid(String),
}

#[derive(Debug, Clone)]
pub struct FormData {
    // Url
    pub url: String,
    // Wifi
    pub wifi_ssid: String,
    pub wifi_password: String,
    pub wifi_auth: WifiAuth,
    pub wifi_hidden: bool,
    // Contact (vCard)
    pub contact_first: String,
    pub contact_last: String,
    pub contact_phone: String,
    pub contact_email: String,
    pub contact_org: String,
    pub contact_title: String,
    pub contact_url: String,
    // Text
    pub text: String,
    // Pix
    pub pix_key: String,
    pub pix_name: String,
    pub pix_city: String,
    pub pix_amount: String,
    pub pix_txid: String,
    pub pix_desc: String,
    // WhatsApp
    pub wa_phone: String,
    pub wa_message: String,
    // Email
    pub email_to: String,
    pub email_subject: String,
    pub email_body: String,
    // Phone
    pub phone_number: String,
    // Sms
    pub sms_number: String,
    pub sms_message: String,
    // Geo
    pub geo_lat: String,
    pub geo_lon: String,
    pub geo_label: String,
    // Event
    pub event_title: String,
    pub event_start: String,
    pub event_end: String,
    pub event_location: String,
    pub event_description: String,
    // Totp
    pub totp_issuer: String,
    pub totp_account: String,
    pub totp_secret: String,
    pub totp_digits: u8,
    pub totp_period: u32,
}

impl Default for FormData {
    fn default() -> Self {
        Self {
            url: String::new(),
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            wifi_auth: WifiAuth::Wpa,
            wifi_hidden: false,
            contact_first: String::new(),
            contact_last: String::new(),
            contact_phone: String::new(),
            contact_email: String::new(),
            contact_org: String::new(),
            contact_title: String::new(),
            contact_url: String::new(),
            text: String::new(),
            pix_key: String::new(),
            pix_name: String::new(),
            pix_city: String::new(),
            pix_amount: String::new(),
            pix_txid: "***".to_string(),
            pix_desc: String::new(),
            wa_phone: String::new(),
            wa_message: String::new(),
            email_to: String::new(),
            email_subject: String::new(),
            email_body: String::new(),
            phone_number: String::new(),
            sms_number: String::new(),
            sms_message: String::new(),
            geo_lat: String::new(),
            geo_lon: String::new(),
            geo_label: String::new(),
            event_title: String::new(),
            event_start: String::new(),
            event_end: String::new(),
            event_location: String::new(),
            event_description: String::new(),
            totp_issuer: String::new(),
            totp_account: String::new(),
            totp_secret: String::new(),
            totp_digits: 6,
            totp_period: 30,
        }
    }
}

impl FormData {
    pub fn clear_kind(&mut self, kind: QrKind) {
        match kind {
            QrKind::Url => self.url.clear(),
            QrKind::Wifi => {
                self.wifi_ssid.clear();
                self.wifi_password.clear();
                self.wifi_auth = WifiAuth::Wpa;
                self.wifi_hidden = false;
            }
            QrKind::Contact => {
                self.contact_first.clear();
                self.contact_last.clear();
                self.contact_phone.clear();
                self.contact_email.clear();
                self.contact_org.clear();
                self.contact_title.clear();
                self.contact_url.clear();
            }
            QrKind::Text => self.text.clear(),
            QrKind::Pix => {
                self.pix_key.clear();
                self.pix_name.clear();
                self.pix_city.clear();
                self.pix_amount.clear();
                self.pix_txid = "***".to_string();
                self.pix_desc.clear();
            }
            QrKind::WhatsApp => {
                self.wa_phone.clear();
                self.wa_message.clear();
            }
            QrKind::Email => {
                self.email_to.clear();
                self.email_subject.clear();
                self.email_body.clear();
            }
            QrKind::Phone => self.phone_number.clear(),
            QrKind::Sms => {
                self.sms_number.clear();
                self.sms_message.clear();
            }
            QrKind::Geo => {
                self.geo_lat.clear();
                self.geo_lon.clear();
                self.geo_label.clear();
            }
            QrKind::Event => {
                self.event_title.clear();
                self.event_start.clear();
                self.event_end.clear();
                self.event_location.clear();
                self.event_description.clear();
            }
            QrKind::Totp => {
                self.totp_issuer.clear();
                self.totp_account.clear();
                self.totp_secret.clear();
                self.totp_digits = 6;
                self.totp_period = 30;
            }
        }
    }

    pub fn build_payload(&self, kind: QrKind) -> Result<String, PayloadHint> {
        match kind {
            QrKind::Url => build_url(&self.url),
            QrKind::Wifi => build_wifi(
                &self.wifi_ssid,
                &self.wifi_password,
                self.wifi_auth,
                self.wifi_hidden,
            ),
            QrKind::Contact => build_vcard(self),
            QrKind::Text => {
                if self.text.trim().is_empty() {
                    Err(PayloadHint::Empty(
                        "Digite qualquer texto para gerar o QR Code.",
                    ))
                } else {
                    Ok(self.text.clone())
                }
            }
            QrKind::Pix => build_pix(
                &self.pix_key,
                &self.pix_name,
                &self.pix_city,
                &self.pix_amount,
                &self.pix_txid,
                &self.pix_desc,
            ),
            QrKind::WhatsApp => build_whatsapp(&self.wa_phone, &self.wa_message),
            QrKind::Email => build_email(&self.email_to, &self.email_subject, &self.email_body),
            QrKind::Phone => build_phone(&self.phone_number),
            QrKind::Sms => build_sms(&self.sms_number, &self.sms_message),
            QrKind::Geo => build_geo(&self.geo_lat, &self.geo_lon, &self.geo_label),
            QrKind::Event => build_event(
                &self.event_title,
                &self.event_start,
                &self.event_end,
                &self.event_location,
                &self.event_description,
            ),
            QrKind::Totp => build_totp(
                &self.totp_issuer,
                &self.totp_account,
                &self.totp_secret,
                self.totp_digits,
                self.totp_period,
            ),
        }
    }
}

fn build_url(raw: &str) -> Result<String, PayloadHint> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PayloadHint::Empty(
            "Informe o endereço do site (ex: https://exemplo.com).",
        ));
    }
    if trimmed.contains(char::is_whitespace) {
        return Err(PayloadHint::Invalid(
            "A URL não pode conter espaços em branco.".into(),
        ));
    }
    if trimmed.contains("://") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("https://{trimmed}"))
    }
}

fn escape_wifi_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | ';' | ',' | '"' | ':') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn build_wifi(
    ssid: &str,
    password: &str,
    auth: WifiAuth,
    hidden: bool,
) -> Result<String, PayloadHint> {
    if ssid.trim().is_empty() {
        return Err(PayloadHint::Empty("Informe o nome da rede Wi-Fi (SSID)."));
    }
    if auth != WifiAuth::NoPass && password.is_empty() {
        return Err(PayloadHint::Empty(
            "Informe a senha da rede ou selecione \"Aberta\".",
        ));
    }
    let ssid_esc = escape_wifi_field(ssid.trim());
    let mut out = format!("WIFI:T:{};S:{};", auth.token(), ssid_esc);
    if auth != WifiAuth::NoPass {
        out.push_str(&format!("P:{};", escape_wifi_field(password)));
    }
    if hidden {
        out.push_str("H:true;");
    }
    out.push(';');
    Ok(out)
}

fn escape_vcard_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {}
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_vcard(form: &FormData) -> Result<String, PayloadHint> {
    let first = form.contact_first.trim();
    let last = form.contact_last.trim();
    let phone = form.contact_phone.trim();
    let email = form.contact_email.trim();
    let org = form.contact_org.trim();
    let title = form.contact_title.trim();
    let url = form.contact_url.trim();

    if first.is_empty() && last.is_empty() && org.is_empty() {
        return Err(PayloadHint::Empty(
            "Preencha ao menos o nome ou a empresa do contato.",
        ));
    }

    let full_name = match (first.is_empty(), last.is_empty()) {
        (false, false) => format!("{first} {last}"),
        (false, true) => first.to_string(),
        (true, false) => last.to_string(),
        (true, true) => org.to_string(),
    };

    let mut out = String::new();
    let _ = writeln!(out, "BEGIN:VCARD");
    let _ = writeln!(out, "VERSION:3.0");
    let _ = writeln!(
        out,
        "N:{};{};;;",
        escape_vcard_value(last),
        escape_vcard_value(first)
    );
    let _ = writeln!(out, "FN:{}", escape_vcard_value(&full_name));
    if !org.is_empty() {
        let _ = writeln!(out, "ORG:{}", escape_vcard_value(org));
    }
    if !title.is_empty() {
        let _ = writeln!(out, "TITLE:{}", escape_vcard_value(title));
    }
    if !phone.is_empty() {
        let _ = writeln!(out, "TEL;TYPE=CELL:{}", phone);
    }
    if !email.is_empty() {
        let _ = writeln!(out, "EMAIL:{}", email);
    }
    if !url.is_empty() {
        let full_url = if url.contains("://") {
            url.to_string()
        } else {
            format!("https://{url}")
        };
        let _ = writeln!(out, "URL:{}", full_url);
    }
    out.push_str("END:VCARD");
    Ok(out)
}

/// EMV TLV lengths are two decimal digits, so no value may exceed 99 bytes.
const EMV_MAX_VALUE_LEN: usize = 99;
/// Two-digit id + two-digit length.
const EMV_TLV_HEADER_LEN: usize = 4;
const PIX_MAX_CENTS: u64 = 999_999_999;

fn emv_tlv(id: &str, value: &str) -> String {
    format!("{id}{:02}{value}", value.len())
}

pub fn strip_accents_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'ç' => 'c',
            'Ç' => 'C',
            'ñ' => 'n',
            'Ñ' => 'N',
            c if c.is_ascii() && !c.is_ascii_control() => c,
            _ => continue,
        };
        out.push(mapped);
    }
    out
}

pub fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Parses a Brazilian currency amount into cents, without going through floating point.
///
/// `,` is always the decimal separator and `.` groups thousands (`1.234,56`, `1.000`). A single
/// `.` followed by up to two digits is also accepted as decimal (`25.50`). Anything else is
/// ambiguous and returns `None` instead of guessing the amount to charge.
fn parse_brl_cents(raw: &str) -> Option<u64> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let number = compact.strip_prefix("R$").unwrap_or(&compact);

    let (int_part, dec_part) = if let Some(parts) = number.split_once(',') {
        parts
    } else {
        match number.split_once('.') {
            Some((int, dec)) if dec.len() <= 2 => (int, dec),
            _ => (number, ""),
        }
    };

    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if dec_part.len() > 2 || !all_digits(dec_part) || (int_part.is_empty() && dec_part.is_empty()) {
        return None;
    }

    let mut groups = int_part.split('.');
    let first = groups.next()?;
    let mut int_digits = first.to_string();
    if !all_digits(first) {
        return None;
    }
    if int_part.contains('.') {
        if !(1..=3).contains(&first.len()) || first.starts_with('0') {
            return None;
        }
        for group in groups {
            if group.len() != 3 || !all_digits(group) {
                return None;
            }
            int_digits.push_str(group);
        }
    }

    let reais: u64 = if int_digits.is_empty() {
        0
    } else {
        int_digits.parse().ok()?
    };
    let cents: u64 = format!("{dec_part:0<2}").parse().ok()?;
    reais.checked_mul(100)?.checked_add(cents)
}

fn build_pix(
    key: &str,
    name: &str,
    city: &str,
    amount: &str,
    txid: &str,
    desc: &str,
) -> Result<String, PayloadHint> {
    let key_clean = key.trim();
    if key_clean.is_empty() {
        return Err(PayloadHint::Empty(
            "Informe a chave PIX (CPF/CNPJ, e-mail, celular ou aleatória).",
        ));
    }

    let name_clean = strip_accents_ascii(name.trim());
    let name_clean: String = name_clean.chars().take(25).collect();
    if name_clean.is_empty() {
        return Err(PayloadHint::Empty("Informe o nome do recebedor do PIX."));
    }

    let city_clean = strip_accents_ascii(city.trim());
    let city_clean: String = city_clean.chars().take(15).collect();
    if city_clean.is_empty() {
        return Err(PayloadHint::Empty("Informe a cidade do recebedor."));
    }

    let amount_str = if amount.trim().is_empty() {
        None
    } else {
        let cents = parse_brl_cents(amount).ok_or_else(|| {
            PayloadHint::Invalid(
                "Valor do PIX inválido. Use o formato 1.234,56 (ex: 25,50).".into(),
            )
        })?;
        if cents == 0 {
            return Err(PayloadHint::Invalid(
                "Valor do PIX deve ser maior que zero.".into(),
            ));
        }
        if cents > PIX_MAX_CENTS {
            return Err(PayloadHint::Invalid(
                "Valor do PIX acima do máximo suportado (R$ 9.999.999,99).".into(),
            ));
        }
        Some(format!("{}.{:02}", cents / 100, cents % 100))
    };

    let txid_raw = txid.trim();
    let txid_clean: String = if txid_raw.is_empty() {
        "***".to_string()
    } else {
        let filtered: String = strip_accents_ascii(txid_raw)
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '*')
            .take(25)
            .collect();
        if filtered.is_empty() {
            "***".to_string()
        } else {
            filtered
        }
    };

    let mut mai = emv_tlv("00", "br.gov.bcb.pix");
    // Field 26 holds GUI + key + description and its length is encoded in two digits.
    let key_room = EMV_MAX_VALUE_LEN - mai.len() - EMV_TLV_HEADER_LEN;
    if key_clean.len() > key_room {
        return Err(PayloadHint::Invalid(format!(
            "Chave PIX muito longa (máximo de {key_room} caracteres)."
        )));
    }
    mai.push_str(&emv_tlv("01", key_clean));
    let desc_clean: String = strip_accents_ascii(desc.trim()).chars().take(50).collect();
    if !desc_clean.is_empty() {
        let desc_room = EMV_MAX_VALUE_LEN.saturating_sub(mai.len() + EMV_TLV_HEADER_LEN);
        if desc_clean.len() > desc_room {
            return Err(PayloadHint::Invalid(if desc_room == 0 {
                "Esta chave PIX não deixa espaço para descrição. Remova a descrição.".into()
            } else {
                format!("Descrição muito longa para esta chave PIX (máximo de {desc_room} caracteres).")
            }));
        }
        mai.push_str(&emv_tlv("02", &desc_clean));
    }

    let mut payload = String::new();
    payload.push_str(&emv_tlv("00", "01"));
    payload.push_str(&emv_tlv("26", &mai));
    payload.push_str(&emv_tlv("52", "0000"));
    payload.push_str(&emv_tlv("53", "986"));
    if let Some(amt) = amount_str {
        payload.push_str(&emv_tlv("54", &amt));
    }
    payload.push_str(&emv_tlv("58", "BR"));
    payload.push_str(&emv_tlv("59", &name_clean));
    payload.push_str(&emv_tlv("60", &city_clean));
    let add_data = emv_tlv("05", &txid_clean);
    payload.push_str(&emv_tlv("62", &add_data));
    payload.push_str("6304");

    let crc = crc16_ccitt(payload.as_bytes());
    let _ = write!(payload, "{crc:04X}");
    Ok(payload)
}

pub fn percent_encode_utf8(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn build_whatsapp(phone: &str, message: &str) -> Result<String, PayloadHint> {
    if phone.trim().is_empty() {
        return Err(PayloadHint::Empty(
            "Informe o número com DDI e DDD (ex: +55 11 99999-8888).",
        ));
    }
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 {
        return Err(PayloadHint::Invalid(
            "Número do WhatsApp muito curto. Inclua DDI + DDD (ex: 5511999998888).".into(),
        ));
    }
    let msg = message.trim();
    if msg.is_empty() {
        Ok(format!("https://wa.me/{digits}"))
    } else {
        Ok(format!(
            "https://wa.me/{digits}?text={}",
            percent_encode_utf8(msg)
        ))
    }
}

fn build_email(to: &str, subject: &str, body: &str) -> Result<String, PayloadHint> {
    let to_clean = to.trim();
    if to_clean.is_empty() {
        return Err(PayloadHint::Empty("Informe o endereço de e-mail."));
    }
    if !to_clean.contains('@') || to_clean.contains(char::is_whitespace) {
        return Err(PayloadHint::Invalid(
            "E-mail inválido. Verifique o endereço informado.".into(),
        ));
    }
    let mut params = Vec::new();
    if !subject.trim().is_empty() {
        params.push(format!("subject={}", percent_encode_utf8(subject.trim())));
    }
    if !body.trim().is_empty() {
        params.push(format!("body={}", percent_encode_utf8(body.trim())));
    }
    if params.is_empty() {
        Ok(format!("mailto:{to_clean}"))
    } else {
        Ok(format!("mailto:{to_clean}?{}", params.join("&")))
    }
}

fn clean_tel_number(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    for (i, ch) in trimmed.chars().enumerate() {
        if (i == 0 && ch == '+') || ch.is_ascii_digit() {
            out.push(ch);
        }
    }
    out
}

fn build_phone(phone: &str) -> Result<String, PayloadHint> {
    if phone.trim().is_empty() {
        return Err(PayloadHint::Empty("Informe o número de telefone."));
    }
    let cleaned = clean_tel_number(phone);
    if cleaned.trim_start_matches('+').len() < 3 {
        return Err(PayloadHint::Invalid(
            "Número de telefone inválido. Digite ao menos 3 dígitos.".into(),
        ));
    }
    Ok(format!("tel:{cleaned}"))
}

fn build_sms(phone: &str, message: &str) -> Result<String, PayloadHint> {
    if phone.trim().is_empty() {
        return Err(PayloadHint::Empty("Informe o número de destino do SMS."));
    }
    let cleaned = clean_tel_number(phone);
    if cleaned.trim_start_matches('+').len() < 3 {
        return Err(PayloadHint::Invalid("Número de destino inválido.".into()));
    }
    Ok(format!("SMSTO:{cleaned}:{}", message.trim()))
}

fn build_geo(lat_raw: &str, lon_raw: &str, label: &str) -> Result<String, PayloadHint> {
    if lat_raw.trim().is_empty() || lon_raw.trim().is_empty() {
        return Err(PayloadHint::Empty(
            "Informe a latitude e a longitude (ex: -23.550520 e -46.633308).",
        ));
    }
    let lat: f64 = lat_raw
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| PayloadHint::Invalid("Latitude inválida. Use número decimal.".into()))?;
    let lon: f64 = lon_raw
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| PayloadHint::Invalid("Longitude inválida. Use número decimal.".into()))?;

    if !(-90.0..=90.0).contains(&lat) {
        return Err(PayloadHint::Invalid(
            "Latitude deve estar entre -90 e +90.".into(),
        ));
    }
    if !(-180.0..=180.0).contains(&lon) {
        return Err(PayloadHint::Invalid(
            "Longitude deve estar entre -180 e +180.".into(),
        ));
    }

    let lbl = label.trim();
    if lbl.is_empty() {
        Ok(format!("geo:{lat:.6},{lon:.6}"))
    } else {
        Ok(format!(
            "geo:{lat:.6},{lon:.6}?q={}",
            percent_encode_utf8(lbl)
        ))
    }
}

/// Parses `DD/MM/AAAA HH:MM`, `AAAA-MM-DD HH:MM`, or `YYYYMMDDTHHMMSS` into `YYYYMMDDTHHMM00`.
fn parse_event_datetime(raw: &str) -> Result<String, PayloadHint> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(PayloadHint::Empty(
            "Informe data e hora (ex: 10/12/2026 14:00).",
        ));
    }

    // Already ISO basic YYYYMMDDTHHMMSS[Z]
    if s.len() >= 15 && s.as_bytes()[8] == b'T' {
        let date_ok = s[..8].bytes().all(|b| b.is_ascii_digit());
        let time_ok = s[9..15].bytes().all(|b| b.is_ascii_digit());
        if date_ok && time_ok {
            return Ok(s.to_string());
        }
    }

    let mut parts = s.split(|c: char| c.is_whitespace() || c == 'T');
    let date_part = parts.next().unwrap_or("");
    let time_part = parts.next().unwrap_or("09:00");

    let (y, m, d) = if date_part.contains('/') {
        let segs: Vec<&str> = date_part.split('/').collect();
        if segs.len() != 3 {
            return Err(PayloadHint::Invalid(
                "Data inválida. Use DD/MM/AAAA HH:MM ou AAAA-MM-DD HH:MM.".into(),
            ));
        }
        (
            segs[2].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Ano inválido na data do evento.".into())
            })?,
            segs[1].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Mês inválido na data do evento.".into())
            })?,
            segs[0].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Dia inválido na data do evento.".into())
            })?,
        )
    } else if date_part.contains('-') {
        let segs: Vec<&str> = date_part.split('-').collect();
        if segs.len() != 3 {
            return Err(PayloadHint::Invalid(
                "Data inválida. Use DD/MM/AAAA HH:MM ou AAAA-MM-DD HH:MM.".into(),
            ));
        }
        (
            segs[0].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Ano inválido na data do evento.".into())
            })?,
            segs[1].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Mês inválido na data do evento.".into())
            })?,
            segs[2].parse::<u32>().map_err(|_| {
                PayloadHint::Invalid("Dia inválido na data do evento.".into())
            })?,
        )
    } else {
        return Err(PayloadHint::Invalid(
            "Formato de data inválido. Use DD/MM/AAAA HH:MM (ex: 10/12/2026 14:00).".into(),
        ));
    };

    if !(1900..=2999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(PayloadHint::Invalid("Data fora do intervalo válido.".into()));
    }

    let t_segs: Vec<&str> = time_part.split(':').collect();
    let hh = t_segs
        .first()
        .and_then(|v| v.parse::<u32>().ok())
        .ok_or_else(|| PayloadHint::Invalid("Hora inválida. Use HH:MM.".into()))?;
    let mm = t_segs
        .get(1)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if hh > 23 || mm > 59 {
        return Err(PayloadHint::Invalid("Hora deve ser entre 00:00 e 23:59.".into()));
    }

    Ok(format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}00"))
}

fn escape_ics(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n")
}

fn build_event(
    title: &str,
    start_raw: &str,
    end_raw: &str,
    location: &str,
    description: &str,
) -> Result<String, PayloadHint> {
    let title_clean = title.trim();
    if title_clean.is_empty() {
        return Err(PayloadHint::Empty("Informe o título do evento."));
    }
    let dtstart = parse_event_datetime(start_raw)?;
    let dtend = if end_raw.trim().is_empty() {
        dtstart.clone()
    } else {
        parse_event_datetime(end_raw)?
    };

    let mut out = String::new();
    let _ = writeln!(out, "BEGIN:VCALENDAR");
    let _ = writeln!(out, "VERSION:2.0");
    let _ = writeln!(out, "BEGIN:VEVENT");
    let _ = writeln!(out, "SUMMARY:{}", escape_ics(title_clean));
    let _ = writeln!(out, "DTSTART:{dtstart}");
    let _ = writeln!(out, "DTEND:{dtend}");
    if !location.trim().is_empty() {
        let _ = writeln!(out, "LOCATION:{}", escape_ics(location.trim()));
    }
    if !description.trim().is_empty() {
        let _ = writeln!(out, "DESCRIPTION:{}", escape_ics(description.trim()));
    }
    let _ = writeln!(out, "END:VEVENT");
    out.push_str("END:VCALENDAR");
    Ok(out)
}

fn build_totp(
    issuer: &str,
    account: &str,
    secret_raw: &str,
    digits: u8,
    period: u32,
) -> Result<String, PayloadHint> {
    let account_clean = account.trim();
    let secret_clean: String = secret_raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();

    if account_clean.is_empty() || secret_clean.is_empty() {
        return Err(PayloadHint::Empty(
            "Informe a conta e a chave secreta Base32.",
        ));
    }

    let valid_b32 = secret_clean
        .bytes()
        .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7' | b'='));
    if !valid_b32 || secret_clean.trim_end_matches('=').len() < 8 {
        return Err(PayloadHint::Invalid(
            "Segredo Base32 inválido (use apenas letras A-Z e dígitos 2-7, mínimo 8 caracteres)."
                .into(),
        ));
    }

    let issuer_clean = issuer.trim();
    let label = if issuer_clean.is_empty() {
        percent_encode_utf8(account_clean)
    } else {
        format!(
            "{}:{}",
            percent_encode_utf8(issuer_clean),
            percent_encode_utf8(account_clean)
        )
    };

    let mut url = format!("otpauth://totp/{label}?secret={secret_clean}");
    if !issuer_clean.is_empty() {
        let _ = write!(url, "&issuer={}", percent_encode_utf8(issuer_clean));
    }
    let _ = write!(url, "&algorithm=SHA1&digits={digits}&period={period}");
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_url_with_and_without_scheme() {
        let mut f = FormData::default();
        f.url = "github.com/vluzrmos/qr-gen".into();
        assert_eq!(
            f.build_payload(QrKind::Url).unwrap(),
            "https://github.com/vluzrmos/qr-gen"
        );

        f.url = "http://localhost:3000/test".into();
        assert_eq!(
            f.build_payload(QrKind::Url).unwrap(),
            "http://localhost:3000/test"
        );

        f.url = "site com espaco.com".into();
        assert!(matches!(
            f.build_payload(QrKind::Url),
            Err(PayloadHint::Invalid(_))
        ));
    }

    #[test]
    fn builds_wifi_with_special_char_escapes() {
        let mut f = FormData::default();
        f.wifi_ssid = "Minha;Rede:5G".into();
        f.wifi_password = r#"s3nha\123"!"#.into();
        f.wifi_auth = WifiAuth::Wpa3;
        f.wifi_hidden = true;

        assert_eq!(
            f.build_payload(QrKind::Wifi).unwrap(),
            r#"WIFI:T:WPA3;S:Minha\;Rede\:5G;P:s3nha\\123\"!;H:true;;"#
        );

        f.wifi_auth = WifiAuth::NoPass;
        f.wifi_password.clear();
        f.wifi_hidden = false;
        assert_eq!(
            f.build_payload(QrKind::Wifi).unwrap(),
            r"WIFI:T:nopass;S:Minha\;Rede\:5G;;"
        );
    }

    #[test]
    fn builds_pix_with_exact_emvco_crc16_vector() {
        assert_eq!(crc16_ccitt(b"123456789"), 0x29B1);

        let mut f = FormData::default();
        f.pix_key = "+5511999998888".into();
        f.pix_name = "Fulano de Tal".into();
        f.pix_city = "São Paulo".into();
        f.pix_amount = "10,00".into();
        f.pix_txid = "***".into();

        assert_eq!(
            f.build_payload(QrKind::Pix).unwrap(),
            "00020126360014br.gov.bcb.pix0114+5511999998888520400005303986540510.005802BR5913Fulano de Tal6009Sao Paulo62070503***6304A468"
        );
    }

    #[test]
    fn parses_pix_amounts_in_brazilian_format() {
        for (raw, cents) in [
            ("10,00", 1_000),
            ("25.50", 2_550),
            ("25,5", 2_550),
            ("1000", 100_000),
            ("1.000", 100_000),
            ("1.234,56", 123_456),
            ("R$ 1.234.567,89", 123_456_789),
            (",50", 50),
            ("10,", 1_000),
            ("0,29", 29),
        ] {
            assert_eq!(parse_brl_cents(raw), Some(cents), "{raw}");
        }
        for raw in [
            "", ",", ".", "abc", "-5,00", "1e3", "1,000", "1,234.56", "1.23,45", "0.500",
            "12.34.567", "1000.000", "1,2,3", "99999999999999999999",
        ] {
            assert_eq!(parse_brl_cents(raw), None, "{raw}");
        }
    }

    #[test]
    fn pix_description_never_overflows_merchant_account_field() {
        let uuid = "123e4567-e89b-12d3-a456-426614174000";
        let build = |key: &str, desc: &str| build_pix(key, "Fulano", "Recife", "1.000", "", desc);

        let payload = build(uuid, &"x".repeat(37)).unwrap();
        assert!(payload.starts_with("0002012699"));
        assert!(matches!(
            crate::qr_read::parse_qr_content(&payload),
            crate::qr_read::ParsedQrContent::Pix { amount: Some(ref a), .. } if a == "1000.00"
        ));

        assert!(matches!(
            build(uuid, &"x".repeat(38)),
            Err(PayloadHint::Invalid(ref m)) if m.contains("37")
        ));
        assert!(build(&"k".repeat(77), "").is_ok());
        assert!(matches!(build(&"k".repeat(77), "x"), Err(PayloadHint::Invalid(_))));
        assert!(matches!(build(&"k".repeat(78), ""), Err(PayloadHint::Invalid(_))));
    }

    #[test]
    fn validates_empty_and_invalid_inputs_across_kinds() {
        let mut f = FormData::default();
        for kind in QrKind::ALL {
            assert!(matches!(f.build_payload(kind), Err(PayloadHint::Empty(_))));
        }

        f.email_to = "invalido-sem-arroba".into();
        assert!(matches!(f.build_payload(QrKind::Email), Err(PayloadHint::Invalid(_))));

        f.geo_lat = "120.0".into();
        f.geo_lon = "-46.6".into();
        assert!(matches!(f.build_payload(QrKind::Geo), Err(PayloadHint::Invalid(_))));

        f.totp_account = "user".into();
        f.totp_secret = "123!".into();
        assert!(matches!(f.build_payload(QrKind::Totp), Err(PayloadHint::Invalid(_))));

        f.pix_key = "chave@pix.com".into();
        f.pix_name = "Nome".into();
        f.pix_city = "Cidade".into();
        f.pix_amount = "-5.00".into();
        assert!(matches!(f.build_payload(QrKind::Pix), Err(PayloadHint::Invalid(_))));
    }

    #[test]
    fn builds_vcard_whatsapp_email_phone_sms_geo_event_totp() {
        let mut f = FormData::default();
        f.contact_first = "João".into();
        f.contact_last = "Silva".into();
        f.contact_phone = "+5511912345678".into();
        f.contact_email = "joao@exemplo.com".into();
        let vc = f.build_payload(QrKind::Contact).unwrap();
        assert!(vc.starts_with("BEGIN:VCARD\nVERSION:3.0\n"));
        assert!(vc.contains("FN:João Silva"));
        assert!(vc.ends_with("END:VCARD"));

        f.wa_phone = "+55 (11) 99999-8888".into();
        f.wa_message = "Olá, tudo bem?".into();
        assert_eq!(
            f.build_payload(QrKind::WhatsApp).unwrap(),
            "https://wa.me/5511999998888?text=Ol%C3%A1%2C%20tudo%20bem%3F"
        );

        f.email_to = "contato@exemplo.com".into();
        f.email_subject = "Orçamento".into();
        f.email_body = "Oi".into();
        assert_eq!(
            f.build_payload(QrKind::Email).unwrap(),
            "mailto:contato@exemplo.com?subject=Or%C3%A7amento&body=Oi"
        );

        f.phone_number = "+55 (11) 98888-7777".into();
        assert_eq!(
            f.build_payload(QrKind::Phone).unwrap(),
            "tel:+5511988887777"
        );

        f.sms_number = "+5511988887777".into();
        f.sms_message = "Teste SMS".into();
        assert_eq!(
            f.build_payload(QrKind::Sms).unwrap(),
            "SMSTO:+5511988887777:Teste SMS"
        );

        f.geo_lat = "-23,550520".into();
        f.geo_lon = "-46,633308".into();
        f.geo_label = "Praça da Sé".into();
        assert_eq!(
            f.build_payload(QrKind::Geo).unwrap(),
            "geo:-23.550520,-46.633308?q=Pra%C3%A7a%20da%20S%C3%A9"
        );

        f.event_title = "Reunião".into();
        f.event_start = "10/12/2026 14:00".into();
        f.event_end = "10/12/2026 15:30".into();
        f.event_location = "Sala 3".into();
        let ev = f.build_payload(QrKind::Event).unwrap();
        assert!(ev.contains("DTSTART:20261210T140000"));
        assert!(ev.contains("DTEND:20261210T153000"));
        assert!(ev.contains("LOCATION:Sala 3"));

        f.totp_issuer = "GitHub".into();
        f.totp_account = "vluzrmos".into();
        f.totp_secret = "jbsw y3dp ehp3 pkpx".into();
        assert_eq!(
            f.build_payload(QrKind::Totp).unwrap(),
            "otpauth://totp/GitHub:vluzrmos?secret=JBSWY3DPEHP3PKPX&issuer=GitHub&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn groups_and_reorders_cards_deterministically() {
        let mask = QrKind::DEFAULT_MAIN_MASK;
        let order = CardItem::default_order();
        assert_eq!(order.len(), 14);

        let main_cards: Vec<CardItem> = order
            .iter()
            .copied()
            .filter(|c| c.is_in_main(mask))
            .collect();
        let other_cards: Vec<QrKind> = order
            .iter()
            .filter_map(|c| match c {
                CardItem::Kind(k) if !k.is_in_main(mask) => Some(*k),
                _ => None,
            })
            .collect();

        assert_eq!(main_cards.len(), 8); // Reader + 6 default kinds + Others
        assert_eq!(main_cards[0], CardItem::Reader);
        assert_eq!(main_cards[7], CardItem::Others);
        assert_eq!(order.last().copied(), Some(CardItem::Others));
        assert_eq!(other_cards.len(), 6);
        assert_eq!(
            other_cards,
            vec![
                QrKind::Email,
                QrKind::Phone,
                QrKind::Sms,
                QrKind::Geo,
                QrKind::Event,
                QrKind::Totp
            ]
        );

        // Show Email on main and hide WhatsApp into Others: Others stays at the end
        let next_mask = (mask | QrKind::Email.bit_mask()) & !QrKind::WhatsApp.bit_mask();
        assert!(QrKind::Email.is_in_main(next_mask));
        assert!(!QrKind::WhatsApp.is_in_main(next_mask));
        let next_main: Vec<CardItem> = order
            .iter()
            .copied()
            .filter(|c| c.is_in_main(next_mask))
            .collect();
        assert_eq!(next_main.last().copied(), Some(CardItem::Others));

        // Normalize handles duplicates, unknown IDs, missing items, and forces Others to end
        let normalized = CardItem::normalize_order(&[13, 99, 1, 1, 12]);
        assert_eq!(normalized.len(), 14);
        assert_eq!(normalized[0], CardItem::Kind(QrKind::Wifi));
        assert_eq!(normalized[1], CardItem::Reader);
        assert_eq!(normalized.last().copied(), Some(CardItem::Others));

        // Drag reorder on visible slice preserves full 14-item list and blocks Others
        let mut reordered = CardItem::default_order();
        let vis: Vec<CardItem> = reordered
            .iter()
            .copied()
            .filter(|c| c.is_in_main(mask))
            .collect();
        assert!(!CardItem::reorder_visible_item(&mut reordered, &vis, 7, 1));
        assert!(!CardItem::reorder_visible_item(&mut reordered, &vis, 1, 7));
        assert!(CardItem::reorder_visible_item(&mut reordered, &vis, 1, 5));
        assert_eq!(reordered.len(), 14);
        assert_eq!(reordered.last().copied(), Some(CardItem::Others));
        let vis_after: Vec<CardItem> = reordered
            .iter()
            .copied()
            .filter(|c| c.is_in_main(mask))
            .collect();
        assert_eq!(vis_after[5], CardItem::Kind(QrKind::Url));
        assert_eq!(vis_after.last().copied(), Some(CardItem::Others));
    }
}
