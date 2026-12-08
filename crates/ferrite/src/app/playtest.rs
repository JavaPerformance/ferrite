//! The Playtest tab's "Open replay" (docs/studio/S5.md): the replay of a
//! finding, at its moment, paused.

use std::path::Path;

use super::App;
use crate::emu::{Command, TravelCmd};
use crate::ui::messages::Note;

impl App {
    pub(super) fn open_replay_at(&mut self, path: &Path, frame: u64) {
        match std::fs::read(path) {
            Ok(data) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.emu.send(Command::Travel(TravelCmd::OpenReplay { name, data }));
                // To the moment, and stay there: Play goes on with the replay.
                self.emu.send(Command::Travel(TravelCmd::Seek(frame)));
                self.emu.send(Command::Travel(TravelCmd::ScrubEnd));
                self.emu.send(Command::SetPaused(true));
            }
            Err(e) => self.ui.note(Note::failed("open the replay", path, e)),
        }
    }
}
