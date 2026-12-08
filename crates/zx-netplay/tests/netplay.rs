//! Two sessions talking to each other: over an in-memory network with a
//! hand-driven clock (deterministic, faster than real time, with latency,
//! loss, duplication and reordering), and over real localhost UDP.
//!
//! Every test ends with the two machines compared byte for byte, and with
//! a third machine that replays the confirmed inputs offline.
//! `cargo test -p zx-netplay -- --nocapture` prints the rollback numbers.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zx::{Machine, Model};
use zx_netplay::sim::{Clock, LinkConfig, LinkStats, Lossy, ManualClock, MemNetwork, Rng};
use zx_netplay::*;

/// IM 2 program at 0x8000: every frame it reads all 8 keyboard half-rows
/// and the Kempston port, XORs them into the screen at a pointer that
/// moves by an amount taken from the input, pages a 128K bank chosen by
/// the result into 0xC000 and adds the joystick to a counter there. Any
/// input difference on any frame changes memory for good.
#[rustfmt::skip]
const PROG: &[u8] = &[
    0xF3, 0x31, 0x00, 0x80, 0x3E, 0x90, 0xED, 0x47, 0xED, 0x5E, 0xFB,             // di; ld sp; ld i,0x90; im 2; ei
    0x76, 0x2A, 0x4C, 0x80, 0x01, 0xFE, 0xFE, 0x1E, 0x08,                         // loop: halt; ld hl,(ptr); ld bc,0xFEFE; ld e,8
    0xED, 0x78, 0x2F, 0xE6, 0x1F, 0xAE, 0x77, 0x23, 0xCB, 0x00, 0x1D, 0x20, 0xF3, // rows: in a,(c); cpl; and 31; xor (hl); ld (hl),a; inc hl; rlc b; dec e; jr nz
    0x3E, 0x00, 0xDB, 0x1F, 0x57, 0xAE, 0x77,                                     // in a,(0x1F); ld d,a; xor (hl); ld (hl),a
    0xE6, 0x07, 0xF6, 0x10, 0x01, 0xFD, 0x7F, 0xED, 0x79,                         // and 7; or 0x10; out (0x7FFD),a
    0x3A, 0x00, 0xC0, 0x82, 0x3C, 0x32, 0x00, 0xC0,                               // (0xC000) += d + 1
    0x7A, 0xE6, 0x07, 0x5F, 0x16, 0x00, 0x19,                                     // hl += d & 7
    0x7C, 0xFE, 0x58, 0x38, 0x02, 0x26, 0x40,                                     // wrap to 0x4000 at 0x5800
    0x22, 0x4C, 0x80, 0x18, 0xBF,                                                 // ld (ptr),hl; jr loop
    0x00, 0x40,                                                                   // ptr
];

fn program_machine(model: Model) -> Machine {
    let mut m = Machine::new(model);
    for (i, b) in PROG.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    for a in 0x9000u16..=0x9100 {
        m.poke(a, 0x92);
    }
    m.poke(0x9292, 0xFB); // ei
    m.poke(0x9293, 0xC9); // ret
    m.cpu_mut().pc = 0x8000;
    m
}

static HELLO: &[u8] = include_bytes!("../../zx/tests/data/hello.tap");

fn basic_machine() -> Machine {
    let mut m = Machine::new(Model::Spectrum48k);
    m.load_file("hello.tap", HELLO).unwrap();
    for _ in 0..600 {
        m.run_frame();
    }
    m
}

struct Player {
    session: Session,
    machine: Machine,
    rng: Rng,
    input: Input,
    hold: u32,
    events: Vec<Event>,
    ran: u32,
    stalls: [u32; 4],
    /// Keep advancing until this epoch and frame (then only settle).
    target: (u16, u32),
    /// Hands off the keyboard.
    quiet: bool,
}

impl Player {
    fn new(session: Session, machine: Machine, seed: u64, frames: u32) -> Player {
        Player {
            session,
            machine,
            rng: Rng::new(seed),
            input: Input::NONE,
            hold: 0,
            events: Vec::new(),
            ran: 0,
            stalls: [0; 4],
            target: (1, frames),
            quiet: false,
        }
    }

    /// A player who holds a random combination of keys and joystick
    /// directions for 1-15 frames, sometimes nothing.
    fn next_input(&mut self) -> Input {
        if self.quiet {
            return Input::NONE;
        }
        if self.hold == 0 {
            self.hold = 1 + self.rng.below(15) as u32;
            let mut i = Input::NONE;
            if !self.rng.chance(0.3) {
                for row in i.keys.iter_mut() {
                    if self.rng.chance(0.2) {
                        *row = self.rng.below(32) as u8;
                    }
                }
                i.joystick = self.rng.below(32) as u8;
            }
            self.input = i;
        }
        self.hold -= 1;
        self.input
    }

    fn reached(&self) -> bool {
        self.session.phase() == Phase::Running
            && self.session.epoch() == self.target.0
            && self.session.frame() >= self.target.1
    }

    fn done(&self) -> bool {
        self.reached() && self.session.confirmed_frame() >= self.target.1
    }

    fn step(&mut self) {
        let ev = self.session.poll(&mut self.machine);
        self.events.extend(ev);
        if self.reached() {
            self.session.settle(&mut self.machine);
            return;
        }
        let input = self.next_input();
        match self.session.advance_frame(&mut self.machine, input) {
            Advance::Ran { .. } => self.ran += 1,
            Advance::Offline => {}
            Advance::Stalled { reason, .. } => {
                self.stalls[match reason {
                    Stall::Connecting => 0,
                    Stall::Synchronizing => 1,
                    Stall::WaitingForPeer => 2,
                    Stall::TimeSync => 3,
                }] += 1
            }
        }
        let mut audio = Vec::new();
        self.session.take_audio(&mut self.machine, &mut audio);
    }

    fn desyncs(&self) -> usize {
        self.events.iter().filter(|e| matches!(e, Event::Desync { .. })).count()
    }
}

fn host_addr() -> SocketAddr {
    "10.0.0.1:7777".parse().unwrap()
}

fn guest_addr(n: u8) -> SocketAddr {
    format!("10.0.0.{}:40000", 2 + n).parse().unwrap()
}

/// Two players on a simulated network, ticked every 20 ms of virtual time.
struct Sim {
    clock: Clock,
    ctl: Arc<ManualClock>,
    net: MemNetwork,
    host: Player,
    guest: Player,
    to_guest: Arc<Mutex<LinkStats>>,
    to_host: Arc<Mutex<LinkStats>>,
    ticks: u32,
}

fn opts(clock: &Clock) -> Options {
    Options { clock: clock.clone(), keep_input_log: true, ..Default::default() }
}

impl Sim {
    fn new(
        host_machine: Machine,
        to_guest: LinkConfig,
        to_host: LinkConfig,
        host_opts: impl FnOnce(&mut Options),
        guest_opts: impl FnOnce(&mut Options),
        frames: u32,
        seed: u64,
    ) -> Sim {
        let (clock, ctl) = Clock::manual();
        let net = MemNetwork::new();
        let th = Lossy::new(net.endpoint(host_addr()), to_guest, clock.clone());
        let tg = Lossy::new(net.endpoint(guest_addr(0)), to_host, clock.clone());
        let (sh, sg) = (th.stats_handle(), tg.stats_handle());
        let mut ho = opts(&clock);
        host_opts(&mut ho);
        let mut go = opts(&clock);
        guest_opts(&mut go);
        let host = Session::host_with(Box::new(th), ho);
        let guest = Session::join_with(Box::new(tg), host_addr(), go);
        Sim {
            clock,
            ctl,
            net,
            host: Player::new(host, host_machine, seed, frames),
            guest: Player::new(guest, Machine::new(Model::Spectrum48k), seed ^ 0xABCDEF, frames),
            to_guest: sh,
            to_host: sg,
            ticks: 0,
        }
    }

    fn tick(&mut self) {
        self.ctl.advance(Duration::from_millis(20));
        self.ticks += 1;
        self.host.step();
        self.guest.step();
    }

    fn run_until_done(&mut self, max_ticks: u32) {
        while !(self.host.done() && self.guest.done()) {
            assert!(self.ticks < max_ticks, "no convergence after {max_ticks} ticks: host {:?} guest {:?}", self.host.session.stats(), self.guest.session.stats());
            self.tick();
        }
    }
}

/// Both machines identical, and identical to an offline replay of the
/// confirmed inputs. Returns the number of frames compared.
fn check_converged(host: &mut Player, guest: &mut Player) -> usize {
    let frames = host.session.frame() as usize;
    assert_eq!(guest.session.frame() as usize, frames);
    let hs = host.machine.save_state();
    let gs = guest.machine.save_state();
    assert!(hs == gs, "the two machines differ after {frames} frames");
    let hl = host.session.input_log().expect("host log");
    let gl = guest.session.input_log().expect("guest log");
    assert!(hl.frames.len() >= frames && gl.frames.len() >= frames);
    assert!(hl.frames[..frames] == gl.frames[..frames], "the two input logs differ");
    assert_eq!(hl.start_state, gl.start_state);
    let mut reference = Machine::new(Model::Spectrum48k);
    hl.replay(&mut reference, frames).unwrap();
    assert!(reference.save_state() == hs, "offline replay differs from the session machines");
    // The inputs really varied (both players' inputs reached the machine).
    let changes = hl.frames.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(changes > frames / 20, "inputs hardly changed: {changes}");
    assert_eq!(host.desyncs() + guest.desyncs(), 0, "desync events: {:?} {:?}", host.events, guest.events);
    frames
}

fn report(name: &str, sim: &Sim) {
    for (who, p, link) in [("host", &sim.host, &sim.to_guest), ("guest", &sim.guest, &sim.to_host)] {
        let s = p.session.stats();
        let l = *link.lock().unwrap();
        println!(
            "{name:<34} {who:<5} frames {:>5} rollbacks {:>4} resim {:>5} max {:>2} | stalls wait {:>3} sync {:>3} | ping {:>5.1} ms checks {:>3} | sent {:>5} pkts {:>4} KB (link: lost {:>4} dup {:>3} reord {:>3})",
            s.frame,
            s.rollbacks,
            s.rollback_frames,
            s.max_rollback,
            p.stalls[2],
            p.stalls[3],
            s.ping_ms.unwrap_or(0.0),
            s.checks,
            s.packets_sent,
            s.bytes_sent / 1024,
            l.dropped,
            l.duplicated,
            l.reordered,
        );
    }
}

fn link(delay_ms: u64, jitter_ms: u64, loss: f64, duplicate: f64, reorder: f64, seed: u64) -> LinkConfig {
    LinkConfig {
        delay: Duration::from_millis(delay_ms),
        jitter: Duration::from_millis(jitter_ms),
        loss,
        duplicate,
        reorder,
        seed,
    }
}

#[test]
fn perfect_network_converges() {
    let mut sim = Sim::new(program_machine(Model::Spectrum48k), link(0, 0, 0.0, 0.0, 0.0, 1), link(0, 0, 0.0, 0.0, 0.0, 2), |_| {}, |_| {}, 3000, 1);
    sim.run_until_done(4000);
    report("perfect, delay 2", &sim);
    let Sim { host, guest, .. } = &mut sim;
    check_converged(host, guest);
    // No latency + 2 frames of input delay: no prediction ever fails.
    assert_eq!(host.session.stats().rollbacks + guest.session.stats().rollbacks, 0);
    assert!(host.session.stats().checks >= 45, "{:?}", host.session.stats());
}

#[test]
fn bad_networks_converge() {
    struct Case {
        name: &'static str,
        to_guest: LinkConfig,
        to_host: LinkConfig,
        delay: u8,
        window: u8,
    }
    let cases = [
        Case { name: "0 ms, delay 0", to_guest: link(0, 0, 0.0, 0.0, 0.0, 3), to_host: link(0, 0, 0.0, 0.0, 0.0, 4), delay: 0, window: 8 },
        Case { name: "30+-10 ms, 2% loss, delay 1", to_guest: link(30, 10, 0.02, 0.0, 0.0, 5), to_host: link(30, 10, 0.02, 0.0, 0.0, 6), delay: 1, window: 8 },
        Case { name: "50+-20 ms, 5% loss/dup/reord", to_guest: link(50, 20, 0.05, 0.05, 0.05, 7), to_host: link(50, 20, 0.05, 0.05, 0.05, 8), delay: 2, window: 8 },
        Case { name: "100+-30 ms, 10% loss, delay 2", to_guest: link(100, 30, 0.10, 0.03, 0.05, 9), to_host: link(100, 30, 0.10, 0.03, 0.05, 10), delay: 2, window: 8 },
        Case { name: "150+-0 ms, 20% loss, delay 2", to_guest: link(150, 0, 0.20, 0.05, 0.10, 11), to_host: link(150, 0, 0.20, 0.05, 0.10, 12), delay: 2, window: 8 },
        Case { name: "150+-50 ms, 20% loss, delay 4", to_guest: link(150, 50, 0.20, 0.10, 0.10, 13), to_host: link(150, 50, 0.20, 0.10, 0.10, 14), delay: 4, window: 8 },
        Case { name: "150+-50 ms, 20% loss, d 3, win 12", to_guest: link(150, 50, 0.20, 0.10, 0.10, 17), to_host: link(150, 50, 0.20, 0.10, 0.10, 18), delay: 3, window: 12 },
        Case { name: "asym 10/140 ms, 10% loss", to_guest: link(10, 5, 0.10, 0.02, 0.02, 15), to_host: link(140, 20, 0.10, 0.02, 0.02, 16), delay: 2, window: 8 },
    ];
    for (k, c) in cases.into_iter().enumerate() {
        let (d, w) = (c.delay, c.window);
        let mut sim = Sim::new(
            program_machine(Model::Spectrum48k),
            c.to_guest,
            c.to_host,
            |o| (o.input_delay, o.max_rollback) = (d, w),
            |o| (o.input_delay, o.max_rollback) = (d, w),
            3000,
            100 + k as u64,
        );
        sim.run_until_done(20_000);
        report(c.name, &sim);
        let ticks = sim.ticks;
        let Sim { host, guest, .. } = &mut sim;
        check_converged(host, guest);
        let (hs, gs) = (host.session.stats(), guest.session.stats());
        assert!(hs.max_rollback <= w as u32 && gs.max_rollback <= w as u32);
        // Stalls stay a small fraction of the frames.
        assert!(ticks < 3000 * 13 / 10 + 200, "{} took {ticks} ticks", c.name);
        if k >= 2 {
            assert!(hs.rollbacks + gs.rollbacks > 0);
        }
    }
}

#[test]
fn basic_program_with_random_typing() {
    // hello.tap loaded into a 48K, then both players type at random into
    // the BASIC editor (the ROM's keyboard routines and whatever the
    // typing makes BASIC do): a realistic, ROM-heavy workload.
    let mut sim = Sim::new(basic_machine(), link(60, 20, 0.05, 0.02, 0.02, 21), link(60, 20, 0.05, 0.02, 0.02, 22), |_| {}, |_| {}, 2000, 5);
    sim.run_until_done(4000);
    report("BASIC editor, 60+-20 ms, 5% loss", &sim);
    let Sim { host, guest, .. } = &mut sim;
    // The host's tape was ejected for the session (with a warning).
    assert!(host.events.iter().any(|e| matches!(e, Event::Warning(w) if w.contains("tape"))), "{:?}", host.events);
    check_converged(host, guest);
}

#[test]
fn state_transfer_128k_over_lossy_link() {
    let mut sim = Sim::new(
        program_machine(Model::Spectrum128k),
        link(100, 30, 0.20, 0.05, 0.10, 31),
        link(100, 30, 0.20, 0.05, 0.10, 32),
        |_| {},
        |_| {},
        1000,
        7,
    );
    let t0 = sim.clock.now();
    while sim.guest.session.phase() != Phase::Running {
        assert!(sim.ticks < 500, "transfer did not finish");
        sim.tick();
    }
    let transfer = sim.clock.now() - t0;
    let (bytes, compressed) = sim
        .guest
        .events
        .iter()
        .find_map(|e| match e {
            Event::StateReceived { bytes, compressed, .. } => Some((*bytes, *compressed)),
            _ => None,
        })
        .unwrap();
    assert_eq!(sim.guest.machine.model(), Model::Spectrum128k);
    assert!(bytes > 131_000);
    println!("128K state: {bytes} bytes, {compressed} sent, transfer {} ms over 100+-30 ms / 20% loss", transfer.as_millis());
    sim.run_until_done(3000);
    report("128K, 100+-30 ms, 20% loss", &sim);
    let Sim { host, guest, .. } = &mut sim;
    assert!(host.events.iter().any(|e| matches!(e, Event::StateSent { epoch: 1, .. })));
    check_converged(host, guest);
    // The program really used the 128K paging.
    let banks: Vec<u8> = (0..8).map(|b| host.machine.ram_bank(b)[0]).collect();
    assert!(banks.iter().filter(|&&v| v != 0).count() >= 4, "banks {banks:?}");
}

#[test]
fn resync_after_the_host_changes_game() {
    let mut sim = Sim::new(program_machine(Model::Spectrum48k), link(40, 10, 0.05, 0.0, 0.0, 41), link(40, 10, 0.05, 0.0, 0.0, 42), |_| {}, |_| {}, 300, 9);
    sim.run_until_done(1000);
    // The host loads something else (here: a 128K running the program)
    // and resyncs.
    sim.host.machine = program_machine(Model::Spectrum128k);
    assert!(sim.host.session.resync(&mut sim.host.machine));
    sim.host.target = (2, 600);
    sim.guest.target = (2, 600);
    sim.run_until_done(3000);
    report("resync to 128K, 40 ms", &sim);
    let Sim { host, guest, .. } = &mut sim;
    assert!(guest.events.iter().any(|e| matches!(e, Event::StateReceived { epoch: 2, .. })));
    assert_eq!(guest.machine.model(), Model::Spectrum128k);
    check_converged(host, guest);
}

#[test]
fn suspend_to_load_a_tape_then_resync() {
    let mut sim = Sim::new(program_machine(Model::Spectrum48k), link(40, 10, 0.05, 0.0, 0.0, 43), link(40, 10, 0.05, 0.0, 0.0, 44), |_| {}, |_| {}, 200, 19);
    sim.run_until_done(1000);
    // The host stops play and loads a tape game on its own machine: power
    // cycle, insert the tape (the machine types LOAD "" itself), let it load.
    assert!(sim.host.session.suspend());
    sim.host.machine.reset(true);
    sim.host.machine.load_file("hello.tap", HELLO).unwrap();
    sim.host.quiet = true;
    sim.host.target = (3, 300);
    sim.guest.target = (3, 300);
    // Longer than the disconnect timeout: the Hold keepalives keep the
    // connection up meanwhile.
    for _ in 0..600 {
        sim.tick();
    }
    assert_eq!(sim.host.session.phase(), Phase::Suspended);
    assert_eq!(sim.guest.session.phase(), Phase::Synchronizing);
    let m = &sim.host.machine;
    let word = |a: u16| m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8;
    let program_len = word(23627).wrapping_sub(word(23635)); // VARS - PROG
    assert!(program_len > 10, "the BASIC program did not load: {program_len}");
    assert!(sim.host.events.iter().chain(&sim.guest.events).all(|e| !matches!(e, Event::Disconnected { .. })));
    // Back to playing from the host's new machine.
    assert!(sim.host.session.resync(&mut sim.host.machine));
    sim.host.quiet = false;
    sim.run_until_done(3000);
    report("suspend, load tape, resync", &sim);
    let Sim { host, guest, .. } = &mut sim;
    assert!(guest.events.iter().any(|e| matches!(e, Event::StateReceived { epoch: 3, .. })));
    assert!(host.events.iter().any(|e| matches!(e, Event::Warning(w) if w.contains("tape"))));
    check_converged(host, guest);
}

#[test]
fn input_delay_changes_mid_game() {
    let mut sim = Sim::new(program_machine(Model::Spectrum48k), link(50, 10, 0.05, 0.0, 0.0, 45), link(50, 10, 0.05, 0.0, 0.0, 46), |_| {}, |_| {}, 2000, 21);
    while !(sim.host.done() && sim.guest.done()) {
        assert!(sim.ticks < 4000);
        match sim.host.session.frame() {
            500 => sim.host.session.set_input_delay(4),
            1000 => sim.host.session.set_input_delay(0),
            1500 => sim.host.session.set_input_delay(2),
            _ => {}
        }
        match sim.guest.session.frame() {
            700 => sim.guest.session.set_input_delay(1),
            1200 => sim.guest.session.set_input_delay(3),
            _ => {}
        }
        sim.tick();
    }
    report("input delay changed mid-game", &sim);
    let Sim { host, guest, .. } = &mut sim;
    check_converged(host, guest);
}

#[test]
fn lockstep_without_prediction() {
    // max_rollback 0: never predict, wait for every input (delay-based
    // netplay). Nothing is ever rolled back.
    let mut sim = Sim::new(
        program_machine(Model::Spectrum48k),
        link(30, 0, 0.0, 0.0, 0.0, 47),
        link(30, 0, 0.0, 0.0, 0.0, 48),
        |o| (o.max_rollback, o.input_delay) = (0, 4),
        |o| (o.max_rollback, o.input_delay) = (0, 4),
        1000,
        23,
    );
    sim.run_until_done(3000);
    report("lockstep, 30 ms, delay 4", &sim);
    let Sim { host, guest, .. } = &mut sim;
    assert_eq!(host.session.stats().rollbacks + guest.session.stats().rollbacks, 0);
    check_converged(host, guest);
}

#[test]
fn desync_is_detected_and_repaired() {
    let mut sim = Sim::new(
        program_machine(Model::Spectrum48k),
        link(30, 10, 0.05, 0.0, 0.0, 51),
        link(30, 10, 0.05, 0.0, 0.0, 52),
        |o| o.check_interval = 30,
        |_| {},
        200,
        11,
    );
    sim.run_until_done(1000);
    // Something outside the session changes the guest's machine (memory
    // the program does not touch), every frame for a while.
    sim.guest.target = (1, 400);
    sim.host.target = (1, 400);
    let mut found = None;
    for _ in 0..400 {
        if sim.guest.session.epoch() == 1 {
            sim.guest.machine.poke(0x7000, 0xAA);
        }
        sim.tick();
        if found.is_none() {
            found = sim.host.events.iter().chain(&sim.guest.events).find_map(|e| match e {
                Event::Desync { frame, .. } => Some(*frame),
                _ => None,
            });
        }
        if sim.guest.session.epoch() == 2 {
            break;
        }
    }
    let frame = found.expect("no desync reported");
    println!("desync injected from frame ~200, reported at frame {frame}");
    assert!((200..=300).contains(&frame), "{frame}");
    assert!(sim.host.desyncs() >= 1 && sim.guest.desyncs() >= 1);
    // The host resynced on its own (resync_on_desync): epoch 2, and from
    // there the machines agree again.
    sim.host.events.clear();
    sim.guest.events.clear();
    sim.host.target = (2, 500);
    sim.guest.target = (2, 500);
    sim.run_until_done(3000);
    let Sim { host, guest, .. } = &mut sim;
    check_converged(host, guest);
    assert_eq!(host.machine.peek(0x7000), 0);
}

#[test]
fn desync_without_auto_resync_is_only_reported() {
    let mut sim = Sim::new(
        program_machine(Model::Spectrum48k),
        link(0, 0, 0.0, 0.0, 0.0, 61),
        link(0, 0, 0.0, 0.0, 0.0, 62),
        |o| {
            o.check_interval = 10;
            o.resync_on_desync = false;
        },
        |_| {},
        100,
        13,
    );
    sim.run_until_done(1000);
    // On a perfect network nothing is ever rolled back, so one poke is
    // enough to make the guest's machine differ for good.
    sim.guest.machine.poke(0x7123, 0x55);
    sim.host.target = (1, 200);
    sim.guest.target = (1, 200);
    sim.run_until_done(1000);
    let first = |p: &Player| {
        p.events.iter().find_map(|e| match e {
            Event::Desync { frame, local, remote, .. } => Some((*frame, *local, *remote)),
            _ => None,
        })
    };
    let (hf, hl, hr) = first(&sim.host).expect("host saw no desync");
    let (gf, gl, gr) = first(&sim.guest).expect("guest saw no desync");
    // The poke lands in the state saved at the start of frame 100.
    assert_eq!(hf, 100);
    assert_eq!(gf, 100);
    assert_eq!((hl, hr), (gr, gl));
    assert_eq!(sim.host.session.epoch(), 1, "no resync expected");
    assert!(sim.host.session.stats().desyncs >= 1);
}

#[test]
fn disconnect_rejoin_and_timeouts() {
    let mut sim = Sim::new(program_machine(Model::Spectrum48k), link(20, 5, 0.0, 0.0, 0.0, 71), link(20, 5, 0.0, 0.0, 0.0, 72), |_| {}, |_| {}, 100, 15);
    sim.run_until_done(1000);

    // A second guest is turned away while the first is connected.
    let mut intruder = Session::join_with(Box::new(sim.net.endpoint(guest_addr(1))), host_addr(), opts(&sim.clock));
    let mut im = Machine::new(Model::Spectrum48k);
    let mut rejected = false;
    for _ in 0..20 {
        sim.tick();
        if intruder.poll(&mut im).contains(&Event::Disconnected { reason: DisconnectReason::Rejected(RejectReason::Busy) }) {
            rejected = true;
            break;
        }
    }
    assert!(rejected);
    assert_eq!(intruder.phase(), Phase::Closed);

    // A peer of another protocol version is told so.
    let mut raw = sim.net.endpoint(guest_addr(2));
    let mut hello = b"FeNP".to_vec();
    hello.extend_from_slice(&[PROTOCOL_VERSION + 1, 1, 9, 9, 9, 9]);
    raw.send_to(&hello, host_addr()).unwrap();
    for _ in 0..3 {
        sim.tick();
    }
    let mut buf = [0u8; 64];
    let (n, _) = raw.recv_from(&mut buf).unwrap().expect("no reply to an old-version hello");
    assert_eq!(&buf[..n], &[b'F', b'e', b'N', b'P', PROTOCOL_VERSION, 3, 9, 9, 9, 9, 1]);

    // The guest leaves politely: the host hears it at once and goes back
    // to listening, its game running on with the local input alone.
    sim.guest.session.disconnect();
    for _ in 0..10 {
        sim.tick();
    }
    assert!(sim.host.events.contains(&Event::Disconnected { reason: DisconnectReason::PeerLeft }), "{:?}", sim.host.events);
    assert_eq!(sim.host.session.phase(), Phase::Listening);
    assert_eq!(sim.host.session.advance_frame(&mut sim.host.machine, Input::NONE), Advance::Offline);

    // A new guest joins the same host: a fresh state, and they agree.
    let tg = Lossy::new(sim.net.endpoint(guest_addr(3)), link(20, 5, 0.0, 0.0, 0.0, 73), sim.clock.clone());
    sim.to_host = tg.stats_handle();
    let guest_link = tg.config_handle();
    let s = Session::join_with(Box::new(tg), host_addr(), opts(&sim.clock));
    sim.guest = Player::new(s, Machine::new(Model::Spectrum48k), 99, 300);
    sim.host.target = (2, 300);
    sim.guest.target = (2, 300);
    sim.run_until_done(2000);
    {
        let Sim { host, guest, .. } = &mut sim;
        check_converged(host, guest);
    }

    // The guest vanishes without a word (its link cut, then the session
    // dropped: its goodbye is lost): the host waits for it (stalls once
    // the rollback window is used up), reports the interruption after 1 s
    // and gives up after 5 s.
    guest_link.lock().unwrap().loss = 1.0;
    let nobody = Session::host_with(Box::new(sim.net.endpoint(guest_addr(9))), opts(&sim.clock));
    drop(std::mem::replace(&mut sim.guest, Player::new(nobody, Machine::new(Model::Spectrum48k), 0, 0)));
    sim.host.events.clear();
    sim.host.target = (2, u32::MAX);
    let mut interrupted_at = None;
    let mut gone_at = None;
    let stalls_before = sim.host.stalls[2];
    for t in 0..400 {
        sim.tick();
        let host = &sim.host;
        if interrupted_at.is_none() && host.events.iter().any(|e| matches!(e, Event::Interrupted { .. })) {
            interrupted_at = Some(t);
        }
        if host.events.contains(&Event::Disconnected { reason: DisconnectReason::Timeout }) {
            gone_at = Some(t);
            break;
        }
    }
    let waited = sim.host.stalls[2] - stalls_before;
    let host = &sim.host;
    let (i, g) = (interrupted_at.expect("no Interrupted"), gone_at.expect("no timeout"));
    println!("silent guest: interrupted after {} ms, dropped after {} ms, {waited} stalled frames", i * 20, g * 20);
    assert!((45..=55).contains(&i), "{i}");
    assert!((245..=255).contains(&g), "{g}");
    assert!(waited > 200);
    assert_eq!(host.session.phase(), Phase::Listening);

    // Joining a host that is not there times out too.
    let mut lonely = Session::join_with(Box::new(sim.net.endpoint(guest_addr(11))), "10.9.9.9:7777".parse().unwrap(), opts(&sim.clock));
    let mut m = Machine::new(Model::Spectrum48k);
    let mut timed_out = false;
    for _ in 0..600 {
        sim.ctl.advance(Duration::from_millis(20));
        assert!(!lonely.advance_frame(&mut m, Input::NONE).ran());
        if lonely.poll(&mut m).contains(&Event::Disconnected { reason: DisconnectReason::Timeout }) {
            timed_out = true;
            break;
        }
    }
    assert!(timed_out);
}

// ------------------------------------------------------------ real UDP

fn udp_pair(host_opts: Options, guest_opts: Options) -> (Session, Session) {
    let host = Session::host("127.0.0.1:0".parse().unwrap(), host_opts).unwrap();
    let addr = host.local_addr().unwrap();
    let guest = Session::join(addr, guest_opts).unwrap();
    (host, guest)
}

#[test]
fn udp_localhost_converges() {
    // One thread, as fast as it goes, no input delay: the host predicts
    // the guest's input of every frame and rolls back on each change.
    let o = || Options { keep_input_log: true, input_delay: 0, ..Default::default() };
    let (hs, gs) = udp_pair(o(), o());
    let mut host = Player::new(hs, program_machine(Model::Spectrum48k), 81, 3000);
    let mut guest = Player::new(gs, Machine::new(Model::Spectrum48k), 82, 3000);
    let t = Instant::now();
    while !(host.done() && guest.done()) {
        assert!(t.elapsed() < Duration::from_secs(60), "{:?} {:?}", host.session.stats(), guest.session.stats());
        host.step();
        guest.step();
    }
    println!("UDP localhost, unpaced: 3000 frames in {:?}", t.elapsed());
    for (who, p) in [("host", &host), ("guest", &guest)] {
        let s = p.session.stats();
        println!("  {who}: rollbacks {} resim {} max {} ping {:.2} ms stalls {:?}", s.rollbacks, s.rollback_frames, s.max_rollback, s.ping_ms.unwrap_or(0.0), p.stalls);
    }
    check_converged(&mut host, &mut guest);
    assert!(host.session.stats().rollbacks + guest.session.stats().rollbacks > 0);
}

#[test]
fn udp_two_threads_real_time_lossy() {
    // Two threads each running at 50 frames a second like two computers,
    // over real UDP sockets made bad by Lossy (35+-15 ms, 5% loss, 2%
    // duplicates, 3% reordered).
    const FRAMES: u32 = 750;
    let o = || Options { keep_input_log: true, ..Default::default() };
    let host_t = UdpTransport::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = host_t.local_addr().unwrap();
    let guest_t = UdpTransport::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let hs = Session::host_with(Box::new(Lossy::new(host_t, link(35, 15, 0.05, 0.02, 0.03, 91), Clock::System)), o());
    let gs = Session::join_with(Box::new(Lossy::new(guest_t, link(35, 15, 0.05, 0.02, 0.03, 92), Clock::System)), addr, o());
    let done = Arc::new(AtomicUsize::new(0));
    let run = |mut p: Player, done: Arc<AtomicUsize>| {
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut next = start;
            let mut counted = false;
            loop {
                p.step();
                if p.done() && !counted {
                    counted = true;
                    done.fetch_add(1, Ordering::SeqCst);
                }
                // Keep answering the peer until both are done.
                if done.load(Ordering::SeqCst) == 2 {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(60), "{:?}", p.session.stats());
                next += Duration::from_millis(20);
                if let Some(d) = next.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
            p.session.settle(&mut p.machine);
            p
        })
    };
    let h = run(Player::new(hs, program_machine(Model::Spectrum48k), 93, FRAMES), done.clone());
    let g = run(Player::new(gs, Machine::new(Model::Spectrum48k), 94, FRAMES), done);
    let (mut host, mut guest) = (h.join().unwrap(), g.join().unwrap());
    for (who, p) in [("host", &host), ("guest", &guest)] {
        let s = p.session.stats();
        println!(
            "UDP 2 threads 50 fps, 35+-15 ms 5% loss: {who}: rollbacks {} resim {} max {} ping {:.1} ms stalls wait {} sync {}",
            s.rollbacks,
            s.rollback_frames,
            s.max_rollback,
            s.ping_ms.unwrap_or(0.0),
            p.stalls[2],
            p.stalls[3]
        );
    }
    check_converged(&mut host, &mut guest);
    let ping = host.session.stats().ping_ms.unwrap();
    assert!((40.0..400.0).contains(&ping), "ping {ping}");
}
