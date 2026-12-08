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
