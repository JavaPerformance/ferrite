# S6: the memory budget view (done 2026-12-08)

Where every byte of a game goes, and what moving code into a 128K bank
would save. All three parts read the build; none of them rebuilds.

## The Memory budget tab

View > Memory budget (🗺, the bottom dock; `tab mem-budget` in UI
scripts). It needs a build (Project tab, 🔨 Build or Build & Run).

* **The map:** all 64K, 1K a row, coloured by kind: ROM, screen pixels,
  attributes, system variables, the BASIC area (channels, the loader,
  its variables, the workspace), compiled code by function, Kit modules,
  zxc runtime routines, hand-written code, data and tables by symbol,
  far-call stubs and trampolines, the machine stack, heap and free. On
  128K projects the bar above it picks a bank (0-7); bank 0 is what the
  64K view shows at $C000.
* **Live:** while the machine runs this build (the image's bytes at its
  entry point are in memory), the map takes the system variables (the
  BASIC area's real end and RAMTOP), marks the paged bank, SP (a red
  tick), the stack's deepest point (the Kit's `STACK_TOP`, else RAMTOP,
  down to the lowest written byte below SP) and the bytes written since
  load (white ticks; counted while the tab is open, from the machine's
  access map). Without a running program the build's layout is shown
  alone, with a 64-byte stack guess.
* **Hover** a byte: its symbol, range, bytes and the source line of that
  byte. **Click**: the source line in the Editor, and the symbol is
  selected for the move analysis. **Double-click**: the Memory view at
  that address.
* **Totals** per kind for the area shown, free space and the largest
  free block; on the 128K a table of banks (used, free, largest free,
  contended on the 128K/+2 or the +2A/+3).

The map is `zxc::memmap::of_project` (`crates/zxc/src/memmap.rs`): it
paints the system areas, the BASIC area (from the tape's loader length
when there are no live system variables), the stack, the tape blocks, the
Kit's placements, heap, IM2 vector table and interrupt jump (the Kit's
start-up writes them: no listing line has them), then every listing line
by its origin
(`Build::origins`: C code by function, data by symbol, Kit modules by
routine, runtime, start-up, far calls), then the banks. Every area adds up
to its size (64K or 16K); the tests check it on C, BASIC, asm, banked and
Kit projects.

## The Editor's bytes column

The Editor's toolbar has **▦ Bytes** beside ⏱ T-states (Settings,
"Editor: bytes column", keeps it on). It works for asm, C and BASIC after
a build: each line's bytes; with the T-states on, bytes is the second
column. The column header gives the file's total; a function's first
line's cell gives the function's total, its address and its lines (the
same numbers as the map: `zxc::memmap::source_bytes`, carried by
`zx_lang::BuildFacts::bytes`). A function's cells add up to its size (a
test checks it on the Kit's demo).

## What would moving this save?

Select a function or variable on the map, or right-click a function in
the Editor ("🗺 What would moving this to a bank save?"), pick a bank. The
"Bank N's hot code" buttons take M10b's contention hint (hot functions in
a contended bank). The report (`zxc::memmap::analyse_move`) gives:

* bytes moved (code and data), main memory freed (less the far-call
  stubs, 7 bytes each, and the bank's trampoline: 38 bytes on the ROM
  paging, 34 on the Kit's), the bank's free space before and after;
* call sites that become far or stop being far, their cost (355 T a
  call on the ROM paging, 576 on the Kit's), and whether the code is hot
  (with a profile: the share of the time in it);
* contention on the 128K/+2 (banks 1, 3, 5, 7) and the +2A/+3 (4-7);
* whether the move is allowed, with the reasons: the same checks as the
  planner (M8, M10b): not on a 48K build, never banks 2 and 5, the Kit
  keeps 0 and 7, main and `not_bankable` stay, banked data only its own
  bank's code sees (`check_data_refs`), the Kit's paging routines
  (`check_paging_calls`), callbacks that page $C000 (`callback_warnings`
  made an error), then the planner's warnings (data pointers, returned
  pointers, paged callers, Kit routines run with a bank paged in).
* "with its banked data" moves the banked variables the code names and
  the banked data they point to.

`ferrite-ai` has it too: the read-only `memory_map` tool (the totals, the
regions with `detail`, the largest functions, the contention hint; with
`move` and `to`, the analysis).

### Glimmerwood 2's play logic (M10b's hint)

Bank 1's hot code, 25 functions, 6,773 bytes (6,778 when M10b measured
it), fits in bank 4: 16,382 bytes free, uncontended on the 128K and +2,
contended on the +2A/+3. Main memory loses only bank 4's trampoline
(34 bytes). The code alone is **not** allowed: `level_setup` reads
`level_head`, `level_name` and `level_map`, banked in bank 1. With its
banked data (those three and the eight levels' heads, names and maps they
point to: 27 variables, 2,965 bytes; 9,738 in all) it is allowed, with the
Kit warning that banked code calls hand-written routines (`bg_queue`,
`bg_set_glyph`, `mus_play`...) which then run with bank 4 paged in.
Without `level_setup`, the other 24 functions (6,201 bytes) may move.
Functions that must stay: `frame` (the Kit front end's callback, which
calls `db_end` through `draw`), `draw` and `main`; `pilot` may move.

## Tests and screenshots

* `cargo test -p zxc --test memmap` (C, BASIC, asm and banked maps, far
  calls, the move rules), `cargo test -p ferrite-games --test s6_memmap`
  (Glimmerwood 2), the studio's `ui::memmap` and `lang_ui` tests (the
  panel at three widths, a click to the source, the gutter totals, the
  Editor's menu), `ferrite-ai`'s `tools::memmap`.
* `docs/studio/ux/s6/` (scripts and `run-s6.sh`): the map on Saltglass
  (48K) and Glimmerwood 2 (128K, a bank, live), the move analysis with
  and without the data, the gutter column and a function's total.

Left: per-bank overlays while running (the map shows the paged bank, not
each bank's writes); a move "apply" (the analysis only advises:
`__bank(N)` in the source does it); BASIC's own variables by name.
