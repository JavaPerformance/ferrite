//! The crash walk-back on constructed crashes (docs/studio/S8.md): each
//! program runs normally for a while, then crashes; the history records
//! it, the detector notices it, and the walk-back must name the right
//! source line, with no model anywhere.

use zx::{Machine, Model};
use zx_crash::{CauseKind, CodeMap, Detector, Report, SignKind, walk_back};
use zx_history::{History, Origin, Settings};
use zxc::{Build, Options, Profile, SourceFile};

const OVERRUN_C: &str = include_str!("fixtures/overrun.c");
const IMBALANCE_ASM: &str = include_str!("fixtures/imbalance.asm");
const PAGING_ASM: &str = include_str!("fixtures/paging.asm");

/// The 1-based line of `text` that contains `needle`.
fn line_of(text: &str, needle: &str) -> u32 {
    text.lines().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("no line with {needle}")) as u32 + 1
}

struct Rig {
    m: Machine,
    h: History,
    map: CodeMap,
    build: Build,
    files: Vec<(String, String)>,
}

impl Rig {
    fn new(model: Model, build: Build, files: Vec<(String, String)>, sp: Option<u16>) -> Rig {
        let mut m = Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        for _ in 0..if model == Model::Spectrum48k { 150 } else { 300 } {
            m.run_frame();
        }
        for (a, bytes) in build.image() {
            for (i, b) in bytes.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), *b);
            }
        }
        let mut map = CodeMap::from_debug(&build.debug);
        for (bank, a, bytes) in &build.assembly.banks {
            for (i, b) in bytes.iter().enumerate() {
                m.poke_ram_bank(*bank, a.wrapping_add(i as u16) & 0x3FFF, *b);
            }
            map.add_banked(*bank, *a, bytes.len() as u16);
        }
        // Called as RANDOMIZE USR does: the return goes to the ROM.
        let ret = m.cpu().pc;
        let s = sp.unwrap_or(m.cpu().sp).wrapping_sub(2);
        m.poke(s, ret as u8);
        m.poke(s.wrapping_add(1), (ret >> 8) as u8);
        let c = m.cpu_mut();
        c.sp = s;
        c.pc = build.entry;
        c.halted = false;
        c.iff1 = true;
        c.iff2 = true;
        let mut h = History::new(Settings::default());
        h.begin(&m, Origin::load("test", None));
        Rig { m, h, map, build, files }
    }

    /// Run until the detector notices something (or `max` frames).
    fn run(&mut self, max: u64) -> Option<(SignKind, u64)> {
        let mut det = Detector::new(self.m.model());
        for f in 0..max {
            self.h.before_frame(&mut self.m);
            while self.m.run_frame().breakpoint {}
            self.h.after_run(&self.m);
            if let Some(s) = det.check(&self.m, &self.map) {
                return Some((s.kind, f));
            }
        }
        let mut audio = Vec::new();
        self.m.take_audio(&mut audio);
        None
    }

    fn walk(&mut self, sign: SignKind) -> Report {
        let files = self.files.clone();
        let read = move |p: &str| files.iter().find(|(f, _)| f == p).map(|(_, t)| t.clone());
        let r = walk_back(&mut self.h, &mut self.m, &self.map, Some(&self.build.debug), sign, &read).expect("walk-back");
        eprintln!("{}", r.markdown());
        r
    }
}

fn c_build(profile: Profile) -> Build {
    zxc::build_c(&[SourceFile::new("overrun.c", OVERRUN_C)], &[], &|_, _| None, &Options { profile, ..Default::default() })
        .unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn asm_build(path: &str, text: &str) -> Build {
    zxc::build_asm(&[SourceFile::new(path, text)], &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

#[test]
fn a_c_array_overrun_into_the_return_address_is_traced_to_its_line() {
    let b = c_build(Profile::Debug);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![("overrun.c".into(), OVERRUN_C.into())], None);
    let (sign, frame) = r.run(400).expect("the crash is noticed");
    assert!(frame >= 119, "noticed at frame {frame}, before the bug runs");
    let pos = r.h.position();
    let rep = r.walk(sign);
    let want = line_of(OVERRUN_C, "enemies[i] = 0;");
    assert_eq!(rep.cause, CauseKind::ReturnAddressOverwritten, "{}", rep.summary);
    let c = rep.culprit.as_ref().expect("a line");
    assert_eq!((c.file.as_str(), c.line), ("overrun.c", want), "{}", rep.summary);
    assert_eq!(c.function.as_deref(), Some("spawn_wave"));
    let t = rep.transfer.as_ref().unwrap();
    assert_eq!(t.target, 0, "returned to $0000");
    let near = rep.near.as_ref().expect("the array the write was meant for");
    assert_eq!(near.name, "enemies");
    assert!(near.index.is_some_and(|(_, n)| n == 8), "{near:?}");
    assert!(rep.summary.contains("spawn_wave") && rep.summary.contains("enemies"), "{}", rep.summary);
    // Every piece of evidence has a moment, and the machine is back.
    assert!(rep.evidence.len() >= 3, "{:?}", rep.evidence);
    assert!(rep.evidence.iter().all(|e| e.frame <= rep.noticed_frame));
    assert_eq!(r.h.position(), pos);
}

#[test]
fn an_asm_stack_imbalance_is_traced_to_the_push() {
    let b = asm_build("imbalance.asm", IMBALANCE_ASM);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![("imbalance.asm".into(), IMBALANCE_ASM.into())], Some(0xBFF0));
    // Healthy for the first three seconds.
    let (sign, frame) = r.run(400).expect("the crash is noticed");
    assert!(frame >= 149, "noticed at frame {frame}");
    let rep = r.walk(sign);
    assert_eq!(rep.cause, CauseKind::StackImbalance, "{}", rep.summary);
    let c = rep.culprit.as_ref().expect("a line");
    assert_eq!((c.file.as_str(), c.line), ("imbalance.asm", line_of(IMBALANCE_ASM, "push hl")), "{}", rep.summary);
    let t = rep.transfer.as_ref().unwrap();
    assert_eq!(t.instruction, "RET");
    assert_eq!(t.source.as_ref().map(|s| s.line), Some(line_of(IMBALANCE_ASM, "        ret")));
    assert_eq!(t.target, 0x4800);
}

#[test]
fn a_bad_bank_paging_before_a_call_is_traced_to_the_bank_number() {
    let b = asm_build("paging.asm", PAGING_ASM);
    assert!(!b.assembly.banks.is_empty(), "the routine is in bank 1");
    let mut r = Rig::new(Model::Spectrum128k, b, vec![("paging.asm".into(), PAGING_ASM.into())], Some(0xBFF0));
    let (sign, frame) = r.run(600).expect("the crash is noticed");
    assert!(frame >= 249, "noticed at frame {frame}");
    let rep = r.walk(sign);
    assert_eq!(rep.cause, CauseKind::WrongBank, "{}", rep.summary);
    let c = rep.culprit.as_ref().expect("a line");
    assert_eq!((c.file.as_str(), c.line), ("paging.asm", line_of(PAGING_ASM, "ld a,3")), "{}", rep.summary);
    // The OUT that paged it is part of the evidence, and the call.
    let out = line_of(PAGING_ASM, "out (c),a");
    assert!(rep.evidence.iter().any(|e| e.source.as_ref().is_some_and(|s| s.line == out)), "{:?}", rep.evidence);
    let t = rep.transfer.as_ref().unwrap();
    assert_eq!(t.source.as_ref().map(|s| s.line), Some(line_of(PAGING_ASM, "call play_sound")));
    assert_eq!(t.bank, Some(3));
}

#[test]
fn a_healthy_program_gives_no_sign() {
    let b = asm_build("imbalance.asm", IMBALANCE_ASM);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![], Some(0xBFF0));
    assert_eq!(r.run(140), None);
    let b = asm_build("paging.asm", PAGING_ASM);
    let mut r = Rig::new(Model::Spectrum128k, b, vec![], Some(0xBFF0));
    assert_eq!(r.run(240), None);
}

const JUMP_TABLE_ASM: &str = include_str!("fixtures/jump_table.asm");
const STOP_ASM: &str = include_str!("fixtures/stop.asm");

#[test]
fn a_jp_hl_through_a_table_names_the_line_that_set_the_register() {
    let b = asm_build("jump_table.asm", JUMP_TABLE_ASM);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![("jump_table.asm".into(), JUMP_TABLE_ASM.into())], Some(0xBFF0));
    let (sign, _) = r.run(300).expect("the crash is noticed");
    let rep = r.walk(sign);
    assert_eq!(rep.cause, CauseKind::BadRegister, "{}", rep.summary);
    let t = rep.transfer.as_ref().unwrap();
    assert_eq!(t.instruction, "JP (HL)");
    // HL came from the table entry read past its end: EX DE,HL set it.
    let c = rep.culprit.as_ref().expect("a line");
    assert_eq!(c.line, line_of(JUMP_TABLE_ASM, "ex de,hl"), "{}", rep.summary);
}

#[test]
fn di_halt_in_the_program_is_named_where_it_stops() {
    let b = asm_build("stop.asm", STOP_ASM);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![("stop.asm".into(), STOP_ASM.into())], Some(0xBFF0));
    let (sign, frame) = r.run(300).expect("the stop is noticed");
    assert_eq!(sign, SignKind::DiHalt);
    assert!((99..=102).contains(&frame), "{frame}");
    let rep = r.walk(sign);
    assert_eq!(rep.cause, CauseKind::StoppedItself, "{}", rep.summary);
    assert_eq!(rep.culprit.as_ref().map(|c| c.line), Some(line_of(STOP_ASM, "        di") + 1), "{}", rep.summary);
}

#[test]
fn the_report_serialises_and_reads_for_a_model() {
    let b = asm_build("imbalance.asm", IMBALANCE_ASM);
    let mut r = Rig::new(Model::Spectrum48k, b, vec![("imbalance.asm".into(), IMBALANCE_ASM.into())], Some(0xBFF0));
    let (sign, _) = r.run(400).unwrap();
    let rep = r.walk(sign);
    let j = serde_json::to_value(&rep).unwrap();
    assert_eq!(j["cause"], "stack-imbalance");
    assert_eq!(j["culprit"]["line"], line_of(IMBALANCE_ASM, "push hl"));
    let t = rep.for_model();
    assert!(t.contains("culprit line: imbalance.asm:") && t.contains("evidence"), "{t}");
    // The same recording gives the same report.
    let again = r.walk(sign);
    assert_eq!(again, rep);
}

#[test]
fn a_jump_to_zero_is_a_reset_on_the_48k_and_the_128k() {
    const JP0: &str = "        org $8000\nstart:\n        ei\n        halt\n        halt\n        jp 0\n        end start\n";
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let b = asm_build("jp0.asm", JP0);
        let mut r = Rig::new(model, b, vec![("jp0.asm".into(), JP0.into())], Some(0xBFF0));
        let (sign, _) = r.run(200).expect("the reset is noticed");
        assert_eq!(sign, SignKind::Reset, "{model:?}");
        let rep = r.walk(sign);
        assert_eq!(rep.cause, CauseKind::BadTarget, "{}", rep.summary);
        assert_eq!(rep.culprit.as_ref().map(|c| c.line), Some(6), "{model:?}: {}", rep.summary);
    }
}

/// BASIC enters machine code through the ROM's `USR` routine: PUSH BC at
/// $34BA, RET at $34BB. Code entered so (a tape's boot code, not the
/// build's) that then jumps into the screen is a crash, and the walk-back
/// names that jump, never the ROM's RET as "a stack imbalance" (the false
/// "Why did it crash?" on a tape's start, docs/studio/S8.md "Known bug").
#[test]
fn the_rom_usr_entry_is_never_a_stack_imbalance() {
    let b = asm_build("imbalance.asm", IMBALANCE_ASM);
    let map = CodeMap::from_debug(&b.debug);
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    for _ in 0..150 {
        m.run_frame();
    }
    // A boot stub at $F000, outside the build: wait about 25 frames
    // (LD HL,0 · DEC HL · LD A,H · OR L · JR NZ), then JP $4800.
    let stub = [0x21, 0x00, 0x00, 0x2B, 0x7C, 0xB5, 0x20, 0xFB, 0xC3, 0x00, 0x48];
    for (i, x) in stub.iter().enumerate() {
        m.poke(0xF000 + i as u16, *x);
    }
    // JR $ in the screen: where it stays.
    m.poke(0x4800, 0x18);
    m.poke(0x4801, 0xFE);
    assert!(zx_crash::is_usr_ret(&m, zx_crash::USR_RET), "the 48K ROM's USR routine");
    // RANDOMIZE USR 61440 at its last two instructions: BC = the address.
    let ret = m.cpu().pc;
    let s = m.cpu().sp.wrapping_sub(2);
    m.poke(s, ret as u8);
    m.poke(s.wrapping_add(1), (ret >> 8) as u8);
    let c = m.cpu_mut();
    c.sp = s;
    c.bc = 0xF000;
    c.pc = 0x34BA;
    c.halted = false;
    let mut h = History::new(Settings::default());
    h.begin(&m, Origin::load("usr", None));
    let mut det = Detector::new(Model::Spectrum48k);
    let frame = |h: &mut History, m: &mut Machine| {
        h.before_frame(m);
        while m.run_frame().breakpoint {}
        h.after_run(m);
    };
    // Seen in the stub itself (the detector does not know who entered
    // it): the walk-back finds no bad jump, and never blames the ROM.
    frame(&mut h, &mut m);
    let sign = det.check(&m, &map).expect("the stub is not the build's code").kind;
    let rep = walk_back(&mut h, &mut m, &map, Some(&b.debug), sign, &|_| None).expect("walk-back");
    assert_ne!(rep.cause, CauseKind::StackImbalance, "{}", rep.summary);
    assert!(rep.transfer.as_ref().is_none_or(|t| t.pc != zx_crash::USR_RET), "{}", rep.summary);
    let end = h.end();
    h.seek(&mut m, end).unwrap();
    h.take_over(&m);
    // Then its jump into the screen: that jump is named.
    det.rearm();
    let mut sign = None;
    for _ in 0..200 {
        frame(&mut h, &mut m);
        if (0xF000..0xF00B).contains(&m.cpu().pc) {
            continue;
        }
        if let Some(s) = det.check(&m, &map) {
            sign = Some(s.kind);
            break;
        }
    }
    let mut audio = Vec::new();
    m.take_audio(&mut audio);
    let sign = sign.expect("the jump into the screen is noticed");
    let rep = walk_back(&mut h, &mut m, &map, Some(&b.debug), sign, &|_| None).expect("walk-back");
    let t = rep.transfer.as_ref().unwrap_or_else(|| panic!("{sign:?}: no transfer: {}", rep.markdown()));
    assert_ne!(rep.cause, CauseKind::StackImbalance, "{}", rep.summary);
    assert_ne!(t.pc, zx_crash::USR_RET, "{}", rep.summary);
    assert_eq!((t.pc, t.target), (0xF008, 0x4800), "{}", rep.summary);
}

/// Code the line table leaves out is still code: a `rept` block's copies
/// (the assembler lists one), and what a program writes into RAM as it
/// runs (the Game Kit's IM 2 vector `JP kit_isr`, its hooks' RET).
#[test]
fn rept_blocks_and_ram_hooks_are_code() {
    const REPT: &str = "        org $8000\nstart:\n        ld b,4\nfill:\n        rept 32\n        ld (hl),a\n        inc l\n        endr\n        djnz fill\n        ret\ntable:  db 1,2,3\n        end start\n";
    let b = asm_build("rept.asm", REPT);
    let map = CodeMap::from_debug(&b.debug);
    let end = 0x8000 + 2 + 64 + 3;
    for a in 0x8000..end {
        assert_eq!(map.is_code(a, None), Some(true), "${a:04X} (the rept block runs to ${end:04X})");
    }
    assert_eq!(map.is_code(0x9000, None), Some(false), "past the build");
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..150 {
        m.run_frame();
    }
    for (a, bytes) in b.image() {
        for (i, x) in bytes.iter().enumerate() {
            m.poke(a + i as u16, *x);
        }
    }
    let det = Detector::new(Model::Spectrum48k);
    let at = |m: &mut Machine, pc: u16, bytes: &[u8]| {
        for (i, x) in bytes.iter().enumerate() {
            m.poke(pc + i as u16, *x);
        }
        let c = m.cpu_mut();
        c.pc = pc;
        c.iff1 = true;
        c.halted = false;
        det.sign_of(m, &map)
    };
    assert_eq!(at(&mut m, 0xBFBF, &[0xC3, 0x00, 0x80]), None, "JP into the build's code: the IM 2 vector");
    assert_eq!(at(&mut m, 0xBB00, &[0xC9]), None, "RET: a hook");
    assert_eq!(at(&mut m, 0xBB10, &[0xC3, 0x00, 0x90]), Some(SignKind::NonCode), "JP to memory that is not code");
    assert_eq!(at(&mut m, 0xBB20, &[0x00, 0x00]), Some(SignKind::NonCode), "data");
    assert_eq!(at(&mut m, 0x4800, &[0xC9]), Some(SignKind::NonCode), "the screen is never code");
    let mut audio = Vec::new();
    m.take_audio(&mut audio);
}

/// The map can tell whether its build is the program in memory.
#[test]
fn the_map_knows_whether_its_build_is_in_memory() {
    let b = asm_build("imbalance.asm", IMBALANCE_ASM);
    let mut map = CodeMap::from_debug(&b.debug);
    let mut m = Machine::new(Model::Spectrum48k);
    assert_eq!(map.in_memory(&m), None, "no image to compare");
    map.expect_image(&b.image());
    assert!(map.has_image());
    assert_eq!(map.in_memory(&m), Some(false), "not loaded");
    for (a, bytes) in b.image() {
        for (i, x) in bytes.iter().enumerate() {
            m.poke(a + i as u16, *x);
        }
    }
    assert_eq!(map.in_memory(&m), Some(true), "loaded");
    // A byte patched by the program: still the build.
    let (a, _) = b.image()[0].clone();
    m.poke(a + 1, 0x55);
    assert_eq!(map.in_memory(&m), Some(true), "a byte patched");
    for (a, bytes) in b.image() {
        for i in 0..bytes.len() {
            m.poke(a + i as u16, 0xE5);
        }
    }
    assert_eq!(map.in_memory(&m), Some(false), "another program over it");
}
