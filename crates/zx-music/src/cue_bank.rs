//! The editable cue-bank file shared by Studio and the project compiler.
use crate::{Ornament, Sample, Song};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "ferrite-cues-v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BankFile {
    pub format: String,
    pub selected: String,
    pub samples: Vec<Option<Sample>>,
    pub ornaments: Vec<Option<Ornament>>,
    pub cues: Vec<SavedCue>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedCue {
    pub label: String,
    pub score: Song,
}

pub fn check_song(song: &Song, label: &str) -> Result<(), String> {
    if let Some(error) = song.validate().first() {
        return Err(format!("{label}: {error}"));
    }
    Ok(())
}

impl BankFile {
    pub fn decode(bytes: &[u8]) -> Result<(usize, Vec<SavedCue>), String> {
        let file: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if file.format != FORMAT {
            return Err("Unrecognised music cue bank version".into());
        }
        let mut cues = file.cues;
        let mut labels = std::collections::HashSet::new();
        for cue in &mut cues {
            let label = &cue.label;
            if !label.starts_with("cue_")
                || label.len() == 4
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || !labels.insert(label.to_ascii_lowercase())
            {
                return Err(format!("Invalid or duplicate game label {label:?}"));
            }
            if !cue.score.samples.is_empty() || !cue.score.ornaments.is_empty() {
                return Err(format!("{label} has private instruments in a shared bank"));
            }
            cue.score.samples.clone_from(&file.samples);
            cue.score.ornaments.clone_from(&file.ornaments);
            check_song(&cue.score, label)?;
        }
        let active = cues
            .iter()
            .position(|cue| cue.label == file.selected)
            .ok_or("The selected cue is missing")?;
        Ok((active, cues))
    }
}
