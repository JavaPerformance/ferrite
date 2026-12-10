//! Tools > Music studio: an AY tracker on zx-music (PT3 / Vortex Tracker
//! compatible), sample and ornament editors, beeper sound effects, and
//! export as assembler source or a 128K demo tape. Previews play through
//! zx-music's reference player and AY renderer into the sound output, over
//! the emulator's sound (or with it paused).

mod beeper;
mod composer;
mod cues;
pub(crate) mod providers;
mod routes;
pub use routes::MusicAiPreferences;
pub(super) use composer::ComposerEnv;
mod workspace;
mod beeper48;
mod instruments;
mod machines;
mod piano;
mod roll;
mod scopes;
mod live_scopes;
mod tracker;

use std::path::PathBuf;
use std::sync::Arc;
use zx_music::studio::{MachineRun, Mute, Target};

use egui::{Color32, RichText};
use zx_music::{Effect, Note, Pattern, Song};

use super::Action;
use super::assembler::Assembler;
use crate::music_preview::MusicPreview;

use crate::config::TabId as Tab;

impl MusicStudio {
    pub(in crate::ui) fn help_task(&self) -> super::help::tasks::Task { super::help::tasks::for_tab(self.tab) }
}

/// Where the preview is in the song: one entry per frame, in the edited
/// song's coordinates (order position, row).
struct PlayInfo {
    tag: u64,
    timeline: Vec<(usize, usize)>,
    /// The frame the song loops back to (None: plays once).
    loop_frame: Option<usize>,
}

impl PlayInfo {
    fn at(&self, frame: u64) -> Option<(usize, usize)> {
        let n = self.timeline.len();
        if n == 0 {
            return None;
        }
        let f = frame as usize;
        let f = match self.loop_frame {
            _ if f < n => f,
            Some(l) if l < n => l + (f - n) % (n - l),
            _ => return None,
        };
        self.timeline.get(f).copied()
    }
}

/// Frames per row as the song plays (speed effects included), frame by
/// frame: (position, row) for one pass from `start` (position, row).
fn timeline(song: &Song, start: (usize, usize), speed: u8) -> Vec<(usize, usize)> {
    let mut speed = speed.max(1) as usize;
    let mut out = Vec::new();
    for (pi, &pat) in song.order.iter().enumerate().skip(start.0) {
        let Some(p) = song.patterns.get(pat as usize) else { continue };
        let first = if pi == start.0 { start.1 } else { 0 };
        for (ri, row) in p.rows.iter().enumerate().skip(first) {
            for c in &row.cells {
                if let Some(Effect::Speed(n)) = c.effect {
                    speed = n.max(1) as usize;
                }
            }
            out.extend(std::iter::repeat_n((pi, ri), speed));
            if out.len() > 200_000 {
                return out;
            }
        }
    }
    out
}

/// The speed in effect at (position, row).
fn speed_at(song: &Song, pos: usize, row: usize) -> u8 {
    let mut speed = song.speed;
    for (pi, &pat) in song.order.iter().enumerate().take(pos + 1) {
        let Some(p) = song.patterns.get(pat as usize) else { continue };
        for (ri, r) in p.rows.iter().enumerate() {
            if pi == pos && ri >= row {
                break;
            }
            for c in &r.cells {
                if let Some(Effect::Speed(n)) = c.effect {
                    speed = n;
                }
            }
        }
    }
    speed.max(1)
}

/// The audio source last submitted for which an emulated capture is available.
/// A partial song or composer draft has its own starting point and instrument state.
enum ScopeSource {
    Song { song: Song, target: Target },
    Recording { run: Arc<Result<MachineRun, String>>, mute: Mute },
}

/// Locate a heard sample pair among the captured hardware frames. A machine
/// frame can differ by one sample from its neighbour at the output rate.
fn sample_frame(lengths: &[usize], mut sample: usize) -> Option<usize> {
    lengths.iter().position(|&length| {
        if sample < length {
            true
        } else {
            sample -= length;
            false
        }
    })
}

pub struct MusicStudio {
    pub open: bool,
    tab: Tab,
    composer: composer::Composer,
    compact_composer: bool,
    compact_desk_open: bool,
    compact_desk_signals: bool,
    song: Song,
    bank: Option<cues::Bank>,
    new_cue_name: String,
    name: String,
    pub(super) source: Option<(PathBuf, Vec<u8>)>,
    undo: Vec<Song>,
    redo: Vec<Song>,
    tracker: tracker::Tracker,
    roll: roll::RollView,
    piano: piano::PianoView,
    machines: machines::Machines,
    scopes: scopes::Scopes,
    live_scopes: live_scopes::LiveScopes,
    scope_source: Option<(u64, ScopeSource)>,
    instruments: instruments::Instruments,
    beeper: beeper::BeeperEditor,
    /// The 48K beeper preview's options, and the tag of its play (0: none).
    beeper48: beeper48::Beeper48,
    beeper48_tag: u64,
    preview: Option<MusicPreview>,
    rate: u32,
    play: Option<PlayInfo>,
    next_tag: u64,
    status: String,
    warnings: Vec<String>,
    export_label: String,
    export_org: u16,
    export_player: bool,
    export: Option<(u64, Result<String, String>)>,
}

impl Default for MusicStudio {
    fn default() -> Self {
        MusicStudio {
            open: false,
            tab: Tab::Tracker,
            composer: composer::Composer::new(),
            compact_composer: false,
            compact_desk_open: false,
            compact_desk_signals: false,
            song: zx_music::demo_song(),
            bank: None,
            new_cue_name: String::new(),
            name: "demo".into(),
            source: None,
            undo: Vec::new(),
            redo: Vec::new(),
            tracker: tracker::Tracker::default(),
            roll: roll::RollView::default(),
            piano: piano::PianoView::default(),
            machines: machines::Machines::default(),
            scopes: scopes::Scopes::default(),
            live_scopes: live_scopes::LiveScopes::default(),
            scope_source: None,
            instruments: instruments::Instruments::default(),
            beeper: beeper::BeeperEditor::default(),
            beeper48: beeper48::Beeper48::default(),
            beeper48_tag: 0,
            preview: None,
            rate: 48_000,
            play: None,
            next_tag: 1,
            status: String::new(),
            warnings: Vec::new(),
            export_label: "music".into(),
            export_org: 0x8000,
            export_player: true,
            export: None,
        }
    }
}

impl MusicStudio {
    pub(super) fn asset_name(&self) -> String {
        match &self.bank { Some(bank) => format!("{}.fcues",bank.filename), None => format!("{}.pt3",self.name) }
    }

    pub(super) fn asset_bytes(&self) -> Result<Vec<u8>,String> {
        if let Some(bank) = &self.bank { return bank.save(&self.song); }
        if self.machines.ts_second.is_some() { return Err("Use Machines to export the TurboSound arrangement or choose a single AY song.".into()); }
        zx_music::to_pt3(&self.song).map_err(|e| e.to_string())
    }

    /// The sound output's preview input (None: no sound device).
    pub fn set_audio(&mut self, out: Option<crate::audio::Preview>) {
        self.rate = out.as_ref().map_or(48_000, |o| o.rate);
        self.preview = out.map(MusicPreview::new);
    }

    pub fn selected_view(&self) -> Tab { self.tab }

    pub(super) fn select_editor(&mut self, tab: Tab) {
        if Tab::MUSIC_VIEWS.contains(&tab) && !matches!(tab, Tab::Composer | Tab::SignalMonitors) {
            self.tab = tab;
        }
    }

    /// Open and play the song (visual tests).
    pub fn open_playing(&mut self) {
        self.play_all();
    }

    fn forget_stopped_capture(&mut self) {
        if !self.preview.as_ref().is_some_and(|p| p.state().playing) {
            self.scope_source = None;
            self.live_scopes.last_playing = None;
        }
    }

    /// Record the song before an edit.
    fn checkpoint(&mut self) {
        self.forget_stopped_capture();
        self.undo.push(self.song.clone());
        if self.undo.len() > 300 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.forget_stopped_capture();
            self.redo.push(std::mem::replace(&mut self.song, s));
            self.tracker.clamp(&self.song);
        }
    }

    fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.forget_stopped_capture();
            self.undo.push(std::mem::replace(&mut self.song, s));
            self.tracker.clamp(&self.song);
        }
    }

    /// A file the user picked (.pt3, or the text format).
    pub fn file_opened(&mut self, path: PathBuf, bytes: Vec<u8>) {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("fcues")) {
            match cues::Bank::load(&bytes, name) {
                Ok((bank, song)) => {
                    self.source = Some((path.clone(),bytes.clone()));
                    self.bank = Some(bank);
                    self.song = song;
                    self.machines.ts_second = None;
                    self.new_cue_name.clear();
                    self.reset_cue_view();
                    self.tab = Tab::Cues;
                    self.status = format!("Opened {}", path.display());
                }
                Err(e) => self.status = format!("{}: {e}", path.display()),
            }
            return;
        }
        let mut second_part = None;
        let is_pt3 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pt3"))
            || bytes.starts_with(b"ProTracker")
            || bytes.starts_with(b"Vortex");
        let result = if bytes.starts_with(b"MThd") {
            // U6.1: a MIDI file, through the voice allocator.
            zx_music::midi::import_midi(&bytes, &zx_music::midi::MidiImportOptions::default()).map(|imp| {
                let mut w = vec![format!(
                    "MIDI: {} notes from {} tracks, {} placed, {} lost",
                    imp.placed.len(),
                    imp.file.tracks,
                    imp.placed.len() - imp.lost,
                    imp.lost
                )];
                w.extend(imp.warnings);
                (imp.song, w)
            })
        } else if is_pt3 {
            // A TurboSound file holds two modules, one per AY.
            let second = [&b"ProTracker 3"[..], &b"Vortex Tracker II"[..]]
                .iter()
                .filter_map(|h| bytes.windows(h.len()).skip(100).position(|w| w == *h).map(|i| i + 100))
                .min();
            match second {
                Some(k) => zx_music::from_pt3(&bytes[..k]).map_err(|e| e.to_string()).map(|(s, mut w)| {
                    match zx_music::from_pt3(&bytes[k..]) {
                        Ok((b, _)) => {
                            second_part = Some(b);
                            w.push("TurboSound: AY 2's module is the Machines tab's AY 2 part".into());
                        }
                        Err(e) => w.push(format!("TurboSound: AY 2's module: {e}")),
                    }
                    (s, w)
                }),
                None => zx_music::from_pt3(&bytes).map_err(|e| e.to_string()),
            }
        } else {
            let text = String::from_utf8_lossy(&bytes);
            zx_music::text::from_text(&text).map(|s| (s, Vec::new())).map_err(|e| e.to_string())
        };
        match result {
            Ok((song, warnings)) => {
                if self.bank.take().is_some() {
                    self.reset_cue_view();
                    self.tab = Tab::Tracker;
                } else {
                    self.checkpoint();
                }
                self.composer.clear_draft();
                self.machines.ts_second = second_part;
                self.song = song;
                self.source = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pt3")).then(|| (path.clone(), bytes));
                self.name = name.clone();
                self.export_label = zx_gfx::export::label(&name);
                self.tracker = tracker::Tracker::default();
                self.roll.reset_viewport();
                self.scope_source = None;
                self.live_scopes.last_playing = None;
                self.status = format!("Opened {}", path.display());
                self.warnings = warnings;
                self.stop();
            }
            Err(e) => self.status = format!("{}: {e}", path.display()),
        }
    }

    fn stop(&mut self) {
        self.piano.clear();
        if let Some(p) = &self.preview {
            p.stop();
        }
        self.play = None;
    }

    /// On a new transport, show its analysis target when it is one of the
    /// configured A/B machines. A manual inspection keeps its target.
    fn follow_scope_target(&mut self, target: Target) {
        if self.scopes.follow_playback && self.machines.heard() != target {
            if self.machines.a == target {
                self.machines.use_b = false;
            } else if self.machines.b == target {
                self.machines.use_b = true;
            }
        }
    }

    /// Play `song` (derived from the edited one); `map` turns its
    /// (position, row) back into the edited song's.
    fn play_song(
        &mut self,
        song: &Song,
        looping: bool,
        start: (usize, usize),
        map: impl Fn(usize, usize) -> (usize, usize),
    ) {
        let Some(p) = &self.preview else {
            self.status = "No sound output: previews are off".into();
            return;
        };
        match zx_music::to_pt3(song) {
            Ok(module) => {
                let tag = self.next_tag;
                self.next_tag += 1;
                let tl: Vec<(usize, usize)> =
                    timeline(song, start, song.speed).into_iter().map(|(pos, row)| map(pos, row)).collect();
                let loop_frame = looping.then(|| {
                    let lp = song.loop_position as usize;
                    timeline(song, (0, 0), song.speed).iter().position(|&(pos, _)| pos >= lp).unwrap_or(0)
                });
                p.play_module(module, looping, tag);
                self.scope_source = Some((tag, ScopeSource::Song { song: song.clone(), target: Target::Ay128k }));
                self.follow_scope_target(Target::Ay128k);
                self.play = Some(PlayInfo { tag, timeline: tl, loop_frame });
            }
            Err(e) => self.status = format!("Cannot play: {e}"),
        }
    }

    /// The whole song as a 48K without an AY plays it: two beeper voices
    /// (b2_), converted with the options of the 48K menu, looping.
    fn play_beeper48(&mut self) {
        let Some(p) = &self.preview else {
            self.status = "No sound output: previews are off".into();
            return;
        };
        let tag = self.next_tag;
        self.next_tag += 1;
        let song = &self.song;
        let lp = song.loop_position as usize;
        let tl = timeline(song, (0, 0), song.speed);
        let loop_frame = Some(tl.iter().position(|&(pos, _)| pos >= lp).unwrap_or(0));
        p.play_beeper(song, zx_music::beeper_music::BeeperOptions { looping: true, ..self.beeper48.opts }, tag);
        self.play = Some(PlayInfo { tag, timeline: tl, loop_frame });
        // A machine run uses the default converter. Custom conversions are
        // analysed from the actual output samples instead.
        self.scope_source = (self.beeper48.opts == Default::default())
            .then(|| (tag, ScopeSource::Song { song: song.clone(), target: Target::Beeper48k }));
        self.beeper48_tag = tag;
        self.follow_scope_target(Target::Beeper48k);
    }

    /// The whole song from the start, looping.
    fn play_all(&mut self) {
        let song = self.song.clone();
        self.play_song(&song, true, (0, 0), |p, r| (p, r));
    }

    /// The pattern at `pos`, looping.
    fn play_pattern(&mut self, pos: usize) {
        let Some(&pat) = self.song.order.get(pos) else { return };
        let song =
            Song { order: vec![pat], loop_position: 0, speed: speed_at(&self.song, pos, 0), ..self.song.clone() };
        self.play_song(&song, true, (0, 0), move |_, r| (pos, r));
    }

    /// From (position, row) to the end, then looping as the song does.
    fn play_from(&mut self, pos: usize, row: usize) {
        let s = &self.song;
        let Some(&pat) = s.order.get(pos) else { return };
        let Some(p) = s.patterns.get(pat as usize) else { return };
        let mut song = s.clone();
        song.speed = speed_at(s, pos, row);
        let mut order: Vec<u8> = s.order[pos..].to_vec();
        if row > 0 {
            if s.patterns.len() >= 85 {
                self.status = "No free pattern for playing from a row: playing the pattern".into();
                return self.play_pattern(pos);
            }
            let rows = p.rows[row.min(p.rows.len() - 1)..].to_vec();
            song.patterns.push(Pattern { rows });
            order[0] = (song.patterns.len() - 1) as u8;
        }
        song.loop_position = (s.loop_position as usize).saturating_sub(pos) as u8;
        song.order = order;
        self.play_song(&song, true, (0, 0), move |p, r| (p + pos, if p == 0 { r + row } else { r }));
    }

    /// One note with a sample and ornament (for note entry and the
    /// instrument editors).
    fn preview_note(&mut self, note: u8, sample: u8, ornament: u8) {
        let mut pat = Pattern::new(32);
        pat.rows[0].cells[0] = zx_music::Cell {
            note: Note::On(note),
            sample: Some(sample),
            ornament: Some(ornament),
            ..Default::default()
        };
        pat.rows[24].cells[0].note = Note::Off;
        let song = Song { order: vec![0], loop_position: 0, patterns: vec![pat], speed: 3, ..self.song.clone() };
        // Unused patterns of the song are left out, so the module is small.
        let Some(p) = &self.preview else { return };
        if let Ok(m) = zx_music::to_pt3(&song) {
            p.play_module(m, false, 0);
            self.play = None;
        }
    }

    /// The (position, row) playing now, if a song preview runs.
    fn playing_at(&self) -> Option<(usize, usize)> {
        let st = self.preview.as_ref()?.state();
        let info = self.play.as_ref()?;
        (st.playing && st.tag == info.tag).then(|| info.at(st.frame)).flatten()
    }

    /// Every frame: closed, the preview stops; playing, the grid follows.
    pub fn update(&mut self, ctx: &egui::Context, dock_open: bool, scopes_visible: bool) {
        let open = self.open || dock_open;
        if !scopes_visible && (!self.open || self.tab != Tab::Scopes) && let Some(preview) = &self.preview {
            preview.enable_channel_scopes(false);
        }
        if self.piano.abandoned(ctx) || (!open && !self.piano.notes().is_empty()) {
            self.piano.clear();
            if let Some(p) = &self.preview { p.release_piano(); }
        }
        if !open {
            if self.preview.as_ref().is_some_and(|p| p.state().playing) {
                self.stop();
            }
            return;
        }
        if self.preview.as_ref().is_some_and(|p| p.state().playing) {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    /// The music studio tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        if ui.button("Open Music workspace").clicked() {
            actions.push(Action::ShowTab(crate::config::TabId::Music));
        }
        let playing = self.preview.as_ref().is_some_and(|p| p.state().playing);
        self.toolbar(ui, actions, playing);
        ui.separator();
        self.body(self.tab, ui, assembler, actions);
    }

    fn body(&mut self, view: Tab, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        match view {
            Tab::Tracker => self.tracker_tab(ui),
            Tab::Cues => self.cues_tab(ui, actions),
            Tab::PianoRoll => self.roll_tab(ui, self.playing_at()),
            Tab::Piano => self.piano_tab(ui),
            Tab::Machines => self.machines_tab(ui, actions),
            Tab::Scopes => self.analysis_tab(ui),
            Tab::Samples => self.samples_tab(ui),
            Tab::Ornaments => self.ornaments_tab(ui),
            Tab::BeeperEffects => self.effects_tab(ui, assembler, actions),
            Tab::MusicExport => self.export_tab(ui, assembler, actions),
            _ => unreachable!("not a song editor view: {view:?}"),
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, playing: bool) {
        ui.horizontal_wrapped(|ui| {
            for (t, label) in [
                (Tab::Tracker, "🎹 Tracker"),
                (Tab::Cues, "Cues"),
                (Tab::PianoRoll, "Piano roll"),
                (Tab::Piano, "Piano"),
                (Tab::Machines, "Machines"),
                (Tab::Scopes, "Scopes"),
                (Tab::Samples, "Samples"),
                (Tab::Ornaments, "Ornaments"),
                (Tab::BeeperEffects, "🔊 Beeper effects"),
                (Tab::MusicExport, "📝 Export"),
            ] {
                ui.selectable_value(&mut self.tab, t, RichText::new(label).strong()).on_hover_text(super::help::tasks::for_tab(t).tip);
            }
        });
        self.transport(ui, actions, playing, false);
    }

    pub(in crate::ui) fn docked(&mut self, view: Tab, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        let playing = self.preview.as_ref().is_some_and(|p| p.state().playing);
        self.transport(ui, actions, playing, true);
        ui.separator();
        self.body(view, ui, assembler, actions);
    }

    fn transport(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, playing: bool, docked: bool) {
        self.cue_selector(ui, actions);
        ui.horizontal_wrapped(|ui| {
            if ui.button("▶ Song").on_hover_text("Play the song from the start (looping)").clicked() {
                self.play_all();
            }
            if ui.button("▶ Pattern").clicked() {
                let pos = self.tracker.pos;
                self.play_pattern(pos);
            }
            if ui.button("▶ From row").on_hover_text("Space in the pattern").clicked() {
                let (pos, row) = (self.tracker.pos, self.tracker.row);
                self.play_from(pos, row);
            }
            if ui
                .button("▶ 48K beeper")
                .on_hover_text(
                    "The song as a 48K without an AY plays it: melody and bass on the beeper (Kit module beep2)",
                )
                .clicked()
            {
                self.play_beeper48();
            }
            let report = self.preview.as_ref().and_then(|p| p.state().beeper);
            let mut changed = false;
            ui.menu_button("⚙", |ui| changed = self.beeper48.ui(ui, report.as_ref()))
                .response
                .on_hover_text("The 48K beeper version's options");
            let beeper_on = self.preview.as_ref().is_some_and(|p| {
                let st = p.state();
                st.playing && st.tag == self.beeper48_tag
            });
            if changed && beeper_on {
                self.play_beeper48();
            }
            if ui.add_enabled(playing, egui::Button::new("⏹ Stop")).clicked() {
                self.stop();
            }
            ui.separator();
            if self.bank.is_some() {
                if ui.button("Manage cues").clicked() {
                    if docked { actions.push(Action::ShowTab(Tab::Cues)); } else { self.tab = Tab::Cues; }
                }
            } else if ui.button("New").clicked() {
                self.machines.ts_second = None;
                self.composer.clear_draft();
                self.checkpoint();
                self.song = Song {
                    samples: {
                        let mut s = vec![None; 32];
                        s[1] = Some(zx_music::Sample::constant(zx_music::SampleTick::default()));
                        s
                    },
                    ..Song::default()
                };
                self.name = "song".into();
                self.source = None;
                self.tracker = tracker::Tracker::default();
                self.roll.reset_viewport();
                self.scope_source = None;
                self.live_scopes.last_playing = None;
                self.stop();
            }
            if self.bank.is_some() {
                ui.menu_button("📂 Open…", |ui| {
                    ui.label("Save your cue bank to keep changes before opening another file.");
                    if ui.button("Choose another file…").clicked() {
                        ui.close();
                        actions.push(Action::MusicOpen);
                    }
                });
            } else if ui.button("📂 Open…").on_hover_text("Open a cue bank, PT3, MIDI or Ferrite song text").clicked() {
                actions.push(Action::MusicOpen);
            }
            if ui.button(if self.bank.is_some() { "Cue .pt3…" } else { "💾 .pt3…" }).clicked() {
                match zx_music::to_pt3(&self.song) {
                    Ok(m) => {
                        let name = format!("{}.pt3", self.name);
                        actions.push(if self.bank.is_some() || self.machines.ts_second.is_some() { Action::SaveBytes {name,data:m} } else { Action::SaveMusicAs {name,data:m} });
                    }
                    Err(e) => self.status = format!("Cannot write a module: {e}"),
                }
            }
            if ui.button(if self.bank.is_some() { "Cue text…" } else { "💾 Text…" }).on_hover_text("One line per row: diffs and merges well").clicked() {
                let t = zx_music::text::to_text(&self.song);
                actions.push(Action::SaveBytes { name: format!("{}.txt", self.name), data: t.into_bytes() });
            }
            if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("↩")).on_hover_text("Undo (Ctrl+Z)").clicked()
            {
                self.undo();
            }
            if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("↪")).on_hover_text("Redo (Ctrl+Y)").clicked()
            {
                self.redo();
            }
        });
        if !self.status.is_empty() || !self.warnings.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&self.status).weak());
                if !self.warnings.is_empty() {
                    ui.label(
                        RichText::new(format!("⚠ {} import notes", self.warnings.len()))
                            .color(ui.visuals().warn_fg_color),
                    )
                    .on_hover_text(self.warnings.join("\n"));
                }
            });
        }
    }

    fn song_settings(&mut self, ui: &mut egui::Ui) {
        let before = self.song.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Title");
            ui.add(egui::TextEdit::singleline(&mut self.song.title).desired_width(160.0).char_limit(32));
            ui.label("Author");
            ui.add(egui::TextEdit::singleline(&mut self.song.author).desired_width(120.0).char_limit(32));
            ui.label("Speed");
            ui.add(egui::DragValue::new(&mut self.song.speed).range(1..=255)).on_hover_text("Frames per row");
            ui.label("PT3 version 3.");
            ui.add(egui::DragValue::new(&mut self.song.version).range(0..=9))
                .on_hover_text("Player quirks: 3.3 and older use the old note tables, 3.6+ start a portamento from the current slide...");
            egui::ComboBox::from_id_salt("music-table")
                .selected_text(tone_table_name(self.song.tone_table))
                .show_ui(ui, |ui| {
                    for t in 0..4 {
                        ui.selectable_value(&mut self.song.tone_table, t, tone_table_name(t));
                    }
                });
            ui.checkbox(&mut self.song.vortex_header, "Vortex header");
        });
        if self.song != before {
            let after = std::mem::replace(&mut self.song, before);
            self.checkpoint();
            self.song = after;
        }
    }

    fn tracker_tab(&mut self, ui: &mut egui::Ui) {
        self.song_settings(ui);
        let at = self.playing_at();
        let regs = self.preview.as_ref().map(|p| p.state()).filter(|s| s.playing).map(|s| s.regs);
        let controls = |ui: &mut egui::Ui| {
            meters(ui, regs.as_ref());
            ui.separator();
            self.tracker.side_panel(ui, &self.song);
        };
        if ui.available_width() > 740.0 {
            egui::Panel::right("music-meters").resizable(false).exact_size(178.0).show(ui, controls);
        } else {
            ui.collapsing("AY meters and tracker controls", controls);
        }
        egui::CentralPanel::default_margins().show(ui, |ui| {
            let mut out = tracker::Out::default();
            self.tracker.positions(ui, &self.song, at, false, &mut out);
            self.tracker.grid(ui, &self.song, at, &mut out);
            self.apply(out);
        });
    }

    /// Carry out what the tracker asked for.
    fn apply(&mut self, out: tracker::Out) {
        if let Some(f) = out.edit {
            self.checkpoint();
            f(&mut self.song);
            self.tracker.clamp(&self.song);
        }
        if out.undo {
            self.undo();
        }
        if out.redo {
            self.redo();
        }
        if let Some((note, sample, orn)) = out.preview_note {
            self.preview_note(note, sample, orn);
        }
        if out.play_from {
            if self.preview.as_ref().is_some_and(|p| p.state().playing) {
                self.stop();
            } else {
                let (pos, row) = (self.tracker.pos, self.tracker.row);
                self.play_from(pos, row);
            }
        }
    }

    /// The piano roll of the tracker's position (the same song: edits go
    /// through the same undo).
    fn roll_tab(&mut self, ui: &mut egui::Ui, at: Option<(usize, usize)>) {
        let at = at.filter(|&(pos, _)| pos < self.song.order.len());
        let mut reveal = false;
        if self.roll.follow && let Some((pos, _)) = at && pos != self.tracker.pos {
            self.tracker.pos = pos;
            self.tracker.clamp(&self.song);
            reveal = true;
        }
        let selected = self.tracker.pos;
        let mut out = tracker::Out::default();
        self.tracker.positions(ui, &self.song, at, reveal, &mut out);
        if at.is_some() && self.tracker.pos != selected {
            // Keep the position the musician just chose available for editing.
            self.roll.follow = false;
        }
        let playing = at.filter(|&(pos, _)| pos == self.tracker.pos).map(|(_, row)| row);
        let mut row = self.tracker.row;
        self.roll.ui(ui, &self.song, self.tracker.pos, &mut row, playing, &mut self.tracker.sample, &mut out);
        self.tracker.row = row;
        if at.is_some() {
            // A one-note audition would replace the song in the preview worker.
            out.preview_note = None;
        }
        self.apply(out);
    }

    fn piano_tab(&mut self, ui: &mut egui::Ui) {
        let changed = egui::ScrollArea::vertical().id_salt("music-piano").show(ui, |ui| {
            self.piano.ui(ui, &self.song, &mut self.tracker.keymap, &mut self.tracker.octave)
        }).inner;
        if changed { self.play_piano_keys(); }
    }

    pub(in crate::ui) fn keyboard_strip(&mut self, ui: &mut egui::Ui) {
        let input = self.piano.keyboard(ui, &self.song, &self.tracker.keymap, &mut self.tracker.octave, true);
        if input.chord_changed {
            self.play_piano_keys();
        }
        if self.tab == Tab::Tracker && let Some(pitch) = input.clicked_pitch {
            let mut out = tracker::Out::default();
            if self.tracker.choose_open_pitch(ui, &self.song, pitch, &mut out) {
                // The piano already sounded this note on press and released it on mouse-up.
                out.preview_note = None;
                self.apply(out);
            }
        }
    }

    fn play_piano_keys(&mut self) {
        let notes = self.piano.notes();
        let Some(preview) = &self.preview else {
            if !notes.is_empty() { self.status = "No sound output: previews are off".into(); }
            return;
        };
        if notes.is_empty() {
            preview.release_piano();
            return;
        }
        match piano::chord_module(&self.song, notes, self.tracker.sample, self.tracker.ornament) {
            Ok(module) => {
                self.play = None;
                preview.play_piano(module, self.piano.ay_clock());
            }
            Err(e) => self.status = format!("Could not play the piano: {e}"),
        }
    }

    fn machines_tab(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.machines.rate = self.rate;
        let song = self.song.clone();
        let out = egui::ScrollArea::vertical().id_salt("music-machines").show(ui, |ui| self.machines.ui(ui, &song)).inner;
        if out.play {
            self.play_machine();
        }
        if out.wav {
            match self.machines.mix(&song) {
                Ok((audio, rate)) => {
                    let t = self.machines.heard().name().to_lowercase().replace([' ', '(', ')'], "-");
                    actions.push(Action::SaveBytes {
                        name: format!("{}-{}.wav", self.name, t.trim_matches('-')),
                        data: zx_music::render::wav(&audio, 2, rate),
                    });
                }
                Err(e) => self.status = e,
            }
        }
        if let Some(b) = out.fold {
            let (folded, rep) = zx_music::turbosound::fold(&self.song, &b);
            self.checkpoint();
            self.song = folded;
            self.tracker.clamp(&self.song);
            self.status = format!("TurboSound folded to one AY: {} of AY 2's notes moved, {} lost", rep.moved, rep.lost);
            self.warnings = rep.warnings;
        }
    }

    fn play_machine(&mut self) {
        let target = self.machines.heard();
        let capture = self.machines.run(&self.song, target);
        match (capture.as_ref(), &self.preview) {
            (Ok(run), Some(preview)) => {
                let tag = self.next_tag;
                self.next_tag += 1;
                preview.play_recording(self.machines.mix_run(run), tag);
                self.play = None;
                self.scope_source = Some((tag, ScopeSource::Recording { run: capture, mute: self.machines.mute_mask() }));
                self.status = format!("Playing {} (the emulator's audio)", target.name());
            }
            (Err(error), _) => self.status = error.clone(),
            (Ok(_), None) => self.status = "No sound output: previews are off".into(),
        }
    }

    fn analysis_tab(&mut self, ui: &mut egui::Ui) {
        self.machines.rate = self.rate;
        let previous_target = self.machines.heard();
        ui.horizontal_wrapped(|ui| {
            ui.label("Analysing");
            ui.selectable_value(&mut self.machines.use_b, false, format!("A: {}", self.machines.a.name()));
            ui.selectable_value(&mut self.machines.use_b, true, format!("B: {}", self.machines.b.name()));
            ui.label(RichText::new("(the Machines tab picks A and B)").weak());
        });
        let target = self.machines.heard();
        let state = self.preview.as_ref().map(|p| p.state()).unwrap_or_default();
        let source = self.scope_source.as_ref().filter(|(tag, _)| *tag == state.tag).map(|(_, source)| source);
        let played_target = match source {
            Some(ScopeSource::Recording { run, .. }) => run.as_ref().as_ref().ok().map(|r| r.target),
            Some(ScopeSource::Song { target, .. }) => Some(*target),
            None if state.tag != 0 && state.tag == self.beeper48_tag => Some(Target::Beeper48k),
            None => None,
        };
        if target != previous_target && state.playing && played_target != Some(target) {
            self.scopes.follow_playback = false;
        }
        let was_following = self.scopes.follow_playback;
        let mut mute = self.machines.mute_mask();
        let mut playing_frame = None;
        let capture = match source {
            Some(ScopeSource::Recording { run, mute: heard_mute })
                if run.as_ref().as_ref().is_ok_and(|r| r.target == target) => {
                mute = *heard_mute;
                if state.playing && let Ok(r) = run.as_ref() {
                    playing_frame = sample_frame(&r.frame_samples, state.heard_samples);
                }
                Some(run.clone())
            }
            Some(ScopeSource::Song { song, target: played }) if *played == target
                && (target == Target::Beeper48k || self.machines.stereo == zx::StereoMode::Abc) => {
                // The toolbar plays the whole mix, independently of mute/solo on Machines.
                mute = Mute::NONE;
                let run = self.machines.run(song, target);
                if state.playing && let Ok(r) = run.as_ref() {
                    playing_frame = if target == Target::Beeper48k {
                        sample_frame(&r.frame_samples, state.heard_samples)
                    } else {
                        let frame = r.init_frames.saturating_add(state.frame as usize);
                        (frame < r.frame_samples.len()).then_some(frame)
                    };
                }
                Some(run)
            }
            _ => None,
        };
        egui::ScrollArea::vertical().id_salt("music-scopes").show(ui, |ui| {
            let live = self.scopes.follow_playback && if state.playing {
                playing_frame.is_none()
            } else {
                self.live_scopes.last_playing.is_some() && previous_target == target
            };
            if let Some(preview) = &self.preview {
                preview.enable_channel_scopes(live && state.playing && state.ay_clock.is_some());
            }
            if live {
                self.live_audition_scopes(ui, &state);
            } else {
                self.live_scopes.last_playing = None;
                let run = capture.unwrap_or_else(|| self.machines.run(&self.song, target));
                match run.as_ref() {
                    Ok(r) => self.scopes.ui(ui, &run, r, mute, playing_frame),
                    Err(e) => { ui.label(RichText::new(e).color(ui.visuals().warn_fg_color)); }
                }
            }
        });
        if state.playing && !was_following && self.scopes.follow_playback && let Some(target) = played_target {
            self.follow_scope_target(target);
        }
    }

    /// Headless scripts and visual tests (`--open-window music:SPEC`):
    /// `tracker`, `roll`, `piano`, `machines`, `scopes`; `ab:A,B`
    /// (128k, 48k, pentagon, ts, beeper); `hear:b`; `frame:N`;
    /// `clock:128k|pentagon|48k=MHZ`; `keys:protracker|vortex|musical`;
    /// `solo:N`, `mute:N`; `edit-demo` (a note drawn in the piano roll).
    pub fn open_view(&mut self, spec: &str) {
        let target = |s: &str| match s {
            "48k" => zx_music::studio::Target::Ay48k,
            "pentagon" => zx_music::studio::Target::Pentagon,
            "ts" => zx_music::studio::Target::TurboSound,
            "beeper" => zx_music::studio::Target::Beeper48k,
            _ => zx_music::studio::Target::Ay128k,
        };
        match spec.split_once(':').unwrap_or((spec, "")) {
            ("tracker", _) => self.tab = Tab::Tracker,
            ("cues", _) => self.tab = Tab::Cues,
            ("roll" | "piano-roll", _) => self.tab = Tab::PianoRoll,
            ("piano", _) => self.tab = Tab::Piano,
            ("machines", _) => self.tab = Tab::Machines,
            ("scopes", _) => self.tab = Tab::Scopes,
            ("samples", _) => self.tab = Tab::Samples,
            ("ornaments", _) => self.tab = Tab::Ornaments,
            ("beeper-effects", _) => self.tab = Tab::BeeperEffects,
            ("export", _) => self.tab = Tab::MusicExport,
            ("ab", v) => {
                let (a, b) = v.split_once(',').unwrap_or((v, "beeper"));
                self.machines.a = target(a);
                self.machines.b = target(b);
            }
            ("hear", v) => self.machines.use_b = v == "b",
            ("frame", v) => self.scopes.frame = v.parse().unwrap_or(0),
            ("clock", v) => {
                self.piano.clock = match v {
                    "pentagon" => piano::ClockChoice::Pentagon,
                    v if v.starts_with("48k") => {
                        if let Some(mhz) = v.strip_prefix("48k=").and_then(|m| m.parse::<f64>().ok()) {
                            self.piano.clock48 = mhz * 1e6;
                        }
                        piano::ClockChoice::Ay48k
                    }
                    _ => piano::ClockChoice::Spectrum128k,
                }
            }
            ("keys", v) => {
                use zx_music::keymap::{KeyMap, Preset};
                self.tracker.keymap = KeyMap::preset(match v {
                    "protracker" => Preset::ProTracker,
                    "musical" => Preset::Musical,
                    _ => Preset::VortexTracker,
                });
            }
            ("solo", v) => {
                if let Ok(c) = v.parse::<usize>() {
                    self.machines.solo[c.min(5)] = true;
                }
            }
            ("mute", v) => {
                if let Ok(c) = v.parse::<usize>() {
                    self.machines.mute[c.min(5)] = true;
                }
            }
            ("edit-demo", _) => {
                // A note drawn in the piano roll (channel B, row 6, G-4 for
                // 4 rows): the tracker shows it in the same cells.
                let pat = self.song.order.first().copied().unwrap_or(0) as usize;
                self.checkpoint();
                roll::draw_edit(pat, 1, 6, 4, 43, 1)(&mut self.song);
                self.tracker.pos = 0;
                self.tracker.row = 6;
            }
            _ => {}
        }
    }

    fn samples_tab(&mut self, ui: &mut egui::Ui) {
        let mut song = self.song.clone();
        let mut preview = None;
        self.instruments.samples(ui, &mut song, self.tracker.octave, &mut preview);
        self.commit(song);
        if let Some((n, s, o)) = preview {
            self.preview_note(n, s, o);
        }
    }

    fn ornaments_tab(&mut self, ui: &mut egui::Ui) {
        let mut song = self.song.clone();
        let mut preview = None;
        self.instruments.ornaments(ui, &mut song, self.tracker.octave, self.tracker.sample, &mut preview);
        self.commit(song);
        if let Some((n, s, o)) = preview {
            self.preview_note(n, s, o);
        }
    }

    /// Take an edited copy of the song (with undo).
    fn commit(&mut self, song: Song) {
        if song != self.song {
            self.checkpoint();
            self.song = song;
        }
    }

    fn effects_tab(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        let mut play = None;
        self.beeper.ui(ui, assembler, actions, &mut play);
        if let Some(effect) = play {
            match zx_music::beeper::render_audio(&effect, &zx_music::beeper::BeeperTiming::SPECTRUM_48K, self.rate) {
                Ok(mono) => {
                    if let Some(p) = &self.preview {
                        // Beeper level: the speaker alone is loud; keep it near the AY's.
                        p.play_audio(mono.iter().flat_map(|&v| [v * 0.5, v * 0.5]).collect());
                        self.play = None;
                    } else {
                        self.status = "No sound output: previews are off".into();
                    }
                }
                Err(e) => self.status = format!("{}: {e}", effect.name),
            }
        }
    }

    fn export_tab(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        if self.bank.is_some() {
            self.export_bank(ui, actions);
            ui.separator();
            ui.strong("Selected cue");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Label");
            ui.add(egui::TextEdit::singleline(&mut self.export_label).desired_width(120.0));
            ui.checkbox(&mut self.export_player, "With the Z80 player")
                .on_hover_text("pt3_init (HL = module), pt3_play once per interrupt, pt3_mute; uses AF BC DE HL IX");
            if self.export_player {
                ui.label("ORG");
                ui.add(egui::DragValue::new(&mut self.export_org).hexadecimal(4, false, true).prefix("$"));
            }
        });
        let key = super::studio::hash_of(&(
            zx_music::text::to_text(&self.song),
            &self.export_label,
            self.export_player,
            self.export_org,
        ));
        if self.export.as_ref().is_none_or(|(k, _)| *k != key) {
            let label = zx_gfx::export::label(&self.export_label);
            let r = if self.export_player {
                zx_music::export::music_asm(&[(label.as_str(), &self.song)], Some(self.export_org))
                    .map_err(|e| e.to_string())
            } else {
                zx_music::export::song_asm(&self.song, &label).map_err(|e| e.to_string())
            };
            self.export = Some((key, r));
        }
        let Some((_, r)) = &self.export else { return };
        let name = zx_gfx::export::label(&self.export_label);
        ui.horizontal_wrapped(|ui| match r {
            Ok(text) => {
                let module = zx_music::to_pt3(&self.song).map(|m| m.len()).unwrap_or(0);
                ui.label(format!("{} lines; module {module} bytes", text.lines().count()));
                if ui.button("📋 Copy").clicked() {
                    ui.ctx().copy_text(text.clone());
                    self.status = "Copied to the clipboard".into();
                }
                if ui.button("➡ Insert into the assembler").clicked() {
                    assembler.insert_text(text);
                    self.status = "Appended to the assembler's source".into();
                }
                if ui.button("Save player only…").on_hover_text("A relocatable PT3 player for registered songs. Includes all supported note tables.").clicked() {
                    let source = zx_music::z80player::player_source(&Default::default());
                    actions.push(Action::SaveBytes { name: "pt3-player.asm".into(), data: source.into_bytes() });
                }
                if ui.button("💾 Save .asm…").clicked() {
                    actions.push(Action::SaveBytes { name: format!("{name}.asm"), data: text.clone().into_bytes() });
                }
            }
            Err(e) => {
                ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("▶ Try it on the 128K")
                .on_hover_text("A tape that loads, prints the title and plays the song until a key is pressed")
                .clicked()
            {
                match zx_music::export::demo_tap(&self.song) {
                    Ok(tap) => {
                        actions.push(Action::RunTape {
                            name: format!("{name}.tap"),
                            data: tap,
                            model: Some(zx::Model::Spectrum128k),
                        });
                        self.status = "Loading the demo tape on the 128K".into();
                    }
                    Err(e) => self.status = format!("Cannot make the demo: {e}"),
                }
            }
            if ui.button("💾 Demo .tap…").clicked() {
                match zx_music::export::demo_tap(&self.song) {
                    Ok(tap) => actions.push(Action::SaveBytes { name: format!("{name}.tap"), data: tap }),
                    Err(e) => self.status = format!("Cannot make the demo: {e}"),
                }
            }
            if ui.button("💾 WAV…").on_hover_text("One pass of the song").clicked() {
                match zx_music::to_pt3(&self.song) {
                    Ok(m) => {
                        let secs = (self.song.duration_frames() as f64 / 50.0).clamp(1.0, 600.0);
                        let opts = zx_music::render::RenderOptions::default();
                        let audio = zx_music::render::render_module(&m, secs, &opts);
                        let wav = zx_music::render::wav(&audio, 2, opts.sample_rate);
                        actions.push(Action::SaveBytes { name: format!("{name}.wav"), data: wav });
                    }
                    Err(e) => self.status = format!("Cannot write a module: {e}"),
                }
            }
        });
        let problems = self.song.validate();
        if !problems.is_empty() {
            ui.label(RichText::new(format!("{} problems:", problems.len())).color(ui.visuals().warn_fg_color));
            for p in problems.iter().take(8) {
                ui.label(RichText::new(&p.message).small());
            }
        }
        ui.separator();
        if let Ok(text) = r {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                let mut t = text.as_str();
                ui.add(egui::TextEdit::multiline(&mut t).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
            });
        }
    }
}

fn tone_table_name(t: u8) -> &'static str {
    match t {
        0 => "0: Pro Tracker",
        1 => "1: Sound Tracker",
        2 => "2: ASM / PSC",
        _ => "3: Real sound",
    }
}

/// Live AY register meters.
fn meters(ui: &mut egui::Ui, regs: Option<&[u8; 14]>) {
    ui.label(RichText::new("AY").strong());
    let r = regs.copied().unwrap_or([0; 14]);
    for c in 0..3 {
        let period = r[2 * c] as u32 | ((r[2 * c + 1] as u32 & 0x0F) << 8);
        let vol = r[8 + c] & 0x0F;
        let env = r[8 + c] & 0x10 != 0;
        let tone = r[7] & (1 << c) == 0;
        let noise = r[7] & (8 << c) == 0;
        let note = if period > 0 && tone && (vol > 0 || env) {
            // AY clock 1.7734 MHz; period in 16-cycle units. A-4 (note
            // 45) is 440 Hz (U6.1: this said A-5 before).
            let hz = zx_music::tuning::period_hz(period as u16, zx_music::tuning::AyClock::Spectrum128k.hz());
            let n = zx_music::tuning::note_of_hz(hz).round();
            if (0.0..96.0).contains(&n) { zx_music::note_name(n as u8) } else { "   ".into() }
        } else {
            "---".into()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {note}", ['A', 'B', 'C'][c])).monospace());
            let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 12.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
            let level = if env { 1.0 } else { vol as f32 / 15.0 };
            let mut bar = rect;
            bar.set_width(rect.width() * level);
            let col = if env { Color32::from_rgb(200, 120, 255) } else { Color32::from_rgb(90, 200, 120) };
            ui.painter().rect_filled(bar, 2.0, col);
            ui.label(
                RichText::new(format!("{}{}", if tone { "T" } else { "·" }, if noise { "N" } else { "·" }))
                    .monospace()
                    .small(),
            );
        });
    }
    let env_period = r[11] as u16 | (r[12] as u16) << 8;
    ui.label(
        RichText::new(format!(
            "noise {:2}  env {:5}  shape {}",
            r[6] & 31,
            env_period,
            if r[13] == 0xFF { "-".into() } else { format!("{:X}", r[13] & 15) }
        ))
        .monospace()
        .small(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_follows_order_positions_and_preserves_the_edit_row_when_possible() {
        let mut music = MusicStudio::default();
        music.song.patterns = vec![Pattern::new(64), Pattern::new(8)];
        music.song.order = vec![0, 0, 1];
        music.tracker.row = 53;
        let ctx = egui::Context::default();
        let render = |music: &mut MusicStudio, at| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 430.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| music.roll_tab(ui, at)).textures_delta.clear();
        };
        render(&mut music, Some((1, 46))); // A repeated pattern is still a new order position.
        assert_eq!((music.tracker.pos, music.tracker.row), (1, 53));
        render(&mut music, Some((2, 0)));
        assert_eq!((music.tracker.pos, music.tracker.row), (2, 7));
        music.roll.follow = false;
        render(&mut music, Some((1, 0))); // The song loops while the musician stays where they browsed.
        assert_eq!(music.tracker.pos, 2);
        music.roll.follow = true;
        render(&mut music, Some((1, 4)));
        assert_eq!(music.tracker.pos, 1);
        render(&mut music, None);
        assert_eq!(music.tracker.pos, 1);
    }

    #[test]
    fn follows_the_configured_analysis_target_and_respects_manual_inspection() {
        let mut studio = MusicStudio::default();
        studio.follow_scope_target(Target::Beeper48k);
        assert!(studio.machines.use_b);
        studio.follow_scope_target(Target::Pentagon); // Neither configured machine.
        assert!(studio.machines.use_b);
        studio.scopes.follow_playback = false;
        studio.follow_scope_target(Target::Ay128k);
        assert!(studio.machines.use_b);
        studio.scopes.follow_playback = true;
        studio.follow_scope_target(Target::Ay128k);
        assert!(!studio.machines.use_b);
    }

    #[test]
    fn recorded_scopes_follow_sample_boundaries_without_wrapping() {
        let frames = [0, 959, 960, 959];
        assert_eq!(sample_frame(&frames, 0), Some(1));
        assert_eq!(sample_frame(&frames, 958), Some(1));
        assert_eq!(sample_frame(&frames, 959), Some(2));
        assert_eq!(sample_frame(&frames, 1919), Some(3));
        assert_eq!(sample_frame(&frames, 2878), None);
    }

    #[test]
    fn timeline_and_derived_songs() {
        let song = zx_music::demo_song();
        let tl = timeline(&song, (0, 0), song.speed);
        assert_eq!(tl.len() as u64, song.duration_frames());
        let info = PlayInfo { tag: 1, timeline: tl.clone(), loop_frame: Some(0) };
        assert_eq!(info.at(0), Some((0, 0)));
        assert_eq!(info.at(tl.len() as u64), Some((0, 0)), "loops");
        // Playing from a row: a derived song that is a valid module.
        let mut m = MusicStudio { song: song.clone(), ..MusicStudio::default() };
        m.play_from(1, 5);
        assert!(m.status.is_empty() || m.status.contains("No sound"), "{}", m.status);
        let pat = song.order[1] as usize;
        let rows = song.patterns[pat].rows[5..].to_vec();
        let mut d = song.clone();
        d.patterns.push(Pattern { rows });
        d.order = song.order[1..].to_vec();
        d.order[0] = (d.patterns.len() - 1) as u8;
        assert!(zx_music::to_pt3(&d).is_ok());
    }
}
