//! Time travel on a small test program (docs/studio/S4.md): exact replay,
//! seeking, branching, budget thinning, reverse execution, who-wrote,
//! replay files.

use std::collections::HashMap;

use zx::{Machine, Model};
use zx_history::codec::hash64;
use zx_history::{file, Bot, History, HitKind, Origin, Pos, SearchKind, Settings};

/// Samples the keyboard and the Kempston port every frame into a ring
/// buffer (so inputs change memory), counts frames, writes `mark` once
/// at frame 100 and calls `sub` every frame.
const PROGRAM: &str = r#"
  org $8000
start:
  ei
loop:
  halt
  xor a
  in a,($fe)
  ld hl,(ptr)
  ld (hl),a
  inc hl
  ld a,h
  cp $c0
  jr nz,ok
  ld hl,$9000
ok:
  ld (ptr),hl
  in a,($1f)
  ld (kemp),a
  ld hl,(count)
  inc hl
  ld (count),hl
  ld a,l
  cp 100
  jr nz,nomark
  ld a,h
  or a
  jr nz,nomark
  ld a,$42
mark_write:
  ld (mark),a
nomark:
callsite:
  call sub
after_call:
  jr loop
sub:
  ld a,(count)
  ld (last),a
  ret
ptr: dw $9000
count: dw 0
kemp: db 0
mark: db 0
last: db 0
  end start
"#;

struct Rig {
    m: Machine,
    h: History,
    syms: HashMap<String, u16>,
    /// State hash at each frame start, by history frame.
    hashes: HashMap<u64, u64>,
}

fn rig(model: Model, settings: Settings) -> Rig {
    let asm = z80_asm::assemble(PROGRAM).unwrap_or_else(|e| panic!("{e:?}"));
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    for _ in 0..150 {
        m.run_frame();
    }
    if model != Model::Spectrum48k {
        // 128 menu: go to 48 BASIC-free code anyway (the program does not
        // need the ROM's BASIC; IM 1 works in either ROM).
    }
    for (addr, bytes) in &asm.chunks {
        for (i, b) in bytes.iter().enumerate() {
            m.poke(addr + i as u16, *b);
        }
    }
    m.cpu_mut().pc = asm.entry.unwrap();
    let mut h = History::new(settings);
    h.begin(&m, Origin::load("test", None));
    let syms = asm.symbols.into_iter().collect();
    let mut hashes = HashMap::new();
    hashes.insert(0, hash64(&m.save_state()));
    Rig { m, h, syms, hashes }
}

impl Rig {
    fn sym(&self, s: &str) -> u16 {
        self.syms[s]
    }

    /// Run `n` frames live, the bot playing.
    fn play(&mut self, bot: &mut Bot, n: u64) {
        for _ in 0..n {
            bot.frame(&mut self.m);
            self.h.before_frame(&mut self.m);
            while self.m.run_frame().breakpoint {}
            self.h.after_run(&self.m);
            self.hashes.insert(self.h.position().frame, hash64(&self.m.save_state()));
        }
    }

    fn state_hash(&self) -> u64 {
        hash64(&self.m.save_state())
    }
}

#[test]
fn replay_is_exact_from_the_start_and_from_every_keyframe() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut r = rig(model, Settings::default());
        let mut bot = Bot::new(7);
        r.play(&mut bot, 1500);
        assert!(bot.changes > 100, "the bot did little");
        let end = r.h.end();
        assert_eq!(end, Pos::frame(1500));
        // From the start, following the recording.
        r.h.seek(&mut r.m, Pos::frame(0)).unwrap();
        assert_eq!(r.state_hash(), r.hashes[&0]);
        let mut checked = 0;
        while r.h.position() < end {
            r.h.before_frame(&mut r.m);
            assert!(!r.m.run_frame().breakpoint);
            r.h.after_run(&r.m);
            let f = r.h.position().frame;
            assert_eq!(r.state_hash(), r.hashes[&f], "{model:?}: replay from the start differs at frame {f}");
            checked += 1;
        }
        assert_eq!(checked, 1500);
        assert_eq!(r.h.diverged(), None);
        // From every keyframe to the next.
        let kfs = r.h.keyframe_positions();
        assert!(kfs.len() >= 30, "{} keyframes", kfs.len());
        for (i, k) in kfs.iter().enumerate() {
            r.h.seek_keyframe(&mut r.m, i).unwrap();
            assert_eq!(r.state_hash(), r.hashes[&k.frame], "{model:?}: keyframe {i}");
            let next = kfs.get(i + 1).copied().unwrap_or(end);
            while r.h.position() < next {
                r.h.before_frame(&mut r.m);
                r.m.run_frame();
                r.h.after_run(&r.m);
                let f = r.h.position().frame;
                assert_eq!(r.state_hash(), r.hashes[&f], "{model:?}: from keyframe {i}, frame {f}");
            }
        }
        // Seeking anywhere.
        for f in [1499, 3, 777, 50, 51, 49, 1000, 0, 1500, 1234] {
            r.h.seek(&mut r.m, Pos::frame(f)).unwrap();
            assert_eq!(r.state_hash(), r.hashes[&f], "{model:?}: seek to {f}");
        }
    }
}

#[test]
fn playing_on_from_the_past_drops_the_future_with_one_undo() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(3);
    r.play(&mut bot, 500);
    let end_hash = r.hashes[&500];
    r.h.seek(&mut r.m, Pos::frame(200)).unwrap();
    r.h.take_over(&r.m);
    assert!(r.h.can_undo_drop());
    let mut other = Bot::new(99);
    r.play(&mut other, 100);
    assert_eq!(r.h.end(), Pos::frame(300));
    let branch_hash = r.state_hash();
    // Undo the drop: the old future is back.
    let back = r.h.undo_drop().unwrap();
    assert_eq!(back, Pos::frame(500));
    r.h.seek(&mut r.m, back).unwrap();
    assert_eq!(r.state_hash(), end_hash);
    // And undoing again returns to the branch.
    let again = r.h.undo_drop().unwrap();
    assert_eq!(again, Pos::frame(300));
    r.h.seek(&mut r.m, again).unwrap();
    assert_eq!(r.state_hash(), branch_hash);
}

#[test]
fn a_small_budget_thins_keyframes_and_stays_exact() {
    let settings = Settings { budget_bytes: 100_000, keep_dense: 500, ..Default::default() };
    let mut r = rig(Model::Spectrum128k, settings);
    let mut bot = Bot::new(11);
    r.play(&mut bot, 6000);
    assert!(r.h.bytes() <= 100_000, "{} bytes", r.h.bytes());
    let kfs = r.h.keyframe_positions();
    eprintln!("{} keyframes, {} bytes, start {:?}", kfs.len(), r.h.bytes(), r.h.start());
    assert!(kfs.len() < 120, "not thinned: {}", kfs.len());
    let start = r.h.start().frame;
    for f in [start, start + 777, 3000, 4321, 5999, 6000] {
        if f < start {
            continue;
        }
        r.h.seek(&mut r.m, Pos::frame(f)).unwrap();
        assert_eq!(r.state_hash(), r.hashes[&f], "seek to {f}");
    }
}

#[test]
fn who_wrote_finds_a_write_from_five_minutes_before() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(5);
    r.play(&mut bot, 50 * 60 * 5 + 200);
    let mark = r.sym("mark");
    let t0 = std::time::Instant::now();
    let hits = r.h.search_all(&mut r.m, SearchKind::LastWrite, mark).unwrap();
    eprintln!("who wrote over 5 minutes: {:?}", t0.elapsed());
    assert_eq!(hits.len(), 1);
    let h = &hits[0];
    assert_eq!(h.kind, HitKind::Cpu);
    assert_eq!(h.pc, r.sym("mark_write"));
    assert_eq!((h.old, h.new), (0, 0x42));
    assert!((99..=102).contains(&h.pos.frame), "frame {}", h.pos.frame);
    // To the instruction: just after the write.
    let at = r.h.locate_write(&mut r.m, h).unwrap();
    assert_eq!(r.m.cpu().pc, r.sym("nomark"));
    assert_eq!(r.m.peek(mark), 0x42);
    assert_eq!(at.frame, h.pos.frame);
    // The last writes to `count` (every frame) and when `count` became 7.
    let back = r.h.end();
    r.h.seek(&mut r.m, back).unwrap();
    let count = r.sym("count");
    let w = r.h.search_all(&mut r.m, SearchKind::Writes(5), count).unwrap();
    assert_eq!(w.len(), 5);
    assert!(w.windows(2).all(|p| p[0].pos.frame == p[1].pos.frame + 1), "{w:?}");
    let v = r.m.peek(count).wrapping_sub(5);
    let b = r.h.search_all(&mut r.m, SearchKind::Became(v), count).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].new, v);
    assert_eq!(b[0].pos.frame, back.frame - 6, "{b:?}");
    let b = r.h.search_all(&mut r.m, SearchKind::Became(0x42), mark).unwrap();
    assert_eq!(b[0].pc, r.sym("mark_write"));
    // A byte nothing wrote: it came with the start.
    let w = r.h.search_all(&mut r.m, SearchKind::LastWrite, 0xF000).unwrap();
    assert!(matches!(w[0].kind, HitKind::Load(_)), "{w:?}");
}

#[test]
fn a_poke_is_reported_as_a_change_from_outside() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(5);
    r.play(&mut bot, 300);
    r.m.poke(0xF000, 0x99);
    r.h.note(&r.m, zx_history::MarkKind::Edit, "poke");
    r.play(&mut bot, 300);
    let w = r.h.search_all(&mut r.m, SearchKind::LastWrite, 0xF000).unwrap();
    assert!(matches!(&w[0].kind, HitKind::Outside(zx_history::MarkKind::Edit, l) if l == "poke"), "{w:?}");
    assert_eq!((w[0].old, w[0].new), (0, 0x99));
    assert_eq!(w[0].pos, Pos::frame(300));
    // Replay across the poke is exact.
    r.h.seek(&mut r.m, Pos::frame(250)).unwrap();
    while r.h.position() < Pos::frame(400) {
        r.h.before_frame(&mut r.m);
        r.m.run_frame();
        r.h.after_run(&r.m);
        let f = r.h.position().frame;
        assert_eq!(r.state_hash(), r.hashes[&f], "frame {f}");
    }
}

#[test]
fn reverse_continue_stops_at_the_previous_breakpoint() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(9);
    r.play(&mut bot, 400);
    let sub = r.sym("sub");
    r.m.set_breakpoints(&[sub]);
    // Forward: the machine stops at `sub` in frame 400.
    r.h.before_frame(&mut r.m);
    assert!(r.m.run_frame().breakpoint);
    r.h.after_run(&r.m);
    let here = r.h.position();
    assert_eq!(here.frame, 400);
    assert_eq!(r.m.cpu().pc, sub);
    // Back: the stop before is in frame 399.
    let hits = r.h.search_all(&mut r.m, SearchKind::Stop, 0).unwrap();
    assert_eq!(hits.len(), 1);
    let p = hits[0].pos;
    assert_eq!(p.frame, 399);
    r.h.seek(&mut r.m, p).unwrap();
    assert_eq!(r.m.cpu().pc, sub);
    // And again.
    let hits = r.h.search_all(&mut r.m, SearchKind::Stop, 0).unwrap();
    assert_eq!(hits[0].pos.frame, 398);
    r.m.set_breakpoints(&[]);
}

#[test]
fn step_back_and_step_back_over() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(2);
    r.play(&mut bot, 120);
    // Step forward through a frame, keeping each state.
    let mut states = vec![(r.h.position(), r.state_hash(), r.m.cpu().pc)];
    for _ in 0..60 {
        r.h.before_run(&mut r.m);
        r.m.step_instruction();
        r.h.after_run(&r.m);
        states.push((r.h.position(), r.state_hash(), r.m.cpu().pc));
    }
    for i in (0..states.len() - 1).rev() {
        let p = r.h.step_back(&mut r.m).unwrap();
        assert_eq!(p, states[i].0, "step {i}");
        assert_eq!(r.state_hash(), states[i].1, "step {i}");
    }
    // Over: from just after `call sub` back to the call.
    let after = r.sym("after_call");
    r.h.seek(&mut r.m, Pos::frame(110)).unwrap();
    let mut guard = 0;
    while r.m.cpu().pc != after {
        r.h.before_run(&mut r.m);
        r.m.step_instruction();
        r.h.after_run(&r.m);
        guard += 1;
        assert!(guard < 100_000);
    }
    r.h.step_back_over(&mut r.m).unwrap();
    assert_eq!(r.m.cpu().pc, r.sym("callsite"));
    // Plain step back goes into the subroutine's RET instead.
    r.h.seek(&mut r.m, Pos::frame(110)).unwrap();
    while r.m.cpu().pc != after {
        r.h.before_run(&mut r.m);
        r.m.step_instruction();
        r.h.after_run(&r.m);
    }
    r.h.step_back(&mut r.m).unwrap();
    assert_eq!(r.m.peek(r.m.cpu().pc), 0xC9);
}

#[test]
fn holding_rewind_walks_back_frame_by_frame() {
    let mut r = rig(Model::Spectrum48k, Settings::default());
    let mut bot = Bot::new(4);
    r.play(&mut bot, 300);
    let mut f = 300;
    let t0 = std::time::Instant::now();
    while r.h.rewind(&mut r.m, 1).unwrap() {
        f -= 1;
        assert_eq!(r.h.position(), Pos::frame(f), "rewind");
        assert_eq!(r.state_hash(), r.hashes[&f], "frame {f}");
    }
    eprintln!("rewound 300 frames in {:?}", t0.elapsed());
    assert_eq!(f, 1);
    // Releasing: play on from here drops the future.
    r.h.take_over(&r.m);
    assert_eq!(r.h.end(), Pos::frame(1));
}

#[test]
fn replay_files_round_trip_and_name_the_frame_a_tampered_one_diverges() {
    let mut r = rig(Model::Spectrum128k, Settings::default());
    let mut bot = Bot::new(21);
    r.play(&mut bot, 1000);
    r.m.poke(0xF000, 0x55);
    r.h.note(&r.m, zx_history::MarkKind::Edit, "poke");
    r.play(&mut bot, 500);
    let bytes = r.h.save_replay(&r.m, "test").unwrap();
    eprintln!("replay file: {} bytes for 1500 frames", bytes.len());
    assert!(bytes.len() < 200_000);
    let rp = file::parse(&bytes).unwrap();
    assert_eq!(rp.end, Pos::frame(1500));
    // Played back on another machine: same states, no divergence.
    let mut m2 = Machine::new(Model::Spectrum48k);
    let mut h2 = History::default();
    let (frames, diverged) = h2.verify_replay(&mut m2, &rp).unwrap();
    assert_eq!(frames, 1500);
    assert_eq!(diverged, None);
    assert_eq!(hash64(&m2.save_state()), r.hashes[&1500]);
    // Tampered: an input removed.
    let mut bad = rp.clone();
    let at = bad.tamper_event(bad.event_count() / 3).unwrap();
    let mut m3 = Machine::new(Model::Spectrum128k);
    let mut h3 = History::default();
    let (_, diverged) = h3.verify_replay(&mut m3, &bad).unwrap();
    let d = diverged.expect("tampering went unnoticed");
    eprintln!("tampered event at {at:?}, diverged at frame {d}");
    assert!(d > at.frame && d <= at.frame + 51, "diverged at {d}, event at {}", at.frame);
    // Not a replay.
    assert!(file::parse(b"nope").is_err());
    // Cut short.
    assert!(file::parse(&bytes[..bytes.len() / 2]).is_err());
}

/// Bank 7 stays on screen while $C000 is mapped back to bank 0. Looking up a
/// bitmap or colour must find its own instruction and survive the later paging.
#[test]
fn shadow_screen_writers_survive_paging() {
    use zx_history::SearchOutcome;
    use std::time::Duration;
    let program = z80_asm::assemble(r#"
        org $8000
    start: di
        ld bc,$7ffd
        ld a,15
        out (c),a
        ld a,$5a
    bitmap: ld ($c000),a
        ld a,$46
    colour: ld ($d800),a
        ld a,8
        out (c),a
        ld a,$99
        ld ($c000),a
    done: jr done
        end start
    "#).unwrap();
    let mut m = Machine::new(Model::Spectrum128k);
    for (addr, bytes) in &program.chunks {
        for (i,b) in bytes.iter().enumerate() { m.poke(*addr + i as u16, *b); }
    }
    m.cpu_mut().pc = 0x8000;
    let mut h = History::default();
    h.begin(&m, Origin::load("screen test", None));
    h.before_frame(&mut m);
    m.run_frame();
    h.after_run(&m);
    let end = h.position();
    for (off,label,value) in [(0, "bitmap", 0x5a), (6144, "colour", 0x46)] {
        assert_eq!(m.displayed_screen_byte(off).unwrap().0, 7);
        assert_eq!(m.mapped_ram_bank(0xc000), Some(0));
        let mut search = h.screen_writer(&m, off).unwrap();
        let hits = loop {
            if let SearchOutcome::Done(hits) = h.search_step(&mut m, &mut search, Duration::from_secs(1)).unwrap() { break hits; }
        };
        let hit = &hits[0];
        assert_eq!(hit.pc, program.symbols.iter().find(|(n,_)| n == label).unwrap().1);
        assert_eq!(hit.pc_bank, Some(2));
        assert_eq!(hit.new, value);
        h.seek(&mut m, end).unwrap();
        h.locate_write(&mut m, hit).unwrap();
        assert_eq!(m.cpu().pc, hit.pc + 3);
        h.seek(&mut m, end).unwrap();
    }
}
