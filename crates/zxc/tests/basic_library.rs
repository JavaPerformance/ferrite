//! zxc's own library includes (crates/zxc-basic/lib, written from
//! zxbc's public documentation and observed behaviour only): the parts
//! the BASIC corpus cannot check screen for screen against zxbc (zxc's
//! own fonts, programs that read the keyboard, values that differ by
//! design), run on the headless 48K.

use zxc::differ::{self, Verdict};
use zxc::run::Session;
use zxc::zxbc::ZxbcOptions;
use zxc::{Options, Profile, SourceFile};

/// zxc's options: a profile, and with `base1` what zxbc's --sinclair
/// changes in the language (array and string base 1, any case).
fn options(p: Profile, base1: bool) -> Options {
    let mut o = Options { profile: p, ..Options::default() };
    if base1 {
        o.basic.array_base = 1;
        o.basic.string_base = 1;
        o.basic.ignore_case = true;
    }
    o
}

fn zxbc_options(base1: bool) -> ZxbcOptions {
    if base1 { ZxbcOptions { array_base: 1, string_base: 1, ignore_case: true, ..ZxbcOptions::default() } } else { ZxbcOptions::default() }
}

fn build_with(src: &str, o: &Options) -> zxc::Build {
    zxc::build_basic(&[SourceFile::new("t.bas", src)], &[], &|_, _| None, o).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

/// zxbc's binary for a program (None without zxbc).
fn zxbc_image(src: &str, zo: &ZxbcOptions) -> Option<(Vec<(u16, Vec<u8>)>, u16)> {
    let z = zxc::zxbc::find()?;
    let out = zxc::zxbc::compile(&z, &[("main.bas".into(), src.into())], zo).unwrap_or_else(|e| panic!("zxbc: {e}\n{src}"));
    Some((out.image(), out.org))
}

/// zxc's run of a program (it must return).
fn ours(src: &str, o: &Options) -> differ::Outcome {
    let (r, _) = differ::ours(src, o).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    assert!(r.returned, "{:?}: the program did not return\n{src}", o.profile);
    r
}

/// The program runs as zxbc's build does (screen, attributes, border,
/// global variables), in both profiles.
fn same_as_zxbc(src: &str, base1: bool) {
    for p in [Profile::Debug, Profile::Release] {
        match differ::compare(src, &options(p, base1)) {
            Ok(Verdict::Same(_)) => {}
            Ok(Verdict::NoOracle) => {
                eprintln!("zxbc not installed (tools/zxbc-oracle.sh): comparison skipped");
                return;
            }
            r => panic!("{p:?}: {r:?}\n{src}"),
        }
    }
}

/// Is the pixel (x, y) (y from the top) set?
fn pixel(scr: &[u8], x: usize, y: usize) -> bool {
    let a = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | (x >> 3);
    scr[a] & (0x80 >> (x & 7)) != 0
}

/// A key event: these keys held for `hold` frames, then none for `gap`.
#[derive(Clone)]
struct Press {
    keys: Vec<zx::Key>,
    hold: u64,
    gap: u64,
}

fn press(keys: &[zx::Key]) -> Press {
    Press { keys: keys.to_vec(), hold: 4, gap: 6 }
}

/// Run a call (interrupts on) typing `presses` from frame 10 on; the
/// session when it returns (or after `max_frames`).
fn run_typing(mut s: Session, presses: &[Press], max_frames: u64) -> (Session, bool) {
    let f0 = s.machine.frame_count();
    let mut at = f0 + 10;
    let mut events: Vec<(u64, Vec<zx::Key>, bool)> = Vec::new();
    for p in presses {
        events.push((at, p.keys.clone(), true));
        events.push((at + p.hold, p.keys.clone(), false));
        at += p.hold + p.gap;
    }
    let mut next = 0;
    while !s.done() && s.machine.frame_count() < f0 + max_frames {
        while next < events.len() && s.machine.frame_count() >= events[next].0 {
            for k in &events[next].1 {
                s.machine.key(*k, events[next].2);
            }
            next += 1;
        }
        s.step();
    }
    let done = s.done();
    (s, done)
}

fn screen(m: &zx::Machine) -> Vec<u8> {
    (0x4000u16..0x5B00).map(|a| m.peek(a)).collect()
}

/// The keys of a text (letters, digits, space; capitals with CAPS SHIFT).
fn typing(text: &str) -> Vec<Press> {
    use zx::Key::*;
    let mut v = Vec::new();
    for c in text.chars() {
        let k = match c.to_ascii_lowercase() {
            'a' => A, 'b' => B, 'c' => C, 'd' => D, 'e' => E, 'f' => F, 'g' => G, 'h' => H, 'i' => I, 'j' => J,
            'k' => K, 'l' => L, 'm' => M, 'n' => N, 'o' => O, 'p' => P, 'q' => Q, 'r' => R, 's' => S, 't' => T,
            'u' => U, 'v' => V, 'w' => W, 'x' => X, 'y' => Y, 'z' => Z, '0' => N0, '1' => N1, '2' => N2, '3' => N3,
            '4' => N4, '5' => N5, '6' => N6, '7' => N7, '8' => N8, '9' => N9, ' ' => Space,
            '\n' => Enter,
            '\x08' => {
                v.push(press(&[Caps, N0]));
                continue;
            }
            _ => panic!("no key for {c:?}"),
        };
        v.push(if c.is_ascii_uppercase() { press(&[Caps, k]) } else { press(&[k]) });
    }
    v
}

/// A program reading the keyboard, typed into the same way in zxc's
/// build and zxbc's: the screens (pixels and attributes) afterwards, the
/// programs finished or not alike.
fn same_as_zxbc_typing(src: &str, presses: &[Press], frames: u64) {
    same_as_zxbc_typing_with(src, presses, frames, false);
}

/// `same_as_zxbc_typing`, `base1`: with array and string base 1 and any
/// case (both compilers).
fn same_as_zxbc_typing_with(src: &str, presses: &[Press], frames: u64, base1: bool) {
    let Some((img, org)) = zxbc_image(src, &zxbc_options(base1)) else {
        eprintln!("zxbc not installed (tools/zxbc-oracle.sh): comparison skipped");
        return;
    };
    let (theirs, their_done) = run_typing(Session::from_image(&img, org, true), presses, frames);
    for p in [Profile::Debug, Profile::Release] {
        let b = build_with(src, &options(p, base1));
        let (ours, our_done) = run_typing(Session::new(&b, None, true), presses, frames);
        let (a, z) = (screen(&ours.machine), screen(&theirs.machine));
        assert!(
            a == z,
            "{p:?}: the screen differs from zxbc's:\n--- zxc\n{}--- zxbc\n{}\n{src}",
            zxc::run::screen_text(&ours.machine),
            zxc::run::screen_text(&theirs.machine)
        );
        assert_eq!(our_done, their_done, "{p:?}: finished\n{src}");
    }
}

const INPUT_NAME: &str = "#include <input.bas>
DIM s AS String
CLS
INK 2: PAPER 6
PRINT AT 2, 3; \"Name? \";
PRINT AT 2, 12; PAPER 1; \"  \";
PRINT AT 2, 9;
s = input(5)
PRINT \"X\";
PRINT AT 10, 0; \"[\"; s; \"]\"; LEN(s)
";

/// input.bas against zxbc's: echo, cursor, DELETE, the length limit,
/// ENTER rubbing the line out, the colours.
#[test]
fn input_reads_a_line_as_zxbc_does() {
    for text in ["", "ab", "abc", "ab\n", "aBc\x08d\n", "abcdefg", "abcdefg\n", "\n", "\x08a\n", "ab\x08\x08\x08x\n", "Hi 42\n"] {
        same_as_zxbc_typing(INPUT_NAME, &typing(text), 700);
    }
}

/// The line wrapping onto the next row (and DELETE back across it), and
/// keys other than letters: symbols, CAPS SHIFT codes that do nothing,
/// CAPS LOCK, EXTEND MODE.
#[test]
fn input_wraps_and_ignores_control_keys() {
    use zx::Key::*;
    let src = "#include <input.bas>
DIM s AS String
CLS
PRINT AT 4, 28;
s = input(10)
PRINT \"X\";
PRINT AT 10, 0; \"[\"; s; \"]\"; LEN(s)
DIM i AS UByte
FOR i = 1 TO LEN(s): PRINT CODE s(i - 1); \" \";: NEXT i
";
    let cases: Vec<Vec<Press>> = vec![
        vec![],
        typing("abcdef"),
        typing("abcdef\n"),
        typing("abcdef\x08\x08"),
        typing("abcdef\x08\x08\n"),
        vec![press(&[Sym, C]), press(&[Sym, P]), press(&[Sym, Z]), press(&[Sym, N0]), press(&[Enter])],
        vec![press(&[Caps, N5]), press(&[Caps, N8]), press(&[Caps, N1]), press(&[Caps, N3]), press(&[Caps, N4]), press(&[Caps, N9]), press(&[Caps, Space]), press(&[A]), press(&[Enter])],
        vec![press(&[Caps, N2]), press(&[A]), press(&[B]), press(&[Enter])],
        vec![press(&[Caps, Sym]), press(&[A]), press(&[Enter])],
    ];
    for p in cases {
        same_as_zxbc_typing(src, &p, 700);
    }
}

/// The cursor is a printed space (over what was there); a key waiting
/// before input() starts is dropped; a held key repeats as the ROM's
/// keyboard does (LAST K).
#[test]
fn input_cursor_stale_key_and_repeat() {
    let src = "#include <input.bas>
DIM s AS String
CLS
PRINT AT 4, 0; \"HELLOWORLD\"
PRINT AT 4, 2;
POKE 23560, 122: POKE 23611, PEEK 23611 bOR 32
s = input(3)
PRINT AT 10, 0; \"[\"; s; \"]\"; LEN(s)
";
    for text in ["", "q", "qrst", "qrst\x08", "q\n"] {
        same_as_zxbc_typing(src, &typing(text), 600);
    }
    for text in ["a", "a\n"] {
        let mut p = typing(text);
        p[0].hold = 60;
        same_as_zxbc_typing(INPUT_NAME, &p, 700);
    }
}

/// input.bas with string base 1 and any case (zxbc's --sinclair
/// language): the line it returns starts at index 1. (zxbc's input.bas
/// rubs out the wrong characters with DELETE in this language, and its
/// line then differs; zxc's DELETE works as with base 0.)
#[test]
fn input_with_string_base_1() {
    let src = "#include <input.bas>
DIM s AS String
CLS
PRINT AT 3, 2;
s = input(6)
PRINT AT 10, 0; \"[\"; s; \"]\"; LEN(s)
IF LEN(s) THEN PRINT s(1); s(LEN(s))
";
    for text in ["", "ab\n", "aBc d\n", "abcdefgh\n", "\x08a\n"] {
        same_as_zxbc_typing_with(src, &typing(text), 700, true);
    }
    for p in [Profile::Debug, Profile::Release] {
        let b = build_with(src, &options(p, true));
        let (s, done) = run_typing(Session::new(&b, None, true), &typing("aBc\x08d\x08\x08xy\n"), 700);
        assert!(done, "{p:?}");
        let text = zxc::run::screen_text(&s.machine);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[3].trim_end(), "", "{p:?}: the line is not rubbed out\n{text}");
        assert_eq!(lines[10].trim_end(), "[axy]3", "{p:?}\n{text}");
        assert_eq!(lines[11].trim_end(), "ay", "{p:?}\n{text}");
    }
}

/// The library programs of the corpus (tests/basic/compat/lib_*.bas,
/// which basic_corpus.rs runs in the debug profile) in the release
/// profile, and the libraries with zxbc's --sinclair language.
#[test]
fn library_programs_match_zxbc_in_release() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/basic/compat");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !(name.starts_with("lib_") && name.ends_with(".bas")) {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        match differ::compare(&src, &options(Profile::Release, false)) {
            Ok(Verdict::Same(_)) => n += 1,
            Ok(Verdict::NoOracle) => {
                eprintln!("zxbc not installed (tools/zxbc-oracle.sh): comparison skipped");
                return;
            }
            r => panic!("{name}: {r:?}"),
        }
    }
    assert!(n >= 11, "only {n} library programs");
}

const ALL_LIBRARIES: &str = "#include <sinclair.bas>
#include <hex.bas>
#include <memcopy.bas>
#include <putchars.bas>
#include <scroll.bas>
#include <winscroll.bas>
#include <puttile.bas>
#include <fastplot.bas>
#include <print42.bas>
#include <print64.bas>
#include <random.bas>
";

/// Every library together, with string and array base 1 and any case
/// (what zxbc's --sinclair changes in the language) and without.
#[test]
fn libraries_together_and_with_base_1() {
    let body = "DIM i AS UInteger
CLS
PRINT hex(48879); \" \"; hex16(4660); \" \"; hex8(171)
PRINT AT 3, 5; \"ab\";
PRINT pos(); \" \"; csrlin()
FOR i = 0 TO 99: POKE 50000 + i, i * 3: NEXT i
MemMove(50000, 50002, 10)
MemSet(50020, 7, 3)
FOR i = 0 TO 23: PRINT PEEK(50000 + i); \" \";: NEXT i
putChars(2, 10, 3, 2, 50000)
paint(2, 10, 3, 2, 23)
putTile(10, 10, 50000)
fastPlotXORAttr(100, 100, 66)
ScrollRight(0, 0, 255, 100)
WinScrollLeft(10, 0, 20, 3)
printat42(20, 0): print42(\"  \" + CHR$(144))
printat64(21, 0): print64(\"   \")
PRINT AT 22, 0; ATTR(0, 0); POINT(0, 0); PEEK(23675) = 88 AND PEEK(23676) = 255
";
    let src = format!("{ALL_LIBRARIES}{body}");
    for base1 in [false, true] {
        same_as_zxbc(&src, base1);
    }
}

/// print42's places, wrapping, control codes, colours and UDGs, as
/// zxbc's (spaces and UDGs only: the font is zxc's own).
#[test]
fn print42_places_and_colours_as_zxbc() {
    same_as_zxbc(
        "#include <print42.bas>
DIM i AS UInteger
DIM u AS UInteger
DIM s AS String
FOR i = 0 TO 6143: POKE 16384 + i, (i * 37) bAND 255: NEXT i
FOR i = 0 TO 767: POKE 22528 + i, i bAND 127: NEXT i
u = PEEK(23675) + 256 * PEEK(23676)
FOR i = 0 TO 167: POKE u + i, (i * 73 + 11) bAND 255: NEXT i
print42(\"  \")
printat42(1, 1)
POKE 23693, 9
print42(\" \" + CHR$(144) + \" \" + CHR$(145) + CHR$(146) + CHR$(147) + \"   \" + CHR$(164))
printat42(2, 41)
POKE 23693, 21
print42(\"  \" + CHR$(150) + CHR$(8) + CHR$(8) + CHR$(8) + CHR$(151))
printat42(3, 0)
print42(\" \" + CHR$(13) + \" \" + CHR$(22) + CHR$(5) + CHR$(5) + \" \")
printat42(30, 5)
print42(\" \")
printat42(7, 50)
print42(\" \")
printat42(23, 41)
print42(\"  \")
printat42(9, 0)
print42(CHR$(8) + \" \")
printat42(0, 0)
print42(CHR$(8) + CHR$(160))
printat42(10, 3)
print42(CHR$(22) + CHR$(13) + CHR$(4) + \" \")
print42(CHR$(4) + CHR$(145))
print42(\"\")
printat42(15, 0)
FOR i = 1 TO 50: s = s + CHR$(144 + i MOD 21): NEXT i
print42(s)
print42(s)
printat42(20, 20)
print42(CHR$(13) + CHR$(13) + CHR$(13) + CHR$(13) + CHR$(13) + \" \")
",
        false,
    );
}

/// print64's places, wrapping, control codes and colours, as zxbc's
/// (spaces only: the font is zxc's own).
#[test]
fn print64_places_and_colours_as_zxbc() {
    same_as_zxbc(
        "#include <print64.bas>
DIM i AS UInteger
DIM s AS String
FOR i = 0 TO 6143: POKE 16384 + i, (i * 37) bAND 255: NEXT i
FOR i = 0 TO 767: POKE 22528 + i, i bAND 127: NEXT i
print64(\"   \")
printat64(1, 1)
POKE 23693, 9
print64(\"     \")
printat64(2, 63)
POKE 23693, 21
print64(\"   \")
printat64(3, 0)
print64(\" \" + CHR$(13) + \" \" + CHR$(22) + CHR$(5) + CHR$(5) + \" \")
printat64(30, 5)
print64(\" \")
printat64(7, 70)
print64(\" \")
printat64(23, 63)
print64(\"  \")
printat64(10, 3)
print64(CHR$(22) + CHR$(13) + CHR$(4) + \" \")
print64(\"\")
printat64(15, 0)
FOR i = 1 TO 70: s = s + \" \": NEXT i
print64(s)
print64(s)
printat64(20, 20)
print64(CHR$(13) + CHR$(13) + CHR$(13) + CHR$(13) + CHR$(13) + \" \")
",
        false,
    );
}

/// Every character 32-127 printed one after another by `lib` (`width`
/// pixels each, `per_row` to a line): the glyphs (rows of `width` bits),
/// and nothing drawn outside them. Same in both profiles.
fn glyphs(lib: &str, width: usize, per_row: usize) -> Vec<Vec<u8>> {
    let src = format!("#include <{lib}.bas>\nDIM c AS UByte\nCLS\nFOR c = 32 TO 127\n    {lib}(CHR$(c))\nNEXT c\n");
    let mut first: Option<Vec<Vec<u8>>> = None;
    for p in [Profile::Debug, Profile::Release] {
        let r = ours(&src, &options(p, false));
        let mut gs = Vec::new();
        let mut inside = vec![false; 256 * 192];
        for i in 0..96 {
            let (x0, y0) = ((i % per_row) * width, (i / per_row) * 8);
            let mut g = Vec::new();
            for y in y0..y0 + 8 {
                let mut row = 0u8;
                for x in x0..x0 + width {
                    inside[y * 256 + x] = true;
                    row = row << 1 | pixel(&r.screen, x, y) as u8;
                }
                g.push(row);
            }
            gs.push(g);
        }
        for y in 0..192 {
            for x in 0..256 {
                assert!(inside[y * 256 + x] || !pixel(&r.screen, x, y), "{lib}: pixel ({x}, {y}) outside the characters");
            }
        }
        // The colours: ATTR_P (CLS: black on white) where it printed.
        assert!(r.screen[6144..].iter().all(|&a| a == 0x38), "{lib}: attributes");
        match &first {
            None => first = Some(gs),
            Some(f) => assert_eq!(f, &gs, "{lib}: the release build draws other glyphs"),
        }
    }
    first.unwrap()
}

fn check_font(lib: &str, gs: &[Vec<u8>]) {
    assert!(gs[0].iter().all(|&r| r == 0), "{lib}: the space is not blank");
    for (i, g) in gs.iter().enumerate().skip(1) {
        let c = (32 + i as u8) as char;
        assert!(g.iter().any(|&r| r != 0), "{lib}: {c:?} is blank");
        if let Some(j) = gs[1..i].iter().position(|h| h == g) {
            panic!("{lib}: {c:?} looks like {:?}", (33 + j as u8) as char);
        }
    }
}

/// print42's own font: 6 pixels across, 42 characters to a line; every
/// printable character drawn and told apart from the others.
#[test]
fn print42_draws_its_own_font() {
    let gs = glyphs("print42", 6, 42);
    check_font("print42", &gs);
}

/// print64's own font: 4 pixels across, 64 characters to a line.
#[test]
fn print64_draws_its_own_font() {
    let gs = glyphs("print64", 4, 64);
    check_font("print64", &gs);
}

/// The flags a program prints on its first line, all "1".
fn all_ones(lib: &str, src: &str) {
    for p in [Profile::Debug, Profile::Release] {
        let r = ours(src, &options(p, false));
        let line = r.text.lines().next().unwrap_or("").trim_end().to_string();
        assert!(!line.is_empty() && line.split(' ').all(|f| f == "1"), "{p:?}: {lib}: {line}\n{}\n{src}", r.text);
    }
}

/// random.bas (zxc's numbers, not zxbc's): randomLimit covers 0 to its
/// limit evenly, RANDOMIZE makes the numbers repeat.
#[test]
fn random_is_in_range_and_repeatable() {
    all_ones(
        "random",
        "#include <random.bas>
DIM hits(10) AS UInteger
DIM i AS UInteger
DIM r, lo, hi AS UByte
DIM even, zero, wide, again, other AS UByte
DIM a, b, c AS ULong
DIM f, g AS Fixed
RANDOMIZE 1234
FOR i = 1 TO 2200
    r = randomLimit(10)
    IF r > 10 THEN r = 10: hits(r) = 9999
    hits(r) = hits(r) + 1
NEXT i
even = 1
FOR i = 0 TO 10: IF hits(i) < 120 OR hits(i) > 280 THEN even = 0
NEXT i
zero = 1: lo = 255: hi = 0
FOR i = 1 TO 500
    IF randomLimit(0) <> 0 THEN zero = 0
    r = randomLimit(255)
    IF r < lo THEN lo = r
    IF r > hi THEN hi = r
NEXT i
wide = lo < 8 AND hi > 247
RANDOMIZE 99: a = randInt(): f = randFixed()
RANDOMIZE 99: b = randInt(): g = randFixed()
again = a = b AND f = g
RANDOMIZE 100: c = randInt()
other = c <> a AND randInt() <> c
CLS
PRINT even; \" \"; zero; \" \"; wide; \" \"; again; \" \"; other
FOR i = 0 TO 10: PRINT hits(i); \" \";: NEXT i
",
    );
}

/// alloc.bas on zxc's heap: everything given back is free again (the
/// free blocks join), allocate fails cleanly when nothing is big enough,
/// reallocate keeps the bytes, callocate zeroes, deallocate(0) is
/// nothing.
#[test]
fn alloc_gives_every_byte_back() {
    all_ones(
        "alloc",
        "#include <alloc.bas>
SUB test
    DIM a, b, c, m0, i AS UInteger
    DIM f(12) AS UByte
    m0 = memavail()
    f(0) = maxavail() = m0 AND m0 > 4000
    f(1) = allocate(m0 + 1) = 0 AND memavail() = m0
    a = allocate(m0)
    f(2) = a <> 0 AND memavail() = 0 AND allocate(1) = 0
    deallocate(a)
    f(3) = memavail() = m0
    a = allocate(100): b = allocate(100): c = allocate(100)
    deallocate(b)
    f(4) = memavail() = m0 - 206 AND maxavail() = m0 - 306
    deallocate(a): deallocate(c)
    f(5) = memavail() = m0 AND maxavail() = m0
    a = allocate(100)
    FOR i = 0 TO 99: POKE a + i, i: NEXT i
    b = reallocate(a, 50)
    f(6) = b = a AND PEEK(b + 49) = 49
    c = allocate(10)
    a = reallocate(b, 300)
    f(7) = 1
    FOR i = 0 TO 49: IF PEEK(a + i) <> i THEN f(7) = 0
    NEXT i
    deallocate(a): deallocate(c)
    f(8) = memavail() = m0
    a = allocate(100)
    f(9) = reallocate(a, 60000) = 0 AND memavail() = m0
    a = allocate(50)
    FOR i = 0 TO 49: POKE a + i, 255: NEXT i
    deallocate(a)
    b = callocate(50)
    f(10) = 1
    FOR i = 0 TO 49: IF PEEK(b + i) <> 0 THEN f(10) = 0
    NEXT i
    deallocate(b)
    deallocate(0)
    a = reallocate(0, 10)
    f(11) = a <> 0 AND reallocate(a, 0) = 0
    f(12) = memavail() = m0
    CLS
    FOR i = 0 TO 12: PRINT f(i); \" \";: NEXT i
    PRINT
    PRINT m0; \" \"; memavail(); \" \"; maxavail()
END SUB
test()
",
    );
}

/// Zero sizes and windows turned the wrong way round do nothing
/// (zxbc's MemCopy, MemSet, MemMove and putChars hang or write over
/// memory with a zero length: zxc's do nothing).
#[test]
fn zero_sizes_do_nothing() {
    let head = "#include <memcopy.bas>
#include <putchars.bas>
#include <winscroll.bas>
#include <scroll.bas>
DIM i AS UInteger
FOR i = 0 TO 6911: POKE 16384 + i, (i * 37 + (i SHR 8) * 11) bAND 255: NEXT i
FOR i = 0 TO 99: POKE 50000 + i, i: NEXT i
";
    let ops = "MemCopy(50000, 50010, 0): MemMove(50000, 50010, 0): MemMove(50010, 50000, 0): MemSet(50000, 9, 0)
putChars(3, 3, 0, 2, 50000): putChars(3, 3, 2, 0, 50000): getChars(3, 3, 0, 0, 50020)
putCharsOverMode(3, 3, 0, 1, 1, 50000)
paint(1, 1, 0, 5, 7): paint(1, 1, 5, 0, 7): paintData(1, 1, 0, 1, 50000): getPaintData(1, 1, 0, 0, 50030)
WinScrollLeft(2, 2, 0, 5): WinScrollRight(2, 2, 5, 0): WinScrollUp(2, 2, 0, 5): WinScrollDown(2, 2, 5, 0)
ScrollLeft(100, 50, 90, 60): ScrollRight(10, 60, 20, 50): ScrollUp(100, 50, 90, 60): ScrollDown(10, 60, 20, 50)
ScrollLeftAligned(100, 50, 90, 60): ScrollRightAligned(10, 60, 20, 50)
ScrollUpAligned(100, 50, 90, 60): ScrollDownAligned(10, 60, 20, 50)
ScrollLeft(0, 192, 255, 255): ScrollUp(0, 200, 255, 220)
";
    let tail = "MemCopy(50000, 16384 + 6000, 100)\n";
    for p in [Profile::Debug, Profile::Release] {
        let want = ours(&format!("{head}{tail}"), &options(p, false));
        let got = ours(&format!("{head}{ops}{tail}"), &options(p, false));
        assert!(got.screen == want.screen, "{p:?}: something changed:\n{}", got.text);
    }
}

/// lcase.bas and ucase.bas (older zxbc includes; zxbc 1.19 has neither)
/// give string.bas's LCase and UCase, together without duplicates.
#[test]
fn lcase_and_ucase_include_the_string_functions() {
    for p in [Profile::Debug, Profile::Release] {
        let r = ours("#include <lcase.bas>\n#include <ucase.bas>\n#include <lcase.bas>\nCLS\nPRINT LCase(\"HeLLo 1\"); UCase(\"wOrld 2\")\n", &options(p, false));
        assert_eq!(r.text.lines().next().unwrap().trim_end(), "hello 1WORLD 2", "{p:?}");
    }
}

/// string.bas: every function zxbc's has, with its results at the edges
/// ("" either side, not found, a longer needle) and its result types,
/// as zxbc's. With string base 1 too: the library keeps its own base 0
/// (`#pragma push(string_base)`), as zxbc's positions do.
#[test]
fn string_functions_as_zxbc_with_either_string_base() {
    let src = "#include <string.bas>
DIM a$ AS String
DIM h$ AS String
DIM n$ AS String
CLS
PRINT left(\"hello\", 2); \"|\"; mid(\"hello\", 1, 3); \"|\"; right(\"hello\", 2); \"|\"; mid(\"hello\", 4, 9); \"|\"; mid(\"hello\", 9, 1); \"|\"; left(\"ab\", 0); \"|\"; right(\"ab\", 5)
PRINT \"[\"; right(\"ab\", 2); \"][\"; right(\"ab\", 3); \"][\"; left(\"ab\", 5); \"][\"; mid(\"ab\", 0, 5); \"][\"; mid(\"abc\", 2, 9); \"][\"; right(\"\", 0); \"]\"
PRINT strpos(\"hello world\", \"o\"); \" \"; strpos(\"hello\", \"z\"); \" \"; strpos(\"hello\", \"he\"); \" \"; strpos(\"hello\", \"\"); \" \"; strpos(\"\", \"a\"); \" \"; strpos(\"\", \"\"); \" \"; strpos(\"ab\", \"abc\"); \" \"; strpos(\"aab\", \"ab\")
h$ = \"abcabc\": n$ = \"bc\"
PRINT strpos2(h$, n$); \" \";
n$ = \"\": PRINT strpos2(h$, n$); \" \";
n$ = \"x\": PRINT strpos2(h$, n$)
PRINT inStr(\"hello world\", \"o\"); inStr(\"hello\", \"z\"); inStr(\"hello\", \"\"); inStr(\"\", \"a\"); inStr(\"\", \"\")
PRINT inStr(\"a\", \"a\") * 200; \" \"; isdigit(\"5\") - 2; \" \"; strpos(\"a\", \"b\") + 1
a$ = \"Hello World 12 az{@[`AZ\"
ucase2(a$): PRINT a$
lcase2(a$): PRINT a$
PRINT UCase(\"abc{\"); LCase(\"ABC@\")
PRINT \"[\"; ltrim(\"  xx  \", \" \"); \"][\"; rtrim(\"  xx  \", \" \"); \"][\"; trim(\"  xx  \", \" \"); \"]\"
PRINT \"[\"; ltrim(\"abab\", \"ab\"); \"][\"; rtrim(\"xxabab\", \"ab\"); \"][\"; trim(\"**x**\", \"*\"); \"][\"; trim(\"\", \" \"); \"][\"; ltrim(\"ab\", \"\"); \"]\"
PRINT \"[\"; trim(\"   x   \", \"  \"); \"][\"; rtrim(\"baaa\", \"aa\"); \"][\"; ltrim(\"x\", \"xyz\"); \"]\"
PRINT isdigit(\"5\"); isdigit(\"a\"); isdigit(\"\"); isdigit(\"55a\"); isdigit(\"/\"); isdigit(\":\"); \" \"; isletter(\"a\"); isletter(\"Z\"); isletter(\"5\"); isletter(\"ab\"); isletter(\"\"); isletter(\"@\"); isletter(\"[\"); isletter(\"`\"); isletter(\"{\")
";
    for base1 in [false, true] {
        same_as_zxbc(src, base1);
    }
}

/// zxc's library SUBs and FUNCTIONs answer to any spelling in a
/// case-sensitive program (`MID`, `Left`, `SetAttr`, `POS`), as zxbc's
/// do; attr.bas's attraddr and setattr (no range checks, as zxbc's).
#[test]
fn library_names_in_any_case_and_attr_functions() {
    let src = "#include <string.bas>
#include <attr.bas>
#include <pos.bas>
#include <csrlin.bas>
DIM p(1) AS UByte
CLS
PRINT MID(\"hello\", 1, 2); Left(\"abc\", 1); RIGHT(\"xyz\", 2); STRPOS(\"ab\", \"b\"); InStr(\"ab\", \"c\"); LTRIM(\"  a\", \" \"); IsDigit(\"7\"); UCASE(\"q\"); lCase(\"Q\")
SetAttr(3, 3, 9): PRINT AttrAddr(1, 1); \" \"; PEEK(AttrAddr(3, 3))
PRINT POS(); CsrLin()
setattr(2, 3, 66)
setattr(23, 31, 5)
PRINT attraddr(0, 0); \" \"; attraddr(2, 3); \" \"; attraddr(23, 31); \" \"; attr(2, 3); \" \"; PEEK(22528 + 67)
PRINT attraddr(24, 0); \" \"; attraddr(0, 32); \" \"; attraddr(1, 33)
setattr(0, 32, 4)
PRINT PEEK(22528 + 32)
";
    same_as_zxbc(src, false);
}

/// pos() and csrlin() where PRINT AT (or CLS) placed the position at
/// column 0 (0 and that row, as zxbc's) and where a newline or a full
/// line took it there (32 and the line before); AT row, 32 is the end
/// of the row. With string base 1 and any case too.
#[test]
fn pos_and_csrlin_after_at_column_0() {
    let src = "#include <pos.bas>
#include <csrlin.bas>
DIM p(14) AS UByte
DIM r(14) AS UByte
DIM i AS UByte
CLS
PRINT AT 5, 0;: p(1) = pos(): r(1) = csrlin()
PRINT AT 5, 0: p(2) = pos(): r(2) = csrlin()
PRINT AT 5, 31; \"x\";: p(3) = pos(): r(3) = csrlin()
PRINT AT 7, 3; \"ab\"; AT 8, 0;: p(4) = pos(): r(4) = csrlin()
PRINT AT 0, 0;: p(5) = pos(): r(5) = csrlin()
PRINT AT 9, 20; \"q\"; TAB 0;: p(6) = pos(): r(6) = csrlin()
PRINT AT 10, 20;,;: p(7) = pos(): r(7) = csrlin()
CLS: p(8) = pos(): r(8) = csrlin()
PRINT \"abc\": p(9) = pos(): r(9) = csrlin()
PRINT AT 23, 0;: p(10) = pos(): r(10) = csrlin()
PRINT AT 12, 0; \"\": p(11) = pos(): r(11) = csrlin()
PRINT AT 21, 5;: PRINT: p(12) = pos(): r(12) = csrlin()
PRINT AT 5, 32;: p(13) = pos(): r(13) = csrlin()
PRINT AT 6, 4; TAB 0;: p(14) = pos(): r(14) = csrlin()
PRINT AT 14, 0;
FOR i = 1 TO 14: PRINT p(i); \",\"; r(i); \" \";: NEXT i
";
    for base1 in [false, true] {
        same_as_zxbc(src, base1);
    }
}

/// A PRINT that ends with AT, TAB or a colour item (no `;` or `,`)
/// ends its line, as zxbc's (and Sinclair BASIC's): `PRINT AT 5, 0`
/// leaves the next PRINT on row 6.
#[test]
fn print_ending_with_at_tab_or_colour_ends_the_line() {
    let src = "CLS
PRINT AT 2, 3
PRINT \"a\"
PRINT AT 4, 3; TAB 6
PRINT \"b\"
PRINT AT 6, 3; INK 2
PRINT \"c\"
PRINT AT 8, 3; \"q\"; INK 2
PRINT \"d\"
PRINT AT 10, 3; BRIGHT 1
PRINT \"e\"
PRINT AT 12, 3; OVER 0; INVERSE 0; PAPER 7; FLASH 0
PRINT \"f\"
PRINT AT 14, 3; \"q\",
PRINT \"g\"
PRINT AT 15, 3; BOLD 1
PRINT \"h\"
PRINT AT 17, 3; ITALIC 1
PRINT \"i\"
PRINT AT 19, 3; TAB 40
PRINT \"j\"
PRINT AT 20, 31; \"q\"; AT 21, 0
PRINT \"k\"
";
    same_as_zxbc(src, false);
}

/// `#pragma push(name)` / `pop(name)` and options that hold from their
/// line on: string and array bases inside and outside a push, nested,
/// and a SUB compiled under the base where it stands, as zxbc's.
#[test]
fn pragma_push_pop_and_positional_bases() {
    let src = "DIM s$ AS String
DIM a(3) AS UByte
CLS
s$ = \"abcdef\"
a(0) = 10: a(1) = 11: a(2) = 12: a(3) = 13
PRINT s$(1 TO 2); a(1);
#pragma push(string_base)
#pragma push(array_base)
#pragma string_base = 1
#pragma array_base = 1
DIM b(3) AS UByte
b(1) = 21: b(3) = 23
PRINT \" \"; s$(1 TO 2); a(1); b(1);
#pragma push(string_base)
#pragma string_base = 0
PRINT \" \"; s$(1 TO 2);
#pragma pop(string_base)
PRINT \" \"; s$(1 TO 2);
#pragma pop(string_base)
#pragma pop(array_base)
PRINT \" \"; s$(1 TO 2); a(1); b(1); b(3)
SUB show()
    PRINT s$(2 TO 3);
END SUB
#pragma string_base = 1
SUB show1()
    PRINT s$(2 TO 3);
END SUB
#pragma string_base = 0
show(): PRINT \" \";: show1(): PRINT \" \"; s$(2 TO 3)
";
    same_as_zxbc(src, false);
}
