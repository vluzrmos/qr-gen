//! Layout and drawing of the main window. Every rectangle is in DIPs.

use super::*;
use crate::fluent::{
    Align, BODY, BODY_STRONG, BUTTON_GAP, BUTTON_HEIGHT, ButtonStyle, CAPTION, CARD_RADIUS,
    COMPACT_HEIGHT, CONTROL_RADIUS, Color, MONO, PAD, Painter, Surface, TITLE, fade, from_rgb,
    glyph, rgba, segments,
};

const HEADER_TOP: f32 = 14.0;
const BODY_TOP: f32 = 72.0;
const BODY_BOTTOM: f32 = 20.0;
const CARD_GAP: f32 = 12.0;
const COLUMN_GAP: f32 = 16.0;
const CARD_PAD: f32 = 16.0;

const GRID_TOP: f32 = 78.0;
const GRID_COLUMNS: usize = 4;
const GRID_CARD_HEIGHT: f32 = 142.0;

const OPTION_ROW: f32 = 46.0;
const EXPORT_HEIGHT: f32 = 94.0;
const READER_ROW: f32 = 66.0;
const LABEL_HEIGHT: f32 = 20.0;
const FIELD_PITCH: (f32, f32) = (56.0, 70.0);
const MIN_MULTILINE_HEIGHT: f32 = 76.0;
const EDIT_PAD: f32 = 11.0;

const MARGINS: [u32; 3] = [2, 4, 6];
const TOTP_DIGITS: [(u8, &str); 2] = [(6, "6"), (8, "8")];
const TOTP_PERIODS: [(u32, &str); 2] = [(30, "30 s"), (60, "60 s")];

/// Exports that need a QR Code to work on.
const EXPORTS: [HitId; 6] = [
    HitId::CopyPayload,
    HitId::ExportSvg,
    HitId::ExportPng,
    HitId::ExportJpg,
    HitId::ExportCopyImage,
    HitId::CopySvgCode,
];

struct EditorCards {
    form: RectF,
    options: RectF,
    preview: RectF,
    export: RectF,
}

/// Splits the area under the header in two columns, the left one with `share` of the width.
fn columns(w: f32, h: f32, share: f32) -> (RectF, RectF) {
    let bottom = h - BODY_BOTTOM;
    let left_w = (w - PAD * 2.0 - COLUMN_GAP) * share;
    let split = PAD + left_w;
    (
        RectF::new(PAD, BODY_TOP, split, bottom),
        RectF::new(split + COLUMN_GAP, BODY_TOP, w - PAD, bottom),
    )
}

fn editor_cards(w: f32, h: f32) -> EditorCards {
    let (left, right) = columns(w, h, 0.49);
    let options_top = left.bottom - OPTION_ROW * 3.0;
    let export_top = right.bottom - EXPORT_HEIGHT;
    EditorCards {
        form: RectF::new(left.left, left.top, left.right, options_top - CARD_GAP),
        options: RectF::new(left.left, options_top, left.right, left.bottom),
        preview: RectF::new(right.left, right.top, right.right, export_top - CARD_GAP),
        export: RectF::new(right.left, export_top, right.right, right.bottom),
    }
}

fn reader_cards(w: f32, h: f32) -> (RectF, RectF) {
    columns(w, h, 0.445)
}

/// Content area of the reader card, under its header.
fn reader_content(card: RectF) -> RectF {
    let inner = card.inset(CARD_PAD, CARD_PAD);
    RectF::new(inner.left, inner.top + 52.0, inner.right, inner.bottom)
}

fn reader_text_frame(card: RectF) -> RectF {
    let content = reader_content(card);
    RectF::new(
        content.left,
        content.top,
        content.right,
        content.bottom - BUTTON_HEIGHT - 14.0,
    )
}

/// Live image and the row of buttons under it.
fn camera_areas(card: RectF) -> (RectF, RectF) {
    let content = reader_content(card);
    let row_top = content.bottom - 16.0 - 12.0 - BUTTON_HEIGHT;
    (
        RectF::new(content.left, content.top, content.right, row_top - 14.0),
        RectF::xywh(content.left, row_top, content.width(), BUTTON_HEIGHT),
    )
}

fn card_toggle_rect(card: RectF) -> RectF {
    RectF::xywh(card.right - 38.0, card.top + 10.0, 28.0, 28.0)
}

/// Segmented control at the right end of an options row.
fn option_segments(row: RectF, count: usize) -> RectF {
    let w = 38.0 * count as f32 + 2.0;
    RectF::xywh(row.right - CARD_PAD - w, row.top + 7.0, w, BUTTON_HEIGHT)
}

fn option_row(card: RectF, index: usize) -> RectF {
    RectF::xywh(
        card.left,
        card.top + OPTION_ROW * index as f32,
        card.width(),
        OPTION_ROW,
    )
}

/// Vertical positions of the fields of a form.
struct FieldGrid {
    left: f32,
    top: f32,
    width: f32,
    bottom: f32,
    pitch: f32,
}

impl FieldGrid {
    fn new(kind: QrKind, specs: &[FieldSpec], card: RectF) -> Self {
        let top = card.top + 50.0;
        let bottom = card.bottom - 14.0;
        let last_row = specs.iter().map(|s| s.row).max().unwrap_or(0);
        let extra_rows = match kind {
            QrKind::Wifi => 2,
            QrKind::Totp => 1,
            _ => 0,
        };
        let pitch = if specs.iter().any(|s| s.multiline) {
            // The multiline field takes whatever the others leave
            let room = bottom - top - LABEL_HEIGHT - MIN_MULTILINE_HEIGHT;
            room / f32::from(last_row.max(1))
        } else {
            (bottom - top) / f32::from(last_row + 1 + extra_rows)
        };
        Self {
            left: card.left + CARD_PAD,
            top,
            width: card.width() - CARD_PAD * 2.0,
            bottom,
            pitch: pitch.clamp(FIELD_PITCH.0, FIELD_PITCH.1),
        }
    }

    fn row(&self, row: u8) -> f32 {
        self.top + self.pitch * f32::from(row)
    }

    /// Label and input areas. `x` and `w` are fractions of the form width.
    fn field(&self, row: u8, x: f32, w: f32) -> (RectF, RectF) {
        const GAP: f32 = 12.0;
        let left = self.left + x * (self.width + GAP);
        let width = w * (self.width + GAP) - GAP;
        let top = self.row(row);
        let label_gap = if self.pitch >= 64.0 { 4.0 } else { 1.0 };
        (
            RectF::xywh(left, top, width, LABEL_HEIGHT),
            RectF::xywh(left, top + LABEL_HEIGHT + label_gap, width, BUTTON_HEIGHT),
        )
    }
}

fn kind_glyph(kind: QrKind) -> &'static str {
    match kind {
        QrKind::Url => glyph::LINK,
        QrKind::Wifi => glyph::WIFI,
        QrKind::Contact => glyph::CONTACT,
        QrKind::Text => glyph::TEXT,
        QrKind::Pix => glyph::PAYMENT,
        QrKind::WhatsApp => glyph::CHAT,
        QrKind::Email => glyph::MAIL,
        QrKind::Phone => glyph::PHONE,
        QrKind::Sms => glyph::MESSAGE,
        QrKind::Geo => glyph::LOCATION,
        QrKind::Event => glyph::CALENDAR,
        QrKind::Totp => glyph::KEY,
    }
}

fn content_glyph(content: &ParsedQrContent) -> &'static str {
    match content {
        ParsedQrContent::Link { .. } => glyph::LINK,
        ParsedQrContent::Wifi(_) => glyph::WIFI,
        ParsedQrContent::Phone { .. } => glyph::PHONE,
        ParsedQrContent::Email { .. } => glyph::MAIL,
        ParsedQrContent::Sms { .. } => glyph::MESSAGE,
        ParsedQrContent::Geo { .. } => glyph::LOCATION,
        ParsedQrContent::Contact { .. } => glyph::CONTACT,
        ParsedQrContent::Event { .. } => glyph::CALENDAR,
        ParsedQrContent::Pix { .. } => glyph::PAYMENT,
        ParsedQrContent::Totp { .. } => glyph::KEY,
        ParsedQrContent::Text(_) => glyph::TEXT,
    }
}

fn form_title(kind: QrKind) -> &'static str {
    match kind {
        QrKind::Url => "Endereço",
        QrKind::Wifi => "Dados da rede",
        QrKind::Contact => "Dados do contato",
        QrKind::Text => "Conteúdo",
        QrKind::Pix => "Dados da cobrança",
        QrKind::WhatsApp => "Dados da conversa",
        QrKind::Email => "Dados do e-mail",
        QrKind::Phone => "Dados do telefone",
        QrKind::Sms => "Dados do SMS",
        QrKind::Geo => "Dados do local",
        QrKind::Event => "Dados do evento",
        QrKind::Totp => "Dados do token",
    }
}

/// Short sentence with the types inside "Outros", such as "E-mail, telefone e SMS".
fn hidden_kinds_summary(kinds: &[QrKind]) -> String {
    let names: Vec<String> = kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| {
            let title = kind.title();
            let acronym = matches!(
                kind,
                QrKind::Url
                    | QrKind::Wifi
                    | QrKind::Pix
                    | QrKind::WhatsApp
                    | QrKind::Sms
                    | QrKind::Totp
            );
            if i == 0 || acronym {
                title.to_string()
            } else {
                title.to_lowercase()
            }
        })
        .collect();
    match names.as_slice() {
        [] => "Nenhum card oculto".to_string(),
        [only] => only.clone(),
        [first @ .., last] if names.len() <= 3 => format!("{} e {last}", first.join(", ")),
        _ => format!("{} e mais\u{a0}{}", names[..3].join(", "), names.len() - 3),
    }
}

/// Centered message for an area with nothing to show.
struct Notice<'a> {
    icon: &'a str,
    color: Color,
    title: &'a str,
    message: &'a str,
}

struct NoticeRects {
    icon: RectF,
    title: RectF,
    message: RectF,
    button_top: f32,
}

fn notice_rects(surface: &Surface, area: RectF, message: &str, button: bool) -> NoticeRects {
    let w = (area.width() - 32.0).clamp(80.0, 380.0);
    let left = area.center().0 - w / 2.0;
    let message_h = surface.measure(message, BODY, Some(w)).1;
    let button_h = if button { 16.0 + BUTTON_HEIGHT } else { 0.0 };
    let total = 32.0 + 12.0 + 20.0 + 4.0 + message_h + button_h;
    let top = area.top + ((area.height() - total) / 2.0).max(0.0);
    let title_top = top + 44.0;
    let message_top = title_top + 24.0;
    NoticeRects {
        icon: RectF::xywh(left, top, w, 32.0),
        title: RectF::xywh(left, title_top, w, 20.0),
        message: RectF::xywh(left, message_top, w, message_h),
        button_top: message_top + message_h + 16.0,
    }
}

fn draw_notice(p: &Painter, surface: &Surface, area: RectF, notice: Notice, button: bool) {
    let rects = notice_rects(surface, area, notice.message, button);
    let theme = p.theme();
    p.icon(notice.icon, rects.icon, 32.0, notice.color);
    p.text(
        notice.title,
        rects.title,
        BODY_STRONG,
        theme.text,
        Align::Center,
    );
    p.paragraph(
        notice.message,
        rects.message,
        BODY,
        theme.muted,
        Align::Center,
    );
}

fn camera_error_action(err: CameraError) -> &'static str {
    if err == CameraError::Blocked {
        "Abrir configurações da câmera"
    } else {
        "Tentar novamente"
    }
}

// ---------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------

impl AppState {
    fn compute_grid_slots(w: f32, h: f32, items: &[CardItem]) -> Vec<(CardItem, RectF)> {
        let grid = RectF::new(PAD, GRID_TOP, w - PAD, h - BODY_BOTTOM);
        let gaps = |count: usize| CARD_GAP * (count - 1) as f32;
        let rows = items.len().div_ceil(GRID_COLUMNS).max(1);
        let card_w = (grid.width() - gaps(GRID_COLUMNS)) / GRID_COLUMNS as f32;
        let card_h = ((grid.height() - gaps(rows)) / rows as f32).min(GRID_CARD_HEIGHT);
        items
            .iter()
            .enumerate()
            .map(|(i, &item)| {
                let x = grid.left + (i % GRID_COLUMNS) as f32 * (card_w + CARD_GAP);
                let y = grid.top + (i / GRID_COLUMNS) as f32 * (card_h + CARD_GAP);
                (item, RectF::xywh(x, y, card_w, card_h))
            })
            .collect()
    }

    pub(super) fn sync_layout(&mut self, sync_text: bool) {
        self.sync_layout_anim(sync_text, true);
    }

    pub(super) fn sync_layout_anim(&mut self, sync_text: bool, snap_anim: bool) {
        let (w, h) = self.surface.client_size();
        if w <= 10.0 || h <= 10.0 {
            return;
        }
        self.controls.clear();
        if self.screen != Screen::Gallery {
            let back = RectF::xywh(PAD, HEADER_TOP + 6.0, BUTTON_HEIGHT, BUTTON_HEIGHT);
            self.controls.add(HitId::HeaderBack, back);
        }

        // Area covered by native EDIT controls
        let opaque = match self.screen {
            Screen::Gallery | Screen::Others => {
                self.layout_gallery(w, h, snap_anim);
                None
            }
            Screen::Reader => {
                self.stop_card_animation();
                self.layout_reader(w, h, sync_text)
            }
            Screen::Editor(kind) => {
                self.stop_card_animation();
                self.layout_editor(kind, w, h, sync_text);
                Some(editor_cards(w, h).form.inset(CARD_RADIUS, CARD_RADIUS))
            }
        };

        let menu = RectF::xywh(
            w - PAD - BUTTON_HEIGHT,
            HEADER_TOP + 6.0,
            BUTTON_HEIGHT,
            BUTTON_HEIGHT,
        );
        if let Some(version) = get_available_update_version() {
            let width = self.surface.button_width(&update_label(&version), true);
            let left = menu.left - BUTTON_GAP - width;
            self.controls.add(
                HitId::HeaderUpdatePill,
                RectF::xywh(left, menu.top, width, BUTTON_HEIGHT),
            );
        }
        self.controls.add(HitId::HeaderMenu, menu);
        self.sync_enabled();
        self.surface.set_opaque_area(opaque);
    }

    /// Exports only work while there is a QR Code.
    pub(super) fn sync_enabled(&mut self) {
        let has_qr = self.preview_qr.is_some();
        for id in EXPORTS {
            self.controls.set_enabled(id, has_qr);
        }
    }

    fn stop_card_animation(&mut self) {
        self.drag_candidate = None;
        self.active_drag = None;
        self.anim_active = false;
        unsafe {
            KillTimer(self.hwnd, TIMER_ANIM);
        }
    }

    fn layout_gallery(&mut self, w: f32, h: f32, snap_anim: bool) {
        for edit in self.all_edits() {
            self.place_edit(edit, None);
        }
        self.active_fields.clear();
        self.hwnd_to_target.clear();

        let visible = self.visible_cards(self.screen);
        self.card_slots = Self::compute_grid_slots(w, h, &visible);

        if snap_anim {
            for &(item, rect) in &self.card_slots {
                self.card_anim_pos.insert(item, (rect.left, rect.top));
            }
            self.anim_active = false;
            unsafe {
                KillTimer(self.hwnd, TIMER_ANIM);
            }
        } else {
            let mut needs_anim = false;
            for &(item, rect) in &self.card_slots {
                let cur = self
                    .card_anim_pos
                    .entry(item)
                    .or_insert((rect.left, rect.top));
                if (cur.0 - rect.left).abs() >= 0.5 || (cur.1 - rect.top).abs() >= 0.5 {
                    needs_anim = true;
                }
            }
            if needs_anim && !self.anim_active {
                self.anim_active = true;
                unsafe {
                    SetTimer(self.hwnd, TIMER_ANIM, 16, None);
                }
            }
        }

        for &(item, slot) in &self.card_slots {
            self.controls.add(HitId::Card(item), slot);
            if let CardItem::Kind(kind) = item {
                // Added after the card, so it wins the hit test
                self.controls
                    .add(HitId::ToggleCardVisibility(kind), card_toggle_rect(slot));
            }
        }
    }

    fn layout_reader(&mut self, w: f32, h: f32, sync_text: bool) -> Option<RectF> {
        for edit in self.form_edits() {
            self.place_edit(edit, None);
        }
        self.active_fields.clear();
        self.hwnd_to_target.clear();

        let (list, card) = reader_cards(w, h);
        for (i, id) in [
            HitId::ReaderSelectArea,
            HitId::ReaderCamera,
            HitId::ReaderOpenFile,
            HitId::ReaderPaste,
        ]
        .into_iter()
        .enumerate()
        {
            let top = list.top + (READER_ROW + 8.0) * i as f32;
            self.controls
                .add(id, RectF::xywh(list.left, top, list.width(), READER_ROW));
        }

        let content = reader_content(card);
        if self.camera.is_some() {
            self.place_edit(self.reader_edit, None);
            let (_, row) = camera_areas(card);
            let stop_w = self.surface.button_width("Parar câmera", false);
            if self.camera_devices.len() > 1
                && let Some(device) = self.camera_devices.get(self.camera_active)
            {
                let name_w = self.surface.measure(&device.name, BODY, None).0 + 70.0;
                let pick_w = name_w.min(row.width() - stop_w - BUTTON_GAP);
                self.controls.add(
                    HitId::ReaderCameraPick,
                    RectF::xywh(row.left, row.top, pick_w, BUTTON_HEIGHT),
                );
            }
            self.controls.add(
                HitId::ReaderCameraStop,
                RectF::xywh(row.right - stop_w, row.top, stop_w, BUTTON_HEIGHT),
            );
            return None;
        }
        if let Some(err) = self.camera_error {
            self.place_edit(self.reader_edit, None);
            let area = card.inset(CARD_PAD, CARD_PAD);
            let top = notice_rects(&self.surface, area, &err.message(), true).button_top;
            let button_w = self.surface.button_width(camera_error_action(err), false);
            self.controls.add(
                HitId::ReaderCameraHelp,
                RectF::xywh(
                    area.center().0 - button_w / 2.0,
                    top,
                    button_w,
                    BUTTON_HEIGHT,
                ),
            );
            return None;
        }

        if self.reader_result.is_some() || self.reader_error.is_some() {
            let clear_w = self.surface.button_width("Limpar", false);
            self.controls.add(
                HitId::ReaderClear,
                RectF::xywh(
                    card.right - 8.0 - clear_w,
                    card.top + CARD_PAD + 4.0,
                    clear_w,
                    COMPACT_HEIGHT,
                ),
            );
        }
        let Some(parsed) = &self.reader_result else {
            self.place_edit(self.reader_edit, None);
            return None;
        };

        let frame = reader_text_frame(card);
        if sync_text && !self.reader_edit.is_null() {
            set_edit_text(self.reader_edit, &normalize_crlf(&parsed.display_text()));
        }
        let mut x = content.left;
        let buttons = [
            (HitId::ReaderPrimaryAction, parsed.primary_action_label()),
            (HitId::ReaderCopy, Some("Copiar")),
            (HitId::ReaderSave, Some("Salvar")),
        ];
        self.controls.add_edit(self.reader_edit, false);
        for (id, label) in buttons {
            let Some(label) = label else { continue };
            let width = self.surface.button_width(label, true);
            self.controls.add(
                id,
                RectF::xywh(x, content.bottom - BUTTON_HEIGHT, width, BUTTON_HEIGHT),
            );
            x += width + BUTTON_GAP;
        }
        self.place_edit(self.reader_edit, Some(frame.inset(12.0, 10.0)));
        fluent::fit_scroll_bar(self.reader_edit);
        Some(frame)
    }

    fn layout_editor(&mut self, kind: QrKind, w: f32, h: f32, sync_text: bool) {
        self.place_edit(self.reader_edit, None);
        let cards = editor_cards(w, h);

        self.layout_fields(kind, cards.form, sync_text);
        let clear_w = self.surface.button_width("Limpar", false);
        self.controls.add(
            HitId::ClearForm,
            RectF::xywh(
                cards.form.right - 8.0 - clear_w,
                cards.form.top + 12.0,
                clear_w,
                COMPACT_HEIGHT,
            ),
        );

        let ecc = option_segments(option_row(cards.options, 0), QrEcc::ALL.len());
        for (i, cell) in segments(ecc, QrEcc::ALL.len()).into_iter().enumerate() {
            self.controls.add(HitId::Ecc(i), cell);
        }
        let margin = option_segments(option_row(cards.options, 1), MARGINS.len());
        for (cell, m) in segments(margin, MARGINS.len()).into_iter().zip(MARGINS) {
            self.controls.add(HitId::Margin(m), cell);
        }
        let colors = option_row(cards.options, 2);
        let mut x = colors.left + CARD_PAD;
        for (id, label) in [(HitId::ColorFg, "QR"), (HitId::ColorBg, "Fundo")] {
            let width = self.surface.measure(label, BODY, None).0 + 44.0;
            self.controls
                .add(id, RectF::xywh(x, colors.top + 7.0, width, BUTTON_HEIGHT));
            x += width + BUTTON_GAP;
        }
        let presets = COLOR_PRESETS.len();
        for i in 0..presets {
            let right = colors.right - CARD_PAD - 32.0 * (presets - 1 - i) as f32;
            self.controls.add(
                HitId::ColorPreset(i),
                RectF::xywh(right - 24.0, colors.top + 11.0, 24.0, 24.0),
            );
        }

        let copy_w = self.surface.button_width("Copiar texto", true) - 8.0;
        self.controls.add(
            HitId::CopyPayload,
            RectF::xywh(
                cards.preview.right - CARD_PAD - copy_w,
                cards.preview.bottom - CARD_PAD - COMPACT_HEIGHT,
                copy_w,
                COMPACT_HEIGHT,
            ),
        );

        let export = cards.export.inset(CARD_PAD, CARD_GAP);
        let share = (export.width() - BUTTON_GAP * 3.0) / 4.45;
        let svg_w = (share * 1.25).max(self.surface.button_width("Salvar SVG", true));
        let copy_w = (share * 1.2).max(self.surface.button_width("Copiar", true) - 8.0);
        let other_w = (export.width() - BUTTON_GAP * 3.0 - svg_w - copy_w) / 2.0;
        let mut x = export.left;
        for (id, width) in [
            (HitId::ExportSvg, svg_w),
            (HitId::ExportPng, other_w),
            (HitId::ExportJpg, other_w),
            (HitId::ExportCopyImage, copy_w),
        ] {
            self.controls
                .add(id, RectF::xywh(x, export.top, width, BUTTON_HEIGHT));
            x += width + BUTTON_GAP;
        }
        let row_top = export.bottom - COMPACT_HEIGHT;
        let toggle_w =
            fluent::SWITCH_WIDTH + 10.0 + self.surface.measure("Fundo transparente", BODY, None).0;
        self.controls.add(
            HitId::SvgTransparentToggle,
            RectF::xywh(export.left, row_top, toggle_w, COMPACT_HEIGHT),
        );
        let code_w = self.surface.button_width("Copiar código SVG", true) - 12.0;
        self.controls.add(
            HitId::CopySvgCode,
            RectF::xywh(export.right + 8.0 - code_w, row_top, code_w, COMPACT_HEIGHT),
        );
    }

    fn layout_fields(&mut self, kind: QrKind, card: RectF, sync_text: bool) {
        let specs = field_specs_for_kind(kind);
        let grid = FieldGrid::new(kind, &specs, card);

        self.active_fields.clear();
        self.hwnd_to_target.clear();
        self.suppress_edit_events = true;

        let mut free_edits = self.single_edits.into_iter();
        let mut used_multi = false;
        for spec in specs {
            let edit = if spec.multiline {
                used_multi = true;
                self.multi_edit
            } else {
                free_edits.next().unwrap_or(null_mut())
            };
            if edit.is_null() {
                continue;
            }

            let (label_rect, mut frame_rect) = grid.field(spec.row, spec.col_x, spec.col_w);
            if spec.multiline {
                frame_rect.bottom = grid.bottom.max(frame_rect.top + MIN_MULTILINE_HEIGHT);
            }
            unsafe {
                if !spec.multiline {
                    let mask_char = if spec.is_password && !self.show_wifi_password {
                        '●' as WPARAM
                    } else {
                        0
                    };
                    SendMessageW(edit, EM_SETPASSWORDCHAR, mask_char, 0);
                }
            }
            if sync_text {
                set_edit_text(edit, &normalize_crlf(self.read_field(spec.target)));
            }

            let area = if spec.multiline {
                frame_rect.inset(EDIT_PAD, 7.0)
            } else {
                let line = fluent::edit_line_height(edit) as f32 / self.surface.scale();
                let mut area = frame_rect.inset(EDIT_PAD, (BUTTON_HEIGHT - line) / 2.0);
                if spec.is_password {
                    area.right = frame_rect.right - 34.0;
                }
                area
            };
            self.place_edit(edit, Some(area));
            if spec.multiline {
                fluent::fit_scroll_bar(edit);
            } else {
                unsafe { InvalidateRect(edit, null(), 1) };
            }

            self.controls.add_edit(edit, !spec.multiline);
            if spec.is_password {
                self.controls.add(
                    HitId::TogglePasswordVis,
                    RectF::xywh(
                        frame_rect.right - 31.0,
                        frame_rect.top + 3.0,
                        28.0,
                        frame_rect.height() - 6.0,
                    ),
                );
            }
            self.hwnd_to_target.insert(edit as isize, spec.target);
            self.active_fields.push(ActiveField {
                spec,
                control_hwnd: edit,
                frame_rect,
                label_rect,
            });
        }
        for edit in free_edits {
            self.place_edit(edit, None);
        }
        if !used_multi {
            self.place_edit(self.multi_edit, None);
        }
        self.suppress_edit_events = false;

        match kind {
            QrKind::Wifi => {
                let (_, auth) = grid.field(2, 0.0, 1.0);
                for (i, cell) in segments(auth, WifiAuth::ALL.len()).into_iter().enumerate() {
                    self.controls.add(HitId::WifiAuth(i), cell);
                }
                self.controls.add(
                    HitId::WifiHidden,
                    RectF::xywh(grid.left, grid.row(3), grid.width, 40.0),
                );
            }
            QrKind::Totp => {
                let (_, digits) = grid.field(2, 0.0, 0.5);
                for (cell, (d, _)) in segments(digits, 2).into_iter().zip(TOTP_DIGITS) {
                    self.controls.add(HitId::TotpDigits(d), cell);
                }
                let (_, period) = grid.field(2, 0.5, 0.5);
                for (cell, (s, _)) in segments(period, 2).into_iter().zip(TOTP_PERIODS) {
                    self.controls.add(HitId::TotpPeriod(s), cell);
                }
            }
            _ => {}
        }
    }

    fn form_edits(&self) -> impl Iterator<Item = HWND> + use<> {
        self.single_edits.into_iter().chain([self.multi_edit])
    }

    pub(super) fn all_edits(&self) -> impl Iterator<Item = HWND> + use<> {
        self.form_edits().chain([self.reader_edit])
    }

    /// Moves a native EDIT to `area` and shows it, or hides it.
    fn place_edit(&self, edit: HWND, area: Option<RectF>) {
        if edit.is_null() {
            return;
        }
        unsafe {
            let Some(area) = area else {
                if GetFocus() == edit {
                    SetFocus(self.hwnd);
                }
                ShowWindow(edit, SW_HIDE);
                return;
            };
            let (left, top) = (self.surface.px(area.left), self.surface.px(area.top));
            SetWindowPos(
                edit,
                null_mut(),
                left,
                top,
                (self.surface.px(area.right) - left).max(20),
                (self.surface.px(area.bottom) - top).max(16),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            ShowWindow(edit, SW_SHOW);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

fn update_label(version: &str) -> String {
    format!("Atualizar para {version}")
}

impl AppState {
    pub(super) fn draw(&self, p: &Painter) {
        let (w, h) = self.surface.client_size();
        self.draw_header(p, w);
        match self.screen {
            Screen::Gallery | Screen::Others => self.draw_gallery(p, w, h),
            Screen::Reader => self.draw_reader(p, w, h),
            Screen::Editor(kind) => self.draw_editor(p, kind, w, h),
        }
        if self.active_drag.is_none()
            && let Some(id) = self.controls.hovered().or(self.controls.focused())
            && let (Some(text), Some(anchor)) = (self.tooltip(id), self.controls.rect(id))
        {
            p.tooltip(&text, anchor, PAD, w - PAD);
        }
        self.draw_toast(p, w);
    }

    fn tooltip(&self, id: HitId) -> Option<String> {
        let text = match id {
            HitId::HeaderBack => "Voltar (Esc)",
            HitId::HeaderMenu => "Menu",
            HitId::ToggleCardVisibility(kind) if kind.is_in_main(self.main_cards_mask) => {
                "Mover para Outros"
            }
            HitId::ToggleCardVisibility(_) => "Exibir na lista principal",
            HitId::TogglePasswordVis if self.show_wifi_password => "Ocultar senha",
            HitId::TogglePasswordVis => "Mostrar senha",
            HitId::Ecc(i) => {
                let percent = QrEcc::ALL.get(i)?.recovery_percent();
                return Some(format!("Lê mesmo com até {percent}% do código danificado"));
            }
            HitId::ColorFg => return Some(format!("Cor do QR: {}", rgb_hex(self.style.fg_rgb))),
            HitId::ColorBg => return Some(format!("Cor do fundo: {}", rgb_hex(self.style.bg_rgb))),
            HitId::ColorPreset(i) => COLOR_PRESETS.get(i)?.0,
            _ => return None,
        };
        Some(text.to_string())
    }

    /// Draws a button if it is part of the current layout.
    fn draw_button(
        &self,
        p: &Painter,
        id: HitId,
        label: &str,
        icon: Option<&str>,
        style: ButtonStyle,
    ) {
        if let Some(r) = self.controls.rect(id) {
            p.button(r, label, icon, style, self.controls.look(id));
        }
    }

    fn draw_header(&self, p: &Painter, w: f32) {
        let theme = p.theme();
        let (title, subtitle) = match self.screen {
            Screen::Gallery => (
                "Escolha o tipo ou leia um QR Code",
                "Arraste os cards para reordenar",
            ),
            Screen::Others => (
                "Outros tipos",
                "Passe o mouse em um card para exibi-lo na tela inicial",
            ),
            Screen::Reader => ("Ler QR Code", "Use a tela, a câmera ou uma imagem salva"),
            Screen::Editor(kind) => (kind.title(), kind.subtitle()),
        };
        self.draw_button(
            p,
            HitId::HeaderBack,
            "",
            Some(glyph::BACK),
            ButtonStyle::Subtle,
        );
        self.draw_button(
            p,
            HitId::HeaderMenu,
            "",
            Some(glyph::MENU),
            ButtonStyle::Standard,
        );
        if let Some(version) = get_available_update_version() {
            self.draw_button(
                p,
                HitId::HeaderUpdatePill,
                &update_label(&version),
                Some(glyph::DOWNLOAD),
                ButtonStyle::Standard,
            );
        }

        let actions_left = [HitId::HeaderUpdatePill, HitId::HeaderMenu]
            .into_iter()
            .find_map(|id| self.controls.rect(id))
            .map_or(w - PAD, |r| r.left);
        let status = if is_auto_update_enabled_flag() {
            "Offline · atualização automática"
        } else {
            "100% offline"
        };
        let status_right = actions_left - 16.0;
        let status_left = status_right - self.surface.measure(status, CAPTION, None).0;
        let center_y = HEADER_TOP + 22.0;
        let status_rect = RectF::new(status_left, center_y - 10.0, status_right, center_y + 10.0);
        p.text(status, status_rect, CAPTION, theme.muted, Align::Left);
        let dot = RectF::xywh(status_left - 16.0, center_y - 4.0, 8.0, 8.0);
        p.fill(dot, 4.0, theme.success);

        let left = if self.screen == Screen::Gallery {
            PAD
        } else {
            PAD + BUTTON_HEIGHT + 12.0
        };
        let width = dot.left - 12.0 - left;
        let title_rect = RectF::xywh(left, HEADER_TOP, width, 26.0);
        p.text(title, title_rect, TITLE, theme.text, Align::Left);
        let subtitle_rect = RectF::xywh(left, HEADER_TOP + 27.0, width, 17.0);
        p.text(subtitle, subtitle_rect, CAPTION, theme.muted, Align::Left);
    }

    fn draw_gallery(&self, p: &Painter, w: f32, h: f32) {
        let theme = p.theme();
        if self.card_slots.is_empty() {
            let area = RectF::new(PAD, GRID_TOP, w - PAD, h - BODY_BOTTOM);
            let notice = Notice {
                icon: glyph::CHECK,
                color: theme.muted,
                title: "Todos os tipos já estão na tela inicial",
                message: "Para trazer um tipo para cá, passe o mouse no card dele e clique no ícone de ocultar.",
            };
            draw_notice(p, &self.surface, area, notice, false);
            return;
        }

        let dragged = self.active_drag.map(|d| d.item);
        if let Some(item) = dragged
            && let Some(&(_, slot)) = self.card_slots.iter().find(|(it, _)| *it == item)
        {
            p.fill(slot, CARD_RADIUS, theme.control);
            p.outline(slot, CARD_RADIUS, fade(theme.accent, 0.6));
        }
        let hidden = self.hidden_kinds();
        // Every card gets two lines if one needs them, so the titles stay aligned
        let subtitle_h = self
            .card_slots
            .iter()
            .filter(|(_, slot)| slot.height() >= 130.0)
            .map(|&(item, slot)| {
                let (_, _, subtitle) = card_content(item, &hidden);
                let width = slot.width() - CARD_PAD * 2.0;
                self.surface.measure(&subtitle, CAPTION, Some(width)).1
            })
            .fold(17.0, f32::max)
            .min(34.0);
        for &(item, slot) in &self.card_slots {
            if Some(item) == dragged {
                continue;
            }
            let (x, y) = self
                .card_anim_pos
                .get(&item)
                .copied()
                .unwrap_or((slot.left, slot.top));
            let r = RectF::xywh(x, y, slot.width(), slot.height());
            self.draw_gallery_card(p, item, r, &hidden, subtitle_h, false);
        }
        if let Some(drag) = self.active_drag {
            let r = RectF::xywh(drag.cur_x, drag.cur_y, drag.w, drag.h);
            p.shadow(r, CARD_RADIUS);
            self.draw_gallery_card(p, drag.item, r, &hidden, subtitle_h, true);
        }
    }

    fn draw_gallery_card(
        &self,
        p: &Painter,
        item: CardItem,
        r: RectF,
        hidden: &[QrKind],
        subtitle_h: f32,
        dragged: bool,
    ) {
        let theme = p.theme();
        let toggle = match item {
            CardItem::Kind(kind) => Some((
                kind.is_in_main(self.main_cards_mask),
                self.controls.look(HitId::ToggleCardVisibility(kind)),
            )),
            _ => None,
        };
        let idle = self.active_drag.is_none();
        let mut look = self.controls.look(HitId::Card(item));
        let over_toggle = toggle.is_some_and(|(_, t)| t.hovered || t.focused);
        look.hovered = dragged || (idle && (look.hovered || over_toggle));
        look.pressed &= idle;
        p.card_button(r, look, dragged);

        let (icon, title, subtitle) = card_content(item, hidden);
        let pad_y = if r.height() >= 130.0 { 18.0 } else { 12.0 };
        let left = r.left + CARD_PAD;
        let text_w = r.width() - CARD_PAD * 2.0;
        p.icon(
            icon,
            RectF::xywh(left, r.top + pad_y, 26.0, 26.0),
            26.0,
            theme.accent,
        );
        let subtitle_top = r.bottom - pad_y + 1.0 - subtitle_h;
        let subtitle_rect = RectF::xywh(left, subtitle_top, text_w, subtitle_h);
        let title_rect = RectF::xywh(left, subtitle_rect.top - 22.0, text_w, 20.0);
        p.text(title, title_rect, BODY_STRONG, theme.text, Align::Left);
        // Wrapped text is centered in its area: this keeps a single line next to the title
        let wrapped_h = self.surface.measure(&subtitle, CAPTION, Some(text_w)).1;
        if wrapped_h <= subtitle_h {
            let area = RectF::xywh(left, subtitle_rect.top, text_w, wrapped_h);
            p.paragraph(&subtitle, area, CAPTION, theme.muted, Align::Left);
        } else {
            p.text(&subtitle, subtitle_rect, CAPTION, theme.muted, Align::Left);
        }

        if let Some((in_main, toggle_look)) = toggle
            && idle
            && (look.hovered || look.focused)
        {
            let icon = if in_main { glyph::HIDE } else { glyph::SHOW };
            p.button(
                card_toggle_rect(r),
                "",
                Some(icon),
                ButtonStyle::Standard,
                toggle_look,
            );
        }
    }

    fn draw_reader(&self, p: &Painter, w: f32, h: f32) {
        let theme = p.theme();
        let camera_on = self.camera.is_some();
        let camera = if camera_on {
            ("Câmera ligada", "Clique para desligar")
        } else {
            ("Usar câmera", "Aponte o QR Code para a webcam")
        };
        let options = [
            (
                HitId::ReaderSelectArea,
                glyph::AREA,
                "Selecionar área",
                "Capture um trecho de qualquer monitor",
            ),
            (HitId::ReaderCamera, glyph::CAMERA, camera.0, camera.1),
            (
                HitId::ReaderOpenFile,
                glyph::FOLDER,
                "Abrir arquivo",
                "PNG, JPG, BMP, WebP ou GIF",
            ),
            (
                HitId::ReaderPaste,
                glyph::PASTE,
                "Colar imagem",
                "Lê a imagem que você copiou",
            ),
        ];
        for (id, icon, title, subtitle) in options {
            let Some(r) = self.controls.rect(id) else {
                continue;
            };
            let active = camera_on && id == HitId::ReaderCamera;
            p.card_button(r, self.controls.look(id), active);
            let icon_rect = RectF::xywh(r.left + CARD_PAD, r.top, 22.0, r.height());
            p.icon(icon, icon_rect, 20.0, theme.accent);
            let (_, center_y) = r.center();
            let text = RectF::xywh(
                icon_rect.right + 14.0,
                center_y - 19.0,
                r.width() - 52.0 - 100.0,
                20.0,
            );
            p.text(title, text, BODY, theme.text, Align::Left);
            let caption = RectF::xywh(text.left, text.bottom + 1.0, r.width() - 84.0, 17.0);
            if id == HitId::ReaderPaste {
                let caption = RectF::new(caption.left, caption.top, r.right - 90.0, caption.bottom);
                p.text(subtitle, caption, CAPTION, theme.muted, Align::Left);
                p.keys(&["Ctrl", "V"], r.right - CARD_PAD, center_y);
            } else {
                p.text(subtitle, caption, CAPTION, theme.muted, Align::Left);
                let chevron = RectF::xywh(r.right - CARD_PAD - 14.0, r.top, 14.0, r.height());
                p.icon(glyph::CHEVRON_RIGHT, chevron, 12.0, theme.muted);
            }
        }

        let (_, card) = reader_cards(w, h);
        p.card(card);
        let inner = card.inset(CARD_PAD, CARD_PAD);
        self.draw_button(p, HitId::ReaderClear, "Limpar", None, ButtonStyle::Subtle);
        if camera_on {
            self.draw_camera(p, card);
        } else if let Some(err) = self.camera_error {
            let notice = Notice {
                icon: glyph::WARNING,
                color: theme.warning,
                title: err.title(),
                message: &err.message(),
            };
            draw_notice(p, &self.surface, inner, notice, true);
            let label = camera_error_action(err);
            self.draw_button(p, HitId::ReaderCameraHelp, label, None, ButtonStyle::Accent);
        } else if let Some(parsed) = &self.reader_result {
            let hint = "Selecione um trecho para copiar só uma parte";
            let subtitle = if self.reader_source_hint.is_empty() {
                hint.to_string()
            } else {
                format!("{} · {hint}", self.reader_source_hint)
            };
            self.draw_reader_heading(p, card, content_glyph(parsed), &parsed.heading(), &subtitle);
            p.input(reader_text_frame(card), false, false);
            if let Some(label) = parsed.primary_action_label() {
                self.draw_button(
                    p,
                    HitId::ReaderPrimaryAction,
                    label,
                    Some(primary_action_glyph(parsed)),
                    ButtonStyle::Accent,
                );
            }
            self.draw_button(
                p,
                HitId::ReaderCopy,
                "Copiar",
                Some(glyph::COPY),
                ButtonStyle::Standard,
            );
            self.draw_button(
                p,
                HitId::ReaderSave,
                "Salvar",
                Some(glyph::SAVE),
                ButtonStyle::Standard,
            );
        } else if let Some(err) = &self.reader_error {
            let notice = Notice {
                icon: glyph::WARNING,
                color: theme.danger,
                title: "Nada foi lido",
                message: err,
            };
            draw_notice(p, &self.surface, inner, notice, false);
        } else {
            let notice = Notice {
                icon: glyph::READER,
                color: theme.muted,
                title: "O conteúdo lido aparece aqui",
                message: "Links, redes Wi-Fi, contatos, eventos, PIX e outros formatos ganham ações próprias.",
            };
            draw_notice(p, &self.surface, inner, notice, false);
        }
    }

    fn draw_reader_heading(
        &self,
        p: &Painter,
        card: RectF,
        icon: &str,
        title: &str,
        subtitle: &str,
    ) {
        let theme = p.theme();
        let top = card.top + CARD_PAD;
        let icon_rect = RectF::xywh(card.left + CARD_PAD, top, 24.0, 38.0);
        p.icon(icon, icon_rect, 24.0, theme.accent);
        let right = self
            .controls
            .rect(HitId::ReaderClear)
            .map_or(card.right - CARD_PAD, |r| r.left - 8.0);
        let left = icon_rect.right + 14.0;
        let title_rect = RectF::new(left, top, right, top + 20.0);
        p.text(title, title_rect, BODY_STRONG, theme.text, Align::Left);
        let subtitle_rect = RectF::new(left, top + 21.0, right, top + 38.0);
        p.text(subtitle, subtitle_rect, CAPTION, theme.muted, Align::Left);
    }

    fn draw_camera(&self, p: &Painter, card: RectF) {
        let theme = p.theme();
        let title = if self.camera_frame.is_some() {
            "Procurando QR Code…"
        } else {
            "Ligando a câmera…"
        };
        let subtitle = "Centralize o código na moldura";
        self.draw_reader_heading(p, card, glyph::CAMERA, title, subtitle);

        let (view, row) = camera_areas(card);
        let view = p.snap(view);
        p.fill(view, CARD_RADIUS, theme.input(false));
        if let Some(frame) = &self.camera_frame {
            unsafe { draw_camera_frame(p.target, frame, view, CARD_RADIUS) };
            draw_framing_guide(p, view);
            let label = "Ao vivo";
            let label_w = self.surface.measure(label, CAPTION, None).0;
            let tag = RectF::xywh(view.left + 12.0, view.top + 12.0, label_w + 33.0, 24.0);
            p.fill(tag, CONTROL_RADIUS, rgba(0x000000, 0.67));
            let dot = RectF::xywh(tag.left + 9.0, tag.top + 8.0, 8.0, 8.0);
            p.fill(dot, 4.0, rgba(0xFF99A4, 1.0));
            let text = RectF::new(dot.right + 7.0, tag.top, tag.right, tag.bottom);
            p.text(label, text, CAPTION, rgba(0xFFFFFF, 1.0), Align::Left);
        }

        self.draw_button(
            p,
            HitId::ReaderCameraStop,
            "Parar câmera",
            None,
            ButtonStyle::Standard,
        );
        if let Some(device) = self.camera_devices.get(self.camera_active) {
            let pick = self.controls.rect(HitId::ReaderCameraPick);
            let (r, color) = match pick {
                Some(r) => {
                    let look = self.controls.look(HitId::ReaderCameraPick);
                    let (color, _) = p.button_frame(r, ButtonStyle::Standard, look);
                    let chevron = RectF::new(r.right - 26.0, r.top, r.right - 10.0, r.bottom);
                    p.icon(glyph::CHEVRON_DOWN, chevron, 10.0, color);
                    (r, color)
                }
                None => {
                    let stop = self.controls.rect(HitId::ReaderCameraStop).unwrap_or(row);
                    // Without a frame, the icon lines up with the image above
                    let r = RectF::new(row.left - 12.0, row.top, stop.left, row.bottom);
                    (r, theme.muted)
                }
            };
            let icon = RectF::xywh(r.left + 12.0, r.top, 14.0, r.height());
            p.icon(glyph::CAMERA, icon, 14.0, color);
            let name_right = r.right - if pick.is_some() { 32.0 } else { 8.0 };
            let name = RectF::new(icon.right + 8.0, r.top, name_right, r.bottom);
            p.text(&device.name, name, BODY, color, Align::Left);
        }
        let note = RectF::xywh(row.left, row.bottom + 12.0, row.width(), 17.0);
        p.text(
            "As imagens são processadas só neste computador e não são gravadas.",
            note,
            CAPTION,
            theme.muted,
            Align::Left,
        );
    }

    fn draw_editor(&self, p: &Painter, kind: QrKind, w: f32, h: f32) {
        let cards = editor_cards(w, h);
        self.draw_form(p, kind, cards.form);
        self.draw_options(p, cards.options);
        self.draw_preview(p, cards.preview);
        self.draw_export(p, cards.export);
    }

    fn draw_form(&self, p: &Painter, kind: QrKind, card: RectF) {
        let theme = p.theme();
        p.card(card);
        let title = RectF::new(
            card.left + CARD_PAD,
            card.top + 12.0,
            card.right - 90.0,
            card.top + 40.0,
        );
        p.text(
            form_title(kind),
            title,
            BODY_STRONG,
            theme.text,
            Align::Left,
        );
        self.draw_button(p, HitId::ClearForm, "Limpar", None, ButtonStyle::Subtle);

        let native_focus = unsafe { GetFocus() };
        for field in &self.active_fields {
            p.text(
                field.spec.label,
                field.label_rect,
                BODY,
                theme.text,
                Align::Left,
            );
            p.input(field.frame_rect, field.control_hwnd == native_focus, false);
        }
        let eye = if self.show_wifi_password {
            glyph::HIDE
        } else {
            glyph::SHOW
        };
        self.draw_button(
            p,
            HitId::TogglePasswordVis,
            "",
            Some(eye),
            ButtonStyle::Subtle,
        );

        let grid = FieldGrid::new(kind, &field_specs_for_kind(kind), card);
        match kind {
            QrKind::Wifi => {
                let (label, frame) = grid.field(2, 0.0, 1.0);
                p.text("Segurança", label, BODY, theme.text, Align::Left);
                p.segmented(
                    frame,
                    WifiAuth::ALL.iter().enumerate().map(|(i, auth)| {
                        let look = self.controls.look(HitId::WifiAuth(i));
                        (auth.label(), self.form.wifi_auth == *auth, look)
                    }),
                );
                if let Some(r) = self.controls.rect(HitId::WifiHidden) {
                    let title = RectF::xywh(r.left, r.top, r.width() - 56.0, 20.0);
                    p.text("Rede oculta", title, BODY, theme.text, Align::Left);
                    let note = RectF::xywh(r.left, r.top + 21.0, r.width() - 56.0, 17.0);
                    let text = "O nome da rede não aparece na lista";
                    p.text(text, note, CAPTION, theme.muted, Align::Left);
                    let look = self.controls.look(HitId::WifiHidden);
                    p.switch(r.right, r.center().1, self.form.wifi_hidden, look);
                }
            }
            QrKind::Totp => {
                let (label, frame) = grid.field(2, 0.0, 0.5);
                p.text("Dígitos", label, BODY, theme.text, Align::Left);
                p.segmented(
                    frame,
                    TOTP_DIGITS.iter().map(|(d, text)| {
                        let look = self.controls.look(HitId::TotpDigits(*d));
                        (*text, self.form.totp_digits == *d, look)
                    }),
                );
                let (label, frame) = grid.field(2, 0.5, 0.5);
                p.text("Período", label, BODY, theme.text, Align::Left);
                p.segmented(
                    frame,
                    TOTP_PERIODS.iter().map(|(s, text)| {
                        let look = self.controls.look(HitId::TotpPeriod(*s));
                        (*text, self.form.totp_period == *s, look)
                    }),
                );
            }
            _ => {}
        }
    }

    fn draw_options(&self, p: &Painter, card: RectF) {
        let theme = p.theme();
        p.card(card);
        for i in 1..3 {
            p.divider(card.left + 1.0, card.right - 1.0, option_row(card, i).top);
        }
        for (i, label) in ["Correção de erro", "Margem (módulos)"].iter().enumerate() {
            let r = option_row(card, i).inset(CARD_PAD, 0.0);
            p.text(label, r, BODY, theme.text, Align::Left);
        }
        p.segmented(
            option_segments(option_row(card, 0), QrEcc::ALL.len()),
            QrEcc::ALL.iter().enumerate().map(|(i, ecc)| {
                let look = self.controls.look(HitId::Ecc(i));
                (ecc.code_label(), self.style.ecc == *ecc, look)
            }),
        );
        let labels = MARGINS.map(|m| m.to_string());
        p.segmented(
            option_segments(option_row(card, 1), MARGINS.len()),
            MARGINS.iter().zip(&labels).map(|(m, label)| {
                let look = self.controls.look(HitId::Margin(*m));
                (label.as_str(), self.style.quiet_zone == *m, look)
            }),
        );

        for (id, label, color) in [
            (HitId::ColorFg, "QR", self.style.fg_rgb),
            (HitId::ColorBg, "Fundo", self.style.bg_rgb),
        ] {
            let Some(r) = self.controls.rect(id) else {
                continue;
            };
            let (text, style) = p.button_frame(r, ButtonStyle::Standard, self.controls.look(id));
            let sample = RectF::xywh(r.left + 10.0, r.center().1 - 8.0, 16.0, 16.0);
            p.fill(sample, 3.0, from_rgb(color));
            p.outline(sample, 3.0, theme.key_edge);
            let label_rect = RectF::new(sample.right + 8.0, r.top, r.right, r.bottom);
            p.text(label, label_rect, style, text, Align::Left);
        }
        for (i, &(_, fg, bg)) in COLOR_PRESETS.iter().enumerate() {
            let id = HitId::ColorPreset(i);
            let Some(r) = self.controls.rect(id) else {
                continue;
            };
            let selected = self.style.fg_rgb == fg && self.style.bg_rgb == bg;
            p.color_pair(r, from_rgb(fg), from_rgb(bg), selected);
            let look = self.controls.look(id);
            if look.focused {
                p.focus_ring(r.inset(-2.0, -2.0), 14.0);
            } else if look.hovered && !selected {
                p.outline(r.inset(-3.0, -3.0), 15.0, theme.muted);
            }
        }
    }

    fn draw_preview(&self, p: &Painter, card: RectF) {
        let theme = p.theme();
        p.card(card);
        let inner = card.inset(CARD_PAD, CARD_PAD);
        let heading = RectF::xywh(inner.left, inner.top, inner.width(), 20.0);
        p.text("Prévia", heading, BODY_STRONG, theme.text, Align::Left);

        let Some(qr) = &self.preview_qr else {
            let hint = self
                .preview_empty_hint
                .as_deref()
                .unwrap_or("Preencha os campos ao lado para ver o QR Code.");
            let notice = match &self.preview_error {
                Some(err) => Notice {
                    icon: glyph::WARNING,
                    color: theme.warning,
                    title: "Confira os dados",
                    message: err,
                },
                None => Notice {
                    icon: glyph::READER,
                    color: theme.muted,
                    title: "O QR Code aparece aqui",
                    message: hint,
                },
            };
            draw_notice(p, &self.surface, inner, notice, false);
            return;
        };

        let details = format!(
            "Versão {} · {m}×{m} · mínimo {} px",
            qr.version_num,
            qr.min_raster_size_px(),
            m = qr.module_count,
        );
        p.text(&details, heading, CAPTION, theme.muted, Align::Right);

        let footer_top = inner.bottom - COMPACT_HEIGHT;
        let mut stage = RectF::new(
            inner.left,
            heading.bottom + 12.0,
            inner.right,
            footer_top - 12.0,
        );
        if qr.contrast_ratio() < 3.0 {
            let text = "Contraste baixo: aumente a diferença entre a cor do QR e a do fundo";
            let text_w = self.surface.measure(text, CAPTION, None).0;
            stage.bottom -= 24.0;
            let left = (stage.center().0 - (text_w + 20.0) / 2.0).max(inner.left);
            let icon = RectF::xywh(left, stage.bottom + 6.0, 14.0, 18.0);
            p.icon(glyph::WARNING, icon, 13.0, theme.warning);
            let label = RectF::new(icon.right + 6.0, icon.top, inner.right, icon.bottom);
            p.text(text, label, CAPTION, theme.warning, Align::Left);
        }
        let side = stage.width().min(stage.height());
        let (cx, cy) = stage.center();
        let code = p.snap(RectF::xywh(cx - side / 2.0, cy - side / 2.0, side, side));
        p.fill(code, CONTROL_RADIUS, from_rgb(qr.bg_rgb));
        unsafe { draw_qr_modules(p.target, qr, code) };
        p.outline(code, CONTROL_RADIUS, theme.stroke);

        self.draw_button(
            p,
            HitId::CopyPayload,
            "Copiar texto",
            Some(glyph::COPY),
            ButtonStyle::Standard,
        );
        let right = self
            .controls
            .rect(HitId::CopyPayload)
            .map_or(inner.right, |r| r.left - 12.0);
        let payload = RectF::new(inner.left, footer_top, right, inner.bottom);
        let text = qr.payload.replace(['\r', '\n'], " ");
        p.text(&text, payload, MONO, theme.muted, Align::Left);
    }

    fn draw_export(&self, p: &Painter, card: RectF) {
        p.card(card);
        for (id, label, icon, style) in [
            (
                HitId::ExportSvg,
                "Salvar SVG",
                Some(glyph::SAVE),
                ButtonStyle::Accent,
            ),
            (HitId::ExportPng, "PNG", None, ButtonStyle::Standard),
            (HitId::ExportJpg, "JPG", None, ButtonStyle::Standard),
            (
                HitId::ExportCopyImage,
                "Copiar",
                Some(glyph::COPY),
                ButtonStyle::Standard,
            ),
            (
                HitId::CopySvgCode,
                "Copiar código SVG",
                Some(glyph::CODE),
                ButtonStyle::Link,
            ),
        ] {
            self.draw_button(p, id, label, icon, style);
        }
        if let Some(r) = self.controls.rect(HitId::SvgTransparentToggle) {
            let look = self.controls.look(HitId::SvgTransparentToggle);
            let switch_right = r.left + fluent::SWITCH_WIDTH;
            p.switch(switch_right, r.center().1, self.svg_transparent_bg, look);
            let label = RectF::new(switch_right + 10.0, r.top, r.right + 4.0, r.bottom);
            p.text(
                "Fundo transparente",
                label,
                BODY,
                p.theme().text,
                Align::Left,
            );
        }
    }

    fn draw_toast(&self, p: &Painter, w: f32) {
        let Some(toast) = &self.toast else { return };
        let theme = p.theme();
        let text_w = self.surface.measure(&toast.text, BODY, None).0;
        let width = (text_w + 52.0).min(w - PAD * 2.0);
        // Over the card titles: native EDIT controls would cover it further down
        let r = RectF::xywh((w - width) / 2.0, BODY_TOP + 4.0, width, 38.0);
        p.flyout(r);
        let (icon, color) = if toast.is_error {
            (glyph::WARNING, theme.danger)
        } else {
            (glyph::CHECK, theme.success)
        };
        let icon_rect = RectF::xywh(r.left + 14.0, r.top, 16.0, r.height());
        p.icon(icon, icon_rect, 15.0, color);
        let text = RectF::new(icon_rect.right + 8.0, r.top, r.right - 10.0, r.bottom);
        p.text(&toast.text, text, BODY, theme.text, Align::Left);
    }
}

/// Icon, title and subtitle of a card of the gallery.
fn card_content(item: CardItem, hidden: &[QrKind]) -> (&'static str, &'static str, String) {
    match item {
        CardItem::Reader => (
            glyph::READER,
            "Ler QR Code",
            "Capture da tela ou abra uma imagem".to_string(),
        ),
        CardItem::Others => (glyph::MORE, "Outros", hidden_kinds_summary(hidden)),
        CardItem::Kind(kind) => (kind_glyph(kind), kind.title(), kind.subtitle().to_string()),
    }
}

fn primary_action_glyph(content: &ParsedQrContent) -> &'static str {
    match content {
        ParsedQrContent::Contact { .. } | ParsedQrContent::Event { .. } => glyph::SAVE,
        ParsedQrContent::Pix { .. } => glyph::COPY,
        ParsedQrContent::Wifi(_) => glyph::WIFI,
        ParsedQrContent::Phone { .. } => glyph::PHONE,
        ParsedQrContent::Email { .. } => glyph::MAIL,
        ParsedQrContent::Sms { .. } => glyph::MESSAGE,
        _ => glyph::OPEN,
    }
}

/// Four corner brackets showing where to hold the QR Code.
fn draw_framing_guide(p: &Painter, view: RectF) {
    const ARM: f32 = 40.0;
    const HALF_STROKE: f32 = 2.0;
    let half = view.width().min(view.height()) * 0.4;
    let (cx, cy) = view.center();
    let white = rgba(0xFFFFFF, 1.0);
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (x, y) = (cx + sx * half, cy + sy * half);
        let (x2, y2) = (x - sx * ARM, y - sy * ARM);
        let t = HALF_STROKE;
        let horizontal = RectF::new(x.min(x2) - t, y - t, x.max(x2) + t, y + t);
        let vertical = RectF::new(x - t, y.min(y2) - t, x + t, y.max(y2) + t);
        p.fill(horizontal, t, white);
        p.fill(vertical, t, white);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Client area of the smallest window allowed (860 × 600), leaving room for the frame.
    const SMALLEST: (f32, f32) = (844.0, 560.0);

    #[test]
    fn fields_fit_the_form_in_the_smallest_window() {
        let form = editor_cards(SMALLEST.0, SMALLEST.1).form;
        for kind in QrKind::ALL {
            let specs = field_specs_for_kind(kind);
            let grid = FieldGrid::new(kind, &specs, form);
            for spec in &specs {
                let (label, frame) = grid.field(spec.row, spec.col_x, spec.col_w);
                let bottom = if spec.multiline {
                    frame.top + MIN_MULTILINE_HEIGHT
                } else {
                    frame.bottom
                };
                assert!(bottom <= form.bottom, "{kind:?}: {} overflows", spec.label);
                assert!(label.left >= form.left && frame.right <= form.right);
            }
            let extra_bottom = match kind {
                QrKind::Wifi => grid.row(3) + 40.0,
                QrKind::Totp => grid.field(2, 0.0, 0.5).1.bottom,
                _ => continue,
            };
            assert!(extra_bottom <= form.bottom, "{kind:?}: options overflow");
        }
    }

    #[test]
    fn every_card_fits_the_smallest_window() {
        let all = CardItem::default_order();
        let slots = AppState::compute_grid_slots(SMALLEST.0, SMALLEST.1, &all);
        assert_eq!(slots.len(), all.len());
        assert!(slots.iter().all(|(_, r)| r.bottom <= SMALLEST.1));
        // Icon, title and subtitle need this much
        assert!(slots.iter().all(|(_, r)| r.height() >= 100.0));
    }

    #[test]
    fn summarizes_hidden_kinds() {
        use QrKind::*;
        assert_eq!(hidden_kinds_summary(&[]), "Nenhum card oculto");
        assert_eq!(hidden_kinds_summary(&[Email]), "E-mail");
        assert_eq!(hidden_kinds_summary(&[Email, Phone]), "E-mail e telefone");
        assert_eq!(
            hidden_kinds_summary(&[Email, Phone, Sms]),
            "E-mail, telefone e SMS"
        );
        assert_eq!(
            hidden_kinds_summary(&[Email, Phone, Sms, Geo, Event, Totp]),
            "E-mail, telefone, SMS e mais\u{a0}3"
        );
    }
}
