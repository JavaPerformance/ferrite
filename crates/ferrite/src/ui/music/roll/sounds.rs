//! Choose a PT3 instrument directly where notes are drawn.
use super::Out;
use std::sync::LazyLock;
use zx_music::{Sample, Song};

// The shipped tune already contains these original instruments. Match their
// actual settings so imported songs can use any of the same slot numbers.
static FACTORY: LazyLock<Song> = LazyLock::new(zx_music::demo_song);
const NAMES: [(usize, &str); 5] = [(1, "Lead"), (2, "Bass"), (4, "Kick"), (3, "Snare"), (5, "Hi-hat")];

fn factory_slot(sample: &Sample) -> Option<(usize, &'static str)> {
    NAMES.iter().copied().find(|&(i, _)| FACTORY.samples[i].as_ref() == Some(sample))
}

fn label(slot: u8, sample: Option<&Sample>) -> String {
    match sample {
        Some(sample) => factory_slot(sample)
            .map(|(_, name)| format!("{name} · {slot:02}"))
            .unwrap_or_else(|| format!("Sample {slot:02}")),
        None => format!("Empty slot {slot:02}"),
    }
}

fn free_slot(song: &Song) -> Option<u8> {
    let mut referenced = [false; 32];
    for cell in song.patterns.iter().flat_map(|p| &p.rows).flat_map(|row| &row.cells) {
        if let Some(slot) = cell.sample.and_then(|s| referenced.get_mut(s as usize)) {
            *slot = true;
        }
    }
    (1..32u8).find(|&s| !referenced[s as usize] && song.samples.get(s as usize).is_none_or(Option::is_none))
}

pub(super) fn picker(ui: &mut egui::Ui, song: &Song, selected: &mut u8, out: &mut Out) {
    ui.label("Sound");
    let current = song.samples.get(*selected as usize).and_then(Option::as_ref);
    egui::ComboBox::from_id_salt("roll-sound")
        .selected_text(label(*selected, current))
        .show_ui(ui, |ui| {
            let mut present = [false; 6];
            for (i, sample) in song.samples.iter().enumerate().take(32).skip(1) {
                if let Some(sample) = sample {
                    if let Some((factory, _)) = factory_slot(sample) {
                        present[factory] = true;
                    }
                    ui.selectable_value(selected, i as u8, label(i as u8, Some(sample)));
                }
            }
            if present[3..].contains(&false) {
                ui.separator();
                let free = free_slot(song);
                for &(factory, name) in &NAMES[2..] {
                    if present[factory] {
                        continue;
                    }
                    let add = ui.add_enabled(free.is_some(), egui::Button::new(format!("Add {name}")))
                        .on_hover_text("Add this drum to the song and use it for new notes")
                        .on_disabled_hover_text("All 31 instrument slots are in use");
                    if add.clicked() && let Some(slot) = free {
                        *selected = slot;
                        out.edit = Some(Box::new(move |song| {
                            if song.samples.len() <= slot as usize {
                                song.samples.resize_with(slot as usize + 1, || None);
                            }
                            song.samples[slot as usize] = FACTORY.samples[factory].clone();
                        }));
                        ui.close();
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drum_names_follow_the_instrument_and_new_drums_only_use_free_slots() {
        let mut song = Song::default();
        song.samples[2] = FACTORY.samples[4].clone();
        assert_eq!(label(2, song.samples[2].as_ref()), "Kick · 02");
        song.patterns[0].rows[0].cells[0].sample = Some(1); // A missing but referenced instrument.
        assert_eq!(free_slot(&song), Some(3));
        for slot in 3..32 {
            song.samples[slot] = song.samples[2].clone();
        }
        assert_eq!(free_slot(&song), None);
    }
}
