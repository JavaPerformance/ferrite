//! The AI game designer (`ai` feature) borrows the machine the user sees:
//! at the start of a request the emulation pauses and hands its state to
//! the designer's workspace; while the designer's tools run, the window
//! shows the workspace's machine (read with `try_lock`, so neither side
//! waits); at the end the emulation takes the state back and carries on.

use std::sync::mpsc::Sender;

use ferrite_ai::SharedWorkspace;

use super::{Emu, lock};

impl Emu {
    pub(super) fn ai_begin(&mut self, reply: Sender<(zx::Model, Vec<u8>)>) {
        if self.ai_ws.is_none() {
            self.ai_was_paused = self.paused;
        }
        self.paused = true;
        self.status.ai = true;
        let _ = reply.send((self.machine.model(), self.machine.save_state()));
        self.publish_status(true);
    }

    pub(super) fn ai_show(&mut self, ws: SharedWorkspace) {
        self.ai_ws = Some(ws);
    }

    /// Take the workspace machine's state; `None`: just resume.
    pub(super) fn ai_end(&mut self, ws: Option<SharedWorkspace>) {
        if let Some(ws) = ws {
            let state = ws.lock().map(|w| w.machine.save_state()).unwrap_or_default();
            if !state.is_empty() {
                match self.machine.load_state(&state) {
                    Ok(()) => {
                        let m = self.machine.model();
                        self.model_changed(m);
                        self.rewind.clear();
                    }
                    Err(e) => self.msg(super::Level::Error, format!("Cannot take the designer's machine back: {e}")),
                }
            }
        }
        self.ai_ws = None;
        self.paused = self.ai_was_paused;
        self.status.ai = false;
        self.publish_frame();
        self.publish_status(true);
    }

    /// While paused for the designer: show its machine.
    pub(super) fn ai_mirror(&mut self) {
        let Some(ws) = &self.ai_ws else { return };
        let Ok(w) = ws.try_lock() else { return };
        {
            let mut f = lock(&self.shared.frame);
            let (fw, fh) = w.machine.framebuffer_size();
            f.pixels.clear();
            f.pixels.extend_from_slice(&w.machine.framebuffer()[..fw * fh]);
            f.width = fw as u32;
            f.height = fh as u32;
            f.seq += 1;
        }
        drop(w);
        self.shared.frame_cv.notify_all();
        self.shared.wake();
    }
}
