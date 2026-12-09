//! Save a Beta disk without ejecting it or changing its controller state.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use super::{Command, Emu, EmuHandle, Level, PeriphCmd, beta_drive_name};

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum BetaFormat {
    Udi,
    Trd,
}

impl BetaFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Udi => "udi",
            Self::Trd => "trd",
        }
    }

    pub fn destination(self, mut path: PathBuf) -> Result<PathBuf, String> {
        let ext = self.extension();
        match path.extension() {
            None => {
                path.set_extension(ext);
            }
            Some(s) if s.eq_ignore_ascii_case(ext) => {}
            _ => return Err(format!("Choose a .{ext} file for this operation")),
        }
        Ok(path)
    }
}

struct DiskWrite {
    path: PathBuf,
    token: Option<zx::beta::SaveToken>,
    worker: JoinHandle<std::io::Result<()>>,
    done: Sender<bool>,
}

#[derive(Default)]
pub(super) struct BetaWrites([Option<DiskWrite>; 4]);

impl Drop for BetaWrites {
    fn drop(&mut self) {
        // A user can quit immediately after exporting a clean disk.
        for job in self.0.iter_mut().filter_map(Option::take) {
            let _ = job.worker.join();
        }
    }
}

fn write_image(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

impl Emu {
    pub(super) fn start_beta_write(&mut self, drive: usize, path: PathBuf, format: BetaFormat, done: Sender<bool>) {
        if self.beta_writes.0.get(drive).is_none_or(Option::is_some)
            || self.beta_writes.0.iter().flatten().any(|job| job.path == path)
        {
            self.msg(Level::Warning, "A Beta disk write is already in progress for that drive or file");
            let _ = done.send(false);
            return;
        }
        let Some(disk) = self.machine.beta_mounted_disk_mut(drive) else {
            self.msg(Level::Warning, format!("No disk in drive {}", beta_drive_name(drive)));
            let _ = done.send(false);
            return;
        };
        let (bytes, token) = match format {
            BetaFormat::Udi => (disk.to_udi(), Some(disk.save_token())),
            BetaFormat::Trd => (disk.to_trd(), None),
        };
        let dest = path.clone();
        match std::thread::Builder::new().name("Beta disk writer".into()).spawn(move || write_image(&dest, &bytes)) {
            Ok(worker) => self.beta_writes.0[drive] = Some(DiskWrite { path, token, worker, done }),
            Err(e) => {
                self.msg(Level::Error, format!("Could not start disk save: {e}"));
                let _ = done.send(false);
            }
        }
    }

    pub(super) fn finish_beta_writes(&mut self) {
        for drive in 0..4 {
            if !self.beta_writes.0[drive].as_ref().is_some_and(|job| job.worker.is_finished()) {
                continue;
            }
            let DiskWrite { path, token, worker, done } = self.beta_writes.0[drive].take().unwrap();
            let name = path.display();
            let (ok, level, message) = match worker.join() {
                Ok(Ok(())) => match token {
                    None => (true, Level::Info, format!("Exported {name}")),
                    Some(t) if self.machine.beta_mounted_disk_mut(drive).is_some_and(|d| d.mark_saved(&t)) => {
                        self.beta_names[drive] = path.file_name().map(|n| n.to_string_lossy().into_owned());
                        (true, Level::Info, format!("Saved {name}"))
                    }
                    Some(_) => {
                        (false, Level::Warning, format!("Saved {name}. The mounted disk changed during the save."))
                    }
                },
                Ok(Err(e)) => (false, Level::Error, format!("Could not save {name}: {e}")),
                Err(_) => (false, Level::Error, format!("The disk writer stopped while saving {name}")),
            };
            self.publish_status(true);
            self.msg(level, message);
            let _ = done.send(ok);
        }
    }
}

impl EmuHandle {
    pub fn save_beta(&self, drive: usize, path: PathBuf, format: BetaFormat) -> Receiver<bool> {
        let (done, rx) = mpsc::channel();
        self.send(Command::Periph(PeriphCmd::BetaSave { drive, path, format, done }));
        rx
    }

    /// Keep guest writes between the last successful save and a confirmed eject/quit
    /// out of the gap between UI and emulation commands. The user's pause setting survives.
    pub fn hold_for_beta_save(&self) -> Option<BetaHold> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::Periph(PeriphCmd::BetaSaveHold(Some(tx))));
        rx.recv().ok().map(|()| BetaHold(self.sender()))
    }
}

pub struct BetaHold(Sender<Command>);

impl Drop for BetaHold {
    fn drop(&mut self) {
        let _ = self.0.send(Command::Periph(PeriphCmd::BetaSaveHold(None)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::emu::{EmuSettings, Shared};
    use std::time::{Duration, Instant};

    fn run_write(emu: &mut Emu, path: &Path, format: BetaFormat, in_flight: impl FnOnce(&mut zx::Machine)) -> bool {
        let (done, rx) = mpsc::channel();
        emu.periph(PeriphCmd::BetaSave { drive: 0, path: path.into(), format, done });
        in_flight(&mut emu.machine);
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            emu.finish_beta_writes();
            if let Ok(result) = rx.try_recv() {
                return result;
            }
            assert!(Instant::now() < end, "disk write timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn beta_save_tracks_dirty_state_and_failed_writes() {
        let cfg = Config::default();
        let model = zx::Model::Spectrum48k;
        let (_tx, rx) = mpsc::channel();
        let mut emu = Emu::new(
            model,
            cfg.machine_options(),
            EmuSettings::from_config(&cfg),
            None,
            rx,
            Shared::new(model, Box::new(|| {})),
        );
        emu.machine.attach_beta128(vec![0; 16 * 1024], false).unwrap();
        // A deleted-data mark on the last sector, and a writable TR-DOS filesystem on
        // the other sectors, let a single fixture exercise both preservation and editing.
        let trd = zx::beta::Disk::new_trdos(40, 1, "BETA").to_trd();
        let cyls = 2;
        let header_size: u16 = 14 + cyls * (7 + 16 * 7);
        let mut fdi = vec![b'F', b'D', b'I', 0];
        for word in [cyls, 1, 0, header_size, 0] {
            fdi.extend(word.to_le_bytes());
        }
        for cyl in 0..cyls {
            fdi.extend((cyl as u32 * 4096).to_le_bytes());
            fdi.extend([0, 0, 16]);
            for sector in 0..16u8 {
                let flags = if cyl == 1 && sector == 15 { 0x82 } else { 0x02 };
                fdi.extend([cyl as u8, 0, sector + 1, 1, flags]);
                fdi.extend((u16::from(sector) * 256).to_le_bytes());
            }
        }
        fdi.extend(&trd[..8192]);
        let mut expected = zx::beta::Disk::from_fdi(&fdi).unwrap();
        let input = tempfile::tempdir().unwrap();
        let src = input.path().join("source.fdi");
        std::fs::write(&src, &fdi).unwrap();
        emu.periph(PeriphCmd::BetaInsert { drive: 0, name: "source.fdi".into(), data: std::fs::read(&src).unwrap() });
        let edit = |disk: &mut zx::beta::Disk, name: &str| disk.add_file(name, b'C', 32768, 1, &[42]).unwrap();
        edit(emu.machine.beta_mounted_disk_mut(0).unwrap(), "ONE");
        edit(&mut expected, "ONE");
        let copy = input.path().join("copy.udi");
        let export = input.path().join("copy.trd");
        let failed = input.path().join("missing/failed.udi");
        assert!(!run_write(&mut emu, &failed, BetaFormat::Udi, |_| {}));
        assert_eq!(emu.beta_names[0].as_deref(), Some("source.fdi"));
        assert!(emu.machine.beta_mounted_disk(0).unwrap().modified());
        assert!(run_write(&mut emu, &export, BetaFormat::Trd, |_| {}));
        assert_eq!(std::fs::read(export).unwrap(), expected.to_trd());
        assert_eq!(emu.beta_names[0].as_deref(), Some("source.fdi"));
        assert!(emu.machine.beta_mounted_disk(0).unwrap().modified());
        assert!(!run_write(&mut emu, &copy, BetaFormat::Udi, |m| edit(m.beta_mounted_disk_mut(0).unwrap(), "TWO")));
        assert_eq!(std::fs::read(&copy).unwrap(), expected.to_udi());
        assert!(emu.machine.beta_mounted_disk(0).unwrap().modified());
        edit(&mut expected, "TWO");
        assert!(run_write(&mut emu, &copy, BetaFormat::Udi, |_| {}));
        let reopened = zx::beta::Disk::from_udi(&std::fs::read(&copy).unwrap()).unwrap();
        assert_eq!(reopened.to_udi(), expected.to_udi());
        assert_eq!(reopened.catalogue().len(), 2);
        assert_eq!(emu.beta_names[0].as_deref(), Some("copy.udi"));
        assert!(!emu.machine.beta_mounted_disk(0).unwrap().modified());
        assert_ne!(zx::beta::Disk::from_trd(&reopened.to_trd()).unwrap().to_udi(), reopened.to_udi());
        assert!(!run_write(&mut emu, &copy, BetaFormat::Udi, |m| m.beta_insert(0, &fdi).unwrap()));
        assert_eq!(std::fs::read(&src).unwrap(), fdi);
    }

    #[test]
    fn beta_hold_waits_for_confirmed_save_before_eject() {
        let h = crate::emu::tests::spawn(&Config::default());
        h.send(Command::Periph(PeriphCmd::AttachBeta { rom: vec![0; 16384], autoboot: false }));
        let data = zx::beta::Disk::new_trdos(40, 1, "HOLD").to_udi();
        h.send(Command::Periph(PeriphCmd::BetaInsert { drive: 1, name: "original.udi".into(), data }));
        let hold = h.hold_for_beta_save().unwrap();
        let frame = h.status().frame;
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("missing/test.udi");
        assert_eq!(h.save_beta(1, bad, BetaFormat::Udi).recv_timeout(Duration::from_secs(10)), Ok(false));
        assert_eq!(h.status().beta.as_ref().unwrap().drives[1].as_ref().unwrap().name, "original.udi");
        let out = tmp.path().join("saved.udi");
        assert_eq!(h.save_beta(1, out.clone(), BetaFormat::Udi).recv_timeout(Duration::from_secs(10)), Ok(true));
        assert_eq!(h.status().frame, frame);
        assert!(zx::beta::Disk::from_udi(&std::fs::read(out).unwrap()).is_ok());
        h.send(Command::Periph(PeriphCmd::BetaEject(1)));
        drop(hold);
        crate::emu::tests::wait_for(&h, "eject and resume", 5.0, |s| {
            s.frame > frame && s.beta.as_ref().unwrap().drives[1].is_none()
        });
        assert!(BetaFormat::Udi.destination(PathBuf::from("original.fdi")).is_err());
        assert_eq!(BetaFormat::Udi.destination("copy".into()).unwrap(), PathBuf::from("copy.udi"));
    }
}
