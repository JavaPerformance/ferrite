//! A game's AY cues share the active editor's sample and ornament tables.
//! Parked scores own only patterns, order and song settings. Switching cues
//! moves both instrument tables, so tracker, piano, composer and exporter
//! always see a normal, complete PT3 song.
use super::{Action, MusicStudio};
use serde::{Deserialize, Serialize};
use zx_music::{Ornament, Sample, Song};

const FORMAT: &str = "ferrite-cues-v1";

struct Cue {
    label: String,
    parked: Option<Song>,
}

pub(super) struct Bank {
    cues: Vec<Cue>,
    active: usize,
    pub filename: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BankFile {
    format: String,
    selected: String,
    samples: Vec<Option<Sample>>,
    ornaments: Vec<Option<Ornament>>,
    cues: Vec<SavedCue>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedCue {
    label: String,
    score: Song,
}

fn check_song(song: &Song, label: &str) -> Result<(), String> {
    if let Some(error) = song.validate().first() {
        return Err(format!("{label}: {error}"));
    }
    Ok(())
}

impl Bank {
    pub fn new(song: &Song) -> Self {
        let mut bank = Self { cues: Vec::new(), active: 0, filename: "game-music".into() };
        bank.cues.push(Cue { label: bank.next_label(&song.title), parked: None });
        bank
    }

    fn next_label(&self, name: &str) -> String {
        let suffix = zx_gfx::export::label(&name.trim().to_ascii_lowercase());
        let base = format!(
            "cue_{}",
            if suffix.trim_matches('_').is_empty() { "song" } else { suffix.trim_start_matches('_') }
        );
        let mut label = base.clone();
        let mut n = 2;
        while self.cues.iter().any(|c| c.label.eq_ignore_ascii_case(&label)) {
            label = format!("{base}_{n}");
            n += 1;
        }
        label
    }

    pub fn active_label(&self) -> &str {
        &self.cues[self.active].label
    }

    fn score<'a>(&'a self, index: usize, current: &'a Song) -> &'a Song {
        self.cues[index].parked.as_ref().unwrap_or(current)
    }

    fn select(&mut self, index: usize, current: &mut Song) {
        if index == self.active {
            return;
        }
        let mut next = self.cues[index].parked.take().expect("only the selected score lives in the editor");
        std::mem::swap(&mut current.samples, &mut next.samples);
        std::mem::swap(&mut current.ornaments, &mut next.ornaments);
        self.cues[self.active].parked = Some(std::mem::replace(current, next));
        self.active = index;
    }

    fn add(&mut self, name: &str, current: &mut Song) {
        let score = Song {
            title: name.to_owned(),
            author: current.author.clone(),
            version: current.version,
            tone_table: current.tone_table,
            vortex_header: current.vortex_header,
            speed: current.speed,
            samples: Vec::new(),
            ornaments: Vec::new(),
            ..Song::default()
        };
        self.cues.push(Cue { label: self.next_label(name), parked: Some(score) });
        self.select(self.cues.len() - 1, current);
    }

    fn song(&self, i: usize, current: &Song) -> Song {
        let mut song = self.score(i, current).clone();
        if i != self.active {
            song.samples.clone_from(&current.samples);
            song.ornaments.clone_from(&current.ornaments);
        }
        song
    }

    fn save(&self, current: &Song) -> Result<Vec<u8>, String> {
        let mut cues = Vec::with_capacity(self.cues.len());
        for (i, cue) in self.cues.iter().enumerate() {
            let mut score = self.song(i, current);
            check_song(&score, &cue.label)?;
            score.samples.clear();
            score.ornaments.clear();
            cues.push(SavedCue { label: cue.label.clone(), score });
        }
        serde_json::to_vec(&BankFile {
            format: FORMAT.to_owned(),
            selected: self.active_label().to_owned(),
            samples: current.samples.clone(),
            ornaments: current.ornaments.clone(),
            cues,
        })
        .map_err(|e| e.to_string())
    }

    pub fn load(bytes: &[u8], filename: String) -> Result<(Self, Song), String> {
        let file: BankFile = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if file.format != FORMAT {
            return Err("Unrecognised music cue bank version".into());
        }
        let mut cues = Vec::with_capacity(file.cues.len());
        let mut current = None;
        let mut labels = std::collections::HashSet::new();
        for (index, saved) in file.cues.into_iter().enumerate() {
            let SavedCue { label, mut score } = saved;
            if !label.starts_with("cue_")
                || label.len() == 4
                || zx_gfx::export::label(&label) != label
                || !labels.insert(label.to_ascii_lowercase())
            {
                return Err(format!("Invalid or duplicate game label {label:?}"));
            }
            if !score.samples.is_empty() || !score.ornaments.is_empty() {
                return Err(format!("{label} has private instruments in a shared bank"));
            }
            score.samples.clone_from(&file.samples);
            score.ornaments.clone_from(&file.ornaments);
            check_song(&score, &label)?;
            let parked = if label == file.selected {
                current = Some((index, score));
                None
            } else {
                score.samples.clear();
                score.ornaments.clear();
                Some(score)
            };
            cues.push(Cue { label, parked });
        }
        let (active, song) = current.ok_or("The selected cue is missing")?;
        Ok((Self { cues, active, filename }, song))
    }

    fn assembly(&self, current: &Song) -> Result<String, String> {
        let songs: Vec<_> = (0..self.cues.len()).map(|i| self.song(i, current)).collect();
        let named: Vec<_> = self.cues.iter().zip(&songs).map(|(c, song)| (c.label.as_str(), song)).collect();
        zx_music::export::music_asm(&named, None).map_err(|e| e.to_string())
    }
}

impl MusicStudio {
    pub(super) fn reset_cue_view(&mut self) {
        self.stop();
        self.undo.clear();
        self.redo.clear();
        self.tracker.pos = 0;
        self.tracker.row = 0;
        self.tracker.clamp(&self.song);
        self.roll.reset_viewport();
        self.scope_source = None;
        self.live_scopes.last_playing = None;
        self.composer.clear_draft();
        self.export = None;
        self.warnings.clear();
        if let Some(bank) = &self.bank {
            self.name = bank.active_label().into();
            self.export_label.clone_from(&self.name);
        }
    }

    fn switch_cue(&mut self, index: usize) {
        let Some(bank) = self.bank.as_mut() else { return };
        if index != bank.active {
            bank.select(index, &mut self.song);
            self.reset_cue_view();
            self.status.clear();
        }
    }

    pub(super) fn cue_selector(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(bank) = self.bank.as_ref() else { return };
        let mut selected = bank.active;
        ui.horizontal_wrapped(|ui| {
            ui.label("Cue");
            egui::ComboBox::from_id_salt("cue-selector").selected_text(cue_title(&self.song)).show_ui(ui, |ui| {
                for i in 0..bank.cues.len() {
                    ui.selectable_value(&mut selected, i, cue_title(bank.score(i, &self.song)));
                }
            });
            if ui.button("Save bank…").clicked() {
                match bank.save(&self.song) {
                    Ok(data) => actions.push(Action::SaveBytes { name: format!("{}.fcues", bank.filename), data }),
                    Err(e) => self.status = e,
                }
            }
        });
        self.switch_cue(selected);
    }

    pub(super) fn export_bank(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(bank) = &self.bank else { return };
        if ui
            .button("Export cue bank .asm…")
            .on_hover_text("One includable Z80 player and each cue under its game label")
            .clicked()
        {
            match bank.assembly(&self.song) {
                Ok(source) => actions
                    .push(Action::SaveBytes { name: format!("{}-cues.asm", bank.filename), data: source.into_bytes() }),
                Err(e) => self.status = format!("Cannot export cues: {e}"),
            }
        }
    }

    pub(super) fn cues_tab(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(bank) = &self.bank else {
            ui.label("Keep game cues together and share their AY samples and ornaments.");
            if ui
                .add_enabled(self.machines.ts_second.is_none(), egui::Button::new("Create bank from this song"))
                .on_disabled_hover_text(
                    "A cue uses one AY. Save the desired single-AY arrangement as a PT3 and open it here.",
                )
                .clicked()
            {
                self.bank = Some(Bank::new(&self.song));
                self.reset_cue_view();
                self.status.clear();
            }
            return;
        };
        let mut next = bank.active;
        let mut play = false;
        egui::ScrollArea::vertical().id_salt("cue-list").max_height(170.0).show(ui, |ui| {
            for (i, cue) in bank.cues.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(i == bank.active, cue_title(bank.score(i, &self.song))).clicked() {
                            next = i;
                        }
                        if ui.button("▶ Audition").clicked() {
                            next = i;
                            play = true;
                        }
                        ui.monospace(&cue.label);
                    })
                });
            }
        });
        self.switch_cue(next);
        if play {
            self.play_all();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Cue title");
            let mut title = self.song.title.clone();
            if ui.add(egui::TextEdit::singleline(&mut title).char_limit(32)).changed() {
                self.checkpoint();
                self.song.title = title;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_cue_name).char_limit(32).hint_text("New cue name"));
            if ui.add_enabled(!self.new_cue_name.trim().is_empty(), egui::Button::new("Add cue")).clicked() {
                let name = std::mem::take(&mut self.new_cue_name);
                self.bank.as_mut().unwrap().add(name.trim(), &mut self.song);
                self.reset_cue_view();
                self.status.clear();
            }
        });
        ui.small(
            "Edit the selected cue in Tracker or Piano roll. Changes in Samples and Ornaments apply to every cue.",
        );
        self.export_bank(ui, actions);
    }
}

fn cue_title(song: &Song) -> &str {
    if song.title.trim().is_empty() { "Untitled cue" } else { &song.title }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{TabId, UiMode},
        script::Harness,
    };
    use zx_music::{Cell, Pattern, Pt3Player, SampleTick};

    fn first_frame(song: &Song) -> [u8; 14] {
        Pt3Player::new(&zx_music::to_pt3(song).unwrap()).next_frame().regs
    }

    #[test]
    fn cue_bank_shares_instrument_edits_in_the_ay_output_and_round_trips_all_scores() {
        let mut song = Song { title: " Title theme ".into(), ..Song::default() };
        song.samples[2] = Some(Sample::constant(SampleTick::tone(15)));
        song.samples[31] = Some(Sample::constant(SampleTick::tone(7))); // unused in all three exports
        song.ornaments[4] = Some(Ornament::arpeggio(&[0, 3, 7]));
        song.patterns[0].rows[0].cells[0] = Cell::note(40, 2);
        song.patterns.push(Pattern::new(7)); // not in the order list
        let mut bank = Bank::new(&song);
        bank.add("Stage loop", &mut song);
        song.patterns[0].rows[0].cells[0] = Cell::note(45, 2);
        bank.add("Game over", &mut song);
        song.patterns[0].rows[0].cells[0] = Cell::note(50, 2);

        let before: Vec<_> = (0..3).map(|i| first_frame(&bank.song(i, &song))).collect();
        song.samples[2] = Some(Sample::constant(SampleTick::tone(3)));
        let after: Vec<_> = (0..3).map(|i| first_frame(&bank.song(i, &song))).collect();
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a[8], 15);
            assert_eq!(b[8], 3);
            assert_eq!(&a[..2], &b[..2]);
        }
        assert_ne!(&after[0][..2], &after[1][..2]);
        bank.select(1, &mut song);
        let label = bank.active_label().to_owned();
        song.title = "Interlude".into();
        assert_eq!(bank.active_label(), label);
        let orig: Vec<_> = (0..3).map(|i| bank.song(i, &song)).collect();
        let bytes = bank.save(&song).unwrap();
        let (restored, selected) = Bank::load(&bytes, "my-game".into()).unwrap();
        assert_eq!(restored.active_label(), "cue_stage_loop");
        assert_eq!(selected.title, "Interlude");
        for (i, expected) in orig.iter().enumerate() {
            assert_eq!(&restored.song(i, &selected), expected);
        }

        let source = restored.assembly(&selected).unwrap();
        let binary = z80_asm::assemble(&format!("ORG #8000\n{source}")).unwrap();
        for (i, cue) in restored.cues.iter().enumerate() {
            let start = binary.symbols.iter().find(|(label, _)| label == &cue.label).unwrap().1;
            let module = zx_music::to_pt3(&orig[i]).unwrap();
            for (j, byte) in module.into_iter().enumerate() {
                assert_eq!(binary.bytes_at(start + j as u16), Some(byte));
            }
        }
        assert_eq!(binary.symbols.iter().filter(|(name, _)| name == "pt3_init").count(), 1);
    }

    #[test]
    fn malformed_cue_bank_leaves_the_current_song_and_its_bank_intact() {
        let mut studio = MusicStudio::default();
        let mut bank = Bank::new(&studio.song);
        bank.add("Outro", &mut studio.song);
        bank.add("Outro", &mut studio.song);
        assert_eq!(bank.active_label(), "cue_outro_2");
        let bytes = bank.save(&studio.song).unwrap();
        studio.bank = Some(bank);
        let song = studio.song.clone();
        for mutation in 0..4 {
            let mut file: BankFile = serde_json::from_slice(&bytes).unwrap();
            match mutation {
                0 => file.cues[0].label = file.cues[1].label.clone(),
                1 => file.cues[0].score.patterns.clear(),
                2 => file.selected = "cue_missing".into(),
                _ => file.samples.clear(),
            }
            studio.file_opened("bad.fcues".into(), serde_json::to_vec(&file).unwrap());
            assert!(!studio.status.starts_with("Opened"), "{}", studio.status);
            assert_eq!(studio.song, song);
            assert_eq!(studio.bank.as_ref().unwrap().save(&studio.song).unwrap(), bytes);
        }
    }

    #[test]
    fn composer_creates_a_cue_from_the_music_workspace_and_reopens_the_bank() {
        let mut h = Harness::new(UiMode::Studio);
        h.size = (1850., 1080.);
        h.ui.open_tab(TabId::Music);
        let failures = h.run(
            r#"
            wait 3
            click "Cues"
            click "Create bank from this song"
            click "New cue name"
            type "Stage"
            click "Add cue"
            expect text "cue_stage"
            click "Save bank…"
            click "Export cue bank .asm…"
        "#,
            130,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(h.ui.music.song.title, "Stage");
        let saved = h
            .actions
            .iter()
            .find_map(|a| match a {
                Action::SaveBytes { name, data } if name.ends_with(".fcues") => Some(data.clone()),
                _ => None,
            })
            .unwrap();
        assert!(h.actions.iter().any(|a| matches!(a, Action::SaveBytes { name, data }
            if name.ends_with(".asm") && data.windows(10).any(|s| s == b"cue_stage:"))));
        let mut reopened = MusicStudio::default();
        reopened.file_opened("score.fcues".into(), saved);
        assert_eq!(reopened.song.title, "Stage");
        assert_eq!(reopened.tab, super::super::Tab::Cues);
        reopened.switch_cue(0);
        assert_eq!(reopened.song, zx_music::demo_song());
    }
}
