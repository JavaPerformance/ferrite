//! The performance view's lab on the emulation thread (S1 phases 2-3):
//! `PerfCmd::Lab` runs here. A slow update is replayed on the history's
//! own machine (with the other recorders quiet, as the history's seeks
//! are) and the machine put back; the session's profile, A/B, the game
//! loop and the model matrix run on a thread with machines of their own
//! (`perf_lab::LabEngine`), so emulation goes on meanwhile.

use super::Emu;
use crate::perf_lab::{LabCmd, LabCtx, Names};

impl Emu {
    pub(super) fn perf_lab(&mut self, c: LabCmd, names: Names) {
        let found = if matches!(c, LabCmd::ReplaySlow(_)) && self.travel_active() {
            self.quiet(|e| {
                let tel = e.perf.telemetry().cloned();
                let cx = LabCtx { h: Some(&mut e.travel.h), m: &mut e.machine, tel, status: None, sync: false };
                e.lab.command(c, names, cx)
            })
        } else {
            let tel = self.perf.telemetry().cloned();
            let status = matches!(c, LabCmd::Export(..)).then(|| self.perf.status());
            let h = if self.travel_active() { Some(&mut self.travel.h) } else { None };
            let cx = LabCtx { h, m: &mut self.machine, tel, status: status.as_ref(), sync: false };
            self.lab.command(c, names, cx)
        };
        if let Some(t) = found {
            self.perf_detected(t);
        }
    }

    /// A lab job finished: its results are in the next status.
    pub(super) fn perf_lab_poll(&mut self) {
        if let Some(t) = self.lab.poll() {
            self.perf_detected(t);
        }
    }

    /// A loop was found: the tracker times its updates, unless the program
    /// has the Kit's telemetry (with `fr_stats`).
    fn perf_detected(&mut self, t: crate::perf::Telemetry) {
        let tel = crate::perf_lab::with_loop(self.perf_kit.clone(), Some(t));
        if tel.as_ref().is_some_and(|x| x.detected) {
            self.perf.set_telemetry(tel);
            self.apply_perf();
        }
    }
}
