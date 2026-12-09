//! Time travel actions on the UI thread (docs/studio/S4.md): the replay
//! files' dialogs, and the "who last wrote this byte?" questions from the
//! memory and source views.

use std::path::Path;

use winit::window::Window;

use super::App;
use crate::config::TabId;
use crate::emu::{Command, TravelCmd};
use crate::ui::messages::Note;
use crate::ui::travel::TravelAct;

impl App {
    pub(super) fn travel_action(&mut self, window: &Window, a: TravelAct) {
        match a {
            TravelAct::OpenWriterSource(file, line) => {
                if let Some(dir) = self.ui.project.dir() {
                    match self.ui.assembler.open_at(&dir.join(file), line) {
                        Ok(_) => self.ui.open_tab(TabId::Assembler),
                        Err(e) => self.ui.toast(crate::emu::Level::Warning, e),
                    }
                } else {
                    self.ui.toast(crate::emu::Level::Warning, "Open the matching project to see this source file");
                }
            }
            TravelAct::Cmd(TravelCmd::ScreenWriter(offset)) => {
                self.ui.travel.ask(0x4000 + offset);
                self.ui.open_tab(TabId::History);
                self.emu.send(Command::Travel(TravelCmd::ScreenWriter(offset)));
            }
            TravelAct::Cmd(c) => self.emu.send(Command::Travel(c)),
            TravelAct::SaveReplay => {
                let stem = self.replay_stem();
                let picked = self
                    .file_dialog(window)
                    .set_file_name(format!("{stem}.{}", zx_history::file::EXTENSION))
                    .add_filter("Ferrite replay", &[zx_history::file::EXTENSION])
                    .save_file();
                if let Some(mut p) = picked {
                    if p.extension().is_none() {
                        p.set_extension(zx_history::file::EXTENSION);
                    }
                    self.emu.send(Command::Travel(TravelCmd::SaveReplay(p)));
                }
            }
            TravelAct::OpenReplay => {
                let picked = self
                    .file_dialog(window)
                    .add_filter("Ferrite replay", &[zx_history::file::EXTENSION])
                    .pick_file();
                if let Some(p) = picked {
                    self.open_replay(&p);
                }
            }
            TravelAct::ExportRzx => {
                let stem = self.replay_stem();
                let picked = self
                    .file_dialog(window)
                    .set_file_name(format!("{stem}.rzx"))
                    .add_filter("RZX input recording", &["rzx"])
                    .save_file();
                if let Some(mut p) = picked {
                    if p.extension().is_none() {
                        p.set_extension("rzx");
                    }
                    self.emu.send(Command::Travel(TravelCmd::ExportRzx(p)));
                }
            }
            TravelAct::WhoWrote(addr) => {
                self.ui.travel.ask(addr);
                self.ui.open_tab(TabId::History);
                self.emu.send(Command::Travel(TravelCmd::Search { kind: zx_history::SearchKind::LastWrite, addr }));
            }
            TravelAct::Problem(text) => self.ui.toast(crate::emu::Level::Warning, text),
        }
    }

    /// A `.fzr` file (File > Open, a dropped file, the command line).
    pub(super) fn open_replay(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(data) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.emu.send(Command::Travel(TravelCmd::OpenReplay { name, data }));
                self.cfg.add_recent(path);
                self.mark_dirty();
            }
            Err(e) => self.ui.note(Note::failed("open the replay", path, e)),
        }
    }

    fn replay_stem(&self) -> String {
        self.file_name
            .as_deref()
            .and_then(|f| Path::new(f).file_stem())
            .map_or_else(|| "session".to_string(), |s| s.to_string_lossy().into_owned())
    }
}
