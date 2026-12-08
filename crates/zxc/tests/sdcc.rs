//! SDCC as an optional second oracle and scoreboard (dev-time only; never
//! a dependency): every corpus program SDCC compiles is run on the Z80
//! core, its result compared with the corpus expectation, and the
//! T-states of `main` (call to return, uncontended) and code sizes put
//! side by side with zxc's. Skipped cleanly when `sdcc --version` does not
//! list z80. Ignored by default (SDCC takes a minute or more for the
//! corpus): `cargo test -p zxc --test sdcc -- --ignored --nocapture`; the
//! table is also written to `target/.../tmp/sdcc/scoreboard.txt`.
//!
//! zxc's code (M12a): release and `-Os`, each split into the compiled C
//! and the runtime routines (the start-up, `__zxc_start`/`__zxc_exit`,
//! apart; data never counted). "zxc B" is C + runtime, as before.

mod common;

use std::process::Command;

use common::*;
use z80::{Bus, Z80};
use zxc::Profile;

struct Flat {
    mem: Vec<u8>,
    t: u64,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.t += 3;
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.t += 3;
        self.mem[a as usize] = v;
    }
    fn internal(&mut self, _a: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, _p: u16) -> u8 {
        self.t += 4;
        0xFF
    }
    fn output(&mut self, _p: u16, _v: u8) {
        self.t += 4;
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

/// Run from `pc` with `sp`; measure `main` from its entry to its return.
/// Returns (T-states in main, cpu after main returned).
fn measure(mem: Vec<u8>, pc: u16, sp: u16, main: u16) -> Option<(u64, Z80)> {
    let mut bus = Flat { mem, t: 0 };
    let mut cpu = Z80::new();
    cpu.pc = pc;
    cpu.sp = sp;
    cpu.iy = 0x5C3A;
    let mut start: Option<(u64, u16, u16)> = None;
    for _ in 0..50_000_000u64 {
        if start.is_none() && cpu.pc == main {
            let ret = bus.mem[cpu.sp as usize] as u16 | (bus.mem[cpu.sp as usize + 1] as u16) << 8;
            start = Some((bus.t, cpu.sp, ret));
        }
        if let Some((t0, sp0, ret)) = start
            && cpu.pc == ret
            && cpu.sp == sp0.wrapping_add(2)
        {
            return Some((bus.t - t0, cpu));
        }
        if cpu.halted {
            return None;
        }
        cpu.step(&mut bus);
    }
    None
}

const SDCC_TIMEOUT_S: u64 = 30;

fn sdcc_ok() -> bool {
    Command::new("sdcc").arg("--version").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("z80"))
}

struct Sdcc {
    result: u16,
    tstates: u64,
    code: u32,
}

fn run_sdcc(dir: &std::path::Path, name: &str, text: &str) -> Result<Sdcc, String> {
    let stem = name.trim_end_matches(".c");
    let src = dir.join(name);
    std::fs::write(&src, text).map_err(|e| e.to_string())?;
    // SDCC's plain char is unsigned, as zxc's default. Some programs take
    // SDCC minutes (large switches): bounded.
    let mut child = Command::new("sdcc")
        .current_dir(dir)
        .args(["-mz80", "--std-c99"])
        .arg(name)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if t0.elapsed().as_secs() >= SDCC_TIMEOUT_S {
            let _ = child.kill();
            let _ = child.wait();
            return Err("sdcc: timed out".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    if !status.success() {
        return Err("sdcc: failed".into());
    }
    let ihx = std::fs::read_to_string(dir.join(format!("{stem}.ihx"))).map_err(|e| e.to_string())?;
    let map = std::fs::read_to_string(dir.join(format!("{stem}.map"))).map_err(|e| e.to_string())?;
    let mut mem = vec![0u8; 65536];
    for l in ihx.lines() {
        let l = l.trim_start_matches(':');
        let b: Vec<u8> = (0..l.len() / 2).filter_map(|i| u8::from_str_radix(&l[2 * i..2 * i + 2], 16).ok()).collect();
        if b.len() < 5 || b[3] != 0 {
            continue;
        }
        let (n, a) = (b[0] as usize, (b[1] as usize) << 8 | b[2] as usize);
        mem[a..a + n].copy_from_slice(&b[4..4 + n]);
    }
    let sym = |s: &str| {
        map.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            let v = w.next()?;
            (w.next()? == s).then(|| u32::from_str_radix(v, 16).ok()).flatten()
        })
    };
    let main = sym("_main").ok_or("no _main")? as u16;
    let code = sym("l__CODE").unwrap_or(0);
    let (t, cpu) = measure(mem, 0, 0xFFFE, main).ok_or("sdcc program did not return")?;
    Ok(Sdcc { result: cpu.de, tstates: t, code })
}

/// zxc's code bytes: (compiled C, runtime routines, start-up).
#[derive(Clone, Copy, Default)]
struct Code {
    c: u32,
    rt: u32,
    start: u32,
}

impl Code {
    fn of(b: &zxc::Build) -> Code {
        let mut k = Code::default();
        for f in &b.debug.functions {
            let n: u32 = f.ranges.iter().map(|r| r.1 as u32).sum();
            if f.symbol == "__zxc_start" || f.symbol == "__zxc_exit" {
                k.start += n;
            } else if f.lang == zxc_debug::Lang::C {
                k.c += n;
            } else {
                k.rt += n;
            }
        }
        k
    }
}

fn run_zxc(b: &zxc::Build) -> Option<(u16, u64, u32)> {
    let mut mem = vec![0u8; 65536];
    for (a, bytes) in b.image() {
        mem[a as usize..a as usize + bytes.len()].copy_from_slice(&bytes);
    }
    // A return address for the start-up's RET.
    mem[0xFF00] = 0x00;
    mem[0xFF01] = 0x00;
    let main = b.symbol("_main")?;
    let (t, cpu) = measure(mem, b.entry, 0xFF00, main)?;
    // Code: compiled functions and the runtime (start-up and data excluded).
    let code: u32 = b
        .debug
        .functions
        .iter()
        .filter(|f| f.symbol != "__zxc_start" && f.symbol != "__zxc_exit")
        .map(|f| f.ranges.iter().map(|r| r.1 as u32).sum::<u32>())
        .sum();
    Some((cpu.hl, t, code))
}

#[test]
#[ignore]
fn sdcc_scoreboard() {
    if !sdcc_ok() {
        eprintln!("sdcc with z80 not installed: skipped");
        return;
    }
    let dir = scratch("sdcc");
    let mut rows = Vec::new();
    let mut disagree = Vec::new();
    let (mut sum_z, mut sum_s, mut n) = (0u64, 0u64, 0);
    let (mut size_z, mut size_s) = (0u64, 0u64);
    // (release, -Os): C, runtime, start-up
    let mut split = [Code::default(); 2];
    let mut skipped = 0;
    for c in corpus() {
        let Ok(s) = run_sdcc(&dir, &c.name, &c.text) else {
            skipped += 1;
            continue;
        };
        let Ok(b) = build(&c.name, &c.text, Profile::Release) else { continue };
        let Some((zr, zt, zc)) = run_zxc(&b) else { continue };
        let db = build(&c.name, &c.text, Profile::Debug).ok().and_then(|b| run_zxc(&b));
        let os = zxc::build_c(&[zxc::SourceFile::new(&c.name, &c.text)], &[], &|_, _| None, &zxc::Options { size: true, ..opts(Profile::Release) })
            .unwrap_or_else(|e| panic!("{}: -Os: {}", c.name, e.join("\n")));
        assert_eq!(run_zxc(&os).map(|x| x.0), Some(zr), "{}: zxc -Os result", c.name);
        let (kr, ko) = (Code::of(&b), Code::of(&os));
        for (t, k) in split.iter_mut().zip([kr, ko]) {
            t.c += k.c;
            t.rt += k.rt;
            t.start += k.start;
        }
        if c.expect.is_some_and(|e| e != s.result) {
            disagree.push(format!("{}: sdcc {} (expect {:?})", c.name, s.result, c.expect));
        }
        assert_eq!(Some(zr), c.expect.or(Some(zr)), "{}: zxc result", c.name);
        rows.push(format!(
            "{:<28} {:>10} {:>10} {:>10} {:>6.2} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6}",
            c.name,
            db.map_or(0, |x| x.1),
            zt,
            s.tstates,
            zt as f64 / s.tstates.max(1) as f64,
            zc,
            s.code,
            kr.c,
            ko.c,
            kr.rt,
            ko.rt
        ));
        sum_z += zt;
        sum_s += s.tstates;
        size_z += zc as u64;
        size_s += s.code as u64;
        n += 1;
    }
    let mut out = format!(
        "{:<28} {:>10} {:>10} {:>10} {:>6} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6}\n",
        "program", "zxc dbg T", "zxc rel T", "sdcc T", "ratio", "zxc B", "sdcc B", "C rel", "C -Os", "rt rel", "rt Os"
    );
    for r in &rows {
        out += r;
        out.push('\n');
    }
    out += &format!(
        "{n} programs (sdcc could not compile {skipped}): zxc release {sum_z} T, sdcc {sum_s} T (ratio {:.2}); code {size_z} B vs {size_s} B\n",
        sum_z as f64 / sum_s.max(1) as f64
    );
    for (name, k) in ["release", "-Os"].iter().zip(split) {
        out += &format!(
            "zxc {name}: compiled C {} B, runtime {} B, start-up {} B (C + runtime {} B)\n",
            k.c,
            k.rt,
            k.start,
            k.c + k.rt
        );
    }
    if !disagree.is_empty() {
        out += &format!("sdcc disagrees with the corpus expectation:\n{}\n", disagree.join("\n"));
    }
    std::fs::write(dir.join("scoreboard.txt"), &out).unwrap();
    println!("{out}");
    assert!(n >= 20, "too few programs compiled by both");
}
