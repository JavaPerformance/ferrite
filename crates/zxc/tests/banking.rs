//! 128K banking (M8): banked C and BASIC programs built as projects
//! (tapes with the 128K bank loader), loaded from .tap and .tzx on the
//! emulated 128K family and run; the placement rules and diagnostics.

use std::collections::HashMap;

use zx::{Machine, Model, Options as ZxOptions, Tape128Mode};
use zx_pack::Manifest;
use zxc::project::{ProjectBuild, build_project};

fn project(manifest: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    let m = Manifest::parse(manifest).map_err(|e| e.to_string())?;
    let files: HashMap<String, Vec<u8>> = files.iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect();
    let read = |p: &str| files.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string()));
    build_project(&m, &read).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

fn sym(b: &ProjectBuild, name: &str) -> u16 {
    b.build.symbol(name).unwrap_or_else(|| panic!("no symbol {name}"))
}

/// Load `file` of the build on `model` and run until `_done` is $A5;
/// the machine then.
fn play(b: &ProjectBuild, model: Model, file: &str, mode: Tape128Mode, max_frames: usize) -> Result<Machine, String> {
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(ZxOptions { tape_fast_load: true, tape_sound: false, tape_128_mode: mode, ..Default::default() });
    m.load_file(file, b.output.file(file).unwrap()).unwrap();
    let done = sym(b, "_done");
    for _ in 0..max_frames {
        m.run_frame();
        if m.peek(done) == 0xA5 {
            return Ok(m);
        }
    }
    Err(format!("{model:?} {file}: not done; PC {:04X}; {}", m.cpu().pc, m.paging_description()))
}

fn peek16(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

const SMALL_C: &str = r#"
unsigned result;
unsigned char done;
unsigned deep;

unsigned leaf4(unsigned x) __bank(4) { return x * 3 + 1; }
unsigned in4(unsigned x) __bank(4) { return leaf4(x) + 2; }
unsigned in3(unsigned x, unsigned char k) __bank(3) { return in4(x) ^ k; }
unsigned in1(unsigned x) __bank(1) { return in3(x, 7) + in4(x); }
/* Recursion across banks: down6 (bank 6) and down1b (bank 1) call each other. */
unsigned down1b(unsigned n) __bank(1);
unsigned down6(unsigned n) __bank(6) { if (n == 0) return 0; return down1b(n - 1) + 2; }
unsigned down1b(unsigned n) __bank(1) { if (n == 0) return 0; return down6(n - 1) + 1; }
unsigned helper(unsigned x) { return in3(x, 1) + 1; }       /* main memory calls bank 3 */
unsigned back(unsigned x) __bank(6) { return helper(x) * 2; } /* bank 6 calls main, which calls bank 3 */

unsigned char bm0, bm1;
int main(void) {
    unsigned s = 0;
    bm0 = *(volatile unsigned char *)0x5B5C;
    for (unsigned i = 0; i < 20; i++) s += in1(i) + back(i);
    deep = down6(40);
    bm1 = *(volatile unsigned char *)0x5B5C;
    result = s;
    done = 0xA5;
    return 0;
}
"#;

fn small_expect() -> (u16, u16) {
    let leaf4 = |x: u16| x.wrapping_mul(3).wrapping_add(1);
    let in4 = |x: u16| leaf4(x).wrapping_add(2);
    let in3 = |x: u16, k: u16| in4(x) ^ k;
    let in1 = |x: u16| in3(x, 7).wrapping_add(in4(x));
    let helper = |x: u16| in3(x, 1).wrapping_add(1);
    let back = |x: u16| helper(x).wrapping_mul(2);
    let mut s = 0u16;
    for i in 0..20 {
        s = s.wrapping_add(in1(i)).wrapping_add(back(i));
    }
    (s, 60)
}

const MANIFEST_C: &str = r#"
name = "banked"
source = "main.c"
model = "128k"
formats = ["tap", "tzx"]
"#;

#[test]
fn small_c_program_debug_profile() {
    let b = project(&format!("{MANIFEST_C}\n[compile]\nopt = \"debug\"\n"), &[("main.c", SMALL_C)]).unwrap();
    assert!(b.build.bank_map.is_some() && !b.build.fdbg().is_empty());
    let (want, deep) = small_expect();
    let m = play(&b, Model::Spectrum128k, "banked.tap", Tape128Mode::Auto, 3000).unwrap();
    assert_eq!((peek16(&m, sym(&b, "_result")), peek16(&m, sym(&b, "_deep"))), (want, deep));
}

#[test]
fn small_c_program_calls_across_banks() {
    let b = project(MANIFEST_C, &[("main.c", SMALL_C)]).unwrap();
    let map = b.build.bank_map.as_ref().expect("a bank map");
    eprintln!("{map}");
    assert_eq!(map.banks.iter().map(|x| x.bank).collect::<Vec<_>>(), [1, 3, 4, 6]);
    let (want, deep) = small_expect();
    for (model, file, mode) in [
        (Model::Spectrum128k, "banked.tap", Tape128Mode::Auto),
        (Model::Spectrum128k, "banked.tzx", Tape128Mode::Auto),
        (Model::Spectrum128k, "banked.tap", Tape128Mode::Basic128),
        (Model::SpectrumPlus2A, "banked.tap", Tape128Mode::Auto),
        (Model::SpectrumPlus3, "banked.tzx", Tape128Mode::Usr0),
    ] {
        let m = play(&b, model, file, mode, 3000).unwrap_or_else(|e| panic!("{e}\n{}", b.build.asm));
        assert_eq!(peek16(&m, sym(&b, "_result")), want, "{model:?} {file} {mode:?}");
        assert_eq!(peek16(&m, sym(&b, "_deep")), deep, "{model:?} {file} {mode:?}: recursion across banks");
        // The 128K ROM's shadow of $7FFD agrees with the hardware while the
        // program runs (bank 0, ROM 1), at main's start and end. (48 BASIC
        // clears its printer buffer, BANKM included, after the program.)
        assert_eq!((m.peek(sym(&b, "_bm0")), m.peek(sym(&b, "_bm1"))), (0x10, 0x10), "{model:?} {file} {mode:?}: BANKM");
    }
}

/// A generated C program of `n` functions, each a few hundred bytes of
/// 16-bit arithmetic, calling others (`d` levels down): `main` adds up
/// every function's value into `_result` and sets `_done`.
fn big_c(n: usize, seed: u32) -> String {
    let mut r = seed;
    let mut rnd = move |k: u32| {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r % k
    };
    let mut s = String::from("unsigned result;\nunsigned char done;\nunsigned table[16];\n");
    for i in 0..n {
        s += &format!("unsigned f{i}(unsigned x, unsigned char d);\n");
    }
    for i in 0..n {
        s += &format!("unsigned f{i}(unsigned x, unsigned char d) {{\n    unsigned a = x + {}, b = x ^ {};\n", rnd(60000), rnd(60000));
        for _ in 0..28 {
            let k = rnd(250) + 1;
            s += &match rnd(9) {
                0 => format!("    a = a * {} + b;\n", rnd(13) + 2),
                1 => format!("    b ^= a >> {};\n", rnd(7) + 1),
                2 => format!("    if (a & {k}) b += {}; else b -= a;\n", rnd(1000)),
                3 => format!("    a += table[(b + {k}) & 15];\n"),
                4 => format!("    table[a & 15] = b + {k};\n"),
                5 => format!("    b = (b << {}) | (b >> {});\n", rnd(4) + 1, rnd(4) + 9),
                6 => format!("    a -= b & {};\n", rnd(4000)),
                7 => format!("    for (unsigned char j = 0; j < {}; j++) a += b ^ j;\n", rnd(4) + 1),
                _ => format!("    b += a / {};\n", rnd(9) + 2),
            };
        }
        let callee = (i * 7 + 3 + rnd(n as u32) as usize) % n;
        s += &format!("    if (d) a += f{callee}(b, d - 1);\n    return a ^ b;\n}}\n");
    }
    s += "int main(void) {\n    unsigned s = 0;\n";
    s += &format!("    for (unsigned i = 0; i < {n}; i++) {{\n        unsigned v;\n        switch (i) {{\n");
    for i in 0..n {
        s += &format!("        case {i}: v = f{i}(i * 31, 2); break;\n");
    }
    s += "        default: v = 0;\n        }\n        s = s * 3 + v;\n    }\n    result = s;\n    done = 0xA5;\n    return 0;\n}\n";
    s
}

/// The IR interpreter's `_result` for a build (the oracle: it knows
/// nothing of banks).
fn interp_result(b: &ProjectBuild) -> u16 {
    let (_, it) = zxc_ir::interp::run(&b.build.module, "main", &[]).unwrap();
    let r = it.global_bytes("result").unwrap();
    r[0] as u16 | (r[1] as u16) << 8
}

#[test]
fn big_c_program_placed_automatically() {
    let src = big_c(75, 12345);
    let manifest = format!("{MANIFEST_C}\n[compile]\nbanks = \"auto\"\n");
    let t0 = std::time::Instant::now();
    let b = project(&manifest, &[("main.c", &src)]).unwrap();
    let took = t0.elapsed();
    let map = b.build.bank_map.as_ref().expect("banked");
    let code: usize = b.build.backend.code.iter().map(|l| match &l.item {
        zxc_z80::Item::Inst(i) => i.cost().bytes as usize,
        _ => 0,
    }).sum();
    eprintln!("{} lines of C, {code} bytes of compiled code, built in {took:?}\n{map}", src.lines().count());
    assert!(code > 40 * 1024, "only {code} bytes of code");
    let banked: u32 = map.banks.iter().map(|x| x.used).sum();
    assert!(banked > 24 * 1024 && map.banks.len() >= 2, "{map}");
    let want = interp_result(&b);
    for (model, file) in [(Model::Spectrum128k, "banked.tap"), (Model::Spectrum128k, "banked.tzx"), (Model::SpectrumPlus3, "banked.tap")] {
        let m = play(&b, model, file, Tape128Mode::Auto, 6000).unwrap();
        assert_eq!(peek16(&m, sym(&b, "_result")), want, "{model:?} {file}");
    }
}

/// The BASIC version: `n` FUNCTIONs, function `i` calling only higher
/// ones (defined first: BASIC sees them before their use); groups of
/// functions placed by `#pragma zxc_bank` (`banks[i]`: `None` = main).
fn big_bas(n: usize, seed: u32, bank_of: &dyn Fn(usize) -> Option<u8>) -> String {
    let mut r = seed;
    let mut rnd = move |k: u32| {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r % k
    };
    let mut s = String::from("DIM result AS UInteger\nDIM done AS UByte\nDIM tbl(15) AS UInteger\n");
    let mut cur: Option<u8> = None;
    for i in (0..n).rev() {
        let b = bank_of(i);
        if b != cur || i == n - 1 {
            s += &match b {
                Some(b) => format!("#pragma zxc_bank = {b}\n"),
                None => "#pragma zxc_bank = main\n".into(),
            };
            cur = b;
        }
        s += &format!("FUNCTION f{i}(x AS UInteger, d AS UByte) AS UInteger\n    DIM a AS UInteger = x + {}\n    DIM b AS UInteger = x bXOR {}\n    DIM j AS UByte\n", rnd(60000), rnd(60000));
        for _ in 0..26 {
            let k = rnd(250) + 1;
            s += &match rnd(8) {
                0 => format!("    a = a * {} + b\n", rnd(13) + 2),
                1 => format!("    b = b bXOR (a >> {})\n", rnd(7) + 1),
                2 => format!("    IF (a bAND {k}) <> 0 THEN\n        b = b + {}\n    ELSE\n        b = b - a\n    END IF\n", rnd(1000)),
                3 => format!("    a = a + tbl((b + {k}) bAND 15)\n"),
                4 => format!("    tbl(a bAND 15) = b + {k}\n"),
                5 => format!("    b = (b << {}) bOR (b >> {})\n", rnd(4) + 1, rnd(4) + 9),
                6 => format!("    a = a - (b bAND {})\n", rnd(4000)),
                _ => format!("    FOR j = 0 TO {}\n        a = a + (b bXOR j)\n    NEXT j\n", rnd(3)),
            };
        }
        if i + 1 < n {
            let callee = i + 1 + rnd((n - i - 1) as u32) as usize;
            s += &format!("    IF d > 0 THEN a = a + f{callee}(b, d - 1)\n");
        }
        s += "    RETURN a bXOR b\nEND FUNCTION\n\n";
    }
    s += "#pragma zxc_bank = main\nDIM s AS UInteger = 0\n";
    for i in 0..n {
        s += &format!("s = s * 3 + f{i}({}, 2)\n", i * 31);
    }
    s += "result = s\ndone = 165\n";
    s
}

const MANIFEST_BAS: &str = r#"
name = "banked"
source = "main.bas"
model = "128k"
formats = ["tap", "tzx"]
"#;

#[test]
fn big_basic_program_placed_by_pragmas() {
    let n = 75;
    let bank_of = |i: usize| match i {
        0..=14 => None,
        15..=29 => Some(1),
        30..=44 => Some(3),
        45..=59 => Some(4),
        _ => Some(6),
    };
    let src = big_bas(n, 777, &bank_of);
    let t0 = std::time::Instant::now();
    let b = project(MANIFEST_BAS, &[("main.bas", &src)]).unwrap();
    let took = t0.elapsed();
    let map = b.build.bank_map.as_ref().expect("banked");
    let code: usize = b.build.backend.code.iter().map(|l| match &l.item {
        zxc_z80::Item::Inst(i) => i.cost().bytes as usize,
        _ => 0,
    }).sum();
    eprintln!("{} lines of BASIC, {code} bytes of compiled code, built in {took:?}\n{map}", src.lines().count());
    assert!(code > 40 * 1024, "only {code} bytes of code");
    assert_eq!(map.banks.iter().map(|x| x.bank).collect::<Vec<_>>(), [1, 3, 4, 6]);
    for f in &b.build.module.functions {
        if let Some(k) = f.name.strip_prefix('f').and_then(|k| k.parse::<usize>().ok()) {
            let placed = map.banks.iter().find(|x| x.functions.iter().any(|(n, _)| *n == f.name)).map(|x| x.bank);
            assert_eq!(placed, bank_of(k), "{}", f.name);
        }
    }
    let want = interp_result(&b);
    for (model, file) in [(Model::Spectrum128k, "banked.tap"), (Model::SpectrumPlus2A, "banked.tzx")] {
        let m = play(&b, model, file, Tape128Mode::Auto, 6000).unwrap();
        assert_eq!(peek16(&m, sym(&b, "_result")), want, "{model:?} {file}");
    }
}

/// An IM 2 handler that pages bank 7 in and out the 128K ROM's way
/// (BANKM first, then the port; back from the saved BANKM), counting
/// where the interrupts came: in the stubs and trampolines, in banked
/// code.
const ISR_ASM: &str = "
; isr_on: IM 2 with the handler below; isr_off: back to IM 1.
;@ isr_on()
;@   clobbers AF BC DE HL
;@ isr_off()
;@   clobbers AF
isr_on: di
        ld hl,$BD00
        ld de,$BD01
        ld bc,256
        ld (hl),$BC
        ldir
        ld a,$C3
        ld ($BCBC),a
        ld hl,isr
        ld ($BCBD),hl
        ld a,$BD
        ld i,a
        im 2
        ei
        ret
isr_off:
        di
        ld a,$3F
        ld i,a
        im 1
        ei
        ret
isr:    push af
        push hl
        push bc
        push de
        ld hl,8
        add hl,sp
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a                  ; the interrupted PC
        ld a,h
        cp $C0
        jr c,.main
        ld bc,(isr_inbank)
        inc bc
        ld (isr_inbank),bc
        jr .page
.main:  ld de,_twist            ; the first stub
        or a
        sbc hl,de
        jr c,.page
        add hl,de
        ld de,__zxc_bstart      ; the end of the trampolines
        or a
        sbc hl,de
        jr nc,.page
        ld bc,(isr_far)
        inc bc
        ld (isr_far),bc
.page:  ld a,($5B5C)
        push af
        and $F8
        or 7
        ld ($5B5C),a            ; BANKM first
        ld bc,$7FFD
        out (c),a
        ld a,($C000)
        ld (isr_seen),a
        pop af
        ld ($5B5C),a
        out (c),a               ; back as BANKM said
        ld hl,(isr_count)
        inc hl
        ld (isr_count),hl
        pop de
        pop bc
        pop hl
        pop af
        ei
        reti
isr_count:  dw 0
isr_far:    dw 0
isr_inbank: dw 0
isr_seen:   db 0
";

const ISR_C: &str = r#"
void isr_on(void) __contract("isr_on() clobbers AF BC DE HL");
void isr_off(void) __contract("isr_off() clobbers AF");
unsigned result;
unsigned char done;
volatile unsigned char pad;
unsigned twist(unsigned x) __bank(3) { return (x << 1) ^ (x >> 3) ^ 0x5A5A; }
unsigned mix(unsigned x, unsigned y) __bank(4) { return twist(x) + y; }
unsigned char flag(unsigned x) __bank(6) { return (x & 0x40) != 0; }
int main(void) {
    unsigned s = 1, n = 0;
    isr_on();
    for (unsigned i = 0; i < 12000; i++) {
        s = mix(s, i);
        if (flag(s)) n++;
        /* a varying delay: the interrupts must not lock to the loop's period
           (an iteration a few T-states shorter put every one in the stubs) */
        for (unsigned char k = s & 7; k; k--)
            pad++;
    }
    isr_off();
    result = s + n;
    done = 0xA5;
    return 0;
}
"#;

#[test]
fn interrupts_during_far_calls() {
    let manifest = format!("{MANIFEST_C}sources = [\"isr.asm\"]\n");
    let b = project(&manifest, &[("main.c", ISR_C), ("isr.asm", ISR_ASM)]).unwrap();
    let (mut s, mut n) = (1u16, 0u16);
    for i in 0..12000u16 {
        let t = (s << 1) ^ (s >> 3) ^ 0x5A5A;
        s = t.wrapping_add(i);
        n += (s & 0x40 != 0) as u16;
    }
    for (model, file) in [(Model::Spectrum128k, "banked.tap"), (Model::SpectrumPlus3, "banked.tzx")] {
        let m = play(&b, model, file, Tape128Mode::Auto, 6000).unwrap();
        let (count, far, inbank) = (peek16(&m, sym(&b, "isr_count")), peek16(&m, sym(&b, "isr_far")), peek16(&m, sym(&b, "isr_inbank")));
        eprintln!("{model:?}: {count} interrupts, {far} in stubs and trampolines, {inbank} in banked code");
        assert_eq!(peek16(&m, sym(&b, "_result")), s.wrapping_add(n), "{model:?}");
        assert!(count > 50 && far > 10 && inbank > 5, "{model:?}: {count} {far} {inbank}");
    }
}

/// A Kit project (the real games/kit modules) with `files` besides.
fn kit_project(manifest_extra: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    use zx_pack::include::{MANIFEST, read_manifest};
    let kit_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    let manifest = format!(
        "name = \"banked\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\", \"tzx\"]\n{manifest_extra}\n[kit]\npath = \"kit\"\nmodules = [\"core\"]\n"
    );
    let mut map: HashMap<String, Vec<u8>> = HashMap::new();
    map.insert(MANIFEST.into(), manifest.into_bytes());
    for (n, t) in files {
        map.insert(n.to_string(), t.as_bytes().to_vec());
    }
    let mut names = Vec::new();
    for e in std::fs::read_dir(&kit_dir).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().to_string();
        if n.ends_with(".asm") {
            map.insert(format!("kit/{n}"), std::fs::read(kit_dir.join(&n)).unwrap());
            names.push(n);
        }
    }
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"));
    let list = move |d: &str| -> std::io::Result<Vec<String>> { Ok(if d == "kit" { names.clone() } else { Vec::new() }) };
    let m = read_manifest(&read).map_err(|e| e.to_string())?;
    zxc::project::build_project_with(&m, &read, &list).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

/// An isr_hook that pages bank 7 in and out by the Kit's rule (save
/// bank_port, page_c000, page_c000 the saved bank), counting where the
/// interrupts came.
const HOOK_ASM: &str = "
;@ hook_on()
;@   clobbers AF HL
hook_on:
        ld hl,my_hook
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ret
my_hook:
        ld hl,22                ; kit_isr's ten pushes and the call
        add hl,sp
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a                  ; the interrupted PC
        ld a,h
        cp $C0
        jr c,.main
        ld bc,(hk_inbank)
        inc bc
        ld (hk_inbank),bc
        jr .page
.main:  ld de,_twist
        or a
        sbc hl,de
        jr c,.page
        add hl,de
        ld de,__zxc_bstart
        or a
        sbc hl,de
        jr nc,.page
        ld bc,(hk_far)
        inc bc
        ld (hk_far),bc
.page:  ld a,(bank_port)
        push af
        ld a,7
        call page_c000
        ld a,($C000)
        ld (hk_seen),a
        pop af
        jp page_c000            ; the bank as it was
hk_far:     dw 0
hk_inbank:  dw 0
hk_seen:    db 0
";

const KIT_C: &str = r#"
#include "kit.h"
void hook_on(void) __contract("hook_on() clobbers AF HL");
unsigned result;
unsigned char done;
unsigned char port_seen;
volatile unsigned char pad;
unsigned twist(unsigned x) __bank(3) { return (x << 1) ^ (x >> 3) ^ 0x5A5A; }
unsigned mix(unsigned x, unsigned y) __bank(4) { return twist(x) + y; }
unsigned char flag(unsigned x) __bank(6) { return (x & 0x40) != 0; }
unsigned id_far(unsigned x) __bank(3) { return x + 1; }
unsigned id_near(unsigned x) __attribute__((used)) { return x + 1; }
int main(void) {
    unsigned s = 1, n = 0;
    s += id_far(0) + id_near(0) - 2;
    kit_init();
    hook_on();
    for (unsigned i = 0; i < 12000; i++) {
        s = mix(s, i);
        if (flag(s)) n++;
        for (unsigned char k = s & 7; k; k--)   /* (see ISR_C) */
            pad++;
    }
    port_seen = *(volatile unsigned char *)0;
    result = s + n;
    done = 0xA5;
    for (;;) {}
}
"#;

#[test]
fn kit_profile_far_calls_with_the_kit_isr() {
    let b = kit_project("sources = [\"hook.asm\"]", &[("main.c", KIT_C), ("hook.asm", HOOK_ASM)]).unwrap();
    assert!(b.build.asm.contains("call page_out"), "the Kit's paging");
    assert!(b.build.warnings.is_empty(), "{:?}", b.build.warnings);
    // A Kit routine called from banked code: a warning.
    let w = kit_project("", &[("main.c", "#include \"kit.h\"\nvoid f(void) __bank(3) { kit_wait_frames(2); }\nint main(void) { kit_init(); f(); for (;;) {} }\n")]).unwrap();
    assert!(w.build.warnings.iter().any(|x| x.contains("f (bank 3): wait_frames") && x.contains("call those from functions in main memory")), "{:?}", w.build.warnings);
    assert!(!b.build.asm.contains("__ZXC_BANKM"), "no BANKM under the Kit");
    let (mut s, mut n) = (1u16, 0u16);
    for i in 0..12000u16 {
        s = ((s << 1) ^ (s >> 3) ^ 0x5A5A).wrapping_add(i);
        n += (s & 0x40 != 0) as u16;
    }
    let port = sym(&b, "bank_port");
    for (model, file) in [(Model::Spectrum128k, "banked.tap"), (Model::SpectrumPlus2A, "banked.tzx")] {
        let m = play(&b, model, file, Tape128Mode::Auto, 6000).unwrap();
        let (count, far, inbank) = (peek16(&m, sym(&b, "frames")), peek16(&m, sym(&b, "hk_far")), peek16(&m, sym(&b, "hk_inbank")));
        eprintln!("{model:?}: {count} interrupts, {far} in stubs and trampolines, {inbank} in banked code");
        assert_eq!(peek16(&m, sym(&b, "_result")), s.wrapping_add(n), "{model:?}");
        assert!(count > 50 && far > 10 && inbank > 5, "{model:?}: {count} {far} {inbank}");
        assert_eq!(m.peek(port), 0x10, "{model:?}: bank_port back to bank 0");
        assert!(m.paging_description().contains("RAM 0,"), "{model:?}: {}", m.paging_description());
        let mut m = m;
        let ret = sym(&b, "__zxc_bstart");
        let near = call_tstates(&mut m, sym(&b, "_id_near"), ret);
        let far = call_tstates(&mut m, sym(&b, "_id_far"), ret);
        eprintln!("{model:?} (kit): {near} T in main memory, {far} T through the trampoline: {} T a far call", far - near);
        assert_eq!(m.peek(port), 0x10, "{model:?}: bank_port after the far call");
    }
}

const DATA_C: &str = r#"
unsigned result;
unsigned char done;
unsigned got;
const unsigned char tbl[256] __bank(3) = { 3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3, 2, 3, 8, 4, 6, 2, 6, 4 };
unsigned char counts[64] __bank(3);
static unsigned sum_of(const unsigned char *p, unsigned n) __bank(3) {
    unsigned s = 0;
    for (unsigned i = 0; i < n; i++) s += p[i] * ((i & 7) + 1);
    return s;
}
unsigned sum_tbl(void) __bank(3) { return sum_of(tbl, 256); }
void count(unsigned char k) __bank(3) { counts[k & 63]++; }
unsigned char get(unsigned char k) __bank(3) { return counts[k & 63]; }
int main(void) {
    for (unsigned i = 0; i < 1000; i++) count(i * 7);
    unsigned g = 0;
    for (unsigned char k = 0; k < 64; k++) g = g * 5 + get(k);
    got = g;
    result = sum_tbl();
    done = 0xA5;
    return 0;
}
"#;

/// Banked variables: a table and zeroed data in bank 3, seen by the
/// bank's code (a pointer to the table passed between bank-3 functions).
#[test]
fn banked_data_in_its_bank() {
    let b = project(MANIFEST_C, &[("main.c", DATA_C)]).unwrap();
    let map = b.build.bank_map.as_ref().unwrap();
    eprintln!("{map}");
    let bank3 = map.banks.iter().find(|x| x.bank == 3).unwrap();
    assert_eq!(bank3.data.iter().map(|d| (d.0.as_str(), d.1)).collect::<Vec<_>>(), [("tbl", 256), ("counts", 64)]);
    assert!(sym(&b, "_tbl") >= 0xC000 && sym(&b, "_counts") >= 0xC000);
    let t = [3u16, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3, 2, 3, 8, 4, 6, 2, 6, 4];
    let want: u16 = t.iter().enumerate().map(|(i, &v)| v * ((i as u16 & 7) + 1)).sum();
    let mut counts = [0u8; 64];
    for i in 0..1000u16 {
        counts[(i.wrapping_mul(7) & 63) as usize] += 1;
    }
    let g = counts.iter().fold(0u16, |g, &c| g.wrapping_mul(5).wrapping_add(c as u16));
    let m = play(&b, Model::Spectrum128k, "banked.tap", Tape128Mode::Auto, 3000).unwrap();
    assert_eq!(peek16(&m, sym(&b, "_result")), want);
    assert_eq!(peek16(&m, sym(&b, "_got")), g);
}

fn errors_of(src: &str, manifest: &str) -> String {
    match project(manifest, &[("main.c", src)]) {
        Ok(_) => panic!("built:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn diagnostics() {
    // Banked data named outside its bank.
    let e = errors_of(
        "const unsigned char t[4] __bank(3) = {1,2,3,4};\nunsigned char f(unsigned char i) __bank(4) { return t[i & 3]; }\nint main(void) { return t[1] + f(2); }\n",
        MANIFEST_C,
    );
    assert!(e.contains("main (in main memory) uses t, which is in bank 3: only code in bank 3 sees it"), "{e}");
    assert!(e.contains("f (in bank 4) uses t, which is in bank 3"), "{e}");
    // Stack arguments: banked since M8.1 (run in tests/banking_m81.rs).
    let ok = project(MANIFEST_C, &[("main.c", "unsigned f(unsigned a, unsigned b, unsigned c, unsigned d) __bank(1) { return a + b + c + d; }\nint main(void) { return f(1, 2, 3, 4); }\n")]);
    assert!(ok.is_ok(), "{:?}", ok.err());
    // Banks that are main memory, and no bank.
    let e = errors_of("int f(void) __bank(5) { return 1; }\nint main(void) { return f(); }\n", MANIFEST_C);
    assert!(e.contains("bank 5 is always paged in"), "{e}");
    let e = errors_of("int f(void) __bank(9) { return 1; }\nint main(void) { return f(); }\n", MANIFEST_C);
    assert!(e.contains("there is no bank 9"), "{e}");
    // A function bigger than a bank.
    let mut big = String::from("volatile unsigned v;\nunsigned huge(unsigned x) __bank(6) {\n");
    for i in 0..2200 {
        big += &format!("    v = v * {} + x;\n", i % 7 + 3);
    }
    big += "    return v;\n}\nint main(void) { return huge(3); }\n";
    let e = errors_of(&big, MANIFEST_C);
    assert!(e.contains("huge is ") && e.contains("bytes of code, more than a bank holds (16382 bytes at $C000-$FFFF): split it"), "{e}");
    // A bank too full: code and data.
    let e = errors_of(
        "const unsigned char t[9000] __bank(4) = {1};\nconst unsigned char u[8000] __bank(4) = {2};\nunsigned char f(unsigned i) __bank(4) { return t[i] + u[i]; }\nint main(void) { return f(3); }\n",
        MANIFEST_C,
    );
    assert!(e.contains("bank 4 is full: its code and data are") && e.contains("(the biggest: t 9000, u 8000"), "{e}");
    // Main memory too full in a banked build.
    let e = errors_of(&big_c(75, 5).replace("unsigned f0(unsigned x, unsigned char d) {", "unsigned f0(unsigned x, unsigned char d) __bank(1) {"), MANIFEST_C);
    assert!(e.contains("main code and data go past $FFFF; in a banked build main memory ends below the bank paged in at $C000"), "{e}");
}

#[test]
fn diagnostics_basic() {
    let e = match project(MANIFEST_BAS, &[("main.bas", "#pragma zxc_bank = 2\nFUNCTION f() AS UByte\n RETURN 1\nEND FUNCTION\nPRINT f()\n")]) {
        Ok(_) => panic!("built"),
        Err(e) => e,
    };
    assert!(e.contains("#pragma zxc_bank = 2: bank 2 is always paged in on the 128K"), "{e}");
    let e = match project(MANIFEST_BAS, &[("main.bas", "#pragma zxc_bank = 3\nFUNCTION FASTCALL f(a AS UByte, b AS UByte) AS UByte\n RETURN a + b\nEND FUNCTION\nPRINT f(1, 2)\n")]) {
        Ok(_) => panic!("built"),
        Err(e) => e,
    };
    assert!(e.contains("f cannot go into bank 3: it is FASTCALL"), "{e}");
}

/// What an interrupt handler reaches stays in main memory.
#[test]
fn interrupt_code_is_not_banked() {
    let c = zxc::SourceFile::new("t.c", "unsigned g(unsigned x) __bank(3) { return x + 1; }\nunsigned h(unsigned x) { return g(x); }\nint main(void) { return h(1); }\n");
    let (mut m, _, _) = zxc::compile_c(&[c], &|_, _| None, &zxc::Options::default()).unwrap();
    assert!(zxc::banking::explicit_plan(&m).unwrap().is_some());
    m.function_mut("h").unwrap().attrs.interrupt = true;
    let e = zxc::banking::explicit_plan(&m).unwrap_err();
    assert!(e[0].contains("g cannot go into bank 3: an interrupt handler calls it"), "{e:?}");
}

/// T-states of a call of `addr` with HL = 5 (interrupts off), from the
/// call instruction's 17 T to the return.
fn call_tstates(m: &mut Machine, addr: u16, ret: u16) -> u64 {
    let frame = m.model().frame_tstates() as i64;
    let sp = m.cpu().sp.wrapping_sub(64);
    m.poke(sp, ret as u8);
    m.poke(sp.wrapping_add(1), (ret >> 8) as u8);
    {
        let c = m.cpu_mut();
        c.sp = sp;
        c.pc = addr;
        c.hl = 5;
        c.iff1 = false;
        c.iff2 = false;
        c.halted = false;
    }
    let mut t = 17i64;
    while m.cpu().pc != ret {
        let (f0, t0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        t += (m.frame_count() - f0) as i64 * frame + m.frame_tstate() as i64 - t0 as i64;
    }
    assert_eq!(m.cpu().hl, 6, "the function's result");
    t as u64
}

/// The far-call cost: a banked function against the same function in
/// main memory (the trampoline keeps every register, so the callers'
/// register allocation is unchanged).
#[test]
fn far_call_cost() {
    let src = "unsigned char done;\nunsigned id_far(unsigned x) __bank(3) { return x + 1; }\nunsigned id_near(unsigned x) __attribute__((used)) { return x + 1; }\n\
               unsigned twice(unsigned x) __bank(4) { return id_far(x) + id_far(x); }\n\
               int main(void) { unsigned r = id_far(1) + id_near(2) + twice(3); done = 0xA5; return r; }\n";
    let b = project(MANIFEST_C, &[("main.c", src)]).unwrap();
    let mut m = play(&b, Model::Spectrum128k, "banked.tap", Tape128Mode::Basic128, 3000).unwrap();
    let ret = sym(&b, "__zxc_bstart");
    let near = call_tstates(&mut m, sym(&b, "_id_near"), ret);
    let far = call_tstates(&mut m, sym(&b, "_id_far"), ret);
    eprintln!("call and return: {near} T in main memory, {far} T through the trampoline: {} T a far call", far - near);
    assert_eq!(far - near, 355, "far-call overhead");
}

/// Banking is opt-in: games that fit main memory build byte for byte the
/// same with `[compile] banks = "auto"` as without (and no bank map).
#[test]
fn programs_that_fit_are_unchanged_by_auto() {
    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let mut built = Vec::new();
    for dir in ["swarm", "dodge", "kit/demo-c", "kit/demo-bas", "rooms", "loworbit"] {
        let root = games.join(dir);
        if !root.join("ferrite-game.toml").exists() {
            continue;
        }
        let read = |p: &str| std::fs::read(root.join(p));
        let mut m = zx_pack::include::read_manifest(&read).unwrap();
        // (Games whose data their tests generate first are left out.)
        let Ok(plain) = zxc::project::build_project_with(&m, &read, &zxc::project::lister(&root)) else { continue };
        built.push(dir);
        m.compile.banks = Some(Vec::new());
        let auto = zxc::project::build_project_with(&m, &read, &zxc::project::lister(&root)).unwrap();
        assert!(plain.build.bank_map.is_none() && auto.build.bank_map.is_none(), "{dir}");
        assert_eq!(plain.output.files.len(), auto.output.files.len(), "{dir}");
        for (a, b) in plain.output.files.iter().zip(&auto.output.files) {
            assert!(a.name == b.name && a.data == b.data, "{dir}: {} differs", a.name);
        }
        assert_eq!(plain.build.asm, auto.build.asm, "{dir}");
    }
    eprintln!("unchanged: {built:?}");
    assert!(built.len() >= 2, "{built:?}");
}

/// Function pointers to banked functions are their stubs in main
/// memory: callable from anywhere.
#[test]
fn function_pointers_to_banked_code() {
    let src = r#"
unsigned result;
unsigned char done;
unsigned dbl(unsigned x) __bank(1) { return x * 2; }
unsigned inc(unsigned x) __bank(3) { return x + 1; }
unsigned (*const ops[2])(unsigned) = { dbl, inc };
unsigned apply(unsigned x, unsigned char k) __bank(4) { return ops[k & 1](x); }
int main(void) {
    unsigned s = 0;
    for (unsigned i = 0; i < 50; i++) s = ops[i & 1](s) + apply(i, i >> 1);
    result = s;
    done = 0xA5;
    return 0;
}
"#;
    let b = project(MANIFEST_C, &[("main.c", src)]).unwrap();
    assert!(sym(&b, "_dbl") < 0xC000 && sym(&b, "_inc") < 0xC000, "the pointers are the stubs");
    let f = |x: u16, k: u16| if k & 1 == 0 { x.wrapping_mul(2) } else { x.wrapping_add(1) };
    let mut s = 0u16;
    for i in 0..50u16 {
        s = f(s, i).wrapping_add(f(i, i >> 1));
    }
    let m = play(&b, Model::Spectrum128k, "banked.tap", Tape128Mode::Auto, 3000).unwrap();
    assert_eq!(peek16(&m, sym(&b, "_result")), s);
}

/// BASIC with `banks = "auto"` and no pragmas.
#[test]
fn big_basic_program_placed_automatically() {
    let src = big_bas(75, 99, &|_| None);
    let b = project(&format!("{MANIFEST_BAS}\n[compile]\nbanks = \"auto\"\n"), &[("main.bas", &src)]).unwrap();
    let map = b.build.bank_map.as_ref().expect("banked");
    eprintln!("{map}");
    assert!(map.banks.iter().all(|x| x.auto == x.functions.len()), "{map}");
    let want = interp_result(&b);
    let m = play(&b, Model::Spectrum128k, "banked.tap", Tape128Mode::Auto, 6000).unwrap();
    assert_eq!(peek16(&m, sym(&b, "_result")), want);
}

/// A banked program is for the 128K family: a 48K model (or one in
/// `models`) is an error.
#[test]
fn banks_need_a_128k_model() {
    let src = "unsigned f(unsigned x) __bank(4) { return x + 1; }\nint main(void) { return f(1); }\n";
    let e = project("name = \"b\"\nsource = \"main.c\"\nmodel = \"48k\"\n", &[("main.c", src)]).unwrap_err();
    assert!(e.contains("128K banks, but the manifest's model is \"48k\""), "{e}");
    let e = project("name = \"b\"\nsource = \"main.c\"\nmodel = \"128k\"\nmodels = [\"128k\", \"48k\"]\n", &[("main.c", src)]).unwrap_err();
    assert!(e.contains("models has 48k"), "{e}");
    let ok = project("name = \"b\"\nsource = \"main.c\"\nmodel = \"128k\"\nmodels = [\"128k\", \"plus2a\", \"plus3\"]\n", &[("main.c", src)]);
    assert!(ok.is_ok(), "{:?}", ok.err());
}
