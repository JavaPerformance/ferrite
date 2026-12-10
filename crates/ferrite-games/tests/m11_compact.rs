//! M11 (compiler: compiled code size): measurements for compact code.
//! Development aids, ignored: `cargo test --release -p ferrite-games
//! --test m11_compact -- --ignored --nocapture` (M11_OUT=dir writes the
//! files there).

use ferrite_games::{glimmerwood2, saltglass};

fn out_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("M11_OUT").map(std::path::PathBuf::from)
}

/// The optimised IR and the build's assembler of Glimmerwood 2 and
/// Saltglass (`ZXC_DUMP_IR` for each build in turn).
#[test]
#[ignore]
fn m11_dump_ir() {
    let Some(d) = out_dir() else { return };
    std::fs::create_dir_all(&d).unwrap();
    for (name, p) in [("glimmerwood2", glimmerwood2::project()), ("saltglass", saltglass::project())] {
        let m = p.manifest().unwrap();
        let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(d.join(format!("{name}.ir")), b.build.ir()).unwrap();
        std::fs::write(d.join(format!("{name}.asm")), &b.build.asm).unwrap();
    }
}

/// T-states by compiled C function over a run, from `main`: the per-address
/// profile summed over each function's range (bank 1's `__b` copies at
/// $C000 as paged; Glimmerwood 2 keeps bank 1 paged in while its play
/// step runs).
fn by_function(b: &zxc::project::ProjectBuild, prof: &[u32]) -> Vec<(String, u16, u64)> {
    let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
    let mut syms: Vec<(u16, String)> = b.output.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(n, a)| (*a, n.clone())).collect();
    syms.sort();
    let mut out = Vec::new();
    let mut stubs = (0u16, 0u64);
    for w in syms.windows(2) {
        let base = w[0].1.strip_suffix("__b").unwrap_or(&w[0].1);
        if base.starts_with("__zxc_ol") && w[1].0 > w[0].0 {
            // (M11's stubs, all together)
            stubs.0 += w[1].0 - w[0].0;
            stubs.1 += (w[0].0..w[1].0).map(|a| prof[a as usize] as u64).sum::<u64>();
            continue;
        }
        if !funcs.contains(base) || w[1].0 <= w[0].0 || w[1].0 - w[0].0 > 4000 {
            continue;
        }
        let t: u64 = (w[0].0..w[1].0).map(|a| prof[a as usize] as u64).sum();
        out.push((w[0].1.clone(), w[1].0 - w[0].0, t));
    }
    if stubs.0 > 0 {
        out.push(("(compact stubs)".into(), stubs.0, stubs.1));
    }
    out.sort_by(|a, b| b.2.cmp(&a.2));
    out
}

fn profile_text(title: &str, v: &[(String, u16, u64)], frames: usize) -> String {
    let total: u64 = v.iter().map(|x| x.2).sum();
    let mut s = format!("== {title}: {frames} frames, C total {} T/frame ({total} T)\n", total / frames as u64);
    for (n, sz, t) in v {
        s += &format!("{:6} {:10} {:6.2}% {n} ({t} T)\n", sz, t / frames as u64, 100.0 * *t as f64 / total.max(1) as f64);
    }
    s
}

/// Where the C time goes over a whole session: Glimmerwood 2 (128K) from
/// `main` through the title into 3,000 frames of attract play; Saltglass
/// (48K) from `main` through the title into 3,000 frames of soak play.
/// Functions with (almost) no time are the cold ones.
#[test]
#[ignore]
fn m11_cold_profile() {
    use ferrite_games::front_end::{until_scene, FE_ATTRACT, FE_PLAY, FE_TITLE};
    let mut text = String::new();
    {
        let p = glimmerwood2::project();
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        let model = zx::Model::Spectrum128k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..6000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        g.m.set_profiling(true);
        g.m.reset_profile();
        let mut frames = 0;
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        while frames < 3000 {
            g.m.run_frame();
            frames += 1;
        }
        let prof = g.m.profile().unwrap().to_vec();
        text += &profile_text("Glimmerwood 2 (128K, title and attract)", &by_function(&b, &prof), frames);
    }
    {
        let p = saltglass::project();
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        let model = zx::Model::Spectrum48k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
        m.load_file("saltglass.tap", b.output.file("saltglass.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..4000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        g.m.set_profiling(true);
        g.m.reset_profile();
        assert!(until_scene(&mut g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
        g.run(3000);
        let prof = g.m.profile().unwrap().to_vec();
        text += &profile_text("Saltglass (48K, title and soak play)", &by_function(&b, &prof), 3000);
    }
    eprint!("{text}");
    if let Some(d) = out_dir() {
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cold_profile.txt"), text).unwrap();
    }
}

/// Bytes of compiled C (functions and M11's stubs) in a build: (in main
/// memory, in bank 1).
fn c_bytes(b: &zxc::project::ProjectBuild) -> (u32, u32, u32) {
    let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
    let (mut main, mut bank, mut stubs) = (0u32, 0u32, 0u32);
    for banked in [false, true] {
        let mut syms: Vec<(u16, String)> = b
            .output
            .symbols
            .iter()
            .filter(|(n, a)| !n.contains('.') && if banked { n.ends_with("__b") || n.starts_with("_level") || n == "__zxc_bank1_end" || (n.starts_with("__zxc_ol") && *a >= 0xC000) } else { *a < 0xC000 && *a >= 0x4000 })
            .map(|(n, a)| (*a, n.clone()))
            .collect();
        syms.sort();
        syms.dedup_by(|a, b| a.0 == b.0 && { b.1 = if b.1.starts_with('_') { b.1.clone() } else { a.1.clone() }; true });
        for w in syms.windows(2) {
            let n = &w[0].1;
            let size = (w[1].0 - w[0].0) as u32;
            if size >= 4000 {
                continue;
            }
            let is_stub = n.starts_with("__zxc_ol");
            let is_fn = funcs.contains(n) || n.strip_suffix("__b").is_some_and(|f| funcs.contains(f));
            if !(is_stub || is_fn) {
                continue;
            }
            if is_stub {
                stubs += size;
            }
            if banked {
                if n.ends_with("__b") || is_stub {
                    bank += size;
                }
            } else if !b.output.symbols.iter().any(|(s, _)| *s == format!("{n}__b")) {
                main += size;
            }
        }
    }
    (main, bank, stubs)
}

/// Glimmerwood 2's cold functions by the M11 profile (`m11_cold_profile`:
/// under 0.3 % of the C time over the title and 3,000 frames of attract
/// play), for `ZXC_COLD`.
pub const GW2_COLD: &str = "level_setup,hud_digits,enemy_spawn,score_add,intro_draw,hud_full,damp,start,pip_respawn,pip_die,title,main,flare_ring,solid_at,enemy_flared,dew_set,dew_remove,friction,idle_step";
/// Saltglass's, the same way (under 0.3 %).
pub const SALTGLASS_COLD: &str = "title,view_colours,add_score,next_wave,set_view,main,start,show_hint";

/// Sizes of Glimmerwood 2 (128K) and Saltglass with this process's
/// environment (run once with `ZXC_NEXT_EXTRA` unset, then `outline`,
/// then `outline-cold` with `ZXC_COLD`), and Glimmerwood 2's 48K gap
/// (glimmerwood2.rs `fit_48k`'s speed and size builds).
#[test]
#[ignore]
fn m11_sizes() {
    let label = format!("ZXC_NEXT_EXTRA={} ZXC_COLD={}", std::env::var("ZXC_NEXT_EXTRA").unwrap_or_default(), std::env::var("ZXC_COLD").unwrap_or_default());
    let mut text = format!("== {label}\n");
    for (name, p) in [("glimmerwood2", glimmerwood2::project()), ("saltglass", saltglass::project())] {
        let m = p.manifest().unwrap();
        let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
        let (main, bank, stubs) = c_bytes(&b);
        text += &format!("{name}: C main {main} + bank1 {bank} = {} bytes (stubs {stubs})\n", main + bank);
        if let Some(map) = &b.build.bank_map {
            text += &format!("{map}");
        }
    }
    // The 48K Glimmerwood 2 (as fit_48k builds it).
    let dir = ferrite_games::games_dir().join("glimmerwood2");
    let main_c = std::fs::read_to_string(dir.join("main.c")).unwrap().replace(" __bank(1)", "");
    let toml = std::fs::read_to_string(dir.join("ferrite-game.toml")).unwrap();
    for (name, opt) in [("speed", "opt = \"speed\""), ("size", "opt = \"size\"")] {
        let mut p = glimmerwood2::project();
        let levels = String::from_utf8(p.generated["gen/levels.h"].clone()).unwrap().replace(" __bank(1)", "");
        p.generated.insert("gen/levels.h".into(), levels.into_bytes());
        p.generated.insert("main.c".into(), main_c.clone().into_bytes());
        let text48 = toml
            .replace("model    = \"128k\"", "model    = \"48k\"")
            .replace("models   = [\"128k\"]", "models   = [\"48k\"]")
            .replace("best     = \"128k\"", "best     = \"48k\"")
            .replace("opt = \"speed\"", opt);
        let m = zx_pack::Manifest::parse(&text48).unwrap();
        match p.build(&m) {
            Ok(_) => text += &format!("48K {name}: fits\n"),
            Err(e) => {
                let e = e.to_string();
                text += &format!("48K {name}: {}\n", e.lines().find(|l| l.contains("past")).unwrap_or(&e));
            }
        }
    }
    eprint!("{text}");
    if let Some(d) = out_dir() {
        std::fs::create_dir_all(&d).unwrap();
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(d.join("sizes.txt")).unwrap().write_all(text.as_bytes()).unwrap();
    }
}

/// Stored profiles (`zxc profile` text, as `zxc run --profile-out` and the
/// studio write them) of the `m11_cold_profile` sessions, for
/// `ZXC_COMPACT_PROFILE` (compact code from a profile): M11_OUT/
/// glimmerwood2.profile (the 128K build: its line numbers serve the 48K
/// one too) and saltglass.profile.
#[test]
#[ignore]
fn m11_write_profiles() {
    use ferrite_games::front_end::{until_scene, FE_ATTRACT, FE_PLAY, FE_TITLE};
    let Some(d) = out_dir() else { return };
    std::fs::create_dir_all(&d).unwrap();
    let write = |name: &str, b: &zxc::project::ProjectBuild, prof: &[u32]| {
        let t: Vec<u64> = prof.iter().map(|&x| x as u64).collect();
        std::fs::write(d.join(format!("{name}.profile")), b.build.debug.compiler_profile(&t)).unwrap();
    };
    {
        let p = glimmerwood2::project();
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        let model = zx::Model::Spectrum128k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..6000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        g.m.set_profiling(true);
        g.m.reset_profile();
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        g.run(3000);
        write("glimmerwood2", &b, g.m.profile().unwrap());
    }
    {
        let p = saltglass::project();
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        let model = zx::Model::Spectrum48k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
        m.load_file("saltglass.tap", b.output.file("saltglass.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..4000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        g.m.set_profiling(true);
        g.m.reset_profile();
        assert!(until_scene(&mut g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
        g.run(3000);
        write("saltglass", &b, g.m.profile().unwrap());
    }
}
