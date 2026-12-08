//! The source profile: every T-state of every frame is on a line or
//! outside the source, so the totals are the machine's T-states per frame;
//! executions per line and calls per function are the program's.

use std::sync::Arc;

use zxc::run::Session;
use zxc::{Options, Profile, SourceFile};
use zxdb::Engine;
use zxdb::profile::Profiler;

mod common;
use common::*;

#[test]
fn totals_are_the_machines() {
    let b = zxc::build_c(&[SourceFile::new("game.c", GAME_C)], &[], &|_, _| None, &Options { profile: Profile::Debug, ..Default::default() })
        .unwrap();
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    let mut s = Session::new(&b, None, true);
    s.machine.set_perf(Some(zx::PerfConfig { profile: true, entries: e.entries(), ..Default::default() }));
    let frame_t = s.machine.model().frame_tstates() as u64;
    let mut prof = Profiler::new();
    let mut complete = 0;
    // The machine's own count of T-states.
    let elapsed = |m: &zx::Machine| m.frame_count() * frame_t + m.frame_tstate() as u64;
    let start = elapsed(&s.machine);
    for _ in 0..20 {
        s.machine.run_frame();
        for f in s.machine.take_perf_frames() {
            let sum: u64 = f.profile.iter().map(|c| c.t as u64).sum();
            // A frame runs from where the last instruction of the one
            // before ended to where its own last instruction ends.
            assert_eq!(sum, (f.t_end - f.t_start) as u64, "frame {}", f.frame);
            if f.complete {
                assert!(sum.abs_diff(frame_t) < 24, "frame {}: {sum}", f.frame);
                complete += 1;
            }
            prof.add(&f);
        }
    }
    assert_eq!(complete, 20);
    assert_eq!(prof.mismatched, 0);
    let p = prof.report(Some(&b.debug));
    assert_eq!(p.total_t, elapsed(&s.machine) - start, "the profile's T-states are the machine's");
    assert_eq!(p.total_t, p.on_lines() + p.outside.iter().map(|o| o.1).sum::<u64>());
    assert_eq!(p.total_t, p.functions.iter().map(|f| f.self_t).sum::<u64>());
    assert_eq!(p.frames, prof.frames());
    let func = |n: &str| p.functions.iter().find(|f| f.name == n).unwrap_or_else(|| panic!("{n}: {:?}", p.functions));
    assert_eq!(func("move").calls, 40);
    assert_eq!(func("add").calls, 40);
    assert!(func("move").total_t >= func("move").self_t + func("add").total_t, "{:?}", p.functions);
    let line = |l: u32| p.lines.iter().find(|x| x.file == "game.c" && x.line == l).unwrap();
    assert_eq!(line(25).count, 40);
    assert_eq!(line(7).count, 40);
    assert_eq!(line(7).function.as_deref(), Some("add"));
    assert!(p.heat("game.c", 7).unwrap() > 0.0);
    // The ROM (interrupts, the BASIC the program returns to) is outside.
    assert!(p.outside.iter().any(|(n, t)| n == "ROM" && *t > 0), "{:?}", p.outside);
    assert!(!p.per_frame.is_empty());
}
