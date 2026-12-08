//! "Who last wrote this?" from the Source tab's variables and lines (S4,
//! docs/studio/S4.md): the variable's address in the frame the machine is
//! stopped in, then the history search (the Time travel tab answers).

use super::{SourceView, regs};
use crate::emu::DebugSnapshot;
use crate::ui::Action;
use crate::ui::travel::{TravelAct, take_var_request};

impl SourceView {
    /// A variable asked about this frame: its address, and the search.
    pub(super) fn who_wrote_requests(&mut self, d: &DebugSnapshot, actions: &mut Vec<Action>, ctx: &egui::Context) {
        let Some(name) = take_var_request(ctx) else { return };
        if self.frame != 0 {
            actions.push(Action::Travel(TravelAct::Problem(format!(
                "Who last wrote {name}?: pick the innermost frame of the call stack first"
            ))));
            return;
        }
        let Some(info) = self.engine.debug_info().cloned() else { return };
        let r = regs(d);
        let mem = |a: u16| d.mem[a as usize];
        let scope = zxc_debug::expr::Scope { regs: r, mem: &mem, outer: false };
        match zxc_debug::expr::address_of(&info, &name, zxdb::syntax_at(&info, r.pc), &scope) {
            Ok((addr, len, _)) => {
                // The last byte of a little-endian value changes last;
                // the first is the one asked about.
                let _ = len;
                actions.push(Action::Travel(TravelAct::WhoWrote(addr)));
            }
            Err(e) => actions.push(Action::Travel(TravelAct::Problem(format!("Who last wrote {name}?: {e}")))),
        }
    }
}
