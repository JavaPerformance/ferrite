//! Temporary diagnostics (removed when done): a timeline of a tape load
//! (PC, tape block, playing) and a disassembly where the program sits.
use zx::{Key, Machine, Model, Options};

fn model_of(s: &str) -> Model {
    Model::from_id(s).unwrap()
}

#[test]
#[ignore]
fn timeline() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("48k".into()));
    let traps = std::env::var("T").map_or(true, |v| v == "1");
    let frames: u32 = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(30000);
    let every: u32 = std::env::var("EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(250);
    // KEYAT=frame: SPACE held for 10 frames from that frame (repeatable, comma list).
    let keys: Vec<u32> = std::env::var("KEYAT").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_sound: false, tape_fast_load: traps, issue2: std::env::var_os("ISSUE2").is_some(), ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    let dis = std::env::var("DIS").ok().map(|r| {
        let (a, b) = r.split_once('-').unwrap();
        (u16::from_str_radix(a, 16).unwrap(), u16::from_str_radix(b, 16).unwrap())
    });
    let mut shown = false;
    for f in 0..frames {
        for &k in &keys {
            if f == k {
                m.key(Key::Space, true);
            }
            if f == k + 10 {
                m.key(Key::Space, false);
            }
        }
        m.run_frame();
        let c = m.cpu();
        if every > 0 && f % every == 0 {
            let t = m.tape_summary().unwrap();
            eprintln!("f{f} pc {:04X} sp {:04X} iff {} tape {}/{} {}", c.pc, c.sp, c.iff1 as u8, t.current, t.blocks, if t.playing { "play" } else { "stop" });
        }
        if let Ok(dir) = std::env::var("SCR")
            && every > 0
            && f % (every * 4) == 0
        {
            std::fs::write(format!("{dir}/f{f:06}.scr"), m.save_screen()).unwrap();
        }
        if let Some((a, b)) = dis
            && !shown
            && (a..=b).contains(&c.pc)
        {
            shown = true;
            eprintln!("f{f}: at {:04X}", c.pc);
            let mut x = a.saturating_sub(0x20);
            while x <= b.saturating_add(0x20) {
                let (s, n) = m.disassemble(x);
                eprintln!("DIS {x:04X} {s}");
                x = x.wrapping_add(n.max(1));
            }
        }
    }
}

/// PORTIN=from_frame:count: after `from_frame`, stop at each IN from an
/// even port and print the PC, the port and the value read (`count`
/// reads), with SPACE held from KEYDOWN (frame) on.
#[test]
#[ignore]
fn port_reads() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("48k".into()));
    let (from, count) = {
        let v = std::env::var("PORTIN").unwrap();
        let (a, b) = v.split_once(':').unwrap();
        (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap())
    };
    let keydown: u32 = std::env::var("KEYDOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(u32::MAX);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    let mut f = 0;
    while f < from {
        if f == keydown {
            m.key(Key::Space, true);
        }
        m.run_frame();
        f += 1;
    }
    if f >= keydown {
        m.key(Key::Space, true);
    }
    m.set_watchpoints(&[zx::Watchpoint::port(zx::WatchKind::In, 0x0000, 0x0001)]);
    let mut seen = std::collections::BTreeMap::new();
    let mut n = 0;
    while n < count {
        let st = m.run_frame();
        if st.breakpoint {
            if let Some(zx::StopReason::Watch { address, value, pc, .. }) = m.stop_reason() {
                *seen.entry((pc, address, value)).or_insert(0u32) += 1;
                n += 1;
            }
        }
    }
    for ((pc, port, value), k) in &seen {
        eprintln!("IN at {pc:04X} port {port:04X} = {value:02X} x{k}");
    }
    for (pc, ..) in seen.keys().take(1) {
        let mut x = pc.wrapping_sub(0x18);
        for _ in 0..24 {
            let (s, l) = m.disassemble(x);
            eprintln!("DIS {x:04X} {s}");
            x = x.wrapping_add(l.max(1));
        }
    }
}

/// SLTLIST=file: for each .slt in the list, run 8000 frames with keys
/// pressed now and then, stop at every ED FB found in memory at the start,
/// and print the level asked for and what happened after.
#[test]
#[ignore]
fn slt_requests() {
    let list = std::fs::read_to_string(std::env::var("SLTLIST").unwrap()).unwrap();
    let keys = [Key::Space, Key::Enter, Key::N0, Key::N1, Key::N5, Key::M, Key::P];
    for file in list.lines().filter(|l| !l.is_empty()) {
        let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_frame_skip(true);
        let info = m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
        let mut pcs = Vec::new();
        for a in 0x4000u32..0xFFFF {
            if m.peek(a as u16) == 0xED && m.peek(a as u16 + 1) == 0xFB {
                pcs.push(a as u16);
            }
        }
        m.set_breakpoints(&pcs);
        let mut hits = Vec::new();
        let mut last_hit = None;
        for f in 0..8000u32 {
            let k = keys[(f / 400) as usize % keys.len()];
            m.key(k, f % 400 < 8);
            if m.run_frame().breakpoint {
                let c = m.cpu();
                let level = c.a();
                let hl = c.hl;
                // Run the request, then look at the bytes written.
                m.step_instruction();
                let first: Vec<u8> = (0..4u16).map(|i| m.peek(hl.wrapping_add(i))).collect();
                if hits.len() < 6 {
                    hits.push(format!("f{f} level {level} -> {hl:04X} [{:02X?}]", first));
                }
                last_hit = Some(f);
            }
        }
        let c = m.cpu();
        eprintln!(
            "SLT {} | {} | requests: {} | end pc {:04X} sp {:04X} last request {:?}",
            &file[..file.len().min(60)],
            info.message.unwrap_or_default(),
            if hits.is_empty() { "none".to_string() } else { hits.join("; ") },
            c.pc,
            c.sp,
            last_hit
        );
    }
}

/// LD-BYTES calls and returns, and a stop at address 0 (a reset), with
/// the 6 words on the stack.
#[test]
#[ignore]
fn ldlog() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("48k".into()));
    let traps = std::env::var("T").map_or(true, |v| v == "1");
    let frames: u32 = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    let mode = std::env::var("MODE").ok().and_then(|v| zx::Tape128Mode::from_id(&v)).unwrap_or(zx::Tape128Mode::Auto);
    m.set_options(Options { tape_sound: false, tape_fast_load: traps, tape_128_mode: mode, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    m.set_breakpoints(&[0x0556, 0x053F, 0x0000]);
    for f in 0..frames {
        if m.run_frame().breakpoint {
            let c = m.cpu();
            let st: Vec<String> = (0..6u16).map(|i| format!("{:02X}{:02X}", m.peek(c.sp.wrapping_add(2 * i + 1)), m.peek(c.sp.wrapping_add(2 * i)))).collect();
            let t = m.tape_summary().unwrap();
            eprintln!(
                "f{f} pc {:04X} AF {:04X} DE {:04X} IX {:04X} SP {:04X} stack {} iff {} tape {}/{} {}",
                c.pc,
                c.af,
                c.de,
                c.ix,
                c.sp,
                st.join(" "),
                c.iff1 as u8,
                t.current,
                t.blocks,
                if t.playing { "play" } else { "stop" }
            );
            if c.pc == 0 && f > 10 {
                break;
            }
        }
    }
}

/// The last instructions before a jump to address 0 (a reset), with the
/// paging, after frame FROM.
#[test]
#[ignore]
fn reset_trace() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("128k".into()));
    let from: u32 = std::env::var("FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    let mode = std::env::var("MODE").ok().and_then(|v| zx::Tape128Mode::from_id(&v)).unwrap_or(zx::Tape128Mode::Auto);
    m.set_options(Options { tape_sound: false, tape_128_mode: mode, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    for _ in 0..from {
        m.run_frame();
    }
    m.set_trace(4000);
    let bps: Vec<u16> = std::env::var("BP").unwrap_or("0000".into()).split(',').map(|x| u16::from_str_radix(x, 16).unwrap()).collect();
    m.set_breakpoints(&bps);
    for _ in 0..2000 {
        if m.run_frame().breakpoint && !m.paging_description().starts_with("ROM 0") {
            break;
        }
    }
    eprintln!("stopped at {:04X}, paging {}", m.cpu().pc, m.paging_description());
    let tr = m.trace();
    for e in &tr[tr.len().saturating_sub(std::env::var("LAST").ok().and_then(|v| v.parse().ok()).unwrap_or(60))..] {
        let (s, _) = m.disassemble(e.pc);
        eprintln!("T {:04X} {:<20} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X} t {}", e.pc, s, e.af, e.bc, e.de, e.hl, e.sp, e.t);
    }
}

/// Writes to the 128K paging port ($7FFD decoding: A15 = 0, A1 = 0) after
/// frame FROM, with the instructions before each.
#[test]
#[ignore]
fn paging_writes() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("128k".into()));
    let from: u32 = std::env::var("FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    let mode = std::env::var("MODE").ok().and_then(|v| zx::Tape128Mode::from_id(&v)).unwrap_or(zx::Tape128Mode::Auto);
    m.set_options(Options { tape_sound: false, tape_128_mode: mode, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    for _ in 0..from {
        m.run_frame();
    }
    m.set_trace(200);
    m.set_watchpoints(&[zx::Watchpoint::port(zx::WatchKind::Out, 0x0000, 0x8002)]);
    let mut n = 0;
    for f in 0..3000 {
        if m.run_frame().breakpoint {
            if let Some(zx::StopReason::Watch { address, value, pc, .. }) = m.stop_reason()
                && pc >= std::env::var("MINPC").ok().and_then(|v| u16::from_str_radix(&v, 16).ok()).unwrap_or(0x5C00)
            {
                eprintln!("frame +{f}: OUT ({address:04X}),{value:02X} at {pc:04X}; {}", m.paging_description());
                let quiet = std::env::var_os("QUIET").is_some();
                eprintln!("  SP {:04X} IFF {} IM {:?} BANK_M {:02X}", m.cpu().sp, m.cpu().iff1 as u8, m.cpu().im, m.peek(0x5B5C));
                for e in m.trace().iter().rev().take(if quiet { 0 } else { 40 }).rev() {
                    let (s, _) = m.disassemble(e.pc);
                    eprintln!("  T {:04X} {:<20} AF {:04X} BC {:04X} HL {:04X} SP {:04X}", e.pc, s, e.af, e.bc, e.hl, e.sp);
                }
                if n == std::env::var("DISAT").ok().and_then(|v| v.parse().ok()).unwrap_or(0) && let Ok(r) = std::env::var("DIS") {
                    let (a, b) = r.split_once('-').unwrap();
                    let (mut x, b) = (u16::from_str_radix(a, 16).unwrap(), u16::from_str_radix(b, 16).unwrap());
                    while x <= b {
                        let (s, l) = m.disassemble(x);
                        eprintln!("DIS {x:04X} {s}");
                        x = x.wrapping_add(l.max(1));
                    }
                }
                n += 1;
                if let Ok(k) = std::env::var("FOLLOW")
                    && n >= std::env::var("MAXN").ok().and_then(|v| v.parse().ok()).unwrap_or(6)
                {
                    for _ in 0..k.parse::<u32>().unwrap() {
                        let c = m.cpu();
                        let (s, _) = m.disassemble(c.pc);
                        eprintln!("  F {:04X} {:<20} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X} | {}", c.pc, s, c.af, c.bc, c.de, c.hl, c.sp, &m.paging_description()[..30]);
                        m.step_instruction();
                    }
                }
                if n >= std::env::var("MAXN").ok().and_then(|v| v.parse().ok()).unwrap_or(6) {
                    break;
                }
            }
        }
    }
}

/// Step from frame FROM until the paging description contains WANT; print
/// the instructions before.
#[test]
#[ignore]
fn paging_change() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("128k".into()));
    let from: u32 = std::env::var("FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let want = std::env::var("WANT").unwrap();
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    for _ in 0..from {
        m.run_frame();
    }
    let mut ring = std::collections::VecDeque::new();
    for i in 0..40_000_000u64 {
        let c = m.cpu();
        let (s, _) = m.disassemble(c.pc);
        ring.push_back(format!("  T {:04X} {:<20} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X} | {}", c.pc, s, c.af, c.bc, c.de, c.hl, c.sp, &m.paging_description()[..28]));
        if ring.len() > 60 {
            ring.pop_front();
        }
        m.step_instruction();
        if m.paging_description().contains(&want) {
            eprintln!("after {i} steps: {}", m.paging_description());
            for l in &ring {
                eprintln!("{l}");
            }
            let after: u32 = std::env::var("AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            for _ in 0..after {
                let c = m.cpu();
                let (s, _) = m.disassemble(c.pc);
                eprintln!("  A {:04X} {:<20} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X} | {}", c.pc, s, c.af, c.bc, c.de, c.hl, c.sp, &m.paging_description()[..28]);
                m.step_instruction();
            }
            return;
        }
    }
    eprintln!("never: {}", m.paging_description());
}

/// Does the 128K ROM's start-up overwrite RAM banks? Fill every bank with
/// $55 at power-on, run to the menu and count the bytes still $55.
#[test]
#[ignore]
fn rom_clears_banks() {
    for model in [Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A] {
        let mut m = Machine::new(model);
        for b in 0..8u8 {
            for o in 0..0x4000u16 {
                m.poke_ram_bank(b, o, 0x55);
            }
        }
        for _ in 0..150 {
            m.run_frame();
        }
        let left: Vec<String> = (0..8u8).map(|b| {
            let r = m.ram_bank(b);
            format!("bank {b}: {} still $55, C000 byte {:02X}", r.iter().filter(|&&v| v == 0x55).count(), r[0])
        }).collect();
        eprintln!("{model:?}: {}", left.join("; "));
    }
}

/// Step from frame FROM until a HALT with interrupts off (at most UNTIL
/// frames); print the instructions before it and the paging.
#[test]
#[ignore]
fn until_di_halt() {
    let file = std::env::var("F").unwrap();
    let model = model_of(&std::env::var("M").unwrap_or("128k".into()));
    let from: u32 = std::env::var("FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let until: u64 = std::env::var("UNTIL").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    let mode = std::env::var("MODE").ok().and_then(|v| zx::Tape128Mode::from_id(&v)).unwrap_or(zx::Tape128Mode::Auto);
    m.set_options(Options { tape_sound: false, tape_128_mode: mode, ..Default::default() });
    m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
    for _ in 0..from {
        m.run_frame();
    }
    let mut ring = std::collections::VecDeque::new();
    let f0 = m.frame_count();
    while m.frame_count() - f0 < until {
        let c = m.cpu();
        if c.halted && !c.iff1 {
            eprintln!("DI+HALT at {:04X} frame {}: {}", c.pc, m.frame_count(), m.paging_description());
            for l in &ring {
                eprintln!("{l}");
            }
            return;
        }
        let (s, _) = m.disassemble(c.pc);
        ring.push_back(format!("  T {:04X} {:<20} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X} | {}", c.pc, s, c.af, c.bc, c.de, c.hl, c.sp, &m.paging_description()[..28]));
        if ring.len() > 50 {
            ring.pop_front();
        }
        m.step_instruction();
    }
    eprintln!("no DI+HALT; at {:04X}", m.cpu().pc);
}

/// Histogram of B at PC=AT (e.g. a loader's bit compare), per model.
#[test]
#[ignore]
fn reg_b_histogram() {
    let file = std::env::var("F").unwrap();
    let at = u16::from_str_radix(&std::env::var("AT").unwrap(), 16).unwrap();
    let frames: u32 = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    let data = std::fs::read(format!("/root/Downloads/Games/Games/{file}")).unwrap();
    for model in ["48k", "128k", "pentagon"] {
        let mut m = Machine::new(model_of(model));
        m.set_frame_skip(true);
        m.set_options(Options { tape_sound: false, ..Default::default() });
        m.load_file(file.rsplit('/').next().unwrap(), &data).unwrap();
        m.set_breakpoints(&[at]);
        let mut h = std::collections::BTreeMap::new();
        let mut calls = 0;
        while calls < frames * 4 {
            calls += 1;
            if m.run_frame().breakpoint {
                *h.entry(m.cpu().b()).or_insert(0u32) += 1;
            }
        }
        eprintln!("{model}: {:?}", h.iter().map(|(b, n)| format!("{b:02X}:{n}")).collect::<Vec<_>>().join(" "));
    }
}
