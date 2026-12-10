//! `[kit] strip = true` and `;@ inline` (milestone M3): Kit projects can
//! leave out the routines nothing references, and compiled code pastes
//! tiny marked routines in. Builds with and without, prints the bytes
//! saved and the frame work, and checks the demos do the same either way.

use ferrite_games::Project;
use zx_pack::Manifest;

fn size(p: &Project, m: &Manifest) -> usize {
    let b = p.build(m).unwrap_or_else(|e| panic!("{e}"));
    b.build.image().iter().map(|(_, d)| d.len()).sum()
}

fn with_strip(m: &Manifest, on: bool) -> Manifest {
    let mut m = m.clone();
    let k = m.kit.as_mut().expect("a Kit project");
    k.config.retain(|(n, _, _)| !n.eq_ignore_ascii_case("strip"));
    k.config.push(("strip".into(), if on { "1" } else { "0" }.into(), 0));
    m
}

fn saved(name: &str, p: &Project, m: &Manifest) -> (usize, usize) {
    let (full, stripped) = (size(p, &with_strip(m, false)), size(p, &with_strip(m, true)));
    println!("kit strip: {name}: {full} bytes -> {stripped} bytes ({} saved)", full - stripped);
    (full, stripped)
}

#[test]
fn stripping_unused_kit_routines() {
    let c = ferrite_games::demo::project_c();
    let (a, b) = saved("demo-c", &c, &c.manifest().unwrap());
    assert!(b < a);
    let bas = ferrite_games::demo::project_bas();
    let (a, b) = saved("demo-bas", &bas, &bas.manifest().unwrap());
    assert!(b < a);
    // A C program calling one Kit routine.
    let mut tiny = ferrite_games::demo::project_c();
    tiny.generated.insert("main.c".into(), b"#include \"kit.h\"\nint main(void)\n{\n    kit_cls(0);\n    for (;;) {}\n}\n".to_vec());
    let mut m = tiny.manifest().unwrap();
    m.sources.clear();
    let kit = m.kit.as_mut().unwrap();
    kit.modules = Some(vec!["screen".into()]);
    kit.config.retain(|(name, _, _)| !name.to_ascii_lowercase().starts_with("spr_"));
    let (a, b) = saved("one routine (C)", &tiny, &m);
    assert!(b < a);
    // Asm-only projects are not stripped by default (build_path.rs checks
    // they stay byte-identical).
    let asm = ferrite_games::demo::project();
    let m = asm.manifest().unwrap();
    if m.kit.is_some() {
        assert_eq!(size(&asm, &m), size(&asm, &with_strip(&m, false)));
    }
}

fn screen_after(p: &Project, m: &Manifest, model: zx::Model, frames: usize) -> (Vec<u8>, usize) {
    let b = p.build(m).unwrap_or_else(|e| panic!("{e}"));
    // Kit routines pasted in: inline sites whose code is assembler (the
    // others are compiled functions inlined by the optimiser).
    let d = &b.build.debug;
    let pasted: Vec<&str> = (0..d.inline_sites.len())
        .filter(|&k| d.lines.iter().any(|r| r.inline == Some(k as u32) && d.files[r.file as usize].path.ends_with(".asm")))
        .map(|k| d.inline_sites[k].callee.as_str())
        .collect();
    let sites = pasted.len();
    let names = pasted;
    println!("kit inline: pasted in: {names:?}");
    let out = b.output;
    let tap = out.files.iter().find(|f| f.name.ends_with(".tap")).map(|f| (f.name.clone(), f.data.clone())).unwrap();
    let main = out.symbols.iter().find(|(s, _)| s == "_main").unwrap().1;
    let mut mc = zx::Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    mc.load_file(&tap.0, &tap.1).unwrap();
    mc.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    // `frames` main-loop iterations (each waits in frame_sync once), not
    // frames: the set-up may take a frame more or less either way.
    let sync = out.symbols.iter().find(|(s, _)| s == "frame_sync").unwrap().1;
    mc.set_breakpoints(&[sync]);
    let mut n = 0;
    for _ in 0..frames * 3 {
        if n == frames {
            break;
        }
        if mc.run_frame().breakpoint {
            n += 1;
        }
    }
    assert_eq!(n, frames, "frame_sync not reached once a frame");
    mc.set_breakpoints(&[]);
    ((0x4000..0x5B00).map(|a| mc.peek(a)).collect(), sites)
}

/// Pasting Kit routines in and leaving unused ones out change nothing the
/// demos do: the same screen after 300 main-loop iterations either way.
#[test]
fn demos_the_same_with_and_without() {
    for (name, p) in [("demo-c", ferrite_games::demo::project_c()), ("demo-bas", ferrite_games::demo::project_bas())] {
        let mut m = p.manifest().unwrap();
        let mut plain = m.clone();
        m.kit.as_mut().unwrap().config.push(("strip".into(), "true".into(), 0));
        for k in ["strip", "inline"] {
            plain.kit.as_mut().unwrap().config.push((k.into(), "false".into(), 0));
        }
        let (a, sites) = screen_after(&p, &m, zx::Model::Spectrum48k, 300);
        let (b, none) = screen_after(&p, &plain, zx::Model::Spectrum48k, 300);
        println!("kit inline: {name}: {sites} routine copies pasted in");
        assert_eq!(none, 0);
        assert!(a == b, "{name}: the screens differ");
    }
}

fn boot_at_main(p: &Project, m: &Manifest, model: zx::Model) -> (zx::Machine, zx_pack::BuildOutput) {
    let out = p.build(m).unwrap_or_else(|e| panic!("{e}")).output;
    let f = out.files.iter().find(|f| f.name.ends_with(".tap")).unwrap();
    let main = out.symbols.iter().find(|(s, _)| s == "_main").unwrap().1;
    let mut mc = zx::Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    mc.load_file(&f.name, &f.data).unwrap();
    mc.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    for _ in 0..50 {
        mc.run_frame();
    }
    (mc, out)
}

/// Mean T-states of frame work (from `db_flip` to the next `frame_sync`).
fn mean_work(mc: &mut zx::Machine, out: &zx_pack::BuildOutput, frames: usize) -> u32 {
    let sym = |n: &str| out.symbols.iter().find(|(s, _)| s == n).unwrap().1;
    let (top, after) = (sym("frame_sync"), sym("db_flip"));
    let frame_len = mc.model().frame_tstates() as u64;
    mc.set_breakpoints(&[top, after]);
    let (mut costs, mut start, mut n) = (Vec::new(), None, 0);
    while n < frames {
        if !mc.run_frame().breakpoint {
            n += 1;
            continue;
        }
        let now = mc.frame_count() * frame_len + mc.frame_tstate() as u64;
        if mc.cpu().pc == after {
            start = Some(now);
        } else if let Some(s) = start.take() {
            costs.push(now - s);
        }
    }
    mc.set_breakpoints(&[]);
    (costs.iter().sum::<u64>() / costs.len() as u64) as u32
}

/// Frame work of the C and BASIC demos with Kit routines pasted in and
/// without (`[kit] inline = false`).
#[test]
fn frame_work_with_and_without_inlining() {
    for (name, p) in [("demo-c", ferrite_games::demo::project_c()), ("demo-bas", ferrite_games::demo::project_bas())] {
        let m = p.manifest().unwrap();
        let mut off = m.clone();
        off.kit.as_mut().unwrap().config.push(("inline".into(), "0".into(), 0));
        for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
            let (mut a, oa) = boot_at_main(&p, &m, model);
            let (mut b, ob) = boot_at_main(&p, &off, model);
            let (on, off) = (mean_work(&mut a, &oa, 200), mean_work(&mut b, &ob, 200));
            println!("kit inline frame work: {name} {model:?}: inline {on} T, calls {off} T");
            assert!(on <= off + off / 100, "{name}: pasting in made the frame slower");
        }
    }
}
