//! Kit's bank module (games/kit/bank.asm):
//!
//! * `bk_dzx0` is zx-pack's own ZX0 decompressor (the loader's), the
//!   same bytes at the same address; it restores what zx-pack's
//!   compressor packed (text, a screen, random bytes, runs, the empty
//!   stream), returns the ends, and takes exactly the T-states zx-pack's
//!   cost model gives (flat memory);
//! * `bk_unzx0`, `bk_copy` and `bk_call` on the emulated 128K and +3:
//!   data from other banks, a routine in bank 6 that calls one in bank 7
//!   (nested: each returns into its own bank), and the bank at $C000 put
//!   back; on a 48K they work on the one RAM;
//! * the declared costs (flat memory, both paging paths).

use ferrite_games::kit_support::{self, Cpu, Map, TEST_DATA};
use zx::{Machine, Model};

const CODE: &str = "
start:  di
        ld sp,STACK_TOP
        call kit_init
main:   halt
        jr main
sled:   call 0
.wait:  jr .wait
";

fn build() -> z80_asm::Assembly {
    kit_support::assemble(&kit_support::program(Map::High, &["bank.asm"], CODE))
}

/// Test inputs: name, bytes.
fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let mut rng = kit_support::Rng(0xBA7C);
    let text = b"The Ferrite Game Kit pages its banks with interrupts on. ".repeat(40);
    let mut screen = vec![0u8; 6912];
    for (i, b) in screen.iter_mut().enumerate() {
        *b = if i < 6144 { [0x00, 0x18, 0x3C, 0x7E][(i / 256) % 4] ^ ((i % 7 == 0) as u8) } else { 0x47 };
    }
    vec![
        ("one byte", vec![0x42]),
        ("text", text),
        ("a screen", screen),
        ("random", (0..3000).map(|_| rng.u8()).collect()),
        ("runs", (0..4000).map(|i| (i / 300) as u8).collect()),
        ("short repeats", (0..2000).map(|i| [1u8, 2, 3, 1, 2, 4][i % 6]).collect()),
    ]
}

fn cost_of(name: &str) -> zxc_contract::Cost {
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/bank.asm")).unwrap();
    let d = zxc_contract::parse_source(&text);
    assert!(d.errors.is_empty(), "{:?}", d.errors);
    d.contracts.iter().find(|c| c.name == name).and_then(|c| c.cost.clone()).unwrap()
}

#[test]
fn bk_dzx0_is_zx_packs_decompressor() {
    let a = build();
    let mut c = Cpu::new(&a);
    let at = c.sym("bk_dzx0");
    let theirs = zx_pack::routines::dzx0(at);
    let ours: Vec<u8> = (0..theirs.len() as u16).map(|i| c.peek(at + i)).collect();
    assert_eq!(ours, theirs, "bk_dzx0's bytes are zx-pack's dzx0 at {at:04X}");
    let cost = cost_of("bk_dzx0");
    let (src, dst) = (TEST_DATA, 0xC000u16);
    let mut report = Vec::new();
    let mut bad = Vec::new();
    for (name, data) in samples() {
        let packed = zx_pack::zx0::compress(&data);
        assert!(src as usize + packed.len() <= 0xBE00, "{name}: {} bytes packed", packed.len());
        c.bus.mem[src as usize..src as usize + packed.len()].copy_from_slice(&packed);
        c.bus.mem[dst as usize..].fill(0xE5);
        c.cpu.hl = src;
        c.cpu.de = dst;
        let t = c.call(at);
        assert_eq!(&c.bus.mem[dst as usize..dst as usize + data.len()], &data[..], "{name}");
        assert_eq!(c.peek(dst + data.len() as u16), 0xE5, "{name}: wrote past the end");
        assert_eq!((c.cpu.hl, c.cpu.de), (src + packed.len() as u16, dst + data.len() as u16), "{name}: the ends");
        let model = zx_pack::routines::dzx0_tstates(&packed, false).unwrap();
        assert_eq!(t, model.tstates, "{name}: T-states against zx-pack's model");
        if !cost.holds(t, &|_| data.len() as u64) {
            bad.push(format!("{name}: {t} T for {} bytes against `{cost}`", data.len()));
        }
        report.push(format!("{name}: {} -> {} bytes, {t} T ({:.1} T/byte)", packed.len(), data.len(), t as f64 / data.len() as f64));
    }
    eprintln!("{}", report.join("\n"));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Flat memory: the costs of bk_unzx0, bk_copy and bk_call on the 48K
/// path (machine 0) and the paging one (machine 1; the OUTs go nowhere).
#[test]
fn declared_costs_hold() {
    let a = build();
    let mut bad = Vec::new();
    for machine in [0u8, 1] {
        let mut c = Cpu::new(&a);
        c.poke(c.sym("machine"), machine);
        c.poke(c.sym("bank_port"), 0x10);
        let (src, dst) = (0xC000u16, TEST_DATA);
        for (name, data) in samples().into_iter().filter(|(_, d)| d.len() <= 4096) {
            let packed = zx_pack::zx0::compress(&data);
            c.bus.mem[src as usize..src as usize + packed.len()].copy_from_slice(&packed);
            (c.cpu.af, c.cpu.hl, c.cpu.de) = (0x0300, src, dst);
            let t = c.call_sym("bk_unzx0");
            assert_eq!(&c.bus.mem[dst as usize..dst as usize + data.len()], &data[..], "{name}");
            assert_eq!((c.cpu.hl, c.cpu.de), (src + packed.len() as u16, dst + data.len() as u16), "{name}: the ends");
            assert_eq!(c.peek(c.sym("bank_port")), 0x10, "bank 0 again");
            if !cost_of("bk_unzx0").holds(t, &|_| data.len() as u64) {
                bad.push(format!("machine {machine}: bk_unzx0 {name}: {t} T"));
            }
        }
        for n in [1u16, 2, 100, 4096] {
            (c.cpu.af, c.cpu.hl, c.cpu.de, c.cpu.bc) = (0x0400, src, dst, n);
            let t = c.call_sym("bk_copy");
            assert_eq!(c.peek(c.sym("bank_port")), 0x10, "bank 0 again");
            if !cost_of("bk_copy").holds(t, &|_| n as u64) {
                bad.push(format!("machine {machine}: bk_copy {n}: {t} T"));
            }
        }
        // bk_call: a routine that returns at once (RET at $C000).
        c.poke(0xC000, 0xC9);
        (c.cpu.af, c.cpu.hl) = (0x0600, 0xC000);
        let t = c.call_sym("bk_call");
        assert_eq!(c.peek(c.sym("bank_port")), 0x10, "bank 0 again");
        eprintln!("machine {machine}: bk_call of a RET: {t} T");
        if let Some(k) = zxc_contract::parse_source(&std::fs::read_to_string(ferrite_games::games_dir().join("kit/bank.asm")).unwrap())
            .contracts
            .iter()
            .find(|c| c.name == "bk_call")
            .and_then(|c| c.cost.clone())
            && !k.holds(t, &|_| 1)
        {
            bad.push(format!("machine {machine}: bk_call: {t} T"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Call `routine` on the machine with the registers given, interrupts on;
/// run until it returns.
fn call(mc: &mut Machine, a: &z80_asm::Assembly, routine: &str, af: u16, hl: u16, de: u16, bc: u16) {
    let sled = a.symbol("sled").unwrap();
    let r = a.symbol(routine).unwrap();
    mc.poke(sled + 1, r as u8);
    mc.poke(sled + 2, (r >> 8) as u8);
    {
        let c = mc.cpu_mut();
        (c.pc, c.af, c.hl, c.de, c.bc, c.iff1, c.iff2, c.halted) = (sled, af, hl, de, bc, true, true, false);
    }
    kit_support::run_to(mc, sled + 3, 50);
}

/// The routine in bank 6 at $C000: reads its bank's marker, calls the
/// one in bank 7 at $C100 through bk_call, then reads its own marker
/// again (it is still running from bank 6) and returns.
fn banked_code(bk_call: u16, out: u16) -> (Vec<u8>, Vec<u8>) {
    let six = z80_asm::assemble(&format!(
        " org $C000\n ld a,($C0FF)\n ld ({out}),a\n ld a,7\n ld hl,$C100\n call {bk_call}\n ld a,($C0FF)\n ld ({}),a\n ret\n",
        out + 2
    ))
    .unwrap();
    let seven = z80_asm::assemble(&format!(" org $C100\n ld a,($C0FF)\n ld ({}),a\n ret\n", out + 1)).unwrap();
    (six.chunks[0].1.clone(), seven.chunks[0].1.clone())
}

#[test]
fn banks_on_the_128k_and_the_48k() {
    let a = build();
    let s = |n: &str| a.symbol(n).unwrap();
    let (src_data, packed) = {
        let d = samples().remove(2).1; // a screen
        let p = zx_pack::zx0::compress(&d);
        (d, p)
    };
    let mut report = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3, Model::Pentagon128] {
        let mut mc = kit_support::start_machine(&a, model, "main");
        let paged = model != Model::Spectrum48k;
        let out = TEST_DATA;
        let (six, seven) = banked_code(s("bk_call"), out);
        let put = |mc: &mut Machine, bank: u8, off: u16, bytes: &[u8]| {
            for (i, b) in bytes.iter().enumerate() {
                if paged {
                    mc.poke_ram_bank(bank, off + i as u16, *b);
                } else {
                    mc.poke(0xC000 + off + i as u16, *b);
                }
            }
        };
        // bk_unzx0: a packed screen in bank 3 (on a 48K at $C000).
        put(&mut mc, 3, 0x1000, &packed);
        call(&mut mc, &a, "bk_unzx0", 0x0300, 0xD000, 0x4000, 0);
        assert_eq!(&mc.ram_bank(5)[..6912], &src_data[..], "{model:?}: bk_unzx0");
        assert_eq!(mc.peek(s("bank_port")), 0x10, "{model:?}: bank 0 back");
        // bk_copy: 256 bytes from bank 4.
        let block: Vec<u8> = (0..=255).collect();
        put(&mut mc, 4, 0x0200, &block);
        call(&mut mc, &a, "bk_copy", 0x0400, 0xC200, TEST_DATA + 0x100, 256);
        let got: Vec<u8> = (0..256).map(|i| mc.peek(TEST_DATA + 0x100 + i)).collect();
        assert_eq!(got, block, "{model:?}: bk_copy");
        // bk_call, nested: bank 6's routine calls bank 7's.
        put(&mut mc, 6, 0, &six);
        put(&mut mc, 7, 0x100, &seven);
        if paged {
            mc.poke_ram_bank(6, 0xFF, 0x66);
            mc.poke_ram_bank(7, 0xFF, 0x77);
        }
        call(&mut mc, &a, "bk_call", 0x0600, 0xC000, 0, 0);
        let seen = [mc.peek(out), mc.peek(out + 1), mc.peek(out + 2)];
        if paged {
            assert_eq!(seen, [0x66, 0x77, 0x66], "{model:?}: bk_call: the banks each routine saw");
        } else {
            assert_eq!(seen[0], seen[1], "{model:?}: one RAM");
        }
        assert_eq!(mc.peek(s("bank_port")), 0x10, "{model:?}: bank 0 back");
        report.push(format!("{model:?}: bk_unzx0 (a screen, {} bytes packed), bk_copy, nested bk_call: right", packed.len()));
    }
    eprintln!("{}", report.join("\n"));
}
