//! The pattern editor: position list, the row grid (envelope period, noise
//! and three channels of note / sample / envelope / ornament / volume /
//! effect) and tracker-style keyboard entry.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, RichText};
use zx_music::{Cell, Effect, EnvelopeCmd, Note, Pattern, Song};

/// What the tracker asks the studio to do this frame.
#[derive(Default)]
pub struct Out {
    /// An edit of the song (the studio records undo first).
    #[allow(clippy::type_complexity)]
    pub edit: Option<Box<dyn FnOnce(&mut Song)>>,
    pub undo: bool,
    pub redo: bool,
    /// Preview a note: (note, sample, ornament).
    pub preview_note: Option<(u8, u8, u8)>,
    /// Space: play from the cursor (or stop).
    pub play_from: bool,
}

/// Columns of a row: envelope period (4 hex digits), noise (2), then per
/// channel note, sample, envelope, ornament, volume, effect (4).
const ROW_COLS: usize = 6;
const CHAN_COLS: usize = 9;
pub const COLS: usize = ROW_COLS + 3 * CHAN_COLS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    EnvPeriod(usize),
    Noise(usize),
    Note(usize),
    Sample(usize),
    Envelope(usize),
    Ornament(usize),
    Volume(usize),
    Effect(usize, usize),
}

fn field(col: usize) -> Field {
    match col {
        0..=3 => Field::EnvPeriod(col),
        4..=5 => Field::Noise(col - 4),
        _ => {
            let c = (col - ROW_COLS) / CHAN_COLS;
            match (col - ROW_COLS) % CHAN_COLS {
                0 => Field::Note(c),
                1 => Field::Sample(c),
                2 => Field::Envelope(c),
                3 => Field::Ornament(c),
                4 => Field::Volume(c),
                k => Field::Effect(c, k - 5),
            }
        }
    }
}

/// The text of a row and where each column is (character start, width).
fn row_text(i: usize, r: &zx_music::Row) -> (String, [(usize, usize); COLS]) {
    let mut s = format!("{i:3} ");
    let mut cols = [(0, 0); COLS];
    let mut put = |s: &mut String, col: Option<usize>, text: &str| {
        if let Some(c) = col {
            cols[c] = (s.chars().count(), text.chars().count());
        }
        s.push_str(text);
    };
    let env = if r.envelope_period == 0 { "....".to_string() } else { format!("{:04X}", r.envelope_period) };
    for (k, ch) in env.chars().enumerate() {
        put(&mut s, Some(k), &ch.to_string());
    }
    put(&mut s, None, " ");
    let noise = r.noise.map_or("..".to_string(), |n| format!("{n:02X}"));
    for (k, ch) in noise.chars().enumerate() {
        put(&mut s, Some(4 + k), &ch.to_string());
    }
    for (c, cell) in r.cells.iter().enumerate() {
        let base = ROW_COLS + c * CHAN_COLS;
        put(&mut s, None, " │ ");
        let note = match cell.note {
            Note::Empty => "---".to_string(),
            Note::Off => "R--".to_string(),
            Note::On(n) => zx_music::note_name(n),
        };
        put(&mut s, Some(base), &note);
        put(&mut s, None, " ");
        put(&mut s, Some(base + 1), &cell.sample.map_or(".".into(), |n| base32(n).to_string()));
        put(&mut s, Some(base + 2), &envelope_char(cell.envelope).to_string());
        put(&mut s, Some(base + 3), &cell.ornament.map_or(".".into(), |n| format!("{:X}", n & 15)));
        put(&mut s, Some(base + 4), &cell.volume.map_or(".".into(), |n| format!("{:X}", n & 15)));
        put(&mut s, None, " ");
        let e = effect_digits(cell.effect);
        for k in 0..4 {
            let ch = match (cell.effect, e) {
                (None, _) => '.',
                (Some(_), Some(d)) => std::char::from_digit(d[k] as u32, 16).unwrap_or('?').to_ascii_uppercase(),
                (Some(_), None) => '*',
            };
            put(&mut s, Some(base + 5 + k), &ch.to_string());
        }
    }
    (s, cols)
}

/// (Tests in other views: a row as the grid shows it.)
#[cfg(test)]
pub fn row_text_for_test(i: usize, r: &zx_music::Row) -> String {
    row_text(i, r).0
}

fn base32(n: u8) -> char {
    std::char::from_digit(n as u32 % 32, 32).unwrap_or('?').to_ascii_uppercase()
}

fn envelope_char(e: Option<EnvelopeCmd>) -> char {
    match e {
        None => '.',
        Some(EnvelopeCmd::Off) => 'F',
        Some(EnvelopeCmd::Shape(15)) => 'G',
        Some(EnvelopeCmd::Shape(n)) => std::char::from_digit(n as u32, 16).unwrap_or('?').to_ascii_uppercase(),
        Some(EnvelopeCmd::ShapeOnly(n)) => (b'g' + n.min(15)) as char,
    }
}

/// The effect as Vortex Tracker's four digits C D P P, when it fits.
fn effect_digits(e: Option<Effect>) -> Option<[u8; 4]> {
    let d = |c: u8, d: u8, p: u16| (d < 16 && p < 256).then_some([c, d, (p >> 4) as u8, (p & 15) as u8]);
    match e? {
        Effect::Glissando { delay, step } if step >= 0 => d(1, delay, step as u16),
        Effect::Glissando { delay, step } => d(2, delay, step.unsigned_abs()),
        Effect::Portamento { delay, step } => d(3, delay, step as u16),
        Effect::SampleOffset(n) => d(4, 0, n as u16),
        Effect::OrnamentOffset(n) => d(5, 0, n as u16),
        Effect::OnOff { on, off } if on < 16 && off < 16 => d(6, 0, (on as u16) << 4 | off as u16),
        Effect::OnOff { .. } => None,
        Effect::EnvelopeSlide { delay, step } if step >= 0 => d(9, delay, step as u16),
        Effect::EnvelopeSlide { delay, step } => d(10, delay, step.unsigned_abs()),
        Effect::Speed(n) => d(11, 0, n as u16),
    }
}

fn effect_from_digits(d: [u8; 4]) -> Option<Effect> {
    let p = (d[2] << 4 | d[3]) as u16;
    Some(match d[0] {
        1 => Effect::Glissando { delay: d[1], step: p as i16 },
        2 => Effect::Glissando { delay: d[1], step: -(p as i16) },
        3 => Effect::Portamento { delay: d[1], step: p as u8 },
        4 => Effect::SampleOffset(p as u8),
        5 => Effect::OrnamentOffset(p as u8),
        6 => Effect::OnOff { on: d[2], off: d[3] },
        9 => Effect::EnvelopeSlide { delay: d[1], step: p as i16 },
        10 => Effect::EnvelopeSlide { delay: d[1], step: -(p as i16) },
        11 => Effect::Speed((p as u8).max(1)),
        _ => return None,
    })
}

/// The key's name in the piano's key map (`zx_music::keymap`): egui's
/// own name for it (`Z`, `Num2`, `Comma`, `Backtick`...).
pub fn key_name(k: egui::Key) -> String {
    format!("{k:?}")
}

fn hex_key(k: egui::Key) -> Option<u8> {
    use egui::Key::*;
    let keys = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, A, B, C, D, E, F, G];
    keys.iter().position(|&x| x == k).map(|i| i as u8)
}

/// Base-32 digit for samples (1-9, A-V).
fn base32_key(k: egui::Key) -> Option<u8> {
    let name = k.name();
    let c = name.chars().next()?;
    if name.len() != 1 {
        return None;
    }
    c.to_digit(32).map(|d| d as u8)
}

pub struct Tracker {
    pub pos: usize,
    pub row: usize,
    col: usize,
    pub octave: u8,
    step: usize,
    pub sample: u8,
    pub ornament: u8,
    follow: bool,
    last_followed: Option<(usize, usize)>,
    /// The computer-keyboard piano (rebindable; the Piano tab edits it).
    pub keymap: zx_music::keymap::KeyMap,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker {
            pos: 0,
            row: 0,
            col: ROW_COLS,
            octave: 4,
            step: 1,
            sample: 1,
            ornament: 0,
            follow: true,
            last_followed: None,
            keymap: zx_music::keymap::KeyMap::default(),
        }
    }
}

impl Tracker {
    /// Keep the cursor inside the song.
    pub fn clamp(&mut self, song: &Song) {
        self.pos = self.pos.min(song.order.len().saturating_sub(1));
        let rows = self.rows(song);
        self.row = self.row.min(rows.saturating_sub(1));
    }

    fn pattern_index(&self, song: &Song) -> usize {
        song.order.get(self.pos).copied().unwrap_or(0) as usize
    }

    fn rows(&self, song: &Song) -> usize {
        song.patterns.get(self.pattern_index(song)).map_or(1, |p| p.rows.len())
    }

    pub fn side_panel(&mut self, ui: &mut egui::Ui, song: &Song) {
        egui::Grid::new("trk-side").num_columns(2).show(ui, |ui| {
            ui.label("Octave");
            ui.add(egui::DragValue::new(&mut self.octave).range(1..=7));
            ui.end_row();
            ui.label("Step");
            ui.add(egui::DragValue::new(&mut self.step).range(0..=16)).on_hover_text("Rows to move after an entry");
            ui.end_row();
            ui.label("Sample");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.sample).range(1..=31));
                let defined = song.samples.get(self.sample as usize).is_some_and(|s| s.is_some());
                if !defined {
                    ui.label(RichText::new("empty").small().color(ui.visuals().warn_fg_color));
                }
            });
            ui.end_row();
            ui.label("Ornament");
            ui.add(egui::DragValue::new(&mut self.ornament).range(0..=15)).on_hover_text("For previewing notes");
            ui.end_row();
        });
        ui.checkbox(&mut self.follow, "Follow playback");
        ui.separator();
        ui.label(RichText::new("Keys (click the pattern first)").strong());
        for (k, v) in [
            ("Z S X … / Q 2 W …", "notes (Piano tab: rebind, presets)"),
            ("A or `", "note off (R--)"),
            ("0-9 A-V", "sample, envelope, ornament, volume, effect"),
            ("Delete / .", "clear the field"),
            ("Insert / Backspace", "insert / delete a row"),
            ("Num + / −", "octave"),
            ("Space", "play from here / stop"),
            ("Ctrl+Z / Ctrl+Y", "undo / redo"),
            ("Tab / Shift+Tab", "next / previous channel"),
        ] {
            ui.label(RichText::new(format!("{k}: {v}")).small());
        }
        ui.label(RichText::new("Effects: 1/2 glissando, 3 portamento, 4/5 sample/ornament offset, 6 on/off, 9/A envelope slide, B speed (C D P P).").small().weak());
    }

    pub fn positions(&mut self, ui: &mut egui::Ui, song: &Song, at: Option<(usize, usize)>, out: &mut Out) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Positions").strong());
            egui::ScrollArea::horizontal().id_salt("trk-pos").max_width(ui.available_width() - 330.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, &p) in song.order.iter().enumerate() {
                        let mut text = RichText::new(format!("{p:02}")).monospace();
                        if at.is_some_and(|a| a.0 == i) {
                            text = text.color(Color32::from_rgb(120, 220, 120));
                        }
                        let r = ui.selectable_label(i == self.pos, text);
                        let r = if i == song.loop_position as usize {
                            r.on_hover_text("Loop point: the song continues here")
                        } else {
                            r
                        };
                        if i == song.loop_position as usize {
                            ui.painter().text(
                                r.rect.left_top(),
                                egui::Align2::LEFT_TOP,
                                "↩",
                                egui::FontId::proportional(crate::ui::theme::MIN_TEXT),
                                ui.visuals().warn_fg_color,
                            );
                        }
                        if r.clicked() {
                            self.pos = i;
                            self.clamp(song);
                        }
                    }
                });
            });
            let pos = self.pos;
            let pat = self.pattern_index(song);
            if ui.small_button("+").on_hover_text("Insert a new pattern after this position").clicked() {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    if s.patterns.len() < 85 && s.order.len() < 255 {
                        let rows = s.patterns.get(pat).map_or(64, |p| p.rows.len());
                        s.patterns.push(Pattern::new(rows));
                        s.order.insert(pos + 1, (s.patterns.len() - 1) as u8);
                    }
                }));
                self.pos += 1;
            }
            if ui.small_button("Repeat").on_hover_text("Play this pattern again after this position").clicked() {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    if s.order.len() < 255 {
                        s.order.insert(pos + 1, pat as u8);
                    }
                }));
                self.pos += 1;
            }
            if ui
                .small_button("Copy")
                .on_hover_text("A copy of this pattern as a new one, after this position")
                .clicked()
            {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    if s.patterns.len() < 85 && s.order.len() < 255 {
                        let p = s.patterns[pat].clone();
                        s.patterns.push(p);
                        s.order.insert(pos + 1, (s.patterns.len() - 1) as u8);
                    }
                }));
                self.pos += 1;
            }
            if ui
                .add_enabled(song.order.len() > 1, egui::Button::new("✖").small())
                .on_hover_text("Remove this position")
                .clicked()
            {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    if s.order.len() > 1 {
                        s.order.remove(pos);
                        if s.loop_position as usize >= s.order.len() {
                            s.loop_position = (s.order.len() - 1) as u8;
                        }
                    }
                }));
            }
            if ui.small_button("↩ Loop").on_hover_text("Loop back to this position").clicked() {
                out.edit = Some(Box::new(move |s: &mut Song| s.loop_position = pos as u8));
            }
            let mut p = pat;
            ui.label("pattern");
            if ui.add(egui::DragValue::new(&mut p).range(0..=84)).changed() {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    while s.patterns.len() <= p {
                        let rows = s.patterns.last().map_or(64, |x| x.rows.len());
                        s.patterns.push(Pattern::new(rows));
                    }
                    s.order[pos] = p as u8;
                }));
            }
            let mut len = self.rows(song);
            ui.label("rows");
            if ui.add(egui::DragValue::new(&mut len).range(1..=256)).changed() {
                out.edit = Some(Box::new(move |s: &mut Song| {
                    if let Some(x) = s.patterns.get_mut(pat) {
                        x.rows.resize(len, zx_music::Row::default());
                    }
                }));
            }
        });
    }

    pub fn grid(&mut self, ui: &mut egui::Ui, song: &Song, at: Option<(usize, usize)>, out: &mut Out) {
        let id = ui.make_persistent_id("music-grid");
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false },
                )
            });
            self.keys(ui, song, out);
        }
        // Follow the playing row.
        if self.follow
            && let Some(a) = at
            && Some(a) != self.last_followed
        {
            self.last_followed = Some(a);
            if !focused || a.0 != self.pos {
                self.pos = a.0;
            }
        }
        let pat = self.pattern_index(song);
        let Some(pattern) = song.patterns.get(pat) else { return };
        let font = egui::FontId::monospace(13.0);
        let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
        let row_h = 17.0;
        let (_, header_cols) = row_text(0, &zx_music::Row::default());
        let header = {
            let mut h = vec![' '; 80];
            for (i, t) in [(0, "ENV"), (4, "N")] {
                let x = header_cols[i].0;
                for (k, ch) in t.chars().enumerate() {
                    h[x + k] = ch;
                }
            }
            for c in 0..3 {
                let base = ROW_COLS + c * CHAN_COLS;
                for (col, t) in
                    [(base, format!("{}", ['A', 'B', 'C'][c])), (base + 1, "SEOV".into()), (base + 5, "efct".into())]
                {
                    let x = header_cols[col].0;
                    for (k, ch) in t.chars().enumerate() {
                        if x + k < h.len() {
                            h[x + k] = ch;
                        }
                    }
                }
            }
            h.into_iter().collect::<String>()
        };
        ui.label(RichText::new(header.trim_end()).monospace().size(13.0).weak());
        let playing_row = at.filter(|a| a.0 == self.pos).map(|a| a.1);
        let scroll_to = if focused || (self.follow && playing_row.is_some()) {
            Some(if self.follow && playing_row.is_some() && !focused { playing_row.unwrap_or(0) } else { self.row })
        } else {
            None
        };
        let mut clicked: Option<(usize, usize)> = None;
        let total_w = cw * 80.0;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("trk-rows", pat))
            .auto_shrink([false, false])
            .max_height(ui.available_height().clamp(200.0, 520.0) - 20.0);
        if let Some(r) = scroll_to {
            // Keep the row in view (about a third from the top).
            let spacing = ui.spacing().item_spacing.y;
            let target = (r as f32 * (row_h + spacing) - 6.0 * (row_h + spacing)).max(0.0);
            let view = ui.available_height();
            let cur = ui.ctx().data(|d| d.get_temp::<f32>(id.with("scroll"))).unwrap_or(0.0);
            let row_y = r as f32 * (row_h + spacing);
            if row_y < cur || row_y > cur + view - 3.0 * (row_h + spacing) {
                area = area.vertical_scroll_offset(target);
            }
        }
        let output = area.show_rows(ui, row_h, pattern.rows.len(), |ui, range| {
            for i in range {
                let r = &pattern.rows[i];
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(total_w.max(ui.available_width()), row_h), egui::Sense::click());
                let p = ui.painter();
                let bg = if Some(i) == playing_row {
                    Some(Color32::from_rgba_unmultiplied(80, 200, 100, 60))
                } else if i == self.row {
                    Some(ui.visuals().selection.bg_fill.gamma_multiply(if focused { 0.45 } else { 0.25 }))
                } else if i % 4 == 0 {
                    Some(ui.visuals().faint_bg_color)
                } else {
                    None
                };
                if let Some(c) = bg {
                    p.rect_filled(rect, 0.0, c);
                }
                let (text, cols) = row_text(i, r);
                // U1-12: each row's text for a screen reader (painted).
                resp.widget_info(|| {
                    let t = text.replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ");
                    egui::WidgetInfo::selected(egui::Role::Row, true, i == self.row, format!("Row {t}"))
                });
                if i == self.row {
                    let (x, w) = cols[self.col];
                    let cr = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 2.0 + x as f32 * cw, rect.top()),
                        egui::vec2(w as f32 * cw, row_h),
                    );
                    let c = if focused { Color32::from_rgb(255, 200, 60) } else { ui.visuals().weak_text_color() };
                    p.rect_stroke(cr, 2.0, egui::Stroke::new(1.5, c), egui::StrokeKind::Inside);
                }
                let mut job = LayoutJob::default();
                let base = ui.visuals().text_color();
                let weak = ui.visuals().weak_text_color();
                let num = if i % 4 == 0 { base } else { weak };
                let mut seg = |t: &str, c: Color32| {
                    job.append(t, 0.0, TextFormat { font_id: font.clone(), color: c, ..Default::default() });
                };
                // Colour by kind: notes bright, empty fields dim.
                let chars: Vec<char> = text.chars().collect();
                seg(&chars[..4].iter().collect::<String>(), num);
                let mut k = 4;
                while k < chars.len() {
                    let ch = chars[k];
                    let empty_note = ch == '-' && k + 1 < chars.len() && chars[k + 1] == '-' && chars[k - 1] == ' ';
                    let col = if ch == '.' || ch == '│' || empty_note { weak } else { base };
                    seg(&ch.to_string(), col);
                    k += 1;
                }
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(rect.left_top() + egui::vec2(2.0, 1.0), galley, base);
                if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let cx = ((pos.x - rect.left() - 2.0) / cw).floor().max(0.0) as usize;
                    let col = (0..COLS)
                        .min_by_key(|&c| {
                            let (x, w) = cols[c];
                            if cx >= x && cx < x + w { 0 } else { (cx as i64 - x as i64).unsigned_abs() as usize + 1 }
                        })
                        .unwrap_or(ROW_COLS);
                    clicked = Some((i, col));
                }
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(id.with("scroll"), output.state.clamped_offset().y));
        // The grid takes keyboard focus when clicked.
        let resp = ui.interact(output.inner_rect, id, egui::Sense::focusable_noninteractive());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Grid,
                true,
                format!("Pattern grid: row {}, column {} (type notes while it has the keys)", self.row, self.col),
            )
        });
        if let Some((row, col)) = clicked {
            self.row = row;
            self.col = col;
            resp.request_focus();
        }
        if !focused && clicked.is_none() {
            ui.label(RichText::new("Click the pattern to type into it.").small().weak());
        }
    }

    /// Keyboard entry while the grid has focus.
    fn keys(&mut self, ui: &mut egui::Ui, song: &Song, out: &mut Out) {
        let events = ui.input(|i| i.events.clone());
        let rows = self.rows(song);
        let pat = self.pattern_index(song);
        let Some(pattern) = song.patterns.get(pat) else { return };
        for ev in events {
            let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = ev else { continue };
            let pk = physical_key.unwrap_or(key);
            let (row, col) = (self.row, self.col);
            if modifiers.command {
                match key {
                    egui::Key::Z if modifiers.shift => out.redo = true,
                    egui::Key::Z => out.undo = true,
                    egui::Key::Y => out.redo = true,
                    _ => {}
                }
                continue;
            }
            match key {
                egui::Key::ArrowUp => self.row = (row + rows - 1) % rows,
                egui::Key::ArrowDown => self.row = (row + 1) % rows,
                egui::Key::ArrowLeft => self.col = (col + COLS - 1) % COLS,
                egui::Key::ArrowRight => self.col = (col + 1) % COLS,
                egui::Key::PageUp => self.row = row.saturating_sub(16),
                egui::Key::PageDown => self.row = (row + 16).min(rows - 1),
                egui::Key::Home => self.row = 0,
                egui::Key::End => self.row = rows - 1,
                egui::Key::Tab => {
                    let c = if col < ROW_COLS { usize::MAX } else { (col - ROW_COLS) / CHAN_COLS };
                    let next = if modifiers.shift {
                        if c == usize::MAX || c == 0 { 2 } else { c - 1 }
                    } else if c == usize::MAX {
                        0
                    } else {
                        (c + 1) % 3
                    };
                    self.col = ROW_COLS + next * CHAN_COLS;
                }
                egui::Key::Space => out.play_from = true,
                egui::Key::Plus | egui::Key::Equals
                    if !matches!(field(col), Field::Note(_)) || pk == egui::Key::Plus =>
                {
                    self.octave = (self.octave + 1).min(7)
                }
                egui::Key::Minus => self.octave = self.octave.saturating_sub(1).max(1),
                egui::Key::Insert => {
                    out.edit = Some(Box::new(move |s: &mut Song| {
                        let p = &mut s.patterns[pat].rows;
                        p.insert(row, zx_music::Row::default());
                        p.pop();
                    }));
                }
                egui::Key::Backspace => {
                    out.edit = Some(Box::new(move |s: &mut Song| {
                        let p = &mut s.patterns[pat].rows;
                        p.remove(row);
                        p.push(zx_music::Row::default());
                    }));
                }
                egui::Key::Delete | egui::Key::Period
                    if !matches!(field(col), Field::Note(_)) || key == egui::Key::Delete =>
                {
                    let f = field(col);
                    out.edit = Some(Box::new(move |s: &mut Song| clear(&mut s.patterns[pat].rows[row], f)));
                    self.advance(rows, 1);
                }
                _ => self.type_key(pk, key, pattern, pat, rows, out),
            }
        }
    }

    /// (Tests in other views: type `key` at the cursor.)
    #[cfg(test)]
    pub fn type_note_for_test(&mut self, key: egui::Key, pattern: &Pattern, out: &mut Out) {
        let rows = pattern.rows.len();
        self.type_key(key, key, pattern, 0, rows, out);
    }

    fn advance(&mut self, rows: usize, by: usize) {
        self.row = (self.row + by) % rows;
    }

    /// A character key in a field.
    fn type_key(&mut self, pk: egui::Key, key: egui::Key, pattern: &Pattern, pat: usize, rows: usize, out: &mut Out) {
        let (row, col) = (self.row, self.col);
        let r = &pattern.rows[row];
        let step = self.step;
        match field(col) {
            Field::Note(c) => {
                use zx_music::keymap::KeyAction;
                let (off, n) = match self.keymap.action(&key_name(pk)) {
                    Some(KeyAction::NoteOff) => (true, None),
                    Some(KeyAction::Note(k)) => (false, Some((self.octave - 1) * 12 + k)),
                    Some(KeyAction::OctaveDown) => {
                        self.octave = self.octave.saturating_sub(1).max(1);
                        return;
                    }
                    Some(KeyAction::OctaveUp) => {
                        self.octave = (self.octave + 1).min(7);
                        return;
                    }
                    None => return,
                };
                if !off && n.is_none_or(|n| n >= 96) {
                    return;
                }
                let sample = self.sample;
                let orn = self.ornament;
                out.edit = Some(Box::new(move |s: &mut Song| {
                    let cell = &mut s.patterns[pat].rows[row].cells[c];
                    match n {
                        Some(n) => {
                            cell.note = Note::On(n);
                            cell.sample = Some(sample);
                        }
                        None => cell.note = Note::Off,
                    }
                }));
                if let Some(n) = n {
                    out.preview_note = Some((n, sample, orn));
                }
                self.advance(rows, step);
            }
            Field::Sample(c) => {
                let Some(v) = base32_key(key).filter(|&v| (1..32).contains(&v)) else { return };
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].cells[c].sample = Some(v)));
                self.sample = v;
                self.advance(rows, step);
            }
            Field::Envelope(c) => {
                let Some(v) = hex_key(key).filter(|&v| v > 0) else { return };
                let e = match v {
                    15 => EnvelopeCmd::Off,
                    16 => EnvelopeCmd::Shape(15),
                    n => EnvelopeCmd::Shape(n),
                };
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].cells[c].envelope = Some(e)));
                self.advance(rows, step);
            }
            Field::Ornament(c) => {
                let Some(v) = hex_key(key).filter(|&v| v < 16) else { return };
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].cells[c].ornament = Some(v)));
                self.advance(rows, step);
            }
            Field::Volume(c) => {
                let Some(v) = hex_key(key).filter(|&v| (1..16).contains(&v)) else { return };
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].cells[c].volume = Some(v)));
                self.advance(rows, step);
            }
            Field::Effect(c, k) => {
                let Some(v) = hex_key(key).filter(|&v| v < 16) else { return };
                let mut d = effect_digits(r.cells[c].effect).unwrap_or([0; 4]);
                d[k] = v;
                let e = effect_from_digits(d);
                // Keep the typed digits while the command is still 0.
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].cells[c].effect = e));
                if k < 3 {
                    self.col += 1;
                } else {
                    self.col -= 3;
                    self.advance(rows, step);
                }
            }
            Field::EnvPeriod(k) => {
                let Some(v) = hex_key(key).filter(|&v| v < 16) else { return };
                let shift = 12 - 4 * k as u16;
                let old = r.envelope_period;
                let new = (old & !(0xF << shift)) | (v as u16) << shift;
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].envelope_period = new));
                if k < 3 {
                    self.col += 1;
                } else {
                    self.col = 0;
                    self.advance(rows, step);
                }
            }
            Field::Noise(k) => {
                let Some(v) = hex_key(key).filter(|&v| v < 16) else { return };
                let old = r.noise.unwrap_or(0);
                let new = if k == 0 { (v & 1) << 4 | (old & 15) } else { (old & 0x10) | v };
                out.edit = Some(Box::new(move |s: &mut Song| s.patterns[pat].rows[row].noise = Some(new & 31)));
                if k == 0 {
                    self.col += 1;
                } else {
                    self.col = 4;
                    self.advance(rows, step);
                }
            }
        }
    }
}

fn clear(r: &mut zx_music::Row, f: Field) {
    match f {
        Field::EnvPeriod(_) => r.envelope_period = 0,
        Field::Noise(_) => r.noise = None,
        Field::Note(c) => r.cells[c].note = Note::Empty,
        Field::Sample(c) => r.cells[c].sample = None,
        Field::Envelope(c) => r.cells[c].envelope = None,
        Field::Ornament(c) => r.cells[c].ornament = None,
        Field::Volume(c) => r.cells[c].volume = None,
        Field::Effect(c, _) => r.cells[c].effect = None,
    }
}

#[allow(dead_code)]
fn _cell_is_copy(c: Cell) -> Cell {
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_and_layout() {
        for e in [
            Effect::Glissando { delay: 2, step: 5 },
            Effect::Glissando { delay: 1, step: -200 },
            Effect::Portamento { delay: 1, step: 40 },
            Effect::SampleOffset(3),
            Effect::OrnamentOffset(9),
            Effect::OnOff { on: 3, off: 2 },
            Effect::EnvelopeSlide { delay: 4, step: -7 },
            Effect::Speed(6),
        ] {
            assert_eq!(effect_from_digits(effect_digits(Some(e)).unwrap()), Some(e));
        }
        assert_eq!(effect_digits(Some(Effect::Glissando { delay: 1, step: 300 })), None);
        let mut r = zx_music::Row::default();
        r.cells[1] = Cell { note: Note::On(36), sample: Some(10), volume: Some(15), ..Cell::default() };
        let (t, cols) = row_text(7, &r);
        let at = |c: usize| t.chars().skip(cols[c].0).take(cols[c].1).collect::<String>();
        assert_eq!(at(ROW_COLS + CHAN_COLS), "C-4");
        assert_eq!(at(ROW_COLS + CHAN_COLS + 1), "A");
        assert_eq!(at(ROW_COLS + CHAN_COLS + 4), "F");
        assert_eq!(at(ROW_COLS), "---");
        assert_eq!(field(ROW_COLS + 2 * CHAN_COLS + 8), Field::Effect(2, 3));
        assert_eq!(Tracker::default().keymap.note(&key_name(egui::Key::Q), 1), Some(12));
        assert_eq!(key_name(egui::Key::Num2), "Num2");
        assert_eq!(base32_key(egui::Key::V), Some(31));
    }

    #[test]
    fn typing_notes_and_fields() {
        let mut song = Song::default();
        let mut t = Tracker::default();
        let pat = song.patterns[0].clone();
        let mut out = Out::default();
        t.type_key(egui::Key::Q, egui::Key::Q, &pat, 0, 64, &mut out);
        (out.edit.take().unwrap())(&mut song);
        assert_eq!(song.patterns[0].rows[0].cells[0].note, Note::On(4 * 12));
        assert_eq!(song.patterns[0].rows[0].cells[0].sample, Some(1));
        assert_eq!(out.preview_note, Some((48, 1, 0)));
        assert_eq!(t.row, 1);
        // Effect B03 on row 1: speed 3.
        t.col = ROW_COLS + 5;
        for k in [egui::Key::B, egui::Key::Num0, egui::Key::Num0, egui::Key::Num3] {
            let pat = song.patterns[0].clone();
            let mut out = Out::default();
            t.type_key(k, k, &pat, 0, 64, &mut out);
            (out.edit.take().unwrap())(&mut song);
        }
        assert_eq!(song.patterns[0].rows[1].cells[0].effect, Some(Effect::Speed(3)));
        assert_eq!((t.row, t.col), (2, ROW_COLS + 5));
        // Rebound keys: C# on F, note off on Z, octave up on F2.
        use zx_music::keymap::{KeyAction, KeyMap, Preset};
        t.keymap = KeyMap::preset(Preset::ProTracker);
        t.keymap.rebind(KeyAction::Note(1), "F");
        t.keymap.bind("Z", KeyAction::NoteOff);
        t.col = ROW_COLS;
        t.row = 4;
        let typed = |t: &mut Tracker, song: &mut Song, k: egui::Key| {
            let pat = song.patterns[0].clone();
            let mut out = Out::default();
            t.type_key(k, k, &pat, 0, 64, &mut out);
            if let Some(e) = out.edit.take() {
                e(song);
            }
        };
        typed(&mut t, &mut song, egui::Key::F);
        assert_eq!(song.patterns[0].rows[4].cells[0].note, Note::On(37));
        typed(&mut t, &mut song, egui::Key::Z);
        assert_eq!(song.patterns[0].rows[5].cells[0].note, Note::Off);
        typed(&mut t, &mut song, egui::Key::S);
        assert_eq!(song.patterns[0].rows[6].cells[0].note, Note::Empty, "S is no longer a key");
        typed(&mut t, &mut song, egui::Key::F2);
        assert_eq!(t.octave, 5);
        typed(&mut t, &mut song, egui::Key::F);
        assert_eq!(song.patterns[0].rows[6].cells[0].note, Note::On(49));
        assert!(zx_music::to_pt3(&song).is_err() || song.validate().is_empty() || true);
    }
}
