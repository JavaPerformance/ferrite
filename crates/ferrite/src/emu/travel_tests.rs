//! The session history on the emulation thread (S4): holding Rewind,
//! who-wrote, reverse continue, replay files, through `Command`s as the
//! app sends them.

use std::time::{Duration, Instant};

use crate::emu::tests::{spawn, wait_for};
use crate::config::Speed;
use crate::emu::{Breakpoint, Command, DebugCmd, DebugView, EmuHandle, Event, Status, TravelCmd, TravelStatus};
use crate::config::Config;
use zx_history::SearchKind;

fn travel(st: &Status) -> Option<&TravelStatus> {
    st.travel.as_deref().filter(|t| t.history.recording)
}

fn wait_stop(h: &EmuHandle, secs: f64) -> Option<zx::StopReason> {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        for e in h.take_events() {
            if let Event::DebugStop(r) = e {
                return r;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no debugger stop");
}

#[test]
fn rewind_goes_back_through_the_history_and_who_wrote_answers() {
    let h = spawn(&Config::default());
    h.send(Command::SetSpeed(Speed::Unlimited));
    let st = wait_for(&h, "15 s of history", 60.0, |s| travel(s).is_some_and(|t| t.history.end >= 750));
    h.send(Command::SetSpeed(Speed::Normal));
    let t = travel(&st).unwrap();
    assert!(t.history.keyframes.len() >= 14, "a keyframe a second: {:?}", t.history.keyframes.len());
    assert!(t.history.markers.iter().any(|m| m.kind == zx_history::MarkKind::Load), "the start is marked");
    // Who last wrote FRAMES: the ROM's interrupt handler.
    h.send(Command::Travel(TravelCmd::Search { kind: SearchKind::LastWrite, addr: 0x5C78 }));
    let st = wait_for(&h, "search done", 20.0, |s| {
        travel(s).and_then(|t| t.search.as_ref()).is_some_and(|v| v.done)
    });
    let v = travel(&st).unwrap().search.clone().unwrap();
    assert_eq!(v.error, None);
    let hit = &v.hits[0];
    assert!(hit.what.contains("LD ($5C78),HL"), "{hit:?}");
    assert_eq!(hit.new, hit.old.wrapping_add(1), "{hit:?}");
    // Hold Rewind: back well past what the old rewind buffer could.
    let end = travel(&h.status()).unwrap().history.end;
    h.send(Command::Rewind(true));
    let st = wait_for(&h, "rewound 5 s", 30.0, |s| travel(s).is_some_and(|t| t.history.pos.frame + 250 < end));
    assert!(st.rewinding);
    h.send(Command::Rewind(false));
    // Let go: play goes on from there; the rest is kept for one undo.
    let st = wait_for(&h, "the drop", 10.0, |s| travel(s).is_some_and(|t| t.history.dropped.is_some()));
    let (a, b) = travel(&st).unwrap().history.dropped.unwrap();
    assert!(a + 250 < b && b >= end - 5, "dropped {a}..{b}, end was {end}");
    h.send(Command::Travel(TravelCmd::UndoDrop));
    // The dropped part is back (what was played since is kept in the
    // undo slot in its place: the undo undoes itself).
    let st = wait_for(&h, "undone", 10.0, |s| travel(s).is_some_and(|t| t.history.end >= b && t.history.pos.frame >= b));
    assert!(travel(&st).unwrap().history.dropped.is_none_or(|d| d.1 < b));
}

#[test]
fn reverse_continue_stops_at_the_previous_breakpoint() {
    let h = spawn(&Config::default());
    h.send(Command::Watch { tape: false, debug: Some(DebugView { trace: 100, ..DebugView::default() }) });
    h.send(Command::SetSpeed(Speed::Unlimited));
    wait_for(&h, "boot", 30.0, |s| s.frame >= 200 && travel(s).is_some());
    h.send(Command::SetSpeed(Speed::Normal));
    let bp = Breakpoint { addr: 0x0038, condition: String::new(), enabled: true };
    h.send(Command::Debug(DebugCmd::SetBreakpoints(vec![bp])));
    assert_eq!(wait_stop(&h, 5.0), Some(zx::StopReason::Breakpoint { pc: 0x0038 }));
    std::thread::sleep(Duration::from_millis(60));
    let first = h.status().debug.clone().unwrap();
    // On to the next interrupt, then back.
    h.send(Command::Debug(DebugCmd::Run));
    assert_eq!(wait_stop(&h, 5.0), Some(zx::StopReason::Breakpoint { pc: 0x0038 }));
    std::thread::sleep(Duration::from_millis(60));
    let second = h.status().debug.clone().unwrap();
    assert_eq!(second.frame, first.frame + 1);
    h.send(Command::Travel(TravelCmd::ReverseContinue));
    assert_eq!(wait_stop(&h, 10.0), Some(zx::StopReason::Breakpoint { pc: 0x0038 }));
    std::thread::sleep(Duration::from_millis(80));
    let back = h.status().debug.clone().unwrap();
    assert_eq!((back.frame, back.instructions, back.cpu.clone()), (first.frame, first.instructions, first.cpu.clone()));
    // Back over and step back go on from there.
    h.send(Command::Travel(TravelCmd::StepBackOver));
    std::thread::sleep(Duration::from_millis(80));
    let over = h.status().debug.clone().unwrap();
    assert!(over.instructions < back.instructions, "{} !< {}", over.instructions, back.instructions);
    // The machine follows the recording forwards again.
    h.send(Command::Debug(DebugCmd::Run));
    assert_eq!(wait_stop(&h, 5.0), Some(zx::StopReason::Breakpoint { pc: 0x0038 }));
    std::thread::sleep(Duration::from_millis(60));
    let again = h.status().debug.clone().unwrap();
    assert_eq!((again.frame, again.instructions), (first.frame, first.instructions));
}

#[test]
fn replay_files_save_and_play() {
    let dir = std::env::temp_dir().join(format!("ferrite-s4-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let h = spawn(&Config::default());
    h.send(Command::SetSpeed(Speed::Unlimited));
    wait_for(&h, "history", 60.0, |s| travel(s).is_some_and(|t| t.history.end >= 400));
    h.send(Command::SetSpeed(Speed::Normal));
    let path = dir.join("session.fzr");
    h.send(Command::Travel(TravelCmd::SaveReplay(path.clone())));
    wait_for(&h, "replay written", 10.0, |_| path.exists());
    std::thread::sleep(Duration::from_millis(100));
    let data = std::fs::read(&path).unwrap();
    assert_eq!(&data[..4], b"FZR1");
    assert!(data.len() < 64 * 1024, "{} bytes", data.len());
    let _ = h.take_events();
    h.send(Command::Travel(TravelCmd::OpenReplay { name: "session.fzr".into(), data }));
    let st = wait_for(&h, "playing", 10.0, |s| s.travel.as_ref().is_some_and(|t| t.replay_file.is_some()));
    assert!(travel(&st).unwrap().history.replaying);
    h.send(Command::SetSpeed(Speed::Unlimited));
    let st = wait_for(&h, "replay finished", 60.0, |s| s.travel.as_ref().is_some_and(|t| t.replay_file.is_none()));
    assert_eq!(travel(&st).unwrap().history.diverged, None, "the replay matches its hashes");
    let msgs: Vec<String> = h
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Message(_, t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(msgs.iter().any(|m| m.contains("Playing replay")), "{msgs:?}");
    let _ = std::fs::remove_dir_all(dir);
}

const BACK_C: &str = "\
int total;
int add(int a, int b)
{
    return a + b;
}
int main(void)
{
    int i;
    for (;;) {
        for (i = 0; i < 40; i++) {
            total = add(total, i);
            total = total + 1;
        }
        __builtin_halt();
    }
    return total;
}
";

/// Back by source line through the history: back (Alt+F11) goes into the
/// function the previous line called; back over (Alt+F10) stays in main.
#[test]
fn source_lines_back_and_back_over() {
    use crate::emu::SourceCmd;
    let b = zxc::build_c(
        &[zxc::SourceFile::new("back.c", BACK_C)],
        &[],
        &|_, _| None,
        &zxc::Options { profile: zxc::Profile::Debug, ..Default::default() },
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let info = std::sync::Arc::new(b.debug.clone());
    let h = spawn(&Config::default());
    h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
    h.send(Command::SetSpeed(Speed::Unlimited));
    wait_for(&h, "boot", 30.0, |s| s.frame >= 150 && travel(s).is_some());
    h.send(Command::SetPaused(true));
    wait_for(&h, "pause", 5.0, |s| s.paused);
    h.send(Command::Source(SourceCmd::SetDebugInfo(Some(info))));
    h.send(Command::Debug(DebugCmd::Write(b.image())));
    h.send(Command::Debug(DebugCmd::Call(b.entry)));
    h.send(Command::SetSpeed(Speed::Normal));
    h.send(Command::Source(SourceCmd::Add { file: "back.c".into(), line: 12, condition: Some("i == 3".into()) }));
    wait_for(&h, "the breakpoint", 5.0, |s| s.source.as_ref().is_some_and(|x| !x.breakpoints.is_empty()));
    h.send(Command::Debug(DebugCmd::Run));
    assert!(matches!(wait_stop(&h, 10.0), Some(zx::StopReason::Breakpoint { .. })));
    let line = |s: &Status| {
        let at = s.source.as_ref().and_then(|x| x.stop.as_ref()).and_then(|x| x.at.clone()).expect("a source line");
        (at.function.unwrap_or_default(), at.line)
    };
    let st = wait_for(&h, "stopped on 12", 5.0, |s| {
        s.debug_stopped && s.source.as_ref().is_some_and(|x| x.stop.is_some()) && s.debug.is_some()
    });
    assert_eq!(line(&st), ("main".into(), 12));
    let at_bp = st.debug.as_ref().unwrap().instructions;
    // Back over: line 11 of main, before the call.
    h.send(Command::Travel(TravelCmd::StepBackLineOver));
    let st = wait_for(&h, "back over", 10.0, |s| s.debug.as_ref().is_some_and(|d| d.instructions < at_bp));
    std::thread::sleep(Duration::from_millis(80));
    let st = { let _ = st; h.status().clone() };
    assert_eq!(line(&st), ("main".into(), 11));
    let at_11 = st.debug.as_ref().unwrap().instructions;
    // Forward by line again (the machine follows the recording), then
    // back (into): the last line add ran.
    let _ = h.take_events();
    h.send(Command::Source(SourceCmd::RunToLine { file: "back.c".into(), line: 12 }));
    assert!(wait_stop(&h, 10.0).is_some());
    let st = wait_for(&h, "on 12 again", 5.0, |s| s.debug.as_ref().is_some_and(|d| d.instructions > at_11));
    std::thread::sleep(Duration::from_millis(80));
    let st = { let _ = st; h.status().clone() };
    assert_eq!(line(&st), ("main".into(), 12));
    assert_eq!(st.debug.as_ref().unwrap().instructions, at_bp, "the recording repeats exactly");
    h.send(Command::Source(SourceCmd::StepBack));
    wait_for(&h, "back", 10.0, |s| s.debug.as_ref().is_some_and(|d| d.instructions < at_bp));
    std::thread::sleep(Duration::from_millis(80));
    let st = h.status().clone();
    assert_eq!(line(&st).0, "add", "back into the call: {:?}", line(&st));
}
