//! Kit's task scheduler (games/kit/sched.asm) on a flat Z80: which
//! tasks run on which update (periods, staggered phases), catching up
//! (a due task runs once with all the elapsed frames), overruns counted
//! against the task that passed the deadline, the second-screen runs on
//! the 128K (FT_BOTH, A = 0 on the next update), fr_dirty, a full table,
//! and the declared costs. Gauges (tests/gauges.rs) runs it on the
//! emulated 48K and 128K.
//!
//! The test plays fr_update: before each fr_tasks call it moves `frames`
//! on by the elapsed frames and sets fr_last to it. A task logs (frames,
//! its number, A) and, if it is the `slow` one, moves `frames` on itself:
//! it "took" that long.

use ferrite_games::kit_support::{self, Cpu, Map, TEST_DATA};

const CODE: &str = "
start:  ret
task0:  ld b,0
        jr log
task1:  ld b,1
        jr log
task2:  ld b,2
        jr log
task3:  ld b,3
        jr log
task4:  ld b,4
        jr log
task5:  ld b,5
        jr log
task6:  ld b,6
        jr log
task7:  ld b,7
log:    ld c,a
        ld hl,(log_p)
        ld a,(frames)
        ld (hl),a
        inc hl
        ld (hl),b
        inc hl
        ld (hl),c
        inc hl
        ld (log_p),hl
        ld a,(slow_id)
        cp b
        ret nz
        ld a,(slow_n)
        ld hl,frames
        add a,(hl)
        ld (hl),a
        ld ix,0                 ; (fr_tasks keeps its IX even so)
        exx
        ex af,af'
        ret
log_p:  dw 0
slow_id: db $FF
slow_n: db 0
";

/// One run of a task: the frame (low byte), the task, its A.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ran {
    frame: u8,
    task: u8,
    a: u8,
}

struct S {
    c: Cpu,
    frames: u16,
}

impl S {
    fn new() -> S {
        let a = kit_support::assemble(&kit_support::program(Map::High, &["frame.asm", "sched.asm"], CODE));
        let mut c = Cpu::new(&a);
        c.poke(c.sym("fr_rate"), 1);
        c.call_sym("fr_tasks_init");
        S { c, frames: 0 }
    }
    fn sym(&self, n: &str) -> u16 {
        self.c.sym(n)
    }
    fn set(&mut self, n: &str, v: u8) {
        let a = self.sym(n);
        self.c.poke(a, v);
    }
    /// fr_task_add(task<i>, period, phase): the entry.
    fn add(&mut self, i: u8, period: u8, phase: u8) -> u16 {
        self.c.cpu.hl = self.sym(&format!("task{i}"));
        self.c.cpu.de = period as u16;
        self.c.cpu.bc = phase as u16;
        self.c.call_sym("fr_task_add");
        self.c.cpu.hl
    }
    /// An update `elapsed` frames on: fr_tasks; the runs it made, and its
    /// T-states.
    fn update(&mut self, elapsed: u8) -> (Vec<Ran>, u64) {
        self.frames = (self.c.word(self.sym("frames"))).wrapping_add(elapsed as u16);
        let f = self.sym("frames");
        self.c.poke(f, self.frames as u8);
        self.c.poke(f + 1, (self.frames >> 8) as u8);
        self.set("fr_last", self.frames as u8);
        let log = TEST_DATA;
        let p = self.sym("log_p");
        self.c.poke(p, log as u8);
        self.c.poke(p + 1, (log >> 8) as u8);
        self.c.set_a(elapsed);
        let (ix, iy) = (0x1234, 0x5678);
        (self.c.cpu.ix, self.c.cpu.iy) = (ix, iy);
        let t = self.c.call_sym("fr_tasks");
        assert_eq!((self.c.cpu.ix, self.c.cpu.iy), (ix, iy), "fr_tasks keeps IX and IY");
        let n = (self.c.word(p) - log) / 3;
        let runs = (0..n).map(|i| Ran { frame: self.c.peek(log + 3 * i), task: self.c.peek(log + 3 * i + 1), a: self.c.peek(log + 3 * i + 2) }).collect();
        (runs, t)
    }
    fn overruns(&self, entry: u16) -> u8 {
        self.c.peek(entry + 6)
    }
}

#[test]
fn staggered_periods_and_phases() {
    let mut s = S::new();
    s.add(0, 1, 0);
    for p in 0..4 {
        s.add(1 + p, 4, p);
    }
    s.add(5, 25, 12);
    let mut last = [0u16; 8];
    for _ in 0..200 {
        let (runs, _) = s.update(1);
        let f = s.frames;
        let mut want = vec![0u8];
        for p in 0..4u16 {
            if (f + p).is_multiple_of(4) {
                want.push(1 + p as u8);
            }
        }
        if (f + 12).is_multiple_of(25) {
            want.push(5);
        }
        let got: Vec<u8> = runs.iter().map(|r| r.task).collect();
        assert_eq!(got, want, "frame {f}: {runs:?}");
        assert_eq!(got.iter().filter(|t| (1..=4).contains(*t)).count(), 1, "frame {f}: one dial a frame");
        for r in &runs {
            assert_eq!(r.a as u16, f - last[r.task as usize], "frame {f}: task {}'s elapsed", r.task);
            last[r.task as usize] = f;
        }
    }
}

/// The scheduler's rule as a model: count -= elapsed; due at <= 0, then
/// count += period (a full period if still not ahead).
#[test]
fn catch_up_runs_a_due_task_once() {
    let mut s = S::new();
    s.add(0, 4, 0);
    s.add(1, 3, 1);
    s.add(2, 1, 0);
    let tasks = [(4i32, 0i32), (3, 1), (1, 0)];
    let mut count: Vec<i32> = tasks.iter().map(|(p, ph)| p - ph % p).collect();
    let mut last = [0u16; 3];
    let mut rng = kit_support::Rng(0x5EED);
    let (mut runs0, mut frames0) = (0, 0u32);
    for _ in 0..500 {
        let e = 1 + rng.u8() % 6;
        let (runs, _) = s.update(e);
        let f = s.frames;
        frames0 += e as u32;
        let mut want = Vec::new();
        for (i, (p, _)) in tasks.iter().enumerate() {
            count[i] -= e as i32;
            if count[i] <= 0 {
                count[i] += p;
                if count[i] <= 0 {
                    count[i] = *p;
                }
                want.push(i as u8);
            }
        }
        let got: Vec<u8> = runs.iter().map(|r| r.task).collect();
        assert_eq!(got, want, "frame {f} (elapsed {e}): {runs:?}");
        for r in &runs {
            assert_eq!(r.a as u16, f - last[r.task as usize], "frame {f}: task {}'s elapsed", r.task);
            last[r.task as usize] = f;
        }
        runs0 += runs.iter().filter(|r| r.task == 0).count() as u32;
        // Never more than one run per update (no catch-up loop).
        assert!(runs.iter().filter(|r| r.task == 2).count() == 1);
    }
    // At most one run per period: a period-4 task keeps to its rate.
    assert!(runs0 <= frames0 / 4 + 1 && runs0 * 4 >= frames0 / 2, "{runs0} runs in {frames0} frames");
}

#[test]
fn overruns_name_the_slow_task() {
    let mut s = S::new();
    let t0 = s.add(0, 1, 0);
    let t1 = s.add(1, 1, 0);
    let t2 = s.add(2, 2, 0);
    s.set("slow_id", 1);
    s.set("slow_n", 1); // task 1 takes past the next interrupt
    for _ in 0..10 {
        s.update(1);
    }
    assert_eq!((s.overruns(t0), s.overruns(t1), s.overruns(t2)), (0, 10, 0), "only the slow task is blamed");
    s.set("slow_id", 0xFF);
    for _ in 0..10 {
        s.update(1);
    }
    assert_eq!(s.overruns(t1), 10, "on time again: no more");
    s.c.poke(t1 + 6, 254);
    s.set("slow_id", 1);
    for _ in 0..3 {
        s.update(1);
    }
    assert_eq!(s.overruns(t1), 255, "the count stops at 255");
}

#[test]
fn second_screen_runs() {
    for db_on in [0u8, 1] {
        let mut s = S::new();
        s.set("db_on", db_on);
        s.add(0, 4, 0); // FT_BOTH (the default)
        let one = s.add(1, 4, 0);
        s.c.poke(one + 4, 1); // FT_ON only: one screen
        s.add(2, 1, 0); // every frame: both screens anyway
        let mut all = Vec::new();
        for _ in 0..12 {
            let (runs, _) = s.update(1);
            all.extend(runs.iter().map(|r| (r.frame, r.task, r.a)));
        }
        let mut want = Vec::new();
        for f in 1..=12u8 {
            if db_on == 1 && f > 4 && f % 4 == 1 {
                want.push((f, 0, 0)); // the other screen, same state
            }
            if f.is_multiple_of(4) {
                want.extend([(f, 0, 4), (f, 1, 4)]);
            }
            want.push((f, 2, 1));
        }
        assert_eq!(all, want, "db_on {db_on}");
    }
}

#[test]
fn fr_dirty_keeps_one_shadow_per_screen() {
    let mut s = S::new();
    let sh = TEST_DATA + 0x100;
    s.c.poke(sh, 7);
    s.c.poke(sh + 1, 9);
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/sched.asm")).unwrap();
    let d = zxc_contract::parse_source(&text);
    let cost = d.contracts.iter().find(|c| c.name == "fr_dirty").and_then(|c| c.cost.clone()).unwrap();
    let dirty = |s: &mut S, db_on: u8, buf: u8, v: u8| -> (u8, bool) {
        s.set("db_on", db_on);
        s.set("draw_buf", buf);
        s.c.cpu.hl = sh;
        s.c.set_a(v);
        let t = s.c.call_sym("fr_dirty");
        assert!(cost.holds(t, &|_| 1), "fr_dirty: {t} T, contract {cost}");
        (s.c.a(), !s.c.zero())
    };
    assert_eq!(dirty(&mut s, 0, 1, 7), (7, false), "single screen: shadow 0");
    assert_eq!(dirty(&mut s, 1, 1, 9), (9, false), "screen 1's shadow");
    assert_eq!(dirty(&mut s, 1, 1, 3), (9, true));
    assert_eq!((s.c.peek(sh), s.c.peek(sh + 1)), (7, 3));
    assert_eq!(dirty(&mut s, 1, 0, 3), (7, true));
    assert_eq!(dirty(&mut s, 1, 0, 3), (3, false));
    // Shadows across a page boundary.
    s.c.poke(0xAEFF, 1);
    s.c.poke(0xAF00, 2);
    s.set("db_on", 1);
    s.set("draw_buf", 1);
    s.c.cpu.hl = 0xAEFF;
    s.c.set_a(2);
    s.c.call_sym("fr_dirty");
    assert_eq!((s.c.a(), s.c.zero()), (2, true), "screen 1's shadow in the next page");
}

#[test]
fn a_full_table_and_the_costs() {
    let mut s = S::new();
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/sched.asm")).unwrap();
    let d = zxc_contract::parse_source(&text);
    assert!(d.errors.is_empty(), "{:?}", d.errors);
    let cost = |n: &str| d.contracts.iter().find(|c| c.name == n).and_then(|c| c.cost.clone()).unwrap();
    let mut bad = Vec::new();
    let init = s.c.call_sym("fr_tasks_init");
    if !cost("fr_tasks_init").holds(init, &|_| 8) {
        bad.push(format!("fr_tasks_init {init} T"));
    }
    let mut entries = Vec::new();
    for i in 0..8u8 {
        let t0 = s.c.bus.t;
        entries.push(s.add(i, 1 + i, i));
        let t = s.c.bus.t - t0;
        // Items: the entries in use it passes, the steps of phase mod period.
        let items = |n: &str| if n == "entry" { i as u64 } else { (i / (1 + i)) as u64 + 1 };
        if !cost("fr_task_add").holds(t, &items) {
            bad.push(format!("fr_task_add #{i}: {t} T"));
        }
    }
    let tab = s.sym("FR_TASK_TAB");
    {
        let mut s = S::new();
        let t0 = s.c.bus.t;
        s.add(0, 3, 200);
        let t = s.c.bus.t - t0;
        assert_eq!(s.c.peek(tab + 3), 3 - 200 % 3, "count = period - phase mod period");
        if !cost("fr_task_add").holds(t, &|n| if n == "entry" { 0 } else { 200 / 3 + 1 }) {
            bad.push(format!("fr_task_add (phase 200, period 3): {t} T"));
        }
    }
    assert_eq!(entries, (0..8).map(|i| tab + 10 * i).collect::<Vec<u16>>());
    let t0 = s.c.bus.t;
    assert_eq!(s.add(0, 1, 0), 0, "the table is full");
    let full = s.c.bus.t - t0;
    if !cost("fr_task_add").holds(full, &|n| if n == "entry" { 8 } else { 1 }) {
        bad.push(format!("fr_task_add (full): {full} T"));
    }
    // fr_tasks: none due (all tasks off) and all due.
    for e in &entries {
        s.c.poke(e + 4, 0);
    }
    let (_, idle) = s.update(1);
    for e in &entries {
        s.c.poke(e + 4, 1);
        s.c.poke(e + 3, 1);
    }
    let (runs, due) = s.update(1);
    assert_eq!(runs.len(), 8);
    eprintln!("fr_tasks: 8 entries off {idle} T; 8 due {due} T (with the tasks' logging)");
    assert!(idle < 8 * 100 + 200, "fr_tasks with nothing to run: {idle} T");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
