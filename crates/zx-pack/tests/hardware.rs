//! The manifest's `models` and `best` and the TZX hardware block (0x33)
//! they write: every combination, the old `model`-only block kept byte for
//! byte, the .tap and the .wav untouched, and the keys' errors.

use std::path::{Path, PathBuf};

use zx_pack::{BuildError, BuildOutput, LoaderOptions, Machine, Manifest, TapeBuilder, Target, Turbo, build};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bounce")
}

/// The bounce sample's manifest with `extra` lines added after `model`.
fn manifest(extra: &str) -> Result<Manifest, BuildError> {
    let text = std::fs::read_to_string(dir().join("ferrite-game.toml")).unwrap();
    Manifest::parse(&text.replace("model    = \"48k\"\n", &format!("model    = \"48k\"\n{extra}\n")))
}

fn build_it(m: &Manifest) -> BuildOutput {
    let d = dir();
    build(m, &|p| std::fs::read(d.join(p))).unwrap_or_else(|e| panic!("{e}"))
}

/// The hardware block's entries (type, ID, info), read back by zx-tape.
fn hardware(tzx: &[u8]) -> Vec<(u8, u8, u8)> {
    let t = zx_tape::Tape::from_bytes(tzx, "t.tzx").unwrap();
    t.hardware().iter().map(|h| (h.hw_type, h.hw_id, h.info)).collect()
}

fn tzx_hardware(extra: &str) -> Vec<(u8, u8, u8)> {
    let m = manifest(extra).unwrap_or_else(|e| panic!("{extra}: {e}"));
    hardware(build_it(&m).file("bounce.tzx").unwrap())
}

/// TZX IDs and infos.
const K16: u8 = 0;
const K48: u8 = 1;
const K128: u8 = 3;
const PLUS2: u8 = 4;
const PLUS2A_3: u8 = 5;
const TC2048: u8 = 6;
const PENTAGON: u8 = 8;
const RUNS: u8 = 0;
const USES: u8 = 1;
const NO: u8 = 3;

fn hw(entries: &[(u8, u8)]) -> Vec<(u8, u8, u8)> {
    entries.iter().map(|&(id, info)| (0, id, info)).collect()
}

/// A `model`-only manifest writes the block it always did: the same
/// entries, in the same order, at the same place, and the whole tape is
/// the one a builder with only `target` writes.
#[test]
fn model_only_manifests_keep_the_old_block() {
    let m = manifest("").unwrap();
    assert!(m.models.is_empty() && m.best.is_none());
    let out = build_it(&m);
    let tzx = out.file("bounce.tzx").unwrap();
    assert_eq!(hardware(tzx), hw(&[(K48, RUNS), (K128, RUNS)]));
    // Header, archive info (0x32), then the block as before.
    let info_len = u16::from_le_bytes([tzx[11], tzx[12]]) as usize;
    let at = 10 + 3 + info_len;
    assert_eq!(&tzx[at..at + 8], &[0x33, 2, 0, 1, 0, 0, 3, 0]);

    let m = Manifest::parse("name = \"x\"\nsource = \"x.asm\"\nmodel = \"128k\"\n").unwrap();
    assert_eq!(m.machines(), vec![Machine::Spectrum128k]);
    let mut t = TapeBuilder::new("x");
    t.basic_loader(LoaderOptions { entry: Some(0x8000), ..Default::default() });
    t.code("code", 0x8000, &[0xC9; 64]);
    t.target(Target::Spectrum128k);
    let tzx = t.to_tzx(None);
    assert_eq!(hardware(&tzx), hw(&[(K128, USES), (K48, NO)]));
    assert!(tzx.windows(8).any(|w| w == [0x33, 2, 0, 3, 1, 0, 1, 3]));
    // No target, no machines: no block.
    let mut t = TapeBuilder::new("x");
    t.code("code", 0x8000, &[0xC9; 64]);
    assert!(hardware(&t.to_tzx(None)).is_empty());
}

/// Each combination of `models` and `best` (the sample loads code at
/// $8000 and a level at $C000: never a 16K program).
#[test]
fn hardware_block_for_each_combination() {
    // Glimmerwood's: both machines, best on the 128K.
    assert_eq!(
        tzx_hardware("models = [\"48k\", \"128k\"]\nbest = \"128k\""),
        hw(&[(K16, NO), (K48, RUNS), (K128, USES)])
    );
    // Both, no best: "runs" twice (the 16K certain not to).
    assert_eq!(tzx_hardware("models = [\"48k\", \"128k\"]"), hw(&[(K16, NO), (K48, RUNS), (K128, RUNS)]));
    // `best` alone: `model`'s machines (48K and 128K) plus best.
    assert_eq!(tzx_hardware("best = \"128k\""), hw(&[(K16, NO), (K48, RUNS), (K128, USES)]));
    // Best on the 48K: the 48K "uses its features".
    assert_eq!(tzx_hardware("models = [\"48k\", \"128k\"]\nbest = \"48k\""), hw(&[(K16, NO), (K48, USES), (K128, RUNS)]));
    // Only the 48K: nothing said about the 128K (not certain).
    assert_eq!(tzx_hardware("models = [\"48k\"]"), hw(&[(K16, NO), (K48, RUNS)]));
    // The 16K listed: it runs there (as the author says).
    assert_eq!(tzx_hardware("models = [\"16k\", \"48k\"]"), hw(&[(K16, RUNS), (K48, RUNS)]));
    // Other 128K machines, the +2A and +3 sharing one ID, the TC2048.
    assert_eq!(
        tzx_hardware("models = [\"48k\", \"+2\", \"plus2a\", \"plus3\", \"pentagon\", \"tc2048\"]\nbest = \"pentagon\""),
        hw(&[(K16, NO), (K48, RUNS), (PLUS2, RUNS), (PLUS2A_3, RUNS), (TC2048, RUNS), (PENTAGON, USES)])
    );
}

/// `model = "128k"` with `models`: the 48K "does not run".
#[test]
fn hardware_block_of_a_128k_program() {
    let text = std::fs::read_to_string(dir().join("ferrite-game.toml")).unwrap();
    let make = |extra: &str| {
        let t = text.replace("model    = \"48k\"\n", &format!("model    = \"128k\"\n{extra}\n"));
        let m = Manifest::parse(&t).unwrap_or_else(|e| panic!("{extra}: {e}"));
        hardware(build_it(&m).file("bounce.tzx").unwrap())
    };
    assert_eq!(make("models = [\"128k\", \"plus2\"]\nbest = \"128k\""), hw(&[(K48, NO), (K128, USES), (PLUS2, RUNS)]));
    assert_eq!(make("models = [\"pentagon\"]"), hw(&[(K48, NO), (PENTAGON, RUNS)]));
    assert_eq!(make("models = [\"plus2a\", \"plus3\"]"), hw(&[(K48, NO), (PLUS2A_3, RUNS)]));
    // Built for the 128K but runs on the 48K too (it says so).
    assert_eq!(make("models = [\"48k\", \"128k\"]"), hw(&[(K16, NO), (K48, RUNS), (K128, RUNS)]));
}

/// The 16K entry only when certain: code above 32767, the turbo loader
/// (always at $8000 or above) or `needs_48k`.
#[test]
fn sixteen_k_only_when_certain() {
    let small = |needs_48k: bool, turbo: Option<Turbo>| {
        let mut t = TapeBuilder::new("small");
        t.basic_loader(LoaderOptions { entry: Some(0x6000), needs_48k, ..Default::default() });
        t.code("code", 0x6000, &[0xC9; 256]);
        t.target(Target::Spectrum48k);
        t.machines(&[Machine::Spectrum48k, Machine::Spectrum128k], None);
        hardware(&t.to_tzx(turbo))
    };
    assert_eq!(small(false, None), hw(&[(K48, RUNS), (K128, RUNS)]));
    assert_eq!(small(true, None), hw(&[(K16, NO), (K48, RUNS), (K128, RUNS)]));
    assert_eq!(small(false, Some(Turbo::x2())), hw(&[(K16, NO), (K48, RUNS), (K128, RUNS)]));
}

/// The .tap has no hardware block: the same bytes whatever the keys say.
/// The .wav (the .tzx as audio) is the same too: the block makes no sound.
#[test]
fn tap_and_wav_do_not_change() {
    let with_wav = |extra: &str| {
        let mut m = manifest(extra).unwrap();
        m.formats.push(zx_pack::Format::Wav);
        m.wav.rate = 8_000;
        build_it(&m)
    };
    let plain = with_wav("");
    let best = with_wav("models = [\"48k\", \"128k\"]\nbest = \"128k\"");
    assert_eq!(plain.file("bounce.tap"), best.file("bounce.tap"));
    assert_eq!(plain.file("bounce.wav"), best.file("bounce.wav"));
    assert_ne!(plain.file("bounce.tzx"), best.file("bounce.tzx"));
    // Only the hardware block differs: 2 entries became 3.
    let (a, b) = (plain.file("bounce.tzx").unwrap(), best.file("bounce.tzx").unwrap());
    assert_eq!(b.len(), a.len() + 3);
}

/// The keys' errors name the line and say what is wrong.
#[test]
fn bad_keys_are_rejected() {
    let base = "name = \"g\"\nsource = \"g.asm\"\n";
    let err = |extra: &str| -> (usize, String) {
        match Manifest::parse(&format!("{base}{extra}")) {
            Err(BuildError::Manifest { line, message }) => (line, message),
            other => panic!("{extra}: expected an error, got {other:?}"),
        }
    };
    let (line, msg) = err("models = [\"48k\", \"256k\"]\n");
    assert_eq!(line, 3);
    assert!(msg.contains("unknown machine '256k' in models") && msg.contains("pentagon"), "{msg}");
    let (_, msg) = err("best = \"spectrum\"\n");
    assert!(msg.contains("unknown machine 'spectrum' in best"), "{msg}");
    let (line, msg) = err("models = [\"48k\"]\nbest = \"128k\"\n");
    assert_eq!(line, 4);
    assert!(msg.contains("best = \"128k\" is not one of the models"), "{msg}");
    let (_, msg) = err("models = []\n");
    assert!(msg.contains("models is empty"), "{msg}");
    let (_, msg) = err("models = \"48k\"\n");
    assert!(msg.contains("models must be an array"), "{msg}");
    let (_, msg) = err("models = [\"48k\", \"48\"]\n");
    assert!(msg.contains("lists 48k twice"), "{msg}");
    let (line, msg) = err("model = \"128k\"\nmodels = [\"48k\", \"16k\"]\n");
    assert_eq!(line, 4);
    assert!(msg.contains("lists no 128K machine"), "{msg}");
    let (_, msg) = err("models = [\"128k\"]\n");
    assert!(msg.contains("only 128K machines") && msg.contains("set model = \"128k\""), "{msg}");
    let (_, msg) = err("best = 128\nmodels = [\"48k\"]\n");
    assert!(msg.contains("not one of the models"), "{msg}");

    // Accepted spellings.
    let m = Manifest::parse(&format!("{base}models = [\"48\", \"+2A\", \"Pentagon\"]\nbest = 128\n")).unwrap_err();
    assert!(m.to_string().contains("not one of the models"), "{m}");
    let m = Manifest::parse(&format!("{base}models = [\"48\", \"+2A\", \"Pentagon\", \"128K\"]\nbest = 128\n")).unwrap();
    assert_eq!(m.models, vec![Machine::Spectrum48k, Machine::SpectrumPlus2A, Machine::Pentagon128, Machine::Spectrum128k]);
    assert_eq!(m.best, Some(Machine::Spectrum128k));
}

/// What a frontend switches a 48K to for a project's tape.
#[test]
fn better_on_128k() {
    let base = "name = \"g\"\nsource = \"g.asm\"\n";
    let better = |extra: &str| Manifest::parse(&format!("{base}{extra}")).unwrap().better_on_128k();
    assert_eq!(better(""), None, "model 48k: runs on the 48K");
    assert_eq!(better("models = [\"48k\", \"128k\"]"), None, "no best");
    assert_eq!(better("models = [\"48k\", \"128k\"]\nbest = \"128k\""), Some(Machine::Spectrum128k));
    assert_eq!(better("models = [\"48k\", \"pentagon\"]\nbest = \"pentagon\""), Some(Machine::Pentagon128));
    assert_eq!(better("models = [\"48k\", \"128k\"]\nbest = \"48k\""), None);
    assert_eq!(better("model = \"128k\""), Some(Machine::Spectrum128k), "a 128K program");
    assert_eq!(better("model = \"128k\"\nmodels = [\"pentagon\", \"plus2\"]"), Some(Machine::SpectrumPlus2), "+2 before Pentagon");
    assert_eq!(better("model = \"128k\"\nmodels = [\"48k\", \"128k\"]"), None, "runs on the 48K too");
}

/// `[hardware]` (U2): the AY, the joysticks (the first "uses", the others
/// "runs with") and the Kempston mouse follow the computers in the TZX
/// hardware block; TurboSound and ULAplus have no TZX entry; the .tap is
/// untouched; bad keys and names are errors at their line.
#[test]
fn hardware_section() {
    let base = manifest("").unwrap();
    let section = |body: &str| {
        let text = std::fs::read_to_string(dir().join("ferrite-game.toml")).unwrap();
        Manifest::parse(&format!("{text}\n[hardware]\n{body}\n"))
    };
    let m = section("ay = true\nturbosound = true\nulaplus = true\nmouse = true\njoystick = [\"kempston\", \"sinclair1\"]")
        .unwrap();
    assert!(m.hardware.ay && m.hardware.turbosound && m.hardware.ulaplus && m.hardware.mouse);
    assert_eq!(m.hardware.joystick, vec![zx_pack::Joystick::Kempston, zx_pack::Joystick::Sinclair1]);
    let out = build_it(&m);
    let entries = hardware(out.file("bounce.tzx").unwrap());
    let mut want = hw(&[(K48, RUNS), (K128, RUNS)]);
    want.extend([(3, 0, USES), (4, 0, USES), (4, 3, RUNS), (5, 1, USES)]);
    assert_eq!(entries, want);
    assert_eq!(out.file("bounce.tap"), build_it(&base).file("bounce.tap"), "the .tap has no hardware block");
    assert_eq!(
        m.hardware.describe(),
        vec![
            "AY sound",
            "TurboSound (a second AY: 6 voices)",
            "the ULAplus palette",
            "Kempston joystick (also Sinclair 1 (keys 6-0))",
            "the Kempston mouse"
        ]
    );
    // A single name is a list of one.
    assert_eq!(section("joystick = \"Fuller\"").unwrap().hardware.tzx_entries(), vec![(4, 4, USES)]);
    // beam_racing (S2.1: the studio's turbo-CPU warning) is not in the TZX.
    let b = section("beam_racing = true").unwrap();
    assert!(b.hardware.beam_racing && !m.hardware.beam_racing);
    assert!(b.hardware.tzx_entries().is_empty() && b.hardware.describe().is_empty());
    // Nothing set: the block of before.
    assert_eq!(tzx_hardware(""), hw(&[(K48, RUNS), (K128, RUNS)]));
    for (body, what) in [
        ("ay = 1", "true or false"),
        ("joystick = [\"atari\"]", "unknown joystick 'atari'"),
        ("joystick = [\"cursor\", \"CURSOR\"]", "twice"),
        ("speaker = true", "unknown [hardware] key 'speaker'"),
    ] {
        let e = section(body).unwrap_err().to_string();
        assert!(e.to_lowercase().contains(&what.to_lowercase()), "{body}: {e}");
    }
}
