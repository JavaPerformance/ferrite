# Ferrite Game Kit

The Ferrite Game Kit is a Z80 engine for Spectrum arcade games. The smallest
complete example is [the assembler demo](demo/main.asm). It draws a tile map,
HUD, bouncing balls and a steerable ship and plays a sound. On the emulated
48K it sustained a nominal 50 updates per second with five balls and the ship
in the idle and steered replays. On the 128K it draws the same six sprites
on the hidden screen. [Glimmerwood](../showcase/README.md)
is a complete game built with the Kit.

For fixed 16×16 objects like the ship in Glimmerwood, select the `sprites`
module. Select `sprite_frames` when an object needs to move partly off screen,
change size between frames, or use a hotspot and hitbox. Swarm uses it for
the diving enemies. It pulls in `sprites` automatically. Both use the same
sprite slots. Games that select only `sprites` keep the smaller renderer.

| File | What |
|---|---|
| `core.asm` | machine detection, IM 2 interrupts, frame counter and hooks, `frame_sync`, 128K paging, double buffering |
| `screen.asm` | glyph planes (font + tiles), text, numbers, clearing, attribute fills |
| `bg.asm` | the background: tile map, background attributes, change queue, cell / line restores |
| `sprites.asm` | masked pre-shifted 16x16 sprites: slots, sorting, erase/draw, attribute painting with owner maps |
| `sprite_frames.asm` | clipped and mirrored frames, animation sequences, XOR objects and particles |
| `input.asm` | redefinable keys, Kempston, Sinclair 1 / 2, cursor joystick |
| `sound.asm` | sound effects (beeper on the 48K, AY channel C on the 128K), AY music player, external player hook |
| `util.asm` | xorshift random numbers, BCD scores, `memset`, `mul8` |
| `maths.asm` | multiply (quarter squares), divide, square root, sine / cosine, atan2, distance |
| `pixel.asm` | plot, lines (clipped too), spans with patterns, rectangles, circles, discs; OR / XOR / clear |
| `frame.asm` | the main loop's pace (50 / 25 / 16.7 fps), elapsed frames, the flip in the ISR, `fr_page`, spare time, `fr_detect` |
| `sched.asm` | the multi-rate task scheduler (periods, phases, catch-up, overruns, both screens) |
| `bank.asm` | ZX0 decompression (`bk_dzx0`, zx-pack's), from other banks, `bk_copy`, `bk_call` |
| `wire.asm` | wireframe 3D: objects, instances, the camera, culling, clipping, four erase modes, stars ([*Vector*](../vector/main.asm) is its demo) |
| `beep2.asm` | two-voice beeper music for 48K titles and menus (`b2_play`, `b2_cont`; songs from zx-music's `to_beeper`). `b2_play` takes the whole CPU, so it is for screens that stand still. On a moving screen, `b2_` plays in idle time only (the 48K sound rule). See [BEEPER.md](../../docs/kit/BEEPER.md) |
| `ay48.asm` | `snd_ay48`, is there an AY on this 48K (Melodik-style interfaces and clones) |
| `guard.asm` | `tg_check`, a turbo CPU (above 1.2 x 3.5 MHz) for beam-racing code to fall back; the Issue 2 rule (key reads keep bits 0-4) |
| `multi.asm` | `mc_`, an 8x2 multicolour band (16 columns, 1-8 rows) racing the beam on the 48K, 128K, +3 and Pentagon, early and late ULA; plain colours on a turbo CPU |
| `ulaplus.asm` | `up_`, ULAplus detection, palette load / read-back / off, the U5.2 editor hook (`up_pal`, `up_dirty`, `up_frame`); standard colours without it |
| `mouse.asm` | `ms_`, the Kempston mouse as a pointer: detection, clamped position, buttons, an 8x8 XOR pointer |
| `tsound.asm` | `ts_`, `have_ay` (the AY on a 48K plays Kit music), TurboSound six voices (three on one AY), the 1.75 MHz note table |
| `drums.asm` | `dr_`, digital drums on Specdrum / Covox, else AY volume samples, else a beeper click |
| `b2slice.asm` | `b2_slice_on` / `off`, beep2's music in frame_sync's idle time (the 48K sound rule) |
| `bankres.asm` | resources by number from zx-pack's resource table (`bk_table`, `bk_load`: copied or ZX0-unpacked, from a bank or main RAM) |
| `map.asm` | maps and flick-screen rooms: meta-tiles, rooms packed in banks or main RAM, exits per machine, spawns, items that stay taken, tile flags (`map_at`), animated tiles ([*Rooms*](../rooms/main.c) is its demo) |
| `plat.asm` | platform physics: variable jump, coyote time, slopes, ladders, moving platforms that carry (`pf_step`) |
| `input2.asm` | the Fuller joystick and the Kempston mouse as control methods for `read_input`, key codes by name, the methods' names |
| `replay.asm` | record the controls and elapsed frames update by update (run-length coded) and play them back through `in_force`: attract modes, deterministic tests |
| `hiscore.asm` | a hi-score table using the Kit’s BCD scores: `hs_check`, `hs_insert`, `hs_show` |
| `scene.asm` | a game as scenes (init, frame, leave) run by `scn_run` at `fr_`'s pace with the pause key; `scn_fade`, `scn_wipe`; frame waits that are not overruns (`scn_sync`) |
| `ui.asm` | menus, the choice of controls, redefining keys, name entry by keys or a letter wheel, boxes, centred text, a ticker, numbers |
| `save.asm` | save and load a block (magic, version, length, checksum) on tape through the ROM (guarded), esxDOS (DivMMC) or TR-DOS (Beta 128) |
| `front.asm` | a whole front end (`fe_run`): title and menu, hi-scores and their entry, saving the scores, the attract mode replaying the last game ([*Swarm*](../swarm/cold.asm) and [*Rooms*](../rooms/main.c) use it) |
| `scroll.asm` | scrolling playfields drawn again every update from rings: horizontal bands and windows (8 px, or 2 px from four phase rings), maps of any width composed as the camera moves and wrapping, `scl_retile`, vertical layers, the 48K's beam race with a turbo-CPU guard, the 128K's flip ([*Low Orbit*](../loworbit/main.c) is its demo) |
| `stamp.asm` | `scl_stamp`, an animated sprite drawn into the scroll layers with no erase |
| `camera.asm` | a camera that follows with a dead zone, looks ahead, shakes and wraps round a world; actors' sprites through it (`cam_sprites`) |
| `script.asm` | bullets in patterns (aimed, fan, ring, spiral) and waves scripted as data on the Kit's actors (`scr_script`) |
| `road.asm` | the 2.5D road (`road_`): a course of segments walked slot by slot into a ring, projected with curves, hills, crests, tunnels and a water line that narrows the road from its low edges; the ground rows (verge, kerbs, road, centre line in distance stripes) drawn in pairs into the hidden screen or the 48K's shadow; the sky and skyline; the view's colours; `road_copy`, the 48K's beam-timed copy; roadside objects collected far to near and cars placed (`road_place`); `road_far`, the detail ladder. The model is `zx_gfx::road` ([*Tideway*](../tideway/main.c) is its demo) |
| `scale.asm` | `rsp_draw`, scaled masked sprites for the road: the size for the distance's scale (`zx_gfx::road::make_scaled` makes them), 4 pre-shifts, clipped at the view's sides, its top and the crest in front |

All of it is plain Ferrite assembler (`crates/z80-asm`: Pasmo / sjasmplus
subset). z80-asm has no `INCLUDE`, so a game's main file lists the kit
files with `include "../kit/core.asm"` lines and is built through
`ferrite_games::Project`, which expands them (relative to the including
file) and hands the result to `zx_pack::build` with the game's
`ferrite-game.toml`. Assembler errors are reported against the original
files and lines.

## Routine contracts (`;@`)

Every routine's header comment ends with its machine-readable contract
(the format is in [docs/compilers/DESIGN.md](../../docs/compilers/DESIGN.md),
parsed by `crates/zxc-contract`):

```
; print_glyph: draw glyph A at cell B = column, C = row with attribute
; E. B, C, E are kept.
;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8)
;@   clobbers AF AF' D HL
;@   cost 386
;@   stack 4
```

Inputs and outputs are registers (an output `C` is register C, and a
`bool` output `C` the carry flag; bool results are flag conditions,
`any_key() -> NZ=pressed:bool`). Outputs after the first may be left out
of a call from C or BASIC (`kit_rand()`); write separate byte outputs
(`B=col:u8, C=row:u8`), not a packed pair. Every register that
is neither an output nor in `clobbers` is kept, flags included. `cost`
is uncontended T-states from the first instruction through the RET
(`A..B` over the paths, `~N per byte` for loops, terms joined by `+`);
`stack` the bytes pushed below the return address, callees included
(none when absent; `N+` for routines that call a hook, whose depth is the
game's: `frame_sync`, `kit_isr`, ...). `ei` marks routines that may
turn interrupts on whatever they were before (`kit_init`, `spr_blit`,
`spr_render`, ...); routines that wait for the interrupt (`frame_sync`, `wait_frames`,
the idle hooks) say `requires interrupts on`, and the rest leave the
state alone. The paging routines never turn interrupts off (see
*Paging and interrupts* below). `;@ var` and
`;@ const` export the variables and constants a game uses; `isr_hook`,
`idle_hook` and `mus_xhook` have contracts that a game's own hook
routine must keep (`stack ?`: the game's). Each file also says which
module it is and what it needs (`;@ module sprites uses core bg util`),
its settings (`;@ config SPR_SLOTS 8`), the memory it needs placed
(`;@ reserve SPR_TAB 32*SPR_SLOTS page fast`), its records (`;@ struct
sprite`, one `;@ field` per byte range) and its self-modifying call sites
(`;@ patch bg_lines.cc -> fwd_copy bwd_copy`). The AI designer's
`routines` tool, zx-unit and the C/BASIC bindings read them; the tables
below summarise them.

## Configuration

A game defines these before the kit is included (`EQU`; forward
references are fine). Everything the kit touches while drawing must be
below `$C000` or in the mirror (see double buffering).

| Name | Size | Meaning |
|---|---|---|
| `KIT_VARS` | 256, page aligned | the kit's variables (cleared by `kit_init`). Put it in uncontended RAM ($8000-$BFFF): it is read all the time |
| `SPR_TAB`, `SPR_SLOTS` | 32 x slots, page aligned, 2-8 slots | sprite slots (uncontended RAM recommended) |
| `TILEMAP`, `ATTRBG` | 768 each, page aligned | glyph and background attribute of every cell (uncontended RAM) |
| `BGQ` | 512, page aligned | background change queues |
| `SPR_OWN0`, `SPR_OWN1` | 768 each, page aligned | which sprite painted each cell, per screen |
| `GLYPHS` | 2048, page aligned | the glyph planes (mirror region on 128K games) |
| `IM2_PAGE`, `STACK_TOP` | | IM 2 vector table at `IM2_PAGE`*256 (257 bytes; the ISR jump at (`IM2_PAGE`+1)*$101); pick $80-$BE |
| `MIRROR_START`, `MIRROR_BUF` | | start of the mirror region; a 1 KB buffer below $C000 used once by `kit_mirror` |
| `MUS_INSTR`, `MUS_NOTES`, `BEEP_NOTES` | | music player tables (generated by `ferrite_games::music` / `assets::note_tables_asm`) |
| `SPR_PAINT` (optional) | 256, page aligned | per glyph: 0 = sprites must not recolour cells with this glyph (walls, scenery) |
| `SPR_STILL`, `SPR_INTERLEAVE` (optional) | | sprite render options, see below |

`KIT_VARS` layout: core 0-19, background queue 32-38, sprites 40-48 and
88-95, input 64-77, random seed 80-81, sound 96-198, `spr_still` 200-223;
the rest is free.

### From C (`kit.h`) and the `[kit]` section

A project whose manifest has `kit = true` or a `[kit]` section gets the
Kit from the build instead of including it: `[kit] modules = [...]`
picks modules (plus what they use, plus `core`; all without it), other
`[kit]` keys set `;@ config` values (`spr_slots = 6`, `glyphs = 0xF800`),
and the build lays out every `;@ reserve` (contended blocks up from
$5B00, fast ones down from the stack, page-aligned where asked) in
`build/kit.asm`. With a C main it also generates `build/include/kit.h`
(and `kit.bas`) from the contracts:

```c
#include "kit.h"

kit_sprite *s = kit_spr_slot(2);            /* IX=s:ptr<sprite> */
s->x = 120;
if (kit_in_new & KIT_IN_FIRE)               /* a variable; constants KIT_ + name */
    kit_sfx_play(sfx_zap, 1);
kit_fr_task_add(my_task, 4, 0);             /* a C function as a task */
```

Every routine is `kit_` + its name; the first output is the result, the
others are pointer parameters (NULL skips them); variables are `extern`s
(`kit_frames`). `games/kit/demo-c` is the C version of the demo
(`cargo test -p ferrite-games --test kit`), and `--test kit_c`
calls every Kit routine from C.

### From BASIC (`kit.bas`)

A Boriel ZX BASIC main (`source = "main.bas"`, compiled by zxc) uses the
same build: `#include "kit.bas"` declares every routine as a `SUB` or
`FUNCTION` with its contract (arguments go straight into the registers
it names), further outputs as `BYREF` parameters (named `_out` when an
input has the same name), the variables as `DECLARE EXTERN ... AT`, the
constants as `CONST KIT_...`; `asm.bas` does the same for the project's
own asm routines with `;@` lines.

```basic
#include "kit.bas"

DIM t AS UInteger

SUB dial(elapsed AS UByte)          ' A = the frames since it last ran
    ' ...
END SUB

kit_init()
kit_fr_init(1)
kit_fr_tasks_init()
t = kit_fr_task_add(@dial, 4, 0)    ' a BASIC SUB as a scheduler task
DO
    kit_fr_tasks(kit_fr_update(4))
LOOP
```

Record fields are read and written with `PEEK`/`POKE` at the `KIT_`
offsets (`POKE s + KIT_S_X, 120`). `games/kit/demo-bas` is the demo in
BASIC; its workload matches the C demo on each machine.
`cargo test -p ferrite-games --test kit_basic` runs it, compiles
`kit.bas` for every module, calls every Kit routine from BASIC and runs
BASIC SUBs as scheduler tasks.

## Frames and interrupts (`core.asm`)

```
start:  di
        ld sp,STACK_TOP
        call kit_init          ; machine, IM 2, hooks; interrupts on
        call kit_mirror        ; 128K: copy MIRROR_START..$FFFF into bank 7
        call input_init
        call snd_init          ; ISR hook: effects + music; 48K: beeper idle hook
        ...draw the screen, kit_copy_screen, ld a,1 : call db_enable
main:   call frame_sync        ; 50 Hz
        call db_flip           ; 128K: show the frame drawn last time
        call db_begin          ; select the screen to draw into
        call bg_apply          ; background changes
        call spr_render        ; sprites
        ...HUD
        call db_end
        ...game logic (read_input, move things)
        jr main
```

| Routine | In / out | Clobbers | Notes |
|---|---|---|---|
| `kit_init` | - | AF, BC, DE, HL | detects 128K paging (`machine` 0/1), builds the IM 2 table, `frames` = 0 |
| `kit_isr` | (interrupt) | none | `frames` += 1, then `isr_hook` (JP or RET). 325 T to the RETI without a hook (+29 T: the IM 2 acknowledge and the JP) |
| `frame_sync` | - | AF, BC, DE, HL (BC, DE: the idle hook) | waits for the next interrupt through `idle_hook` (HALT; on 48K with sound: the beeper loop); if the interrupt already came, counts an overrun in `overruns` (a word) and returns at once. A game may put its own routine in `idle_hook+1` for background work, returning once `frames` has changed and chaining to the kit's otherwise (Glimmerwood's path-finder does) |
| `wait_frames` | B = frames | AF, B, DE, HL | |
| `page_c000` | A = bank 0-7 | AF | `bank_port` = the bank and ROM 1, then `page_out`: keeps the screen. Interrupts stay on. 55-175 T; 48K: the variable only |
| `show_screen` | A = 0 bank 5, 1 bank 7 | AF | `bank_scr` = the screen bit, then `page_out`: keeps the bank. Interrupts stay on. 60-190 T; 48K: the variable only |
| `page_out` | - | AF | writes `bank_port` OR `bank_scr` to $7FFD, and again if `bank_scr` changed meanwhile. 126 T (each rewrite +93). For an `isr_hook` that paged by itself |
| `db_enable` | A = 1 double buffer (128K only), 0 off | AF, B | both screens must hold the same picture |
| `db_flip` / `db_begin` / `db_end` | | AF | see the loop above; `scr_hi` = $40 or $C0 tells every draw routine which screen |
| `db_other` | NZ if switched | AF | draw on the other screen too (draw, `db_other`, draw, `db_other`) |
| `kit_copy_screen` | | AF, BC, DE, HL | screen 0 -> screen 1 (LDIR, 145 kT) |
| `kit_mirror` | | AF, BC, DE, HL | 128K: MIRROR_START..$FFFF from bank 0 into bank 7 |

**Double buffering (128K).** Screen 0 is bank 5 at $4000, screen 1 bank 7.
To draw into screen 1, bank 7 is paged at $C000 between `db_begin` and
`db_end`; meanwhile the CPU sees bank 7 there, not bank 0. So everything
used while drawing lives below $C000 or in the *mirror*: the region from
`MIRROR_START` (e.g. $DB00, after bank 7's screen) to $FFFF, which
`kit_mirror` copies into bank 7 at start, so it reads the same whichever
bank is paged. Sprites and glyphs go there; game logic, levels and cold
code can use bank 0 at $C000 freely. The flip happens right after
`frame_sync`, in the top border, so it never tears. Each change to the
background reaches both screens through the change queue (below).

**Paging and interrupts.** Port $7FFD cannot be read back, so the Kit
keeps it in two variables: `bank_port` (the RAM bank at $C000 and the
ROM bit; only `page_c000` writes it) and `bank_scr` (the screen bit; only
`show_screen` writes it, `db_enable` and `db_flip` through it), and
$7FFD always holds `bank_port` OR `bank_scr`. Each routine changes its
variable with one store, then `page_out` writes the port from both and
reads `bank_scr` again after its OUT, writing once more if it changed.
None turns interrupts off, so none can lose the frame interrupt. The base Kit
wrapped the update in DI ... EI, which kept interrupts out for 57 T in
`page_c000` and 77 T in `show_screen` (to the end of the instruction
after the EI): longer than the interrupt pulse (36 T on the 128K and +2,
32 T on the +2A/+3 and Pentagon), so a pulse that fell inside was lost
with that frame's interrupt. `page_c000` lost it when entered 68-88 T
before the interrupt on the 128K (57 - 36 = 21 entry points; 68-92 T,
25, on the +2A/+3 and Pentagon), `show_screen`
60-100 T before (41; 60-104 T, 45).

An interrupt can come between any two instructions, so an `isr_hook`
that pages must keep this rule:

* leave `bank_port` as it found it: save it, `page_c000` the bank it
  needs and `page_c000` the saved one before returning (the saved byte
  is a valid argument); or OUT $7FFD itself and finish with `call
  page_out`;
* flip the screen only with `show_screen`, and only if the main program
  never calls `show_screen` or `db_flip`: one writer per variable.

Then everything the main program writes is right. If the interrupt
comes in `page_c000` before its store, the hook sees and restores the
old bank and the store then sets the new one; after it, the hook
restores the new bank. In `page_out` a hook that restores the variables
changes nothing that is written; one that flips the screen between the
read of `bank_scr` and the OUT makes the main program write the old
screen bit, and the second read catches that and writes again (the
hook's own `page_out` wrote the new one). `crates/ferrite-games/tests/paging.rs`
checks all of it on the 128K, +2, +2A, +3 and Pentagon: entered at every
T-state 1-240 before the frame interrupt, with an IM 2 handler counting,
`page_c000`, `show_screen` and `page_out` lose no interrupt and leave
$7FFD right (the base Kit versions, kept in the test, lose exactly the
entries above); with each kind of paging hook the port, the hook's view
of bank 3 and every flip come out right at every entry; and `kit_init`
detects the 128K after a tape loaded through USR 0 or 128 BASIC (and a
locked 48K mode as a 48K).

**48K.** The ULA and the classic sprite renderer share one screen. A scan can cross a sprite between its erase and redraw, even when the update finishes inside a frame. Check visible splitting and missed frame deadlines separately. [48K measurements](../../docs/kit/BEAMRACE-48K.md)

## Text and glyphs (`screen.asm`)

Glyph *planes*: line n of glyph g is the byte at GLYPHS + n*256 + g, so
drawing a glyph needs no multiplication (`LD A,(DE) : LD (HL),A : INC D :
INC H`). One 2 KB block holds 256 glyphs: codes 32-127 the font, 128-255
the game's tiles, so text and maps are the same thing. Codes 4-31 are free
for HUD glyphs. `ferrite_games::assets::glyph_planes_asm` writes them.

| Routine | In / out | Clobbers | T-states |
|---|---|---|---|
| `print_glyph` | A glyph, B col, C row, E attribute | AF, AF', D, HL | 386 |
| `print_str` | HL text, B, C, E; codes 0 end, 1 col row move, 2 attr set, 3 newline | AF, AF', D | ~480 a character |
| `print_bcd` | HL first byte, A bytes, B, C, E | AF, AF', D, HL | ~950 a byte |
| `print_u8` | A, B, C, E (3 digits) | AF, AF', D, HL | 1365-1595 |
| `cell_pix` / `cell_attr` | B col, C row -> HL | AF | 77 / 88 |
| `cls` | A = attribute | F, BC, DE, HL | 145212 |
| `fill_attr` / `clear_rect` | B, C, D width, E height (, A) | F, BC, E, HL / AF, C, E, HL | |

## The background (`bg.asm`)

`TILEMAP` holds a glyph per cell, `ATTRBG` the attribute it has without
sprites. Index (row/8)*256 + (row%8)*32 + column: the same low byte as the
attribute address, so a cell's map, attribute and pixel addresses differ
only in H.

| Routine | In / out | T-states / notes |
|---|---|---|
| `bg_init` | empties the queues | |
| `bg_index` | B col, C row -> HL index | 60 |
| `bg_set_glyph` / `bg_set_attr` | A, B col, C row: change the map / attribute and queue the cell | 245-283 / 131-276 |
| `bg_queue` | HL = index (bit 7 of H: redraw the glyph too) | |
| `bg_apply` | draws queued cells on the draw screen. Double buffered: this frame's and last frame's lists (each change reaches both screens once). A cell a sprite has painted keeps that sprite's colours | 159 T (double buffered 300) + 139 T an attribute (228 under a sprite), 548 a glyph |
| `bg_draw_rows` | C first row, E rows: whole rows | 229 kT for 22 rows of 32 (contended) |
| `bg_restore` | B, C, D cols, E rows: glyphs + attributes | 4663 for 3x3 |
| `bg_restore_px` / `bg_lines` | 16 / E pixel lines from line C, columns B.. | 2483 / 3180 for 3 columns over 2 / 3 cell rows |
| `attr_restore` | cells' ATTRBG back on screen | 851 for 3x3 |

Overflowing a queue (128 cells a frame) falls back to copying all of
`ATTRBG` to the screen.

## Fixed 16×16 sprites (`sprites.asm`)

**Graphics.** A frame is a table of 8 words, one per `x & 7`, each pointing
at a pre-shifted copy: 16 lines of 3 (mask, data) byte pairs, mask bit 1 =
transparent: `screen = (screen AND mask) OR data`. Sprites with 4 shifts
list each copy twice (half the memory, 2-pixel horizontal steps).
`ferrite_games::assets::sprite_frame_asm` makes them from zx-gfx sprites
(`Sprite::preshift`, `export::sprite_bytes` with `Layout::MASKED`;
`sprite_from_art` adds a black outline mask so sprites read on any
background).

**Slots** (32 bytes, `SPR_TAB` + 32 x n):

| Offset | | |
|---|---|---|
| 0 | `S_FLAGS` | bit 0 show (game), 1/2 drawn on screen 0/1, 3/4 repaint on screen 0/1 (kit) |
| 1, 2 | `S_X`, `S_Y` | position, 0-239 x 0-176, no clipping (the game keeps it in range) |
| 3 | `S_GFX` | frame table |
| 5, 6 | `S_AND`, `S_OR` | colours: attribute = (`ATTRBG` AND `S_AND`) OR `S_OR`; $FF / 0 = take the cell's colours |
| 7 | `S_KEY` | sort key |
| 8-15 | records | per screen: where (and which frame) it is drawn |
| 16-31 | `S_USER` | the game's (Glimmerwood keeps its entities here) |

Write `S_X`, `S_Y`, `S_GFX` and bit 0 directly; set colours with
`spr_paint` (IX = slot, D = AND, E = OR) so the kit repaints; `spr_set`
(A slot, B x, C y, HL frame, D, E) does it all; `spr_hide`, `spr_slot`,
`spr_clear` (forget everything, after redrawing the screen).

**`spr_render`**, once a frame on the draw screen:

1. Sort the slots by top line (old or new position): an insertion sort
   over the order kept from the last frame (usually already sorted: one
   pass of comparisons).
2. Erase every sprite drawn on this screen: `spr_unblit` redraws the 16
   background lines under it from the map, entering unrolled copy code part
   way for the first and last cell rows (blank glyphs take a faster path).
   If it moved to other cells or was hidden, the cells it still owns go
   back to `ATTRBG`.
3. Draw every shown sprite (later ones on top): `spr_blit`, `SP` walking the
   graphic with `POP` (interrupts are off for about 2.5 kT). Its cells are
   painted only when it moved to other cells, changed colour or is new on
   this screen. A sprite colours a fixed 3x3-cell block from the cell of
   its top-left pixel, so its colours move only when it crosses a cell
   boundary; with `SPR_PAINT`, cells whose glyph is scenery keep their own
   colours (the sprite takes them instead of recolouring the wall).

The *owner maps* (`SPR_OWN0/1`) record which sprite painted each cell on
each screen: a sprite leaving cells restores only those it still owns, and
`bg_apply` gives a changed cell under a sprite the sprite's colours, so
nothing needs repainting when backgrounds change under sprites.

Options: `SPR_INTERLEAVE` (single screen only) erases and draws each
sprite in turn and redraws neighbours whose pixels the erase touched:
shorter erase-to-draw windows, but costly when sprites crowd together.
`SPR_STILL` skips sprites that have not changed since this screen drew
them and are not near a changing one (pays off when many stand still).
Measured on Glimmerwood, the default two passes gave 0.02-0.70 % of 48K
sprite redraws a beam crossing between erase and draw (depending on how the
play goes; always with three or more sprites bunched near the top).

Measured costs (48K, uncontended, including RET; `kit` test):

| | T-states |
|---|---:|
| `spr_blit` (any x and y: 2 or 3 character-row crossings) | 2666-2688 |
| `spr_unblit` 2 columns, aligned / 3 columns, y & 7 = 3 | 1667 / 2719 |
| `spr_colour` 3x3 cells / `attr_restore` 3x3 | 1516 / 851 |
| a moving sprite, all in (sort, erase, draw, bookkeeping; no repaint) | ~5000 |
| per sprite whose cells changed (unpaint + paint) | +~2000 |

The three demos start the moving playfield at scanline 16. For fixed
16×16 sprites the 48K can compose masked graphics and colours in RAM,
then publish the changed regions on the next refresh. The supplied demos
enable this with `spr_cells = 1` and `spr_backdrop = 0xE000` in
`[kit]` (assembler uses the corresponding uppercase EQUs). Reserve
`$C000–$DAFF` for the composite and 6,144 bytes at `SPR_BACKDROP` for
the clean bitmap. The demos use `$E000–$F7FF`, immediately below their
glyphs. The 48K reuses its idle bank-copy buffer and second owner map
for the change lists. Draw the starting picture before `kit_start`
(assembler calls `kit_copy_screen`). During play use the Kit's queued
tile and attribute setters. Rebuilding a whole scene starts a new snapshot.
The 128K uses its hardware display banks. [48K beam measurements](../../docs/kit/BEAMRACE-48K.md)

## Animated sprites (`sprite_frames.asm`)

The `sprite_frames` module enables `SPR_EXT`. Any slot can then display an
animation frame. Place it by its **hotspot** at signed 16-bit
coordinates, so it can stand half off any edge; it is **clipped** to the
view (`spr_view`: byte columns left..right, lines top..bottom), drawn
from 8x8 up to 32x32 pixels (the format allows 48 x 255), **mirrored**
by build-time copies or at run time, and **animated** by step lists.

**Frames.** 8 copy pointers (one per `x & 7`; 4-shift sets list each
twice), then an 8-byte header (`;@ struct frame_header`): `w` (bytes a
line of a shifted copy, + `FH_NARROW` when copy 0 is a byte narrower),
`h`, `hot_x`, `hot_y` (from the top-left), `box_x`, `box_y` (i8, from
the hotspot), `box_w`, `box_h`; each copy is `h` lines of `w` (mask,
data) pairs. The studio's animation editor writes `.anim` files
(`zx_gfx::anim`: images with their hotspot and hitbox, `image a mirror
b` for build-time mirrored copies, animations); a game's build turns
them into frames and step lists (`AnimFile::to_asm`). With `SPR_MIRROR
1` a slot is also mirrored at run time (`spr_flip`: a 256-byte reverse
table, 71 T a byte instead of 36).

**Animations** (`;@ struct anim_step`, 3 bytes): `dw frame : db
frames`, or `dw ANIM_GOTO : db step`, `ANIM_EVENT` (the slot's `event`
field = arg), `ANIM_END`, `ANIM_HIDE`. `anim_play` starts one (nothing
changes if it is playing it already), `anim_tick` moves every slot on
by the elapsed frames.

**XOR objects** (`XO_MAX`, default 8): 8-pixel-wide graphics (bullets)
XORed over everything, clipped to the view: `db lines`, `dw` the 8
copies, the copies (`ferrite_games::assets::xor8_asm`). **Particles**
(`PT_MAX` 24, `PT_LIFE` 20): `pt_burst` sends single pixels out in 16
directions (deterministic), `pt_tick` moves them, they vanish after
`PT_LIFE` to `PT_LIFE` + 7 frames or at the screen's edge.
`spr_frame`, once a frame between `fr_begin` and `db_end`, takes the
XOR objects and particles off, applies background changes (`bg_apply`),
erases and draws the sprites and puts the XOR objects and particles
back on.

The blit walks the graphic with `POP` with interrupts on: the Kit's ISR
runs on its own stack (`SPR_ISTACK`) and puts back the word its CPU
push overwrote (DE holds the last word popped), so no frame interrupt
is lost (the base Kit’s `spr_blit` keeps DI and loses the interrupt when it
falls inside: `tests/sprite_frames.rs` measures both).

| Routine | | T-states |
|---|---|---:|
| `spr_image` | A = slot, DE = frame: an animated sprite slot | 142 |
| `spr_move` | A = slot, DE = x, BC = y (i16: the hotspot) | 113 |
| `spr_ink` | A = slot, E = attribute (or `$FF` keep the cells') | 77-123 |
| `spr_flip` | A = slot, E = 1 mirrored (`SPR_MIRROR`) | 54-76 |
| `spr_view` | A = left, E = right (columns), C = top, B = bottom (lines) | 66 |
| `spr_frame` | the frame's sprites, XOR objects and particles | see below |
| `anim_play`, `anim_tick` | A = slot, DE = steps / A = elapsed | 490 (a new animation); 870-1,060 (4 slots, one changing frame) |
| `spr_move_xor`, `spr_image_xor`, `spr_hide_xor` | A = object, E = x, C = y / DE = graphic | 123, 120, 97 |
| `spr_xor8` | A = x, E = y, BC = graphic: XOR it now (twice: off) | 760 (4 lines in the view), 1,088 (cut by the view) |
| `pt_burst`, `pt_tick` | A = x, E = y, C = count / A = elapsed | 395 (one particle), 1,963 (four); 542-842 (`PT_MAX` 8, one live) |

T-states are `tests/sprite_actors.toml`'s (zx-unit on Swarm's build, 48K, the
inputs its tests give; `max_cost` holds them), and the contracts' `cost`
lines say the same. Measured in Swarm on the 48K (`tests/swarm.rs`,
uncontended code): a
16 x 8-12 sprite costs about 2,100 T to blit, 1,400 to erase (the map's
lines under it), 600-1,400 to place (in the view / cut at an edge) and
about 1,000 of bookkeeping: 5,000-6,000 T a moving sprite, plus about
2,000 when it moves to other cells (unpaint and paint), as the base Kit. An XOR
object is about 1,800 T a frame (off and on), a particle about 800.

```c
kit_spr_image(1, gfx_hornet_a);                     /* a frame from swarm.anim */
kit_spr_move(1, -6, 40);                            /* half off the left edge */
kit_anim_play(1, (kit_anim_step *)gfx_hornet_left);
```

```basic
kit_spr_move(1, x, y)
kit_anim_tick(kit_fr_update(3))
```

## Collision (`collide.asm`)

Hitboxes come from the frames (`box_x`, `box_y` from the hotspot,
`box_w` x `box_h`), mirrored with the frame when the slot is mirrored
at run time; a fixed-size slot's box is its 16 x 16 image; hidden slots hit
nothing. `col_update` works out every slot's box once a frame (call it after
moving or drawing the sprites); the tests then use those boxes (about
200-350 T a box tested). Positions are i16
(boxes within +-16,000). `tests/sprite_actors.rs` checks every routine against a
Rust model (140,000 tests, mirrored and cut boxes, fixed-size slots).

| Routine | | T-states |
|---|---|---:|
| `col_update` | every slot's hitbox as it is now | 1,685 (4 slots, one shown) |
| `col_hit` | A, E = slots -> NZ if their boxes overlap | 386-710 |
| `col_scan` | A = slot, E = first, C = count -> A = the first overlapping ($FF none) | 829 (2 slots, the first hits) |
| `col_range` | A = first, E = count: `col_find`'s slots | 40 |
| `col_find` | HL = x, DE = y -> A = the first slot of the range holding the point | 537-595 (2 slots) |
| `col_point` | A = slot, DE = x, BC = y -> NZ if inside | 193-296 |
| `col_tile` | HL = x, DE = y -> A = the map's glyph there (0 outside) | 34-185 |

```c
kit_col_update();
if (kit_col_scan(KEEPER, 1, 3) != 0xFF)             /* a diver touched the keeper */
    keeper_hit();
```

```basic
kit_col_update()
IF kit_col_find(bx, by) <> 255 THEN hits = hits + 1
```

## Actors (`actor.asm`)

Things that fly along paths given as data, in waves given as data, each
drawn by an animated sprite slot (actor n by slot `ACT_SLOT0` + n), with one
handler of the game's told of their events. Up to `ACT_MAX` (default
6) actors of 32 bytes (`;@ struct actor`: type, the game's state, x and
y as 24-bit fixed point (1/256 pixel), velocity in 1/256 pixel a frame,
the path step running, home, 8 user bytes).

A **path** is a list of 4-byte steps (`;@ struct path_step`: cmd, a, b,
frames): `PATH_VEL vx, vy` (1/16 pixel a frame), `PATH_TURN rate`
(rate/256 radian a frame, symplectic so circles close), `PATH_HOME
speed` (to home_x, home_y; then `ACT_EV_HOME`), `PATH_AIM speed` (at
`act_target_x/y`, 8 directions), `PATH_WAIT`, `PATH_EVENT e`,
`PATH_GOTO k`, `PATH_END` (`ACT_EV_END`). A **wave** is a list of
8-byte steps (`;@ struct wave_step`: delay, type, path, x, y; delay $FF
ends it): each spawns an actor (`ACT_EV_SPAWN` first); while every
actor is in use the step waits. `act_update` runs the wave, every
actor's path and moves their sprites; the handler (`act_fn`: HL = IX =
the actor, its `event` field says why) can change anything, kill the
actor or give it a new path. Everything is integer and deterministic:
`tests/sprite_actors.rs` flies 900 frames of paths and waves against a Rust
model (`World`), exact to the byte, and checks that turns close.

**Paths as curves.** A path's curve is what `act_update` integrates
from its steps: the model in `tests/sprite_actors.rs` (`World::step`, the same
rounding) traces it exactly, so an editor can draw a path from the
steps alone and edit it by its steps (each step's end is a control
point; a TURN is a circular arc of radius speed / rate). A curve drawn
freely would go back to data by fitting VEL segments and TURN arcs to
it and writing the steps (the table is regenerated, nothing else
changes). Swarm's paths and wave are C arrays of these steps
(`games/swarm/main.c`).

| Routine | | T-states |
|---|---|---:|
| `act_init` | HL = handler (`act_fn`): every actor free | 2,160 (`ACT_MAX` 3) |
| `act_wave` | HL = wave: start it | 46 |
| `act_spawn` | A = type, DE = x, BC = y -> A = actor ($FF none free) | 257 (none free), 1,136-1,205 |
| `act_path` | A = actor, DE = path: follow it from its first step | 180 |
| `act_kill` | A = actor: free, its sprite hidden | 177 |
| `act_update` | A = elapsed frames: waves, paths, sprites | 2,055 (one actor starting a VEL step); in Swarm about 1,900 a frame for 3 actors |

```c
static void on_actor(kit_actor *a)                  /* HL = IX = the actor */
{
    if (a->event == KIT_ACT_EV_END)
        kit_act_kill(a - kit_act);                  /* its number */
}
kit_act_init(on_actor);
kit_act_wave(arrivals);
```

```basic
kit_act_init(@on_actor)
kit_act_update(kit_fr_update(3))
```

## Input (`input.asm`)

| Routine | In / out | Clobbers | T-states |
|---|---|---|---|
| `input_init` | default keys P O A Q SPACE (R L D U F), keyboard | | |
| `read_input` | -> A = `in_now`, `in_new` = newly pressed; bits as Kempston: 1 right, 2 left, 4 down, 8 up, 16 fire (`IN_*`) | F, B, DE, HL | keys 533-568 (Sinclair, cursor up to 621), Kempston 136 |
| `scan_key` | -> A = key code 0-39 (half-row*5 + bit) or $FF | F, BC, E | 82-645 |
| `any_key` | NZ if any key (or Kempston fire) | AF | 37-90 |
| `key_bits` / `set_key` | A code -> D, E port and bit / A code, C control 0-4: redefine | AF, B / AF, B, DE, HL | |
| `key_name` | A code -> HL name ("SPACE", "Q"...) | AF, B | |

`in_mode`: `CTRL_KEYS` (the redefinable `in_keys`), `CTRL_KEMP` (port $1F,
active high), `CTRL_SIN1` (Interface 2 left port = keys 6 left, 7 right,
8 down, 9 up, 0 fire), `CTRL_SIN2` (right port = 1 left, 2 right, 3 down,
4 up, 5 fire), `CTRL_CURS` (5 8 6 7 0). `in_force` is ORed into the
result (attract-mode autopilots, tests).

## Sound (`sound.asm`)

**Effects.** A list of 4-byte steps `frames, period, sweep, flags` ending
in 0 (flags: bit 0 noise, bit 1 low octave, bit 2 hold the AY volume,
bits 4-7 AY volume). `sfx_play` (HL effect, A priority) starts one unless
a more important one plays; `sfx_stop`. On the 48K the speaker toggles
every 13*period+74 T (low octave 51*period+74) inside `beeper_idle`, the
idle hook: the tone plays in the time `frame_sync` would spend halted, so
effects cost the game nothing. On the 128K they play on AY channel C
(period, x4 for low; volume decays unless held; noise period = period/8).

**Music.** `mus_play` (HL song), `mus_stop`. A song is 3 channel streams
(`DW A, B, C`); stream bytes: $00-$5F note (0 = C1), $60 rest, $61 hold,
$80-$BF length (b - $7F frames), $C0-$CF instrument, $F0 w call, $F1
return, $F2 w jump, $FF stop. Instruments (`MUS_INSTR`, 8 bytes): mixer
flags, noise, volume envelope, arpeggio, detune; envelopes are a byte per
frame with $FF = hold and $80+n = loop to n. `ferrite_games::music`
compiles a text notation to this (`C4 E4 l8 i3 [ ... ]2 r - end`). On a
48K with `mus_beep` = 1 the lead channel (`mus_lead`) plays on the beeper.
`ay_out` writes R0-R12 (unrolled, 561 T).

**External players.** `mus_external` (HL routine, 0 = off) makes the ISR
call another player that writes the AY itself, e.g. zx-music's PT3 player
(`pt3_play`): Glimmerwood's 128K title tune is a zx-music `Song` compiled
with `zx_music::to_pt3` and played by `zx_music::z80player`.

Measured ISR cost in Glimmerwood (ISR entry to RETI, with the IM 2
acknowledge):

| | average | max |
|---|---:|---:|
| 48K, game (effects only) | 558 T | 843 T |
| 128K, game (kit player, 2 channels + effects + `ay_out`) | 2701 T | 6295 T |
| 128K, title (zx-music `pt3_play`, 3 channels) | 4872 T | 7991 T |
| 48K, title (kit player computing the beeper lead) | 3061 T | 5305 T |

The kit player is used in game because the PT3 player's cost (zx-music
measures 4.8 kT average, up to 9-14 kT on dense rows) would not leave
room for five sprites at 50 fps on the 128K.

## Utilities (`util.asm`)

| Routine | | T-states |
|---|---|---:|
| `rand` | -> A (= L), HL seed; xorshift16 (7, 9, 8), period 65535 | 102 |
| `srand` | HL = seed | 45-46 |
| `rand_below` | A = n (1-255) -> 0..n-1 | 243-698 |
| `bcd_add` | HL, DE = last bytes, B = bytes -> C on overflow | ~50 a byte |
| `bcd_cmp` | HL, DE, B: C if (HL) < (DE), Z if equal | |
| `memset` | HL, BC (>= 1), A | ~21 a byte |
| `mul8` | A x E -> HL | 349-397 |

## Maths (`maths.asm`)

Fixed-point formats: fx88 (s8.8, 256 = 1.0), fx14 (s1.14, 16384 = 1.0,
unit vectors and sines), s0.7 (signed byte sines, 127 = 1.0); angles are
bytes, 256 to the turn, from +x towards +y (clockwise on the screen,
192 = up), or words (65536 to the turn). `mx_init` builds the tables:
`MX_QSQ` (1 KB quarter squares, page aligned) and, with `MX_TRIG` 1 (the
default), `MX_SIN` (768 B: fx14 sines, s0.7 sines), 56,000 T (33,000
without trig). Every routine is pure (no variables) and checked against
a Rust model in `tests/maths.rs`: exhaustively for one- and two-byte
inputs (`mx_div16_8` on 951,968 cases), 100,000 random inputs for wider
ones. T-states on uncontended memory, from the routines' contracts:

| Routine | | T-states | Accuracy |
|---|---|---:|---|
| `mx_mul8s` | A x E signed -> HL | 149 | exact |
| `mx_mul8u` | A x E -> HL | 183 | exact |
| `mx_mul16x8u` | BC x A -> A:HL (24 bits) | 225-319 | exact |
| `mx_mul16` | HL x DE -> DEHL | 283-794 | exact |
| `mx_mulfx` | fx88 HL x DE -> HL (rounded down) | 397-980 | exact |
| `mx_mul16s8` | HL x E / 128 signed -> HL | 97-418 | exact |
| `mx_div16_8` | HL / E -> HL, A = remainder | 288-690 | exact |
| `mx_div16` | HL / DE -> HL, DE = remainder | 1,292-1,334 | exact |
| `mx_div32_16` | DEHL / BC -> DEHL, BC = remainder | 1,777-3,600 | exact |
| `mx_sqrt16` | HL -> A = floor(sqrt) | 744-820 | exact |
| `mx_sqrt32` | DEHL -> HL = floor(sqrt) | 1,894-2,132 | exact |
| `mx_recip` | HL = z -> 1/z = HL / 2^A (HL 32768-65535) | 127-294 | 2^-9 |
| `mx_sin`, `mx_cos` | angle A -> A (s0.7) | 28, 35 | rounded |
| `mx_sin14`, `mx_cos14` | angle A -> HL (fx14) | 43, 50 | rounded |
| `mx_sin16`, `mx_cos16` | angle HL -> HL (fx14, interpolated) | 443-583 | 1.9 / 16384 |
| `mx_atan2` | A = dx, E = dy (bytes) -> angle | 151-704 | 0.65 / 256 |
| `mx_atan2_16` | HL = dx, DE = dy -> angle | 204-1,250 | 0.87 / 256 |
| `mx_atan_oct` | B = x, C = y -> 0-64 (the first quadrant) | 19-543 | 0.65 / 256 |
| `mx_dist`, `mx_dist16` | length of (dx, dy): max + 3/8 min | 98-121, 169-208 | -9 % to +7 % |

`mx_recip` is assembled with `MX_RECIP` 1 (default 0): a 512-byte table
of 2^31 over each range's middle, looked up by z's 8 bits after its
leading 1.

## Pixels (`pixel.asm`)

Pixel drawing for line art, into any screen-layout buffer: `gx_target A`
(a base, $40 for screen 0, $C0 for the 128K's screen 1 while it is paged
at $C000) or `gx_screen` (the one `scr_hi` names: call it after
`db_begin`). `gx_init` (61,000 T) builds `GX_TAB` (1,280 B, page
aligned: row addresses, x / 8, bit masks, and the variables `gx_mode`,
`gx_pat`, `gx_pat2`, `gx_view`). Coordinates are bytes, x 0-255, y 0-191.
`gx_set_mode` (0 OR, 1 XOR, 2 clear) patches the drawing code of
`gx_line`, `gx_pset` and the shapes made of lines. XOR draws each pixel
once, so drawing a shape twice removes it. Spans PUT a pattern byte
(`gx_pat`, `gx_pat2`: dithers, 0 to clear). `tests/pixel.rs` compares
every routine with a Rust model, byte for byte (all 49,152 points, lines
from the centre to every border pixel and 20,000 random ones, clipped
lines, spans, circles and discs of every radius).

| Routine | | T-states |
|---|---|---:|
| `gx_plot`, `gx_xplot`, `gx_unplot` | A = x, E = y: set, flip, clear | 89, 89, 93 |
| `gx_point` | A = x, E = y -> NZ if set | 82 |
| `gx_addr` | A = x, E = y -> HL = byte, A = mask | 75 |
| `gx_pset` | in the mode; rows 192-255 skipped | 26-109 |
| `gx_down`, `gx_up` | HL = byte -> the row below / above | 26-65, 30-69 |
| `gx_line` | HL = (x0, y0), DE = (x1, y1), Bresenham | 250-400 + 74-110 a pixel |
| `gx_line_clip` | HL -> 4 words (x0, y0, x1, y1), any 16-bit values, clipped to `gx_view` | 300-16,200 + 74-110 a pixel |
| `gx_vline` | A = x, E = y0, C = y1 | 270-420 + 74-110 a pixel |
| `gx_hline`, `gx_hline2` | A = x0, E = x1, C = y: `gx_pat` / `gx_pat2` | 200-360 + 11 a byte |
| `gx_span2` | as gx_hline, `gx_pat` left of x = B, `gx_pat2` from it | 150-800 + 11 a byte |
| `gx_rect` | HL -> x0, y0, x1, y1: the outline, in the mode | 300-1,700 + 74-110 a pixel |
| `gx_fill` | HL -> box: filled with `gx_pat` | 20-40 + 300-440 a row + 11 a byte |
| `gx_circle` | HL = (x, y), A = r: midpoint, in the mode | 50-400 + 100-300 a pixel |
| `gx_disc` | HL = (x, y), A = r: spans of `gx_pat` | 0-300 + 270-2,700 a midpoint step |
| `gx_mid0`, `gx_mid` | the midpoint circle's start and step, for your own shapes | 62, 77-97 |
| `gx_target`, `gx_screen` | the buffer (10,400 T when it builds the second row table) | 157-10,402 |
| `gx_set_mode` | A = 0 OR, 1 XOR, 2 clear | 188 |
| `gx_clear_view` | A = fill byte: the character rows `gx_view` meets, full width, PUSH | 2,600-6,400 + 5-11 a byte |
| `gx_copy_view` | A = source, E = destination (buffer bases): the same rows, LDI | 1,200-3,700 + 16-17 a byte |
| `gx_flood` | A = x, E = y: 4-connected scanline fill within `gx_view` (64 seeds) | about 150 a pixel tested |

`gx_line_clip` (Cohen-Sutherland) draws straight away when all four
coordinates are bytes within the view (about 300 T); otherwise each end
outside moves onto the boundary its outcode names, the other coordinate
computed exactly (rounded) from the original ends: up to two cuts an
end, each about 1,100-2,000 T. Exact model: `zx_gfx::raster::clip_line`.

`gx_clear_view` writes with PUSH while interrupts stay on (`;@ sp
guarded GX_GUARD`): the lowest `GX_GUARD` bytes of each run (default 64,
a multiple of 32) are written with LD, so an interrupt arriving while SP
is in the buffer pushes only onto bytes still to be cleared. The Kit's
deepest interrupt is 34 bytes (`kit_isr` 24 + `snd_isr` 10;
`tests/clear_isr.rs` checks GX_GUARD against the real frame interrupt):
raise `GX_GUARD` if your own ISR hook (a music player) pushes more. On
the visible screen those few bytes can show the interrupt's junk until
the PUSHes reach them: harmless for back buffers and Kit's shadow
buffer, a flicker of a few bytes on a shown screen.

## Frame pace (`frame.asm`)

The main loop runs at a fixed rate with true-time physics:

```
        ld a,1                  ; 1 = 50 fps, 2 = 25, 3 = 16.7
        call fr_init            ; after snd_init: chains its ISR hook
main:   ld a,4                  ; catch up at most 4 frames
        call fr_update          ; A = frames since the last update
        ... move things A frames on ...
        call fr_begin           ; wait for the last flip, db_begin
        ... draw ...
        call db_end             ; the ISR flips at the next interrupt
        jr main
```

Who runs when: the interrupt (50 Hz) counts frames, plays sound and
flips the screens (`fr_isr`, chained in front of the old ISR hook);
everything else runs in the main loop at its rate, or as a task at a
lower rate (`sched.asm`); the time left is `fr_spare`. With `fr_` the
main program does not call `db_flip` or `show_screen`.

| Routine | | T-states |
|---|---|---:|
| `fr_init` | A = rate (frames per update) | 233 |
| `fr_update` | A = cap -> A = elapsed frames (late: `overruns` + 1) | waits |
| `fr_begin` | wait for the ISR's flip (128K), then `db_begin` | 93 + the wait |
| `fr_page` | A = bank -> A = the bank that was at $C000 | 118-238 |
| `fr_detect` | -> A: 0 48K, 1 128K / +2, 2 +2A / +3, 3 Pentagon, 4 TC2048, 5 16K | 1-4 frames |

`fr_spare` counts the idle spins of the last wait (35 T each, a little
more while the screen is drawn: `KIT_VARS` is contended); $FFFF when
another idle hook (the beeper) ran. `fr_detect` tells the models apart
by RAM at $FFFF (a 16K has none), the TC2048's SCLD port, the
Pentagon's longer frame (1,980 spins of 36 T a frame against 1,959) and
the contention of bank 4 on the +2A / +3 (64 spins fewer). Its counting
loop reads only $C000 and its own code (the interrupt, through a
borrowed ISR hook, ends it by writing into that code), so the counts are
the same wherever `KIT_VARS` and `FR_VARS` are; `tests/frame.rs` runs it
on all eight models with `KIT_VARS` in contended and in fast RAM. Memory: `FR_VARS`, 16 bytes.

**Telemetry for the studio's performance view** (docs/studio/PERF.md):
`fr_updates` counts the updates `fr_update` gave (a word; 38 T an
update), and `fr_stats` is a `;@ struct fr_telemetry` record after
`fr_update`'s code: a version byte (1), then pointers to `fr_updates`,
`frames`, `overruns`, `fr_rate` and `fr_spare`. The studio finds it
through the symbols and the `.fdbg` (asm, C and BASIC projects alike),
reads the counters, and times updates by execution reaching `fr_update`
(the work is done) and `fr_update.go` (the wait is over). It comes with
`fr_update` and adds nothing to programs that do not use it. The
scheduler's table is declared `;@ var FR_TASK_TAB:fr_task[FR_TASKS]`, so
the studio also shows each task's runs, cost (from its `fr_tasks.call`
to its return), overruns and budget.

## Task scheduler (`sched.asm`)

Routines that need not run every frame are tasks: `fr_task_add` (HL =
routine, E = period 1-127, C = phase) puts one in `FR_TASK_TAB`
(`FR_TASKS` entries of 10 bytes, default 8), and `fr_tasks` (A = the
elapsed frames, from `fr_update`) runs those that are due, in table
order. A task runs on the frames where (frames since it was added +
phase) is a multiple of its period, so four dials with period 4 and
phases 0-3 cost one dial a frame. It is called with A = the frames since
its last run and may change every register (fr_tasks keeps its IX).

* Catch-up: after a late update (elapsed > 1) a task that came due runs
  once, with all the elapsed frames; it never runs twice to catch up.
* Overruns: a task during which the next update's deadline passed gets
  its `overruns` byte increased (to 255): the slow task is named. A task
  that starts already late is not blamed.
* Two screens (128K double buffering): a task that drew has drawn one
  screen only. With `FT_BOTH` (the default for periods above 1) it runs
  again on the next update with A = 0, "the same state, the other
  screen". Period-1 tasks draw both screens anyway.
* Skip what has not changed: `fr_dirty` (HL = two shadow bytes, one per
  screen; A = the value now) returns the value the screen being drawn
  shows and NZ if it differs; a task returns at once when nothing moved
  (about 120 T in Gauges).

| Routine | | T-states |
|---|---|---:|
| `fr_tasks_init` | no tasks | 20-30 + 49-50 a task |
| `fr_task_add` | -> HL = the entry (`fr_task`), 0 when full | 72-300 + 103 an entry in use + 16 a phase step |
| `fr_tasks` | A = elapsed | about 100 a task not due, 250 + the task for one due |
| `fr_dirty` | HL = shadows, A = value -> A = old, NZ = changed | 61-89 |

An entry (`;@ struct fr_task`): routine (word), period, count, flags
(`FT_ON` 1, `FT_BOTH` 2, `FT_AGAIN` 128 = the second run is pending),
last (frames at its last run), overruns, budget (word, for the tools).
The ISR stays 50 Hz; tasks are main-loop work at lower rates; the idle
time is `fr_spare`. Tested in
`tests/sched.rs` (due selection, staggering, catch-up against a model,
overruns, second-screen runs, `fr_dirty`, a full table) and by Gauges on
the emulated 48K and 128K.

## Banks (`bank.asm`)

| Routine | | T-states |
|---|---|---:|
| `bk_dzx0` | HL = ZX0 data, DE = destination -> both ends | 600-800 + 21-150 a byte (22-25 measured) |
| `bk_unzx0` | A = bank, HL = data in it ($C000-$FFFF), DE = destination below $C000 | 600-1,300 + 21-150 a byte |
| `bk_copy` | A = bank, HL = source, DE = destination, BC = length | 216-456 + 21 a byte |
| `bk_call` | A = bank, HL = routine in it: called with the bank paged, the old bank back after; nests | + 222 (48K) / 462 (128K) |

`bk_dzx0` is zx-pack's own ZX0 decompressor (the one its loaders use),
the same bytes, so data packed by zx-pack (`zx_pack::zx0::compress`)
unpacks at run time; it modifies its own code (keep it in RAM). The
bank routines page with `page_c000` (interrupts stay on) and put back
the bank that was there; on a 48K the bank number is ignored and they
work on the one RAM. Data gets into the banks from the tape through
zx-pack's bank blocks (`[[block]] bank = N` in `ferrite-game.toml`: the
boot code loads them into the bank on a 128K and skips them on a 48K);
`bankres.asm` finds it there by number.

## Wireframe 3D (`wire.asm`)

Convex objects drawn with hidden-line removal, a camera that flies
among them, a starfield and four ways to erase the last frame. Needs
`maths.asm` and `pixel.asm`; the 3D window is `gx_view`.

```
        call mx_init            ; quarter squares, sines
        call gx_init
        call w3_init            ; the projection's centre: gx_view's middle
loop:   call w3_begin           ; erase (W3_ERASE), target the buffer
        ld ix,camera            ; a w3_inst: its nose is where it looks
        call w3_camera
        ld ix,ship              ; object, position, axes
        call w3_draw            ; NZ: drawn; w3_t = where, camera space
        call w3_end             ; SHADOW: the buffer onto the screen
```

Space: x right, y up, z forward, i16 world units; the view cone is 90
degrees across the view's width (x * 128 / z pixels from the centre),
the near plane z = 128, and w3_draw reaches 16,383 units on each axis
of camera space. An instance (`;@ struct w3_inst`, 32 bytes): +0 the
object, +2 x, y, z (i16), +8 side, +14 up, +20 nose (fx14 unit vectors,
the instance's axes in the world), +26 flags (bit 0 `W3_HIDE`; bits 1-2
the update period, bits 3-5 the cache slot x `W3_SLOT`: see "Per-object
update rates"; bits 6-7 reserved for the Kit), +27 five bytes for the
game. `w3_matrix` sets axes from yaw, pitch and roll (byte sines and
quarter-square products: within about 1 %); `w3_turn` turns them a
little about one of their own axes (a shear pair of quarter-square
products), and `w3_orthonormalise` squares them up again now and then.

Per instance: a bounding-sphere cull (behind, outside the cone, beyond
reach: nothing; far: one dot), the camera moved into object space so
only the faces' planes are tested (an edge is drawn if either of its
faces is seen: exact for convex objects), vertices rotated and
projected once, only when an edge needs them (a 3 x 3 kernel of
quarter-square products patched per instance), edges crossing the near
plane cut in 3D, then `gx_line_clip` (or `gx_line` when both ends are
within the view and nothing is logged). `zx_gfx::wire` is the exact
model: `tests/wire.rs` draws 1,200 random scenes (3,053 instances: near
cuts, culls, dots) on the Z80 and in Rust and compares the screens byte
for byte, with the same counts and camera-space positions.

| `W3_ERASE` | How the last frame goes | For |
|---|---|---|
| 0 CLEAR | `w3_begin` clears the view's rows (`gx_clear_view`) | the 128K's double buffer |
| 1 REDRAW | the lines drawn (`W3_LINES` a screen, two logs) are drawn again in clear mode | sparse scenes |
| 2 XOR | lines XORed on, XORed off again | one screen, flickers |
| 3 SHADOW | draw into a 4 KB buffer (`W3_SHADOW`, rows 0-127), `w3_end` copies it (`gx_copy_view`) | the 48K, no flicker |

Logged modes draw at most `W3_LINES` lines (and stars) a frame, so the
erase always matches. Memory (`;@ reserve`): `W3_VARS` 256 and `W3_VC`
512 (page aligned), `W3_LOG` 8 x `W3_LINES` per log, `W3_STAR_TAB` 6 a
star, `W3_SHADOW` 4 KB ($2000-aligned); a mode that does not use a
block gets size 0 and no code writes through it (asserts and
`tests/wire.rs` `unused_reserves_stay_untouched`).

| Routine | | T-states (measured) |
|---|---|---:|
| `w3_draw` | IX = instance -> NZ drawn | see below |
| `w3_camera` | IX = the camera instance | up to 1,572 |
| `w3_project` | HL -> a world point -> B, C on the screen, NC if in front | up to 6,929 |
| `w3_matrix` | A = yaw, E = pitch, C = roll, HL -> axes | up to 4,789 |
| `w3_turn` | IX, A = axis (0 pitch, 1 yaw, 2 roll), E = angle / 1024 rad | up to 2,122 |
| `w3_orthonormalise` | IX | up to 36,950 |
| `w3_stars` | A = speed, E = roll, C = pitch: `W3_STARS` dots | about 1,430 a star (full view, moving and rolling) |
| `w3_period` | IX, A = turn (256ths of a radian an update) | about 720 |
| `w3_begin`, `w3_end` | erase / show | CLEAR or SHADOW: `gx_clear_view` (4 KB 24,000), `gx_copy_view` (4 KB 67,000) |

Where a ship in view goes (`tests/wire.rs` `draw_profile`: the
*Vector* ships 900-5,000 units ahead, 8.1 vertices, 11 faces, 12 edges
and 206 pixels on average), compared with the design targets (§4.5), before and after tuning:

| | Target | Before tuning | After tuning |
|---|---:|---:|---:|
| a vertex (rotated, projected) | about 1,100 | 4,200 | 3,640 (kernel about 1,300, projection about 780) |
| a face | about 300 | 900 | 890 |
| an edge | about 400 + 40 a pixel | about 1,100 + 95 a pixel | the same (`gx_line`: 74-110 a pixel) |
| setup (cull, M = C R, camera in object space) | | 19,300 | 18,000 |
| a ship as above | 35,000-45,000 | 94,575 | 88,277 |
| Heron (28 vertices, 13 faces, 38 edges; `detail_profile`) | | 147,141 | 135,772 |
| a star | about 300 | about 1,570 | about 1,430 |
| `w3_matrix` | about 2,000 | 16,323 (fx14 products) | 4,789 (byte products) |

The pipeline keeps 16-bit sums throughout (vertices within a world
unit), which is where the factor of two to four goes; the plan's
figures assumed 8-bit precision. *Vector* (games/vector) measures the
whole frame in `crates/ferrite-games/tests/vector.rs`.

### Per-object update rates and planets

With `W3_CACHES` slots (config; 16 + 8 x `W3_CLINES` bytes each in the
`W3_CACHE` reserve), an instance with a period (flags bits 1-2: every
2nd, 4th or 8th update) and a slot (flags bits 3-5, x `W3_SLOT`; also
its phase) is drawn in full once a period and its lines recorded; the
updates between redraw those lines shifted by the centre's move on the
screen (the transform skipped: about a third of a full draw's cost for
the test objects, the pixels being the rest). A full draw comes sooner
when the radius on the screen changes by more than `w3_lag` pixels
(default 2; the game may raise it when late), the slot holds another
instance or object, or the lines overflowed the slot. `w3_period(IX,
A)` picks the period from the apparent turn A (256ths of a radian an
update, the object's own and the camera's roll): the longest that
keeps turn x radius within `w3_lag`. `w3_cached` tells which happened;
`w3_frame` counts updates (`w3_begin`). Exact model: `zx_gfx::wire`
(`Wire::with_caches`, `period`, `draw_at`); `tests/wire.rs`
`cached_flights_equal_the_reference`.

`W3_PLANETS`: an object with flag 2 (`zx_gfx::model::PLANET`, no
vertices) is a circle of its radius: 16 lines around the projected
centre, through `w3_line` (clipped, logged, cached). Models may also
carry `marks`: lines on a face, drawn when it is seen (details such as
engines and hatches).

### Object format and `make_model`

Objects are data the tools make: `zx_gfx::model::make_model` turns a
text model (`*.toml`) or a Wavefront `.obj` into the object format,
working out the faces' normals and plane distances, each edge's two
faces, the bounding radius, and checking the limits (32 vertices, 24
faces, 64 edges, coordinates -127..127, world radius at most 16,256)
and convexity. Use it from a build (as `ferrite_games::vector` does:
`gen/models.asm`) or the command line:

```
cargo run -p zx-gfx --bin make_model -- --asm models.asm models/*.toml
cargo run -p zx-gfx --bin make_model -- --bin out/ --fit 100 --shift 3 ship.obj
```

`--asm` writes each model as `m_<name>:` and its data (to standard
output without it), `--bin DIR` a `<name>.bin` each; the report (sizes,
convexity, a cost estimate) goes to standard error, and a model beyond
a limit fails the run. The text format:

```toml
name = "dart"
shift = 2                  # a model unit = 2^shift world units (0-7)
scale = 1.0                # optional: multiply the coordinates first
fit = 100                  # or: scale so the largest coordinate is 100
vertices = [[0, 0, 60], [-30, 0, -20], [30, 0, -20], [0, 12, -20]]
faces = [[0, 1, 3], [0, 3, 2], [1, 2, 3], [0, 2, 1]]   # vertex loops
hull = true                # instead of faces: the vertices' convex hull
lines = [[0, 3]]           # extra lines, always drawn
marks = [[4, 5]]           # lines on a face, drawn when it is seen
all_edges = false          # true: no back-face culling
```

The object (bytes):

```
header  nverts, nfaces, nedges, shift, radius, flags (bit 0: every edge,
        bit 1: a planet)
verts   nverts x (x, y, z) i8, model units
faces   nfaces x (nx, ny, nz) i8 (the outward unit normal x 127), d i16 (n . a vertex)
edges   nedges x (v0, v1, f0, f1) u8   f0 = $FF: always drawn; f1 = $FF: one face
```

A face is seen when n . camera > d (the camera in model units); hidden
lines are exact for convex objects (make_model warns otherwise). Keep
models small in world units for near views: the radius times 2^shift
decides when an object is culled or becomes a dot. OBJ files are y up
with z towards the viewer; make_model turns them to the Kit's z
forward. The studio's Files tree previews a model (an `.obj`, or
"Preview 3D model" on a model's `.toml`) through `zx_gfx::wire`, which
draws exactly what the Spectrum will.

## Resources (`bankres.asm`)

zx-pack's `banks::layout` places resources (each packed with ZX0 or not)
in main RAM or in banks and writes a table, `BK_RES`: 6 bytes a resource
(the bank or $FF for main RAM, the address, the stored length, flags:
bit 0 ZX0) and an `equ` per name. The bank images become bank blocks.

| Routine | | T-states |
|---|---|---:|
| `bk_table` | HL = the table (`BK_RES`), once | 26 |
| `bk_load` | A = resource, DE = destination below $C000 -> NC loaded, DE after it; carry: in a bank on a 48K (nothing done) | 150-800 + 21-150 a byte |

## Maps and rooms (`map.asm`)

A map is what the graphics studio's map editor exports
(`zx_assets::map::export`): a descriptor (`map_desc`, 20 bytes), the
tiles (8 lines each; `map_init` puts them in the glyph planes from
`glyph0`, both copies on a 128K), the meta-tile table (2 x 2 glyphs and
their colours, page aligned: 64 meta-tiles), each glyph's tile flags
(page aligned), the physics constants (`pf_params`), the animated tiles,
the rooms' titles and the rooms as `bankres` resources. A room is 16 x
`MAP_H` meta-tiles (default 11: rows `MAP_TOP` = 2 to 23, two rows for a
HUD), unpacked into `ROOM_BUF`: exits for the 128K and for the 48K (left,
right, up, down; `MAP_NONE` closed), border, tag, the spawns (type, x, y,
parameter; type bit 7: an item, its parameter the item bit) and the
meta-tiles. Rooms marked `48k` in the editor are in main RAM (the 48K's
world, whose exits close where they would leave it); the others are in
banks.

Tile flags: `MAP_SOLID`, `MAP_PLATFORM` (stood on from above), `MAP_LADDER`,
`MAP_HAZARD`, `MAP_SLOPE_R` (rising to the right), `MAP_SLOPE_L`,
`MAP_ANIM`, `MAP_USER`.

| Routine | | T-states |
|---|---|---:|
| `map_init` | HL = the map (`map_desc`): tiles into the glyph planes, the tables patched in, animation timers reset | 500-800 + 40 an animation + 300-700 a tile |
| `map_clear` | every item untaken (a new game) | 58 + 25 a byte of `MAP_GOT` |
| `map_take` / `map_has` | A = item bit: taken from now on / NZ if taken | 120-290 / 110-280 |
| `room_load` | A = room -> NC loaded: unpacked (`bk_load`), its exits for this machine, border, tag, spawns (taken items left out) and TILEMAP / ATTRBG, its animated cells noted | 60,000-90,000 (measured 69,600-72,400) |
| `room_show` | draw it (rows `MAP_TOP`-23) and forget the background queue. Two screens: drawn hidden, shown at one flip, then the other screen. One screen: a wipe. The frame clock restarts after it (a room change is a pause, not an overrun) | one screen 128,000-192,000 (measured 150,000) |
| `room_go` | A = `MAP_LEFT`/`RIGHT`/`UP`/`DOWN` -> NC moved: `room_load` and `room_show` that way | |
| `map_at` | HL = x, DE = y (signed pixels) -> A = the tile's flags; off the map the nearest edge cell's | 170-230 |
| `map_flags` | B = column, C = row -> A = flags | 245-265 |
| `map_anim` | A = elapsed frames: animated tiles that are due get their next frame's lines and their cells queued (`bg_queue`) | 30-60,000 (1,600-1,800 a step of a 4-cell meta-tile) |

Variables (C: `kit_room_cur`, `kit_room_exits[4]`, `kit_room_border`,
`kit_room_tag`, `kit_room_nspawn`, `kit_room_spawns[]`, `kit_room_time`,
`kit_map_got[]`). Configuration: `MAP_H` (11), `MAP_SPAWNS` (16),
`MAP_ITEMS` (256), `MAP_AMETAS` (animated meta-tiles a room, 16),
`MAP_ANIMS` (8); blocks `MAP_VARS`, `ROOM_BUF`, `MAP_GOT`, `MAP_ACELL`,
`MAP_ASTATE` (fast RAM).

A room change in a game: when the body's centre crosses an edge, load
the room that way (`kit_room_exits[dir]`), move the body to the other side
(x ± 256, or y ± the map's height), place what the spawns say, then
`room_show` (*Rooms*, `edges()`). The studio's reachability check does
the same.

## Platform physics (`plat.asm`)

`pf_step` moves a body (`pf_body`, 16 bytes: x and y with a fraction
byte each, vx, vy in 1/256 pixel a frame, flags, coyote counter, the
platform it rides, width, height, the flags it touched) one frame with
the input bits (`read_input`'s: right, left, down, up, fire = jump)
through the map's tile flags, with the map's constants (`pf_params`:
gravity, gravity while jump is held, jump speed, fall limit, walk speed,
acceleration, deceleration, coyote frames, climb speed):

* walking with acceleration and deceleration, stopped by `MAP_SOLID`
  (`PF_WALL`); slopes walked up and down (the body's centre stands on the
  slope's surface);
* a variable jump (gravity is lower while jump is held and the body
  rises: held 72 pixels, tapped 32 with the defaults), coyote time (a
  jump a few frames after walking off an edge), heads bump (`PF_HEAD`);
* landing on `MAP_SOLID` and on `MAP_PLATFORM` from above (`PF_LANDED`);
* ladders: up or down grabs a ladder at the body's centre (centred on its
  cell), climbs at the climb speed, stands at the top of a ladder (a
  ladder-and-platform tile), jumps off at any height;
* moving platforms (`pf_plat`, `PF_PLATS` of them: x, y, width, dx, dy,
  the range, every how many frames it steps): `pf_plats_move` moves them,
  a body standing on one rides it (`PF_RIDE`) and is carried;
* `hit`: every flag the body touched this frame (`MAP_HAZARD`: the game
  takes a life).

| Routine | | T-states |
|---|---|---:|
| `pf_init` | HL = the constants (the map export's `<map>_phys`) | 294 |
| `pf_plats_move` | one frame of the moving platforms | 60-80 + 200-330 a platform |
| `pf_step` | IX = body, A = input bits | 1,500-9,800 |

`zx_assets::map::phys` is the same physics in Rust, frame for frame
(tests/tile_maps.rs compares every byte of the body for 45,000 frames of
random input): the studio's jump arcs and reachability use it.

## Game framework

`scene`, `ui`, `hiscore`, `replay`, `save`, `front` and `input2` (each
file's head has an example; [front-end measurements](../../docs/kit/FRONT-END.md)
has the details, the costs and the save format):

* **Scenes.** `scn_init(HL=table)` takes `scene` records (init, frame,
  leave, flags `SCN_PAUSE` / `SCN_INPUT`, the most elapsed frames).
  `scn_go(A)` asks for a scene; `scn_run` is the main loop for ever.
  Every update it does the switch, `fr_update`, `rec_step`, the pause
  key, then the frame routine with A = elapsed.
* **Waiting.** Waits for a key or a step use `scn_sync`: the next
  frame, never counted in `overruns`.
* **Still pages on the 128K.** These call `scn_single` (screen 0 shown
  and drawn on).
* **Transitions.** `scn_fade` (8 steps, 21,840 T a screen each),
  `scn_fade_out`, `scn_wipe` (4 columns a frame).
* **The front end.**
  * Give `fe_run` a `fe_game` record:
    * the start, frame, pilot and title routines;
    * the game-over byte and the score;
    * the recording buffer, the ticker, the save file's name and the
      colours.
  * Call `sav_init` before `kit_mirror`.
  * The game must depend only on `in_now` / `in_new`, the elapsed
    frames and `rand`, and its start must reset all of its state.
    Otherwise the attract mode's replay drifts.
* **Saving.** Call `sav_save` / `sav_load` with HL = data, DE = size,
  BC = name and A = `sav_best` (or `SAV_TAPE`, `SAV_ESX`, `SAV_TRD`).
  On failure carry is set and A = `SAV_E...`.
* **Memory.** The data and the save blocks must be paged in.

## Tests

Run `cargo test -p ferrite-games --test kit` from the Ferrite source checkout.
the demo builds into `.tap` / `.tzx`, loads on the 48K and the 128K and
runs 500 frames at 50 fps with no overrun; every routine above is timed in
the emulated 48K (`time_call`: registers set, PC = routine, a sentinel
return address, T-states read from the machine). `--test paging` checks
paging against the frame interrupt (above). The showcase's tests
exercise the rest (see `games/showcase/README.md`).

`cargo test -p ferrite-games --test kit_contracts` checks the `;@`
contracts against the assembled demo: every routine has one; the static
checker (`zxc_contract::check`) follows every routine, on the demo and on
the demo with `SPR_PAINT`, `SPR_STILL` and `SPR_INTERLEAVE`, and finds no
register changed but not declared, nothing declared that no path
changes, and the declared stack depths; every declared cost is measured
(uncontended, on a flat-memory Z80 from the demo's state at `main`) and
each run keeps the registers its contract keeps. The checker follows
every routine, `spr_blit`'s SP-as-pointer copy and `beeper_idle`'s
EX (SP),HL included; the patched call sites are the Kit's `;@ patch`
lines, hooks the routines that call them declare with `stack N+`, and
the test keeps no list of exceptions.

Kit's modules have their own tests: `maths`, `pixel`, `frame`,
`sched` and `bank` (each `--test NAME`) against Rust models, on a flat
Z80 and on the emulated machines; `--test gauges` runs Gauges
(`games/gauges`) on the 48K and the 128K (50 fps, frame times, each
task's T-states, golden screenshots, the 128K's two screens equal);
`kit_contracts` checks their contracts on Gauges, which includes them
all; `tests/kit_support.toml` (zx-unit, on Gauges) has a test with `max_cost`
for every routine.

Kit's modules (bankres, map, plat): `--test tile_maps` against
zx-assets' Rust models on a flat Z80 (rooms as the export says, items,
`map_at`, tile animation, `pf_step` frame for frame, variable jump and
coyote time, the cost lines measured); `--test rooms` runs *Rooms* on
the 48K and the 128K (reachability, a soak with goldens, room changes,
the editor round trip); `kit_contracts` checks their contracts;
`tests/tile_maps.toml` (zx-unit, on Rooms) has 21 tests with `max_cost`. See
[map and platform measurements](../../docs/kit/TILE-MAPS.md).

Kit's modules have these tests:
* `--test front_end`: against Rust models on a flat Z80, with the cost lines
  measured. It also runs on the emulated machines: the Fuller joystick,
  the mouse, an Issue 2 keyboard, and save round trips on tape, esxDOS
  (DivMMC) and TR-DOS (Beta 128; the ROMs are read from
  `third_party`, not bundled).
* `--test front_end_demos`: the whole front-end loop in Swarm and Rooms on
  the 48K and the 128K. That is title, redefine, controls, a game,
  hi-score entry, save and load on tape, and the attract replay
  compared with the game as played.
* `kit_contracts`: checks Kit's contracts. The routines that call the
  ROM or a DOS are listed there and run on the machines instead.

See [front-end measurements](../../docs/kit/FRONT-END.md).

### Kit: scrolling, the camera, bullet patterns

`scroll.asm`, `stamp.asm`, `camera.asm` and `script.asm`; each file's
head has an example. The measured costs of each scroll mode on the 48K
and the 128K, and *Low Orbit*'s figures, are in
[scrolling measurements](../../docs/kit/SCROLLING.md). Tests: `--test scrolling` (the
routines against models), `--test scrolling_window` (every mode on the
machines, pictures and tears checked), `--test loworbit`, and
`tests/scrolling.toml` (zx-unit, on *Low Orbit*).

### Unit tests of Kit routines

`tests/kit.toml` holds Z80 unit tests of the Kit's routines (paging with
interrupts on, screen addresses, `print_glyph` checked as text and
attributes, `mul8`, BCD, `rand`, `memset`), with `max_cost` at the costs
in the tables above, in
the zx-unit format ([crates/zx-unit/README.md](../../crates/zx-unit/README.md)).
A project made from the Kit template gets a copy as `tests/kit.toml`; run
them from the Project tab (Tests > Run all), with `ferrite --test-project
DIR`, or let the AI designer use `run_tests`. Here they run against the
demo in `cargo test -p ferrite-games --test unit`. `tests/kit_support.toml`
(Kit's modules, on Gauges) and `tests/sprite_actors.toml` (Kit's: every public
routine of sprite_frames, collide and actor, 39 tests, on Swarm, set up by its
`swarm_init`) run there too.

To test your own routine on the Kit, start the file with the setup the
Kit needs (its variables, `scr_hi` for the draw screen) and give the
routine's inputs and expected outputs:

```toml
[setup]
call = "kit_init"

[[test]]
name = "draw_hud: score at the top left"
routine = "draw_hud"
memory = [{ address = "score", hex = "00 12 50" }]
expect_text = { row = 0, contains = "001250", glyphs = "GLYPHS" }
expect_screen = { x = 0, y = 0, w = 6, h = 1, attrs = 0x46 }
max_cost = 3000
```

`glyphs = "GLYPHS"` reads the screen with the Kit's glyph planes (your
font), so `expect_text` works for text drawn by `print_glyph`/`print_str`.
Use scratch memory that nothing else uses during a test (the Kit's tests
use the screen's bottom third, $5000-$57FF) and keep routines that wait
for the frame (`frame_sync`) out of unit tests, or give them
`interrupts = true`.

## Limits

* The fixed renderer supports 2–8 slots. Keep 16×16 sprites inside x = 0–239 and y = 0–176. For clipping at the edges, use `sprite_frames`.
* The standard screen has one attribute per 8×8 cell. The optional `scroll` and `multi` modules provide scrolling and software multicolour.
* The second screen needs everything used while drawing below $C000 or in
  the mirror; zx-pack loads only the 48K-visible 64K, so other 128K banks
  are filled at run time if a game wants them.
* The music player has no pitch slides or hardware envelopes (use
  zx-music's PT3 player through `mus_external` for those).
* Timings in this file are for uncontended memory; drawing during the
  picture adds contention (measured 1.2-1.8 kT a frame in Glimmerwood).
