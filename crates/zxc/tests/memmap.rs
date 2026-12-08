//! S6: the memory map of a build, the bytes of each source line, and the
//! move analysis (`zxc::memmap`).

use std::collections::HashMap;

use zx_pack::Manifest;
use zxc::memmap::{self, Kind, MemMap};
use zxc::project::{ProjectBuild, build_project};

fn project(manifest: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    let m = Manifest::parse(manifest).map_err(|e| e.to_string())?;
    let files: HashMap<String, Vec<u8>> = files.iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect();
    let read = |p: &str| files.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string()));
    build_project(&m, &read).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

const C48: &str = "name = \"cmap\"\nsource = \"main.c\"\nmodel = \"48k\"\nformats = [\"tap\"]\n";
const C128: &str = "name = \"cmap\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n";

const C_SRC: &str = "unsigned char table[300];\n\
                     unsigned int total;\n\
                     static const unsigned char steps[8] = {1, 2, 3, 4, 5, 6, 7, 8};\n\
                     __attribute__((noinline)) unsigned int sum(unsigned char n)\n\
                     {\n\
                         unsigned int s = 0;\n\
                         for (unsigned char i = 0; i < n; i++)\n\
                             s += table[i] + steps[i & 7];\n\
                         return s;\n\
                     }\n\
                     __attribute__((noinline)) void fill(unsigned char v)\n\
                     {\n\
                         for (unsigned int i = 0; i < 300; i++)\n\
                             table[i] = v + (unsigned char)i;\n\
                     }\n\
                     int main(void)\n\
                     {\n\
                         fill(3);\n\
                         total = sum(200);\n\
                         return total;\n\
                     }\n";

/// Every area covers its size without gaps, and its totals add up to it.
fn check_cover(map: &MemMap) {
    for a in std::iter::once(&map.main).chain(map.banks.iter()) {
        let mut at = a.base as u32;
        for r in &a.regions {
            assert_eq!(r.start as u32, at, "{} gap at ${at:04X}", a.title());
            at = r.end();
        }
        assert_eq!(at, a.base as u32 + a.size, "{}", a.title());
        let sum: u32 = a.totals().iter().map(|t| t.1).sum();
        assert_eq!(sum, a.size, "{}: {:?}", a.title(), a.totals());
    }
    assert_eq!(map.main.size, 65536);
    for b in &map.banks {
        assert_eq!(b.size, 16384);
    }
}

/// Bytes of code a function has in the debug info (its address ranges).
fn debug_size(pb: &ProjectBuild, name: &str) -> u32 {
    let f = pb.build.debug.functions.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name} in the .fdbg"));
    f.ranges.iter().map(|r| r.1 as u32).sum()
}

/// The sizes three ways: the lines (the Editor's bytes column), the
/// function's size, its regions in the map; and the debug info's ranges.
fn check_functions(pb: &ProjectBuild, map: &MemMap, names: &[&str]) {
    for &n in names {
        let f = map.function(n).unwrap_or_else(|| panic!("{n}: {:?}", map.functions));
        let lines: u32 = map.lines.iter().filter(|l| l.function == n).map(|l| l.bytes).sum();
        assert_eq!(lines, f.bytes, "{n}: the lines' bytes add up to the function's");
        let area = match f.bank {
            Some(b) => map.area(Some(b)),
            None => &map.main,
        };
        let regions: u32 = area.regions.iter().filter(|r| r.kind == Kind::Code && r.name == n).map(|r| r.len).sum();
        assert_eq!(regions, f.bytes, "{n}: the map's regions");
        assert_eq!(debug_size(pb, n), f.bytes, "{n}: the .fdbg's ranges");
        assert!(f.line > 0 && f.last >= f.line, "{n}: lines {}-{}", f.line, f.last);
    }
    // And the per-function sums match `source_bytes`, the Editor's input.
    let (lines, fns) = memmap::source_bytes(&pb.build);
    assert_eq!(lines, map.lines);
    assert_eq!(fns, map.functions);
}

#[test]
fn map_of_a_c_program() {
    let pb = project(C48, &[("main.c", C_SRC)]).unwrap_or_else(|e| panic!("{e}"));
    let map = memmap::of_project(&pb, false, None);
    eprintln!("{}", map.text(true));
    check_cover(&map);
    assert!(map.banks.is_empty());
    let a = &map.main;
    assert_eq!(a.bytes(Kind::Rom), 16384);
    assert_eq!(a.bytes(Kind::Screen), 6144);
    assert_eq!(a.bytes(Kind::Attributes), 768);
    assert!(a.bytes(Kind::SysVars) >= 256 + 182);
    assert!(a.bytes(Kind::Basic) > 20);
    // Code by function, with its source line.
    for n in ["main", "sum", "fill"] {
        let r = a.regions.iter().find(|r| r.kind == Kind::Code && r.name == n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(r.file.as_deref(), Some("main.c"), "{r:?}");
    }
    assert_eq!(a.regions.iter().find(|r| r.name == "main").unwrap().line, 16);
    // Data by symbol: the table (zero-initialised) and the constant steps.
    let t: u32 = a.regions.iter().filter(|r| r.kind == Kind::Data && r.name == "table").map(|r| r.len).sum();
    assert_eq!(t, 300, "{}", map.text(true));
    assert!(a.regions.iter().any(|r| r.kind == Kind::Data && r.name.contains("steps")), "{}", map.text(true));
    assert!(a.bytes(Kind::Runtime) > 0, "start-up");
    assert!(a.bytes(Kind::Stack) > 0 && !map.stack_measured);
    assert!(a.bytes(Kind::Free) > 20000);
    let (at, n) = a.largest_free().unwrap();
    assert!(n > 10000, "${at:04X} {n}");
    check_functions(&pb, &map, &["main", "sum", "fill"]);
    // A line's bytes: `table[i] = v + (unsigned char)i;` is line 14.
    assert!(map.lines.iter().any(|l| l.file == "main.c" && l.line == 14 && l.bytes > 0 && l.function == "fill"));
    assert_eq!(map.line_at(None, map.function("sum").unwrap().addr).map(|x| x.0), Some("main.c"));
}

#[test]
fn map_of_a_basic_program() {
    let src = "DIM scores(20) AS UInteger\n\
               DIM total AS UInteger\n\
               FUNCTION addup(n AS UByte) AS UInteger\n\
                 DIM s AS UInteger = 0\n\
                 FOR i = 0 TO n\n\
                   s = s + scores(i)\n\
                 NEXT i\n\
                 RETURN s\n\
               END FUNCTION\n\
               SUB fillup(v AS UByte)\n\
                 FOR i = 0 TO 20\n\
                   scores(i) = v + i\n\
                 NEXT i\n\
               END SUB\n\
               fillup(5)\n\
               total = addup(20)\n\
               PRINT total\n";
    let pb = project("name = \"bmap\"\nsource = \"main.bas\"\nmodel = \"48k\"\nformats = [\"tap\"]\n", &[("main.bas", src)]).unwrap_or_else(|e| panic!("{e}"));
    let map = memmap::of_project(&pb, false, None);
    eprintln!("{}", map.text(true));
    check_cover(&map);
    let names: Vec<&str> = map.functions.iter().map(|f| f.name.as_str()).collect();
    assert!(names.iter().any(|n| n.eq_ignore_ascii_case("addup")) && names.iter().any(|n| n.eq_ignore_ascii_case("fillup")), "{names:?}");
    let fns: Vec<String> = map.functions.iter().filter(|f| f.file == "main.bas").map(|f| f.name.clone()).collect();
    assert!(fns.len() >= 3, "{fns:?}");
    check_functions(&pb, &map, &fns.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    assert!(map.main.bytes(Kind::Runtime) > 0, "the runtime (PRINT)");
    assert!(map.main.regions.iter().any(|r| r.kind == Kind::Data && r.name.to_ascii_lowercase().contains("scores")), "{}", map.text(true));
}

#[test]
fn map_of_an_asm_program() {
    let asm = [
        "        org $8000",
        "start:  ld hl,msg",
        "loop:   ld a,(hl)",
        "        or a",
        "        ret z",
        "        rst $10",
        "        inc hl",
        "        jr loop",
        "msg:    db \"HELLO\",0",
        "buffer: ds 512",
        "        end start",
        "",
    ]
    .join("\n");
    let asm = asm.as_str();
    let pb = project("name = \"amap\"\nsource = \"main.asm\"\nmodel = \"48k\"\nformats = [\"tap\"]\n", &[("main.asm", asm)]).unwrap_or_else(|e| panic!("{e}"));
    let map = memmap::of_project(&pb, false, None);
    eprintln!("{}", map.text(true));
    check_cover(&map);
    let a = &map.main;
    let r = a.at(0x8000).unwrap();
    assert_eq!((r.kind, r.name.as_str(), r.file.as_deref(), r.line), (Kind::Asm, "start", Some("main.asm"), 2), "{r:?}");
    assert_eq!(a.at(0x8004).unwrap().name, "loop");
    assert_eq!(a.at(0x8003).unwrap().len, 7, "loop's code");
    let msg = a.regions.iter().find(|r| r.name == "msg").unwrap();
    assert_eq!((msg.kind, msg.len), (Kind::Data, 6));
    let buf = a.regions.iter().find(|r| r.name == "buffer").unwrap();
    assert_eq!((buf.kind, buf.len), (Kind::Data, 512));
    assert_eq!((a.bytes(Kind::Asm), a.bytes(Kind::Data)), (10, 518), "{}", map.text(true));
    assert!(map.functions.is_empty() && map.lines.is_empty());
}

const BANKED: &str = "unsigned char cell;\n\
                      unsigned char level[2000] = {1};\n\
                      void (*hook)(unsigned char *);\n\
                      __attribute__((noinline)) void mark(unsigned char *p) { *p = 7; }\n\
                      __attribute__((noinline)) void count(unsigned char n) __bank(1) { cell += n; }\n\
                      __attribute__((noinline)) void step(void) __bank(1) { count(1); cell ^= level[cell]; }\n\
                      __attribute__((noinline)) void tally(void) { for (unsigned char i = 0; i < 9; i++) cell += level[i]; }\n\
                      int main(void) { hook = mark; hook(&cell); for (unsigned char i = 0; i < 10; i++) step(); tally(); return cell; }\n";

#[test]
fn map_of_a_banked_program() {
    let pb = project(C128, &[("main.c", BANKED)]).unwrap_or_else(|e| panic!("{e}"));
    let map = memmap::of_project(&pb, true, None);
    eprintln!("{}", map.text(true));
    check_cover(&map);
    assert_eq!(map.banks.len(), 8);
    let b1 = map.area(Some(1));
    for n in ["count", "step"] {
        assert!(b1.regions.iter().any(|r| r.kind == Kind::Code && r.name == n), "{n} in bank 1");
        assert!(!map.main.regions.iter().any(|r| r.kind == Kind::Code && r.name == n), "{n} not in main memory");
    }
    assert!(map.main.regions.iter().any(|r| r.kind == Kind::FarCalls && r.name == "far-call stub: step"), "{}", map.text(true));
    assert!(map.main.bytes(Kind::FarCalls) > 50);
    // Bank 5 is the screen's, 2 the program's at $8000.
    assert_eq!(map.area(Some(5)).bytes(Kind::Screen), 6144);
    assert!(map.area(Some(2)).bytes(Kind::Code) > 0);
    // Unused banks are free.
    assert_eq!(map.area(Some(4)).bytes(Kind::Free), 16384);
    check_functions(&pb, &map, &["count", "step", "main", "tally"]);
    // The map's text names the banks.
    let t = map.text(false);
    assert!(t.contains("bank 1 (16384 bytes at $C000)") && t.contains("bank 4"), "{t}");
}

/// The trampoline a bank's first far call adds (the constant the move
/// analysis uses), and the stub's size.
#[test]
fn far_call_bytes() {
    let one = "__attribute__((noinline)) unsigned char f(unsigned char x) __bank(1) { return x + 1; }\n\
               __attribute__((noinline)) unsigned char g(unsigned char x) __bank(1) { return x + 2; }\n\
               int main(void) { return f(1) + g(2); }\n";
    let two = one.replace("g(unsigned char x) __bank(1)", "g(unsigned char x) __bank(3)");
    let a = project(C128, &[("main.c", one)]).unwrap();
    let b = project(C128, &[("main.c", &two)]).unwrap();
    let fa = memmap::of_project(&a, true, None).main.bytes(Kind::FarCalls);
    let fb = memmap::of_project(&b, true, None).main.bytes(Kind::FarCalls);
    eprintln!("far calls: one bank {fa}, two banks {fb}");
    let s = |n: &str| b.build.symbol(n).unwrap() as u32;
    assert_eq!(s("__zxc_fjp3") + 3 - s("__zxc_far3"), memmap::TRAMPOLINE_BYTES, "a bank's trampoline");
    // (The second bank's trampoline moves the aligned return entries.)
    assert!(fb - fa >= memmap::TRAMPOLINE_BYTES && fb - fa < memmap::TRAMPOLINE_BYTES + 64, "{}", fb - fa);
    // The first bank's: two stubs, the trampoline, the rest.
    assert_eq!(fa, 2 * 7 + memmap::TRAMPOLINE_BYTES + memmap::FIRST_BANK_BYTES);
}

#[test]
fn move_analysis() {
    let pb = project(C128, &[("main.c", BANKED)]).unwrap_or_else(|e| panic!("{e}"));
    let b = &pb.build;
    // A main-memory function into bank 4: its bytes less the stub, a new
    // bank's trampoline; the call from main becomes far.
    let r = memmap::analyse_move(b, &["tally".into()], 4, true, None);
    eprintln!("{}", r.text());
    assert!(r.allowed(), "{}", r.text());
    let size = memmap::of_project(&pb, true, None).function("tally").unwrap().bytes;
    assert_eq!(r.bytes, size);
    assert_eq!(r.stubs, 7);
    assert_eq!(r.trampoline, memmap::TRAMPOLINE_BYTES);
    assert_eq!(r.freed_main, size as i64 - 7 - memmap::TRAMPOLINE_BYTES as i64);
    assert_eq!((r.far_sites, r.near_sites), (1, 0));
    assert_eq!(r.far_t, memmap::FAR_T_ROM);
    assert!(r.contention.iter().any(|c| c.starts_with("128K and +2: not contended before or after")), "{:?}", r.contention);
    assert!(r.contention.iter().any(|c| c.starts_with("+2A and +3: bank 4 is contended")), "{:?}", r.contention);
    // Into bank 1 (where step and count are): the same, bank 1 contended
    // on the 128K.
    let r = memmap::analyse_move(b, &["tally".into()], 1, true, None);
    assert_eq!(r.trampoline, 0);
    assert!(r.contention.iter().any(|c| c.starts_with("128K and +2: bank 1 is contended")), "{:?}", r.contention);
    // A banked function back to main memory is not a move into a bank;
    // between banks: the call from step becomes far.
    let r = memmap::analyse_move(b, &["count".into()], 3, true, None);
    assert!(r.allowed(), "{}", r.text());
    assert_eq!((r.freed_main, r.stubs, r.far_sites), (-(memmap::TRAMPOLINE_BYTES as i64), 0, 1));
    // Moving both together keeps their call near.
    let r = memmap::analyse_move(b, &["count".into(), "step".into()], 3, true, None);
    assert_eq!((r.far_sites, r.near_sites), (0, 0), "{}", r.text());
    // The callback that writes through the pointer it is given must stay.
    let r = memmap::analyse_move(b, &["mark".into()], 4, true, None);
    eprintln!("{}", r.text());
    assert!(!r.allowed(), "{}", r.text());
    assert!(r.blockers.iter().any(|x| x.contains("mark (bank 4): it is called through a pointer (a callback) and uses memory through a pointer")), "{:?}", r.blockers);
    // main, banks 2 and 5, a 48K program.
    assert!(!memmap::analyse_move(b, &["main".into()], 4, true, None).allowed());
    assert!(memmap::analyse_move(b, &["tally".into()], 5, true, None).blockers.iter().any(|x| x.contains("always paged in")));
    assert!(!memmap::analyse_move(b, &["tally".into()], 4, false, None).allowed());
    // Data: level is read by step (bank 1), tally and main (main memory):
    // into bank 1 it is not allowed while tally reads it.
    let r = memmap::analyse_move(b, &["level".into()], 1, true, None);
    eprintln!("{}", r.text());
    assert!(r.data && r.bytes == 2000 && r.freed_main == 2000, "{}", r.text());
    assert!(r.blockers.iter().any(|x| x.starts_with("tally (in main memory) uses level, which is in bank 1")), "{:?}", r.blockers);
    assert!(!r.blockers.iter().any(|x| x.starts_with("step")), "{:?}", r.blockers);
}
