# zx-pack

The game build pipeline for Ferrite: ZX0 compression, Z80 decompressors, a
TAP/TZX builder (BASIC loader, loading screen, compressed blocks, turbo
loader) and a manifest-driven `build` that assembles a game with `z80-asm` and
writes its tapes (and, with `formats = ["wav"]`, the tape as audio).

Its dependencies are `z80-asm` (this workspace, dependency-free) and
`zx-tape` (the `.wav` writer, `Tape::to_wav`; the tests also use its decoder).
`#![forbid(unsafe_code)]`.

```rust
use zx_pack::{build, LoaderOptions, Manifest, TapeBuilder, TapeInfo, Turbo, zx0};

// Compression
let packed = zx0::compress(&data);                         // optimal, forward, v2
let c = zx0::compress_with(&data, &zx0::Options::backwards()); // c.data, c.delta
let back = zx0::decompress(&packed)?;

// Tapes
let mut t = TapeBuilder::new("mygame");
t.basic_loader(LoaderOptions { entry: Some(32768), border: Some(0), paper: Some(0), ink: Some(7), ..Default::default() });
t.loading_screen(&scr);                                    // 6912 bytes
t.code_compressed("code", 32768, &code);                   // or t.code(...) to store as is
t.info(TapeInfo { title: Some("My Game".into()), author: Some("Me".into()), year: Some("2026".into()), ..Default::default() });
let tap = t.to_tap();
let tzx = t.to_tzx(Some(Turbo::x3()));                     // None: standard-speed .tzx

// A whole game from a manifest
let m = Manifest::parse(&std::fs::read_to_string("ferrite-game.toml")?)?;
let out = build(&m, &|path| std::fs::read(path))?;         // out.files, out.symbols, out.report
```

| Module | What |
|---|---|
| `zx0` | `compress`, `compress_with` (`Options { backwards, classic, quick, window }` -> `Compressed { data, delta }`), `decompress`, `decompress_with`, `block_stats` |
| `routines` | Z80 source of the decompressors (`DZX0`, `DZX0_BACK`), `dzx0(org)` / `dzx0_back(org)` assembled bytes, `dzx0_tstates` (exact cost of a call) |
| `TapeBuilder` | `new`, `basic_loader`, `loading_screen`, `code`, `code_compressed`, `code_bank`, `info`, `target`, `to_tap`, `to_tzx`, `try_to_tap`, `try_to_tzx`, `layout`, `tape_seconds` |
| `turbo` | `Turbo` (pulse timings, `x2()`, `x3()`, `speed(f)`, `with_stripes`), the loader source and its constants |
| `build`, `Manifest` | the manifest format and the pipeline; `BuildOutput { files, symbols, entry, report }`, `Report` (`Display`) |
| `banks` | resources for Kit 2's `bk_load`: `layout(res, banks, prefix)` -> `ResourceLayout { entries, banks, asm }` (see [128K bank blocks](#128k-bank-blocks-and-the-resource-table)) |

`to_tap`/`to_tzx` have the agreed signatures and panic if the blocks cannot
be laid out (overlapping blocks, no room for the boot code); `try_to_tap` /
`try_to_tzx` return the `BuildError` instead, and `build` uses those.

## ZX0

Written from the format description in the original repository's README
(Einar Saukas, <https://github.com/einar-saukas/ZX0>); no code was taken from
it. A stream mixes bytes with bits; bits are read most significant first from
"bit bytes" taken from the stream when needed:

```
literal              0  Elias(length)  byte[1] ... byte[length]
copy, last offset    0  Elias(length)
copy, new offset     1  Elias(MSB+1)  LSB  Elias(length-1)
```

* One bit tells the blocks apart: literals never follow literals and "last
  offset" only follows a literal. The first block is a literal without the
  bit. The last offset starts at 1.
* Numbers are *interlaced* Elias gamma: `0 b 0 b ... 1` (a "continue" flag
  before each data bit below the leading 1, then "stop").
* `MSB = (offset-1) / 128` (offsets 1..32640); the LSB byte holds the other 7
  bits, as `127 - (offset-1) % 128`, in bits 7-1, and its bit 0 is the first
  bit of the following `Elias(length-1)`. `MSB+1 = 256` ends the stream.
* Version 2 (default) stores the data bits of `Elias(MSB+1)` inverted, so a
  Z80 decoder builds the negative offset directly; `classic: true` writes the
  version 1 stream.
* Backwards streams: the data is compressed reversed and the stream stored
  reversed; Elias flags are inverted (1 = continue), the MSB is not, and the
  LSB holds `(offset-1) % 128` as is. Decompression runs from the last byte
  down (`LDDR`), for blocks that end at the top of memory.
* `delta`: the compressed data may overlap the output if its last byte is at
  least `delta` bytes above the output's last byte (backwards: its first byte
  `delta` below the output's first). Computed by decoding the stream and
  tracking, for every byte written, how far the writes are ahead of the reads.
* Empty input gives an empty stream (the format cannot say "0 bytes").

### The compressor

`compress` is a forward dynamic programme over positions. The decoder state
that matters for the future is (position, last offset, last block a literal
or not); every position keeps its 32 cheapest such states ("arrivals"), each
with a back pointer. From each arrival: a literal run starts or extends (its
cost is recomputed from where the run began, so the Elias length is exact),
and after a literal, copies from the last offset of every length are tried.
Copies from a new offset only depend on the cost so far, so they come from the
cheapest arrival only: a hash chain over byte pairs (1024 steps) gives the
matches that are longer than every closer one, plus up to 32 others (they
matter for the "last offset" of later blocks; this took the ROM font from
2.3 % to 0 % above optimal), and every length up to 64 is tried, longer ones at
full length. A per-offset memo of match lengths keeps long runs linear.

`quick` is greedy: longest match in a 2176-byte window with 16 chain steps,
a last-offset copy whenever one is possible after a literal, one step of lazy
matching. Same format.

**Against the exact optimum.** `tests/common/exact.rs` computes the true
optimal stream size by dynamic programming over *every* decoder state (all
offsets, with exact Elias costs via per-distance-class monotone queues;
O(n x window)), independently of the library. On 2 KB slices of real data:

| input (2 KB slices) | optimal | zx-pack |
|---|---:|---:|
| ROM 0000-07FF / 1000-17FF / 3000-37FF | 1840 / 1716 / 1818 | 1840 / 1716 / 1818 |
| ROM font (768 bytes) | 426 | 426 |
| English text (1500) | 858 | 858 |
| screen pixels / attributes | 279 / 49 | 281 / 49 |
| boot screen, ramp with edits, random | 152 / 328 / 605 | 153 / 329 / 606 |
| Horace loading screen / code, Lighthouse, Wonky | 787 / 2013 / 1483 / 1134 | 791 / 2015 / 1483 / 1135 |
| **total** | **13488** | **13500 (+0.09 %)** |

The original `zx0` is an optimal parser too, so its output cannot be smaller
than the "optimal" column: zx-pack is within 0.1 % of it on this data (worst
single case +0.7 %).

**Ratios** (`cargo test -p zx-pack --test zx0 compression_ratios -- --nocapture`):

| input | bytes | zx0 | backwards | quick | |
|---|---:|---:|---:|---:|---:|
| 48K ROM | 16384 | 12483 | 12493 | 12981 | 76.2 % |
| 128K ROM 0 | 16384 | 12289 | 12240 | 12858 | 75.0 % |
| Horace Goes to the Tower loading screen | 6912 | 2023 | 2031 | 2259 | 29.3 % |
| Horace Goes to the Tower code | 31766 | 12247 | 12235 | 13225 | 38.6 % |
| Lighthouse of Doom code | 13418 | 7201 | 7157 | 7772 | 53.7 % |
| Wonky One Key code | 25395 | 11627 | 11559 | 12568 | 45.8 % |
| 48K boot screen | 6912 | 153 | 159 | 165 | 2.2 % |
| procedural screen | 6912 | 914 | 925 | 1119 | 13.2 % |
| English text | 2073 | 1148 | 1138 | 1190 | 55.4 % |
| random | 5000 | 5018 | 5019 | 5078 | 100.4 % |

(The game tapes are read from `/root/thingy/spectrum/games` when present.)
For comparison, the ZX0 README's one published figure is a 6912-byte
screen ("Cobra") compressed backwards to 2202 bytes (31.9 %); the Horace
loading screen compressed backwards here gives 2031 bytes (29.4 %). The optimal compressor takes 10-170 ms per
block in a debug test build.

**Interoperability.** The bit conventions (v2 MSB inversion, LSB
inversion, backwards flags, end marker, initial offset) follow the format
description; my encoder, the Rust decoder and both Z80 decoders agree on
every test input. Streams have **not** been cross-checked against the
original `zx0`/`dzx0` binaries (running them was not permitted here); do
that once before relying on exchanging files with other ZX0 tools.

## Z80 decompressors

`src/asm/dzx0.asm` (labels `dzx0` and `dzx0_standard`) and
`src/asm/dzx0_back.asm` (`dzx0_back`, `dzx0_standard_back`), Ferrite
assembler syntax, written for this crate:

```
        ld hl,compressed        ; forward: first byte
        ld de,destination
        call dzx0               ; HL, DE end just after the data

        ld hl,compressed_last   ; backwards: last bytes
        ld de,destination_last
        call dzx0_back
```

* Only AF, BC, DE, HL (no IX/IY, no shadow registers), two stack levels,
  interrupts can stay on. HL' and IY are untouched, so BASIC survives.
* The last offset is kept in the operand of an `LD HL,nn` (self-modifying),
  so a copy is `PUSH HL / LD HL,-offset / ADD HL,DE / LDIR / POP HL` instead
  of juggling the stack. The routines must run from RAM.
* The bit buffer is A with a sentinel bit; block flags and the first Elias
  flag of each length are read inline (most lengths are 1-3); longer Elias
  codes go through a shared `.flag`/`.more` loop.

| | size | T-states per output byte |
|---|---:|---|
| `dzx0` | 105 bytes | 75 on average (real data over 1 KB); 24 on runs/sparse screens, 46-60 on screens, ~101 on Z80 code, 109 on text |
| `dzx0_back` | 108 bytes | 1-5 % more |

Measured on the emulated 48K (code and data in uncontended RAM, interrupts
off), from the routine's first instruction to its final `RET`:

| input | bytes | T forward | T/byte | T backwards | T/byte |
|---|---:|---:|---:|---:|---:|
| 48K ROM | 16384 | 1653687 | 100.9 | 1718327 | 104.9 |
| boot screen | 6912 | 164892 | 23.9 | 164003 | 23.7 |
| procedural screen | 6912 | 315378 | 45.6 | 320119 | 46.3 |
| Horace loading screen | 6912 | 415276 | 60.1 | 413155 | 59.8 |
| Horace code (16 KB) | 16384 | 1086964 | 66.3 | 1126365 | 68.7 |
| Lighthouse code | 13418 | 1365272 | 101.7 | 1412223 | 105.2 |
| text | 2073 | 225483 | 108.8 | 230747 | 111.3 |

A full screen typically decompresses in 2-6 frames. `routines::dzx0_tstates`
models the routines' control flow instruction by instruction; the test checks
it equals the emulator's count exactly for every input, so the build report's
decompression times are exact (add contention if the data is in
$4000-$7FFF). For size, the original's "standard" routine is 68 bytes; these
trade about 37 bytes for the cheaper copy and the inline bit reads.

## Tape builder

`TapeBuilder` lays out the blocks first (`layout()` shows the result):

* **Compressed blocks** are decompressed in place. The compressed bytes are
  loaded so they end `delta` bytes after the block; if that would pass 64K
  or run into another block, the block is compressed backwards and loaded
  `delta` bytes below its start. Data that does not shrink is stored (with
  a note in the report).
* **Boot block.** When anything is compressed, or the tape is turbo, a small
  machine-code block is loaded first: the decompressor(s), the turbo loader
  if any, and straight-line code that loads each turbo block, decompresses
  each compressed block, restores the border from BORDCR, enables interrupts
  and `JP`s to the entry point (or returns to BASIC without one). It goes in
  the highest free gap of $8000-$FF57 (UDGs kept), else $5E00-$7FFF (not for
  turbo, see below), or at `boot_addr`.
* **CLEAR** goes just below the lowest block or the boot code. Blocks must be
  at $5E00 or above (room for the loader, its variables and stack), or inside
  the screen.
* **BASIC loader** (auto-run line 10, tokenised: keywords as single bytes,
  numbers as digits + 0x0E + the 5-byte integer form), for example:

  ```
  10 CLEAR 32767
  20 BORDER 0: PAPER 0: INK 7: CLS
  30 LOAD ""SCREEN$: POKE 23739,111
  40 LOAD ""CODE
  50 LOAD ""CODE
  60 LOAD ""CODE
  70 POKE 23739,244: RANDOMIZE USR 65240
  ```

  `POKE 23739,111` points channel S's output at a `RET` ($096F in both the 48K
  ROM and 128K ROM 1), so "Bytes: name" is not printed over the loading
  screen; 244 restores it ($09F4) before the program runs, so RST 16 printing
  works. `show_messages: true` leaves them on.
* **.tap**: header + data per block (ROM timings). **.tzx** (1.20): archive
  info (0x32: title, author, year, comment), hardware type (0x33: from
  `model`, or `models`/`best`, see [Machines](#machines-models-and-best)), then the same blocks as 0x10 (1000 ms pauses), or with turbo: BASIC,
  screen and boot block as 0x10, a text block (0x30), and each code block as
  a 0x11 turbo block (flag $FF, data, XOR checksum).
* **Bank blocks** (`code_bank`, manifest `bank = N`) come last, headerless,
  and the boot code loads them; see
  [128K bank blocks](#128k-bank-blocks-and-the-resource-table).
* `tape_seconds()` gives the playing time; the sample game's `.tap` plays in
  1:29 and its turbo `.tzx` in 1:12 (the ROM-speed loading screen dominates;
  code alone loads 3x faster).

## Turbo loader

`src/asm/turbo.asm`, 191 bytes, my own design. It loads TZX 0x11 blocks with
any timings `Turbo` accepts; the presets keep the ROM's 2168 T pilot (a
clear pilot) and scale the rest:

| preset | zero / one (T per half pulse) | sync | bytes/s | samples zero / one, threshold |
|---|---|---|---:|---|
| `Turbo::x2()` | 428 / 856 | 334 / 368 | 341 | 17.6 / 37.1, one if >= 28 |
| `Turbo::x3()` | 285 / 570 | 222 / 245 | 512 | 11.1 / 24.1, one if >= 18 |
| `Turbo::speed(3.4)` (fastest tested) | 251 / 502 | 196 / 216 | 581 | 9.6 / 21.0, one if >= 16 |

ROM loading is 171 bytes/s. Each turbo block has 1000 pilot pulses (0.62 s)
and a 50 ms pause; the boot block's pause is 100 ms.

* **Edges.** EAR (bit 6 of port $FE) is sampled every 44 T-states by
  `INC B / RET Z / IN A,(C) / XOR H / AND $40 / JR Z`, counting in B like the
  ROM (so Fuse-style auto-play detection, which Ferrite also uses, starts and
  stops the tape). B wrapping to 0 is a time-out. H holds the last level in
  bit 6 *and* the border colour in bits 0-2: an edge XORs H with
  `$40 | (colour1 ^ colour2)` and `OUT`s it, so stripes cost the same time
  whether they are on or off (off = both colours the border colour).
  Pilot edges stripe red/cyan, data edges blue/yellow.
* **Pilot and sync.** 128 edges in a row longer than half way between a one
  and a pilot pulse; then the first edge shorter than half way between sync
  and pilot is sync 1, and one more edge ends sync 2.
* **Bits.** Two edges, counted from one start value; a one if B passes the
  threshold. Both edges are inline in the data loop. The constants are
  computed in `turbo.rs` from the instruction timings: between the sample
  that sees an edge and the next wait's first sample there are 65 T (inside a
  bit), 103 T (between bits), 179 T (between bytes, after storing the byte,
  so the first bit's count starts 2 higher), 155 T (sync -> flag). The
  expected count is `(bit length - gap - 65) / 44 + 2`; the threshold is half
  way between zero and one, giving about 6 samples (~270 T) of margin at 3x.
  `Turbo::constants()` refuses timings where a half pulse is shorter than the
  longest gap plus a sample (edges could be missed) or zero and one are too
  close.
* **Bytes.** Flag must be $FF (else it keeps searching), data stored at IX
  with a running XOR in A', then the checksum. On a bad checksum or a time-out
  the boot code restores the border and reports `R Tape loading error`
  (RST 8). Uses AF, AF', BC, DE, HL, IX; not IY or HL'.
* **Uncontended memory only.** On a 48K or 128K the ULA delays the CPU's
  accesses to $4000-$7FFF during the picture, which stretches the 44 T loop
  unpredictably: the same tape loads from $6000 on a Pentagon (no
  contention) and fails on a 48K. The layout keeps the turbo boot block at
  $8000 or above and rejects `boot_addr` below it.

## 128K bank blocks and the resource table

**Bank blocks.** `[[block]] file = "bank1.bin" bank = 1` (or
`TapeBuilder::code_bank(name, bank, addr, data)`) puts a binary file into
128K RAM bank 0-7 at `addr` ($C000-$FFFF while the bank is paged in;
default $C000; the data must end at or before $10000). Assembled chunks
(`at`) are flat 64K and cannot be bank blocks. Banks 2 and 5 are refused:
the 128K always has them at $8000 and $4000. Bank 0 is the RAM at $C000
itself (128K only) and must not overlap a main block. Bank blocks are stored
as they are: the manifest-wide `compress` does not apply, and
`compress = true` on one is an error. An empty file (generators may make
empty banks) is left out of the tape, with a report note; the tape is then
the same as without the block. Errors name the manifest line.

On the tape they follow the main blocks as headerless data blocks (flag
$FF, 1000 ms pauses; turbo blocks on a turbo `.tzx`). The BASIC loader does
not load them; the **boot code** does, so a tape with bank blocks always
has boot code. After its `DI` (and, on a turbo tape, the turbo loads of the
main blocks), before decompressing anything:

1. It saves SP and switches to its own 48-byte stack (the last bytes of the
   boot block), so BASIC's stack and CLEAR may be anywhere.
2. Paging test: `OUT ($7FFD),$10` (bank 0, ROM 1), keep the byte at $C000;
   `$11` (bank 1), write its complement there; `$10`, compare. Unchanged:
   the 128K family (bank 1 keeps the complement). Changed: a 48K (or a 128K
   with paging locked by 48 BASIC); the byte is put back.
3. Each bank block (`ld a,bank / ld ix,addr / ld de,length / call bkload`,
   12 bytes): on a 128K `OUT ($1FFD),$04` (ROM 3 on a +2A/+3; a plain
   128K/+2/Pentagon decodes it as $7FFD, which the next OUT puts right),
   `OUT ($7FFD),$10|bank`, then LD-BYTES ($0556; A = $FF, carry set) or the
   turbo loader. On a 48K IX is set to $0000: the bytes go to the ROM and
   vanish (16K at most), so the tape is just read past. Each load starts
   with `DI` (LD-BYTES returns with interrupts on; ROM 1/3's IM 1 handler is
   harmless in between, the paging sequence is not). A failed load pages
   bank 0 back and stops with `R Tape loading error`. (BREAK during a ROM
   load stops with `D BREAK` as LD-BYTES does, with that bank still paged.)
4. `OUT ($7FFD),$10` (bank 0, ROM 1 or 3; nothing on a 48K), SP back, `DI`;
   then decompression and the jump to the entry as before.

The boot code (with its stack) must end at or below $C000 with bank
blocks: it is placed in the highest free gap of $8000-$BFFF (else
$5E00-$7FFF, not for turbo), and `boot` = an address whose code would pass
$C000 is an error. The bank part is 144 bytes (141 on a turbo tape; 48 of
them the stack) plus 12 per block: one bank block alone gives 161 bytes of
boot code, at $BF5F. `models`/`best` and the TZX hardware block are not
changed by bank blocks.

In the `Report`, bank blocks follow the main blocks with `bank: Some(n)`
(`None` for every other block) and the note "loaded by the boot code into
bank N; skipped on a 48K"; the boot code line says "bank loader +". Builds
without bank blocks report (and write) exactly what they did before
(`tests/banks.rs` checks the sample project's tapes byte for byte).

**The resource table** (`zx_pack::banks`) is for Kit 2's `bk_load`
(games/kit/bank.asm):

```rust
use zx_pack::banks::{layout, Place, Resource};
let l = layout(&[
    Resource::new("title", &scr, true, Place::Main),       // pack: ZX0 (forward)
    Resource::new("level1", &lvl, true, Place::AnyBank),
    Resource::new("music", &tune, false, Place::Bank(4)),
], &[1, 3, 4, 6], "res_")?;
// l.entries: name, symbol, bank (None = main RAM), addr_or_label, stored, raw, packed
// l.banks: (bank, image from $C000) for each bank given, in order (maybe empty)
// l.asm: the source to include; l.table_bytes(labels) the table as assembled
```

* `pack: true` stores the data as `zx0::compress` gives it (forward, v2:
  what `bk_dzx0` reads); data that does not shrink is stored as it is.
* Bank resources are packed one after another from $C000, 16384 bytes a
  bank: the `Bank(n)` ones first (n must be one of the banks given), then
  each `AnyBank` one in the first bank with room, in the order given. An
  error names the resource that does not fit. Banks 2 and 5 are refused.
* Write each image as a file and list it as a bank block; empty ones are
  left out of the tape.

`asm` (z80-asm syntax) holds `<PREFIX>COUNT equ n`, one
`<PREFIX><NAME> equ index` per resource (prefix and name upper-cased;
anything but letters, digits and `_` becomes `_`), the table at `BK_RES`
and the main-RAM resources' bytes, wherever the including file puts them:

```
RES_COUNT equ 3
RES_TITLE equ 0                 ; title: main RAM, 85 bytes, zx0 of 6912
RES_LEVEL1 equ 1                ; level1: bank 1 $C000, 40 bytes, zx0 of 3000
RES_MUSIC equ 2                 ; music: bank 4 $C000, 9000 bytes
BK_RES:                         ; 6 bytes per resource, in resource order:
        db $FF                  ; bank (0-7; $FF = main RAM)
        dw res_title            ; source address (main RAM: its label)
        dw 85                   ; stored length (packed length when packed)
        db 1                    ; flags: bit 0 = ZX0-packed
        db $01
        dw $C000
        ...
res_title:                      ; main-RAM data: <prefix><name>, the prefix
        db $00,$00,...          ; as given, the name in lower case; 16 a line
```

The prefix must start with a letter or `_` and hold only letters, digits
and `_`; every generated name (`equ`s, `BK_RES`, labels) must be distinct.

## Projects with includes (`include`)

z80-asm has no `INCLUDE`; `zx_pack::include` expands `include "file"`
lines (also `INCLUDE`/`.include`, quotes `"` or `'`, paths relative to the
including file, `..` allowed, recursion and depth > 16 refused) and keeps
a line map back to the original files. `build_project(manifest, read)`
builds a project with it and reports assembler and manifest errors as
`file:line:column` (`ProjectFailure`); `read_manifest(read)` parses
`ferrite-game.toml`. zx-unit (the unit test runner) builds projects
through these.

## Manifest (`ferrite-game.toml`)

A small TOML subset, parsed without dependencies (`Manifest::parse`):

```toml
# Comments start with '#'.
name     = "bounce"          # tape program name (10 characters)
title    = "Bounce"          # TZX archive info: title, author, year
author   = "Ferrite zx-pack"
year     = 2026
model    = "48k"             # 48k | 128k: the machine the code is built for
models   = ["48k", "128k"]   # optional: every machine it runs on (TZX hardware block)
best     = "128k"            # optional: the one it is best on (it uses its features)
source   = "game.asm"        # assembled with z80-asm; INCBIN files via the reader
screen   = "loading.scr"     # optional, 6912 bytes
formats  = ["tap", "tzx"]     # any of tap, tzx, wav
wav_rate = 44100             # .wav: sample rate 8000-192000 (default 44100)
wav_bits = 16                # .wav: 8 or 16 bits (default 16), mono
needs_48k = false            # true: the loader's first line stops a 16K with
                             # "This program needs 48K" (IF PEEK 23733<128 ...)
turbo    = "3x"              # off | 2x | 3x | a factor like 2.5 | true (= 3x); used for the .tzx
stripes  = true              # border stripes while turbo loading
compress = true              # default for every block
border = 0                   # BORDER / PAPER / INK set by the loader (0-7)
paper  = 0
ink    = 7
entry  = "start"             # label or address (default: END/ENT, else the first byte)
clear  = 24575               # optional CLEAR address
boot   = 0xF000              # optional boot code address
output = "bounce"            # base name of the files (default: name)

[[block]]                    # settings for the assembled chunk containing
at   = "start"               # this label or address
name = "bounce"
compress = false

[[block]]                    # an extra binary file
file = "level.bin"
addr = 0xC000
name = "level"

[[block]]                    # a 128K bank block: a binary file the boot code
file = "bank1.bin"           # loads into RAM bank 1 (0-7, not 2 or 5) on the
bank = 1                     # 128K family; read past on a 48K. Stored as it
addr = 0xC000                # is; addr $C000-$FFFF (default $C000). An empty
                             # file is left out of the tape (report note).
```

The compilers' keys (read by `zxc::project`, DESIGN.md section 2):

```toml
source  = "main.c"           # a C or BASIC (main.bas) main, or asm as above
sources = ["util.c", "fx.asm", "maths.bas"]
kit     = true               # link the Game Kit from kit/ (or a [kit] section)

[compile]
opt    = "speed"             # debug | balanced | speed | size
org    = 0x8000              # compiled code (default 0x8000 with a C main)
heap   = 4768                # malloc's region in bytes (0: none)
checks = true                # checked heap and runtime: misuse stops with a report

[c]
signed_char = false

[basic]                      # Boriel ZX BASIC (zxbc's options of these names)
array_base  = 0              # 0 or 1
string_base = 0              # 0 or 1
ignore_case = false
explicit    = false          # every variable needs a DIM
strict      = false          # every DIM needs a type
fallback    = "zxbc"         # zxbc (default) | none: features of a later milestone
                             # in a BASIC-only program are built by zxbc, each logged
zxbc        = "/path/to/zxbc" # default: target/zxbc-venv, $ZXBC, then PATH

[kit]
path    = "kit"              # the Kit's folder (default kit)
modules = ["core", "screen", "sprites"]   # plus what they use; default all
spr_slots = 12               # any other key sets a module's ;@ config (any case)
```

`kit = false` with a `[kit]` section, a key given twice, and `[kit]` keys
no selected module declares are errors.

Values: double-quoted strings (`\"`, `\\`, `\n`, `\t`), integers (decimal,
`0x`/`$`/`#` hex, `0b`/`%` binary), decimals, `true`/`false`, one-line
arrays. Unknown keys and sections are errors with their line number (they are
usually typos). Every contiguous chunk the assembler produces (each `ORG`
region) becomes one block, named `code`, `code2`, ... unless a `[[block]]`
names it.

`build(&manifest, &read)` reads files through `read` (relative to the
project), assembles, lays out and writes `<output>.tap` / `<output>.tzx` /
`<output>.wav`. The `.wav` is the `.tzx` as audio (`zx_tape::Tape::to_wav`):
standard ROM timings, or the turbo loader's blocks as written when `turbo`
is set (that loader reads them from a real tape too), for playing into a
real Spectrum's EAR socket. It
returns the files, the assembler's symbol table and a `Report`:

```
block         addr  bytes   tape      % packing    load  delta  decompress
bounce       8000    208    191  91.8% zx0       8013      2  16169 T (77.7 T/byte, 0.23 frames)
level        C000   2048    228  11.1% zx0       C71E      2  88029 T (43.0 T/byte, 1.26 frames)
total               2256    419  18.6%
entry 8000 (32768)
CLEAR 32767
boot code (decompressor): 128 bytes at FED8
boot code (turbo loader + decompressor): 368 bytes at FDE8
.tap playing time: 1:28.8
.tzx playing time: 1:11.8 (turbo 3.0x, 512 bytes/s)
BASIC loader:
10 CLEAR 32767
...
```

### Machines: `models` and `best`

`model` says which machine the code is built for (a 128K build may page).
`models` lists every machine the tape runs on, `best` the one it is best
on (it uses that machine's features: AY music, the extra memory).
Emulators use the TZX hardware block (0x33) to pick a machine: Ferrite
switches a 16K/48K to the 128K for a tape whose block says a 128K-family
machine "uses its special features" (crates/zx/MACHINE_CHOICE.md). The
.tap and .wav carry no such block and do not change.

Machine names: `16k`, `48k`, `128k`, `plus2`, `plus2a`, `plus3`,
`pentagon`, `tc2048` (any case; `16`, `48`, `128`, `+2`, `+2a`, `+3`,
`pentagon128` too). The +2A and +3 share TZX ID 5.

The hardware block, entries sorted by TZX ID (machine, info: 0 runs,
1 uses its special features, 3 does not run):

| Manifest | Hardware block |
|---|---|
| `model = "48k"` only (as before: byte-identical) | 48K runs, 128K runs |
| `model = "128k"` only (as before) | 128K uses, 48K does not run |
| `models = ["48k", "128k"]`, `best = "128k"` (Glimmerwood) | 16K does not run, 48K runs, 128K uses |
| `models = ["48k", "128k"]` | 16K does not run, 48K runs, 128K runs |
| `best = "128k"` alone (models: 48K, 128K) | 16K does not run, 48K runs, 128K uses |
| `models = ["48k"]` | 16K does not run, 48K runs |
| `models = ["16k", "48k"]` | 16K runs, 48K runs |
| `model = "128k"`, `models = ["128k", "plus2a"]` | 48K does not run, 128K runs, +2A/+3 runs |

"16K does not run" is written only when it is certain: a listed 48K-family
machine, no 16K listed, and the program needs more than 16K (a block,
the boot code or CLEAR above $7FFF, or `needs_48k`). "48K does not run"
is written for a `model = "128k"` build that lists no 48K-family machine.
Unlisted machines are left out (unknown).

Checked when the manifest is read: `models` is a non-empty array of known
machines without duplicates; `best` is a known machine and one of
`models` (when `models` is given); a `model = "128k"` build lists a 128K
machine; a `model = "48k"` build that lists only 128K machines is an error
(set `model = "128k"`). `Manifest::machines()` gives the list (the `model`
default when `models` is absent), `Manifest::better_on_128k()` the
128K-family machine a 16K/48K should switch to for the tape, and
`Manifest::of_tape(path)` the project whose own tape a file is (beside
ferrite-game.toml or in its build/).

## Tests

`cargo test -p zx-pack` (about 5 s; set `CARGO_TARGET_DIR` as usual):

* `zx0`: round trips in every mode (optimal, backwards, classic, quick, quick
  backwards) on empty, 1-2 bytes, runs (including 70000 bytes), patterns,
  random, text, the 48K and 128K ROMs, screens and the real game tapes; v2
  and classic are distinct; in-place decompression with the reported delta
  works for every input forward and backwards, and delta-1 breaks some; corrupt
  streams are errors; the ratio table; the parser against the exact optimum
  (fails above 1 %).
* `dzx0`: both Z80 routines on the emulated 48K for 13 inputs, in separate
  buffers and in place: byte-identical output, exit registers, and T-states
  equal to `dzx0_tstates`.
* `tape`: `.tap`, standard `.tzx` and turbo `.tzx` (2x, 3x, without stripes)
  loaded with `Machine::load_file` on 48K and 128K, with fast loading and as a
  real signal through the ROM loader (`tape_fast_load = false`) and through
  the turbo loader: the loading screen must be byte-identical in screen
  memory before the program runs, then the program prints with RST 16, checks
  its compressed table, writes a pattern and returns to BASIC (`0 OK`);
  border stripes appear; the .tzx parses with `zx_tape::Tape::from_bytes`
  with the intended block list, archive info, hardware entries, ROM-loadable
  standard blocks and non-ROM-loadable turbo blocks carrying the stored bytes;
  the BASIC listing and its number encoding; a block ending at $FFFF goes
  backwards and an incompressible one is stored, both load; 12 KB of noise
  through the turbo loader at 2x, 3x and 3.4x, loader high and low in
  uncontended RAM, 48K and 128K; a corrupted turbo block ends in
  `R Tape loading error`; layout errors.
* `build`: the sample project in `tests/fixtures/bounce` (a ball bouncing
  over a scrolling colour floor, an INCBIN sprite, a compressed level map at
  $C000, a loading screen) built from its manifest; the `.tap` and turbo
  `.tzx` load on 48K and 128K (fast and real signal), the loading screen is
  seen, the frame counter runs, the ball moves and is drawn, the floor
  scrolls, the level map is in memory; a 128K / uncompressed / tap-only
  variant; error cases (missing file, assembly errors with line numbers,
  unknown label, bad entry, wrong screen size).
* `wav`: `formats = ["wav"]` (44.1 kHz 16-bit, 48 kHz 8-bit, turbo 2x)
  loaded through the real ROM (or turbo) loader in real time (no trap, no
  edge skipping) on 48K and 128K gives the same memory as the `.tap` (the
  `.tzx` for turbo) loaded normally, except the keyboard state, FRAMES and
  the free stack below SP, and the program runs; `needs_48k`: the listing,
  a 16K prints the message and stops, a 48K loads; bad `wav_rate` /
  `wav_bits` / formats.
* `hardware`: the TZX hardware block for each combination of `model`,
  `models` and `best` (the table in Machines); a `model`-only manifest gives
  the old block byte for byte; the .tap and .wav are identical with and
  without `models`/`best` (the .tzx gains only the block's change); bad
  `models`/`best` values rejected with their message; `better_on_128k`.
* `banks`: a program with a compressed main block at $C000 and bank blocks
  for banks 1 and 4 (and an empty one), built from a manifest: the report
  and the tape's block list; the `.tap` (fast load) on the 48K, 128K, +2,
  +2A, +3 and Pentagon, in 128 BASIC and USR 0 on the 128K and +3; the
  turbo `.tzx` on the 48K, 128K and +2A; real-time loading (ROM and turbo
  loader) on the 128K and 48K: the program runs, the banks hold the blocks
  and bank 0 is paged at $C000 on the 128K family, and on the 48K $C000 up
  still holds the main block; a corrupted bank block gives `R Tape loading
  error` with bank 0 back; empty bank blocks change nothing; manifest and
  layout errors; a `zx_pack::banks` table assembled into the program with
  its bank images as bank blocks, loaded on the 128K and the 48K; the
  sample project's tapes and report unchanged byte for byte (FNV-1a).
* Unit tests: Elias codes, BASIC tokens, manifest parsing and errors, turbo
  presets; `banks`: placement, `AnyBank` fill order, overflow errors,
  packed lengths, the source assembles and the table bytes are right.

## Not done

* No cross-check against the original `zx0`/`dzx0` tools (see
  Interoperability).
* 128K banks only through bank blocks (binary files, stored as they are,
  loaded by the boot code); assembled code is one flat 64K. `model =
  "128k"`, `models` and `best` only set the TZX hardware block. Bank blocks
  are not compressed on the tape (the resource table can pack resources
  inside them).
* The loading screen is loaded at ROM speed (also on turbo tapes), and is not
  compressed (a compressed screen would need the boot code before it, and
  would appear all at once instead of line by line).
* No "prefix"/"suffix" compression (referencing data already in memory).
* Only one decompressor size/speed trade-off (105 bytes); no smaller variant.
* The turbo loader has no break key check and needs uncontended memory.
