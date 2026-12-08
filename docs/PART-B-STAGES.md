# Part B stages: detailed specifications

Written 2026-12-08 by Claude at the user's request ("write detailed
descriptions for these stages as you imagine them"), so another agent
(Codex) can build them. Read `docs/HANDOVER.md` first: its rules
(section 4), its build and screenshot instructions (section 5) and its
way of running a stage (section 6) apply to every stage here.

Each stage has the same parts:
* **Why:** what the developer using Ferrite gets.
* **What the user sees.**
* **How it works:** design, data and the crates involved.
* **AI access:** every feature is reachable by ferrite-ai's tools, as an
  undoable proposal where it edits.
* **Units:** buildable pieces with sizes, in hours of agent work.
* **Tests and acceptance.**
* **Out of scope.**

The existing short specs are the authority where this document is
silent: `docs/ROADMAP.md`, `docs/studio/UPLAN.md` (U5, U6),
`docs/studio/CRT.md` (U4.1 = units D9-D14), `docs/studio/PERF.md` (S1)
and `docs/IDEAS.md`.

**Common rules for every stage:**
* Spectrum truth: previews come from the emulator, costs come from
  contracts or measurement.
* Everything stays local: nothing is uploaded, nothing third-party is
  bundled.
* Original art and music only.
* Every UI feature has a headless screenshot script under
  `docs/studio/ux/<stage>/scripts/`, and someone looks at the shots.

---

## S6: the memory budget view (1-2 h): **DONE 2026-12-08 11:32**

> **Built** (`docs/studio/MEMORY.md`):
> * the map engine in `crates/zxc/src/memmap.rs`;
> * the "Memory budget" tab (`ui/memmap.rs`);
> * the Editor's "▦ Bytes" column;
> * the move analysis (it found *Glimmerwood 2*'s `level_setup` reads bank-1 data, so the code moves only with its data);
> * the `memory_map` AI tool.
>
> **Left, from the spec below:**
> * an "Apply" for a move (today it advises, and `__bank(N)` does the move);
> * writes tracked per bank;
> * BASIC variables by name.

**Why.** Every Spectrum game runs out of memory before it runs out of
ideas. Today a developer can't see where the 48K went, which lines cost
the most bytes, or what banking a function would buy.

**What the user sees.**
1. **A Memory panel** (a dock tab):
   * **The map.** A 64K bar (or a 256x256 grid, one pixel per byte, with
     a zoom) for the address space as the CPU sees it now. On 128K-class
     models, one 16K strip per bank, with the paged bank marked.
   * **Colours by category:**
     * ROM;
     * screen pixels and attributes;
     * system variables;
     * BASIC program and variables;
     * compiled code (each function its own shade of one hue);
     * Kit modules;
     * runtime routines;
     * data tables;
     * the stack (with the deepest point reached);
     * the heap;
     * free space.
   * **Live overlays,** each toggled on or off:
     * the paged bank;
     * SP now and its high-water mark;
     * bytes written since load (from the history or watch machinery);
     * bytes executed (from the profiler).
   * **Hover** shows the symbol, its range, its size and the source line.
     **Click** opens the source in the Editor, or that address in the
     memory view.
   * **A totals table** per category and per bank: used, free, the
     largest free block, and the change since the last build (green when
     smaller).
   * **Before running:** the build's layout alone.
2. **A "Bytes" gutter column in the Editor**, beside the T-states column
   and toggled the same way: the bytes each line produced in asm, C and
   BASIC. Hovering a function's first line shows the function's total; the
   status line shows the file's total. Lines that produced nothing are
   blank, and lines dropped by M12a's dead-function removal show "-".
3. **"What would moving this save?",** from the map's or the Editor's
   context menu on a function or data symbol. Choose a target bank (or let
   it choose):
   * bytes freed in main memory;
   * the added cost: a far-call stub of about 30-40 T per call, times the
     call count from a profile if there is one (else a static estimate),
     plus contention if the target bank is contended (128K/+2: banks
     1/3/5/7; +2A/+3: banks 4-7);
   * whether it's allowed, by the banking planner's rules (M8 and M10b):
     callbacks that write through given pointers, pointers into a bank
     returned to main memory, and routines not marked `;@ pages none`;
   * **"Apply"** writes the `__bank(n)` (C) or the project's bank plan,
     as a proposal with a diff.

**How it works.**
* **The map** comes from what the build already writes: the `.fdbg` (line
  maps, function ranges, banks), the linker map, the listing (`; (unused)`
  lines), and the manifest's layout. If the compiler lacks an API, add a
  small `crates/zxc/src/memmap.rs`. The asm-only projects use the
  assembler's symbol table and listing.
* **The live state** comes from the emulator: paging registers, SP, and
  the S4 history or the profiler's access map.
* **The move analysis** reuses the banking planner's checks
  (`crates/zxc/src/banking.rs`) and doesn't rebuild. If a trial build is
  cheap, offer "Try it" as a real rebuild into scratch and show the
  measured result next to the estimate.

**AI access.** A read-only tool `memory_map` (totals and the largest
symbols), and `move_estimate(symbol, bank)`.

**Units.**

| Unit | What | Hours |
|---|---|---|
| S6.1 | The map panel and totals | 0.75 |
| S6.2 | The gutter column | 0.25 |
| S6.3 | The move analysis and Apply | 0.5 |
| S6.4 | AI tools and docs | 0.25 |

**Tests and acceptance.**
* The categories add up to exactly 65,536 bytes, or 16,384 per bank.
* The per-line bytes summed over a function equal its size in the build,
  for C, BASIC and asm.
* *Glimmerwood 2*: the analysis agrees with M10b that its 25 bank-1
  functions (6,778 B) fit in bank 4, and says bank 4 is uncontended on the
  128K.
* A callback that writes through a given pointer is refused, with the
  reason.
* Screenshots: a 48K game, a 128K game, the gutter, and the analysis.
* Records in `docs/studio/MEMORY.md`.

**Out of scope:** moving data automatically between banks at run time;
the Next.

---

## U5.1: the pixel editor (2-3 h): **DONE 2026-12-08 11:36**

> **Built** (UPLAN "U5.1", `docs/studio/U5.md`):
> * `zx-assets/src/pixel.rs`, `zx-gfx/src/loading.rs` and `ui/gfx/pixel.rs`;
> * sprites with masks and pre-shifts, tile sets with flip-aware duplicates, fonts and SCREEN$;
> * a loading preview checked against the emulator, and "Load in the emulator";
> * the per-cell auto-dither converter;
> * the AI tools `gfx_pixel_info` and `gfx_edit`.
>
> **Left, from the spec below:** the old Graphics studio still sits beside the new editor. Three of its features have not moved yet:
> * the converter's presets and "send to";
> * keeping a tile map when cutting a screen;
> * sprites from a picture region.

**Why.** Today's Graphics studio converts and exports, but drawing
Spectrum graphics well needs a real editor that knows about attribute
cells, masks and pre-shifts.

**What the user sees.**
* **One editor for four kinds of asset,** all on the U5.0 canvas (zoom,
  pan, grids, layers, reference images, undo with visual diffs, the cost
  bar):
  * **Sprites:** frames in a strip; a mask (generated: dilate by 1 px,
    or by hand); an outline (generated); pre-shifted copies (0-7 or
    0/2/4/6 px, as the Kit's sprite engines want), each with its byte
    cost; a hotspot.
  * **Tiles and tile sets:** 8x8 tiles and larger meta-tiles; duplicates
    found (including flips); an attribute per cell; a "used by" count
    from the project's maps.
  * **Fonts:** 96 characters (and UDGs); proportional widths if the Kit
    supports them; a sample-text preview at 1x.
  * **Loading screens:** a full 6,912-byte SCREEN$.
* **Tools:**
  * pencil, line, rectangle, ellipse, fill (within a cell, or ignoring
    cells), select, move, flip, rotate 90°, shift with wrap, mirror
    drawing;
  * INK/PAPER/BRIGHT/FLASH per cell;
  * a live clash overlay;
  * an onion skin for frames;
  * a 1x preview always visible.
* **The loading preview:** the screen loads in the Spectrum's line order
  (the thirds, character rows and pixel lines, then the attributes), with
  border stripes. Speeds: real tape speed, 4x, or instant.
* **The image converter:** PNG/JPEG/GIF in, then:
  * crop and scale;
  * brightness, contrast and gamma;
  * dithering chosen per attribute cell (none, ordered 2x2 or 4x4,
    Floyd-Steinberg, Atkinson), with the INK/PAPER pair per cell chosen
    to minimise error;
  * the target machine's palette (48K attributes; the Timex 8x1 and
    ULAplus if the core's targets support them);
  * before and after side by side, with the clash count.

**How it works.**
* **Assets** are U5.0's text-friendly format (`crates/zx-assets`). Every
  edit is an `ops` call, so undo, proposals and the AI all work the same.
* **Exports** use `crates/zx-gfx` (sprite, tiles, font, screen).
* **The loading preview** should play a generated tape of the SCREEN$
  block in a headless machine, so the order and timing are the real
  ULA's. A simulation in the same order is the fallback.
* **The old Graphics studio** is moved onto the core, keeping every
  feature. If that doesn't fit, it stays beside the new editor and the
  stage's notes list what is left to move.

**AI access:** `draw_pixels`, `set_attr`, `make_mask`, `pre_shift`,
`convert_image(options)` and `critique(asset)`. Each is a proposal with
before and after pictures.

**Units.**

| Unit | What | Hours |
|---|---|---|
| U5.1a | Canvas tools and the four kinds | 1 |
| U5.1b | Masks, outlines and pre-shifts | 0.5 |
| U5.1c | The loading preview | 0.25 |
| U5.1d | The converter | 0.75 |
| U5.1e | Moving the old studio | 0.5 |

**Tests and acceptance.**
* Each tool on the model, plus undo and redo.
* Masks, outlines and pre-shifts against hand-checked bytes.
* A SCREEN$ round trip, byte-exact.
* The converter is deterministic, keeps the attribute rule per cell, and
  finishes a 4000x3000 image in bounded time.
* The loading order: the pixel line written N-th equals the ROM's order.
* Screenshots in `docs/studio/ux/u51/`.

**Out of scope:** animation timelines (U5.3), clash optimisation (U5.2).

---

## U5.2: the clash studio (3 h)

**Done 2026-12-08** (all four units; docs/studio/U5.md "U5.2 status",
docs/studio/UPLAN.md "U5.2"). Built: the plan as a project source the
game assembles (`colours.asm`: `CP_*` regions, INK and Sprites 2
ownership per sprite class, `cp_locks`, read by C through `;@ const`),
edited in place by the plan page; a headless probe at `spr2_xor_on`
that reads the Kit's sprite table from RAM (nothing in the game's
bytes); 60 s recordings (S4 `.fzr`) replayed into a heat map with
pairs and the jump to a frame; the optimiser (three plans, 10 s bound);
the per-model previews and the ULAplus editor with `palette.asm` export;
`clash_report`, `propose_colour_plan`, `ulaplus_palette`. On a copy of
Swarm the best plan took measured clash from 1,906 to 40 clashing
cell-frames (332 plans scored in 1.7 s). Left: 128K double-buffered
screens, a per-class drawing priority (engine code), locks against
sprites, the live ULAplus poke on a real game, a Glimmerwood copy. The
Kit's configuration has no colour settings, so a game reads the plan in
its own code (the Swarm copy's edits show how).

**Why.** Colour clash decides how a Spectrum game looks. Today the
choices that cause it (colours, who owns a shared cell, playfield versus
HUD) are made by trial and error, and the editor and the sprite engine
can disagree.

**What the user sees.**
1. **A live clash overlay**, on any asset and on the running game. Cells
   where two coloured objects meet are outlined, with a count per frame.
   Each cell can be locked to colours ("this cell is always yellow on
   black").
2. **The colour plan:** one page per project. It shows:
   * the playfield and HUD regions;
   * each sprite's INK and whether it is allowed to colour cells (the
     Sprites 2 ownership rules: who colours a shared cell, the player or
     an enemy, or nobody, in a monochrome playfield);
   * the background's PAPER per region.

   Editing it writes straight into the Sprites 2 settings in the
   project's manifest or Kit configuration, so editor and engine agree.
   It's never copied by hand.
3. **The optimiser:** "minimise clash" for the current plan. It searches
   colour assignments, ownership and region splits. It proposes up to
   three plans, each with a clash score (from replaying a recorded
   session, below) and what changes:
   * re-colour the bat;
   * make the playfield monochrome with a colour HUD;
   * split the HUD at row 20.

   Each plan is applied as a proposal with before and after screenshots.
4. **The clash heat map from real play:**
   * Record a session (or use the S5 robot playtester), then replay it
     headless.
   * The map shows where on screen and how often clash happened, and
     which pairs of objects caused it.
   * Clicking a hot cell jumps to a frame where it happened (S4 time
     travel).
5. **Per-model upgrades from one source**, shown side by side:
   * 8x2 multicolour zones (K9/K18);
   * Timex 8x1 hi-colour;
   * ULAplus palettes;
   * GigaScreen (two alternating frames) with a flicker warning and a
     preview.

   Each shows its extra bytes and T-states.
6. **The ULAplus palette editor:**
   * 64 entries chosen from 256 colours (GRB 3-3-2);
   * the four colour sets;
   * a live preview on the running game;
   * the fallback to the standard 15 colours, shown beside it;
   * export as the Kit's palette block.

**How it works.**
* **Clash detection** reads attribute writes and sprite positions per
  frame. A cell has clash when its final INK belongs to an object whose
  pixels don't cover the cell, or two objects with different INK share
  it.
* **The replay** uses the S4 recording format and the headless machine
  with a probe that logs sprite draws. The Kit's sprite routines can
  expose a debug hook in emulator builds only, never in the game's bytes.
  If no hook is wanted, infer objects from the Kit's sprite table in RAM.
* **The optimiser** is a small search over a few variables (INK per
  sprite class, ownership order, playfield PAPER, region split rows),
  with the score from replaying the recorded frames. Bounded to about
  10 s.
* **Crates:** `zx-assets` (plan and palette assets), `zx-gfx` (attribute
  maths), `crates/ferrite/src/ui/gfx/` (the views), and the Kit's Sprites
  2 configuration (read and write its settings, never its code; game work
  is paused, so test on copies).

**AI access:** `clash_report(session)`, `propose_colour_plan` and
`ulaplus_palette(set)`.

**Units.**

| Unit | What | Hours |
|---|---|---|
| U5.2a | Overlay, locks and the plan page | 1 |
| U5.2b | Recording, heat map and the jump to a frame | 0.75 |
| U5.2c | The optimiser | 0.75 |
| U5.2d | The per-model previews and the ULAplus editor | 0.5 |

**Tests and acceptance.**
* The clash count on a constructed scene is known exactly.
* The heat map on a recorded Swarm session is deterministic.
* On a copy of Swarm, the optimiser's best plan has a clash score no
  higher than the current one.
* The ULAplus export bytes round-trip.
* The plan written to the manifest is read back by the engine (build and
  run a copy).
* Screenshots in `docs/studio/ux/u52/`.

**Out of scope:** changing the sprite engine's code; the Next's palettes.

---

## U5.3: the animation studio (3-4 h)

**Done 2026-12-08** (all five units; docs/studio/U5.md "U5.3 status",
docs/studio/UPLAN.md "U5.3"). Built: tracks and keys on the shared
timeline (x, y, path, speed, colour, visible; hold, linear, in, out,
in-out, cubic Bezier), sequence templates; motion paths as `path` items
fitted to K3's `PATH_VEL` and `PATH_TURN` steps on a model of the engine, formations as
wave tables, C and asm export, smoothing; frames with an onion skin and
a light table; `rig` items baked to frames (nearest neighbour and "fix
pixels") with baked against parts costs; preview at 50, 25 or 16.7 fps,
the cost bar; the AI's `make_inbetweens`, `make_cycle`, `smooth_path`,
`formation`, `critique_animation` (approved changes). Measured: the
exported swoop replays in a Swarm copy within 0.844 px on the 48K and
128K (34 + 35 steps, 136 + 140 bytes, the wave 65). Left: a better
than greedy fit, a live per-model emulator preview,
rig pose offsets and a part editor, a K16 parts export, a frame track.


**Why.** Spectrum games live on movement: walk cycles, enemy formations,
explosions. Today animation is frames typed into tables and paths worked
out by hand.

**What the user sees.**
1. **A timeline** (U5.0's shared timeline) with tracks for:
   * frame (which sprite frame);
   * position;
   * path progress;
   * speed;
   * colour;
   * visibility.

   It has keyframes, interpolation (step, linear, ease in/out, cubic
   Bezier with handles), a loop range, named sequences (idle, walk, jump,
   attack, die) and per-sequence durations in game updates. Each frame
   carries a hotspot and hit boxes (K3 collision).
2. **Frame-by-frame pixel animation** in the U5.1 editor:
   * an onion skin (previous and next frames, tinted);
   * a light table;
   * a playback scrubber.
3. **Motion paths:** draw a curve on the playfield and set the speed along
   it. It compiles to K3's actor flight paths and wave tables, so an enemy
   formation is designed in the editor and played by the engine. A
   formation of N actors with an offset per actor along the same path.
4. **Cut-out characters:**
   * a rig of parts (head, torso, limbs) with pivots, posed on keyframes;
   * baked to frames for small sprites, or kept as parts for big sprites
     (K16), with the byte cost of each choice shown.
5. **Preview** at the game's real update rate (50, 25 or 16.7 fps) on each
   model, in the emulator. It shows memory and draw cost per sequence
   (bytes, and T-states from the Kit's contracts).
6. **AI assist:**
   * in-betweens from two key poses;
   * whole cycles (walk, run, jump, attack) from the rig;
   * smoothing a jerky path;
   * a consistency critique (silhouette or size changes between frames;
     a hit box that doesn't match the pixels).

**How it works.**
* **Data:** K3's animation format (`docs/kit2/K3.md`, "The animation
  editor and its data"). The editor writes exactly what the engine reads.
* **Paths:** curves are flattened to the engine's step tables. The
  error tolerance and table size are shown.
* **The rig** is an asset: parts as small sprites with pivots, and poses
  as angles and offsets. Rotation is baked at export (rotated pixel art
  is cleaned with a nearest-neighbour pass plus a "fix pixels" step for
  the artist).

**AI access:** `make_inbetweens`, `make_cycle(kind)`,
`smooth_path`, `critique_animation`, `formation(n, path, spacing)`.

**Units.**

| Unit | What | Hours |
|---|---|---|
| U5.3a | Timeline and keyframes on the shared timeline | 1 |
| U5.3b | Frame animation and onion skin | 0.5 |
| U5.3c | Paths, formations and the K3 export | 1 |
| U5.3d | The cut-out rig and baking | 0.75 |
| U5.3e | Preview, costs and AI | 0.5 |

**Tests and acceptance.**
* Interpolation values for each easing at known points.
* A path exported to K3 tables replays in the engine within one pixel of
  the curve.
* A baked rig's frames are deterministic.
* A sequence's bytes match the export.
* The preview runs at the game's rate.
* Screenshots in `docs/studio/ux/u53/`.

**Out of scope:** skeletal animation at run time on the Spectrum (too
slow), except as parts for big sprites.

---

## U6: the music studio (11-14 h; six parts)

**Why.** Music sells a Spectrum game, and the AY and the beeper are
instruments with their own rules (tuning by the machine's clock, three
voices, one envelope, noise). Composers today use trackers on other
machines and hope it fits. The spec is in `docs/studio/UPLAN.md` "U6"
and `docs/IDEAS.md` (the music studio); this expands it.

### U6.1 Core (4 h)

**Done 2026-12-08 (most of it; `docs/studio/UPLAN.md` "U6.1"):** the
piano roll on the same song as the tracker; the on-screen piano with the
AY's range and each note's cents per clock; the rebindable keyboard
piano with three presets; playback through the real Z80 player on a
headless 128K, 48K + AY, Pentagon, TurboSound (and its fold to 3) and
the 48K beeper version, with A/B, mute/solo, ABC/ACB; the meters
(T-states a frame, size, ZX0 size, bank); scopes, spectrum,
spectrogram, registers, envelope; MIDI import, WAV of the emulator's
audio, PT3 round trip. **Left:** Specdrum/Covox drums (the PT3 player has
none), a 48K AY at a non-1.75 MHz clock in playback, saving the key map,
MIDI export, writing TurboSound files, AI tools.

* **One song model** (`crates/zx-music`: PT3 and the Kit's player
  format) shown as a tracker (rows, channels A/B/C, note, instrument,
  ornament, volume, effect) and as a piano roll. Edits in one show in the
  other.
* **An on-screen piano** showing the AY's range for the machine's clock
  (1.7734 MHz on the 128K, 1.75 on the Pentagon, user-set on a 48K AY).
  Each key shows its tuning error in cents.
* **A computer-keyboard piano** in the tracker layout (two octaves on
  QWERTY rows), with fully rebindable keys and presets (ProTracker,
  Vortex Tracker style).
* **Playback through the real Z80 player** in a headless machine: AY
  128K, AY on a 48K, the Pentagon clock, TurboSound's 6 voices (folded to
  3 for one AY), Specdrum or Covox drum samples, and the 48K beeper
  version from the converter. A/B between versions, mute and solo, and
  ABC or ACB stereo.
* **Views:**
  * per-channel oscilloscopes, a spectrum analyser and a spectrogram;
  * the live AY registers and the envelope shape;
  * meters for the player's T-states per frame, the compressed song size
    and its bank.
* **Import and export:** PT3, MIDI file and WAV. MIDI import maps tracks
  to channels with a voice allocator and warns about lost notes.
* **Tests:**
  * a PT3 round trip, byte-exact;
  * a MIDI import of a test file gives known notes;
  * the player's T-states match the Kit's `;@ cost`;
  * WAV export equals the emulator's own audio.

### U6.2 MIDI live (1-2 h)

* **MIDI in,** through a local backend if a crate is already available
  offline (else this unit waits for a download approval):
  * velocity to volume;
  * step and real-time recording with quantise;
  * MIDI learn for any parameter.
* **MIDI clock in and out,** to sync with external grooveboxes.
* **MIDI out:** the AY channels as MIDI channels, or the song played on
  external synths.
* **Tests:** with a virtual MIDI port or a mock backend; the timing of
  recorded notes after quantise.

### U6.3 Notation (2-3 h)

* **A staff view of the song** with proper engraving: clefs, key
  signatures, ties, tuplets and dynamics from volume. Drums appear on a
  percussion staff.
* **Print and PDF** (the inlay's hand-written PDF writer can be reused),
  and **MusicXML import and export**.
* **Tests:** MusicXML round trip on a test score; engraving rules on known
  cases (tie across a bar, triplets).

### U6.4 The groove engine (3 h)

* **Inspiration:** the M-VAVE FM-1's custom firmwares (Groove OS: eight
  tracks, each looping at its own length).
* **Tracks and steps:**
  * up to 8 tracks of up to 64 steps each, each with its own length
    (polymetric);
  * per-step probability, conditions (every 2nd, fill, not first) and
    ratchets;
  * swing;
  * Euclidean fills;
  * per-step parameter locks (volume, envelope, noise, transpose);
  * pattern chains and scenes.
* **Generation:** seeded, reproducible automatic grooves within a key,
  scale and density.
* **The voice allocator:** fits all of this onto the AY's three voices
  plus noise and envelope. Drums are interleaved on a shared channel, as
  Spectrum musicians did. Conflicts are shown, never silently dropped.
* **Rendering:** to an ordinary song (tracker rows) for the Kit's player,
  so nothing new runs on the Spectrum.
* **Tests:**
  * a seed gives the same groove;
  * the allocator never exceeds three voices;
  * a rendered groove plays in the real player.

### U6.5 The AI co-composer (1-2 h)

* **MCP tools,** with each edit a diff to accept:
  * compose or continue from a prompt;
  * vary, harmonise, add drums or a bass;
  * restyle;
  * fit a budget ("2 KB, 1,500 T a frame");
  * explain.
* **Listening:** the AI "listens" through the analysis views (the notes,
  the spectrogram, the meters).
* **No live model calls without the user's approval.** Tests use a mock
  model with recorded answers.

### U6.6 Game music (inside the parts above)

* **Song structure:** cues, stingers, layers by game state (title, level,
  boss, game over), loop points and transitions.
* **Export to the Kit:** the PT3/Kit format and the beeper version, with
  C and BASIC bindings (`mus_play(cue)`, `mus_layer(n, on)`).
* **The beeper sound-effect designer,** with the same views.
* **Tests:** a cue change in a test game at the right frame; the beeper
  version within its T-state budget.

**Order:** U6.1, then U6.6's export, then U6.4, U6.3, U6.2 and U6.5.

**Out of scope:** the Next's sound hardware; sampled music beyond Specdrum
and Covox drums.

---

## U4.1: display extras and the playable web page (3-4 h)

**Done in part, 2026-12-08:** D15, D9, D12 and D14 are done; D10, D11
and D13 are not started (docs/studio/CRT.md §12 and §14, "D9" to "D10,
D11, D13").

* **D15, the playable release page.** The release's `web/` gains
  `play/`, a copy of the web port's `dist` (Release > Web page >
  Playable, `--release-outputs play`), framed by `index.html`. The tape
  and model are in a `ferrite-release` meta; a click on "Play <title>"
  starts it with sound. CSP `default-src 'self'` and `connect-src 'self'`.
  From `file://` it advises `python3 -m http.server --bind 127.0.0.1
  8000`. The release check also checks `play/`. Tests:
  `playable_page_reaches_its_entry_in_node` (`ports/web/tests/
  release.test.mjs`, 4 checks) and `ports/web/tests/release-browser.mjs`
  (headless Chrome offline under `unshare -n`, 3 checks).
* **D9, motion v1:** BFI and the rolling scan on display sync, the
  flicker warning, disable rules, missed-vblank counter, UI meshes reused
  between frames (`src/video/motion.rs`, 8 tests). Checked headless only;
  it needs the user's 100/150/200 Hz monitor.
* **D12, bezels:** portable TV, family TV, monitor; reflection, glare,
  ambient light; play mode and full screen only (`src/video/bezel.rs`,
  `shaders/bezel.frag`, 3 tests, +0.02 ms at most).
* **D14:** `docs/studio/DISPLAY-GUIDE.md`.
* Shots and their script: `docs/studio/ux/u41/` (`scripts/run-u41.sh`).

**Why.** The U4 display already looks right (CRT.md D0-D8). U4.1 makes
motion look right on modern screens and brings the web version level
with the desktop's. It also lets a release's web page play the game.

**Already there:** a web port exists in `ports/web` (WebAssembly and
plain JavaScript; an installable offline app; no CDN; built into
`ports/web/dist`, 1.2 MB; its README covers building). So "the web port"
here means parity and packaging, not starting from nothing.

**Units** (D9-D14 are specified in `docs/studio/CRT.md` §11.8-§12; this
adds acceptance and the release link):

| Unit | What | Hours | Acceptance |
|---|---|---|---|
| D9 | **Motion v1:** black frame insertion and rolling scan at integer ratios (100/150/200 Hz) on display sync; a per-vblank present path that reuses the last UI meshes; an anti-retention cadence swap; a missed-vblank counter; automatic disable rules | 0.75 | CRT.md's D9 criteria; no visible tearing in a 200 Hz capture; disable rules tested |
| D10 | **Motion v2:** fractional display sync (120/144/165/240 Hz), present timing where available, VRR detection and pacing, the 50-on-60 judder blend | 0.75 | present intervals 19.97 ms ± 1 ms on VRR (measured); judder blend screenshots |
| D11 | **HDR** (Wayland, opt-in): HDR10 and scRGB, paper white and peak settings, the UI unchanged | 0.5 | PQ code value for paper white matches the formula; hidden on X11 |
| D12 | **Bezel:** our own procedural bezels with reflection, glare and ambient light; play and full screen only | 0.5 | cost within budget; screenshots with and without |
| D13 | **Web parity:** WebGL2 versions of the presets, flicker blend, mask v2, beam and halation (no HDR, no rolling scan) | 0.5 | web goldens from a headless browser run offline (`unshare -n`, as U2 did) |
| D15 (new) | **A playable release page:** U2's `web/` folder gains a "Play" section that embeds the web port's `dist` with the game's tape preloaded, its model set, and autoplay on a click (browsers need one for sound). Works from `file://`, or advises a local server if the browser blocks WASM from files. No network requests (the CSP `connect-src 'self'` stays) | 0.5 | the release check loads the page headlessly (offline) and sees the game reach its entry point; the no-external-resources check still passes |
| D14 | **The user's display guide:** presets, controls, monitor advice, flicker safety | 0.25 | reviewed against the UI |

**Out of scope:** HDR on the web; publishing the page anywhere, which is
the user's decision every time.

---

## S1 phases 2-3: the rest of the performance view (2-3 h)

**Why.** Phase 1 shows how a game spends each frame. Phases 2 and 3 are
about catching the bad frames, proving a change made things better, and
handling games without our Kit. The spec is `docs/studio/PERF.md` (§5-§8,
§10 "Remaining"); this is the build order.

**Phase 2, the remaining items:**
1. **Slow-update capture.** When an update overruns its target, keep an
   S4 rewind point at the update's start and its input. "Show me the slow
   ones" lists them; clicking one replays it with the profiler at full
   detail (per-routine T-states and contention).
2. **Deterministic replay profiling:** profile an input recording (RZX or
   our session format) headless, with no timing noise. The same recording
   gives the same numbers.
3. **A/B compare:**
   * pin a baseline run, then overlay a new run of the same recording:
     cadence histogram, per-routine costs, longest slip streak;
   * the differences are coloured and sorted;
   * a "did my change help?" summary line.
4. **Leftovers from §10:**
   * tear reports only when one update's changes land both before and
     after the beam;
   * race marks at their T-states in the timeline;
   * a per-frame contention strip;
   * (routine, memory) pair breakdowns;
   * `.fdbg` variable names in place of the nearest symbol;
   * opening a routine's or a timeline point's source in the Editor.

**Phase 3:**
1. **Find the game loop of an unknown game:**
   * from the profiler, the routine that runs once per frame (or per N
     frames) with the HALT or frame wait;
   * the loop, its rate and the cadence, with no Kit telemetry;
   * shown as "detected" with a confidence.
2. **The model matrix:** replay one recording headless on the 48K, 128K,
   +2A/+3 and Pentagon. A table shows update rate, overruns, worst update
   and stack depth per model.
3. **Headroom estimates:** spare T-states per update, in the game's own
   terms ("room for about 3 more sprites at this size", from the measured
   per-sprite cost).
4. **The AI `performance` tool:** returns the summary, the worst updates
   and the top routines, so the designer can reason about speed.
5. **Report export:** a local Markdown file with PNG charts (never
   published).

**Units.**

| Unit | What | Hours |
|---|---|---|
| S1.2a | Capture and replay | 1 |
| S1.2b | A/B compare | 0.5 |
| S1.2c | Leftovers | 0.5 |
| S1.3 | Phase 3 | 1 |

**Tests and acceptance.**
* Replay determinism: two runs give identical numbers.
* Capture: a forced overrun is caught and replays to the same cost.
* A/B on a known code change shows the change.
* Loop detection finds the main loop of Swarm (Kit) and of a non-Kit test
  program.
* The model matrix on Glimmerwood.
* Screenshots in `docs/studio/ux/s1/`.

**Done 2026-12-08** (S1.2a, S1.2b, S1.3, and S1.2c but for three items;
docs/studio/PERF.md §10). Built: slow updates caught live (the 32 newest,
the 5 worst), each replayed from the S4 history at full detail ("the
same as measured live", its routines and contention); deterministic
replay profiling of the session, a saved `.fzr` or an `.rzx` (recording
now works in RZX playback), headless as `ferrite --perf-replay FILE
[--perf-report DIR]`; A/B compare (pin, build, compare the same inputs on
the new build: the "did my change help?" line, metrics and routines
coloured and sorted, the two cadence histograms); the Statistics tab's
Investigate page; the game loop found for programs with no Kit (HALT or
wait loop, a confidence; it times the updates); the model matrix on
48K/128K/+2A/Pentagon; headroom in the game's own terms; the AI
`performance` tool; report export (local Markdown and PNGs); beam races
at their T-states in the timeline; routines and timeline points opened in
the Editor; contended data named by the `.fdbg`'s variables. Checked:
`perf_lab::tests` (8: determinism of the session and of an RZX, the
forced overrun replayed to the same cost, A/B on a known change, the
loops of a non-Kit program and of Swarm, the matrix on Glimmerwood, data
names), the AI tool's test, `beam_races`; screenshots
`docs/studio/ux/s1/s1-01` to `s1-08` (`scripts/run-s1.sh`). Left (PERF.md
§10 "Remaining"): tears judged per update, a per-frame contention strip,
(routine, memory) pairs.

---

## S7: learning from the masters (3 h): **DONE 2026-12-08 15:00**

> **Built** (`docs/studio/S7.md`):
> * the new crate `crates/zx-study`: coverage and the code/data split from
>   a replayed session's access map, labels and table notes (S7a), the
>   reassembly proof with `crates/z80-asm` (S7c), idioms and the
>   `notes.json` side file (S7b), hot loops from the S1 profiler (S7d),
>   the cheat finder with POKEs proved by replay and a `.pok` export (S7e);
> * the Study panel (Tools > Study…, Alt+M "I just died");
>   `ferrite --study TAPE [--session FILE] [--study-out DIR]`;
> * the AI tools `study_summary`, `explain_routine`, `find_counters`;
> * studies go to the user's data folder (`studies/`), never the repo;
>   the panel and the docs say the user is responsible for owning what
>   they study and that studies stay on this machine.
>
> **Checked:** Glimmerwood from a 150 s robot session: 69.0% of RAM
> classified, the listing reassembles byte-identical (49152 bytes), 190
> of the 191 source routines that ran are labelled at their entry, and
> `g_lives` is found and its POKE proved; Swarm's lives too.
>
> **Left:** per-bank coverage on the 128K; trip counts and strides
> measured rather than read from the code; proofs for timers and scores.

**Why.** The best way to learn Spectrum programming is to study the games
that did it best. Today that means a raw disassembler and a lot of
guesswork. Ferrite has the history, the profiler and the assembler, so
it can produce a labelled, reassemblable, costed disassembly of a game
the user owns. It is for the user's own study only.

**What the user sees.** A "Study" panel for the loaded game:
1. **Record a session:** play normally, with S4's history on. The longer
   and more varied the play, the better the coverage. The panel shows
   coverage as a percentage of RAM classified.
2. **The disassembly:** code and data separated from what the session
   saw.
   * **Code and data:**
     * bytes executed are code;
     * bytes only read are data;
     * bytes written then executed are marked self-modifying;
     * bytes never touched stay `db`, honestly marked "unknown".
   * **Labels:**
     * at call targets (`sub_8A3C`) and jump targets;
     * at data tables, named by access pattern (`tbl_8F00`, read with a
       stride of 8: "sprite table?");
     * at ROM entry points, by name (`ROM_BEEPER`, `LD_BYTES`);
     * at system variables, by name.
   * **Comments for idioms it can recognise:**
     * screen address arithmetic;
     * LDIR and LDDR copies;
     * IM 2 set-up and the interrupt routine;
     * keyboard row reads;
     * AY register writes;
     * a stack-based sprite routine;
     * loops with their trip counts.
   * **Editing in place:** the user can rename labels and add comments.
     Those live in a side file, so a re-analysis keeps them.
3. **Reassembly:** "Verify" reassembles the listing with `crates/z80-asm`
   and proves it byte-identical with the original memory image. Any
   difference is shown and is a bug to fix.
4. **Hot loops:**
   * the profiler's top routines in the session, with T-states per call
     including contention;
   * how often each runs per frame;
   * the inner loop highlighted.

   "Why is this fast?" notes for known tricks (unrolled loops, the stack
   used as a fast pointer, look-up tables, self-modifying code).
5. **The cheat finder:**
   * search memory across the session for values that change on events:
     falling on deaths, counting down with time, rising with score;
   * candidates are verified by replaying the session with a POKE ("lives
     stay at 3 after the second death");
   * exported as a `.pok` file.

**How it works.**
* **Coverage** comes from the S4 history's access log (read, write and
  execute per address, with banks).
* **The disassembler** is the debugger's, with a label pass and an idiom
  matcher (a small table of patterns over instruction sequences).
* **Reassembly** goes through the project's assembler.
* **The cheat finder** compares memory snapshots at event frames. Events
  are detected from input (the player's death is found by looking for a
  counter that decreases together with a recognisable screen change), or
  the user marks the moment with a key ("I just died").

**Rules.**
* Local analysis only.
* Studies are saved in the user's data folder, not the repo. They are
  never uploaded, never bundled, never shared by Ferrite, and no
  disassembly of a commercial game is ever committed to the project.
* The docs say plainly that the user is responsible for owning what they
  study.
* Tests use only our own games.

**AI access:** `study_summary`, `explain_routine(addr)` and
`find_counters(event)`. The AI can help the user understand a routine,
with the same local-only rule.

**Units.**

| Unit | What | Hours |
|---|---|---|
| S7a | Coverage, code/data separation and labels | 1 |
| S7b | Idioms and the editable side file | 0.5 |
| S7c | Reassembly proof | 0.5 |
| S7d | Hot loops | 0.25 |
| S7e | The cheat finder | 0.75 |

**Tests and acceptance.**
* Glimmerwood's tape is studied from a recorded session. The listing
  reassembles byte-identical, and the routines that are also in its
  source map are found at the right addresses.
* The cheat finder finds the lives counter in Swarm and Glimmerwood and
  verifies a POKE by replay.
* Idioms are recognised on test snippets.
* Screenshots in `docs/studio/ux/s7/`.

**Out of scope:** decompiling to C; anything that distributes analysed
code.

---

## S8: an AI that plays and explains (2 h)

**Why.** Two hard questions for a Spectrum developer are "why did it
crash?" and "is my game any good?". Ferrite records everything (S4) and
can play games by robot (S5), so an AI can answer both with evidence.

**What the user sees.**
1. **"Why did it crash?"** It appears when the machine resets, hits a
   DI+HALT, or jumps to 0 or into empty memory. Clicking it starts the AI,
   which:
   * walks back through the S4 history from the crash: the last
     instructions, the stack at each step, the return address it took;
   * finds the write that put the bad value there ("who last wrote this
     byte");
   * names that write's source line from the debug info.

   It answers in plain words with evidence, for example: "`spawn_enemy`
   wrote past `enemies[8]` at main.c:212 (index 8 of 8); that overwrote
   the return address of `update`, which then returned to $0000". Each
   piece of evidence links to a frame (time travel) and a line (Editor).
2. **"Play it and tell me":** the AI plays the user's game. It reports:
   * time to first death;
   * deaths per area;
   * difficulty over time (S5's numbers);
   * unreached rooms;
   * overruns and their causes (S1);
   * clash hot spots (U5.2);
   * the player's view ("the third screen's jump needs pixel-perfect
     timing: 9 of 10 attempts failed").

   Design notes are written as a Markdown file in the project's `tmp/`.
3. **Ask anything about the run:** "When did the score first reach 1000?"
   or "Why is the frame rate low in the cave?" The answers come from the
   recording, with links.

**How it works.**
* **Tools**, in ferrite-ai's tool registry and MCP server:
  * input and frame advance;
  * screenshots;
  * memory and register reads;
  * `rewind(frame)` and `who_wrote(addr, frame)`, from S4;
  * `playtest(n, seed)`, from S5;
  * `perf_summary`, from S1;
  * `source_of(addr)`, from the debug info.
* **The crash walk-back** is deterministic code; the AI only explains
  what it found. The steps:
  1. take the last N instructions from the history;
  2. find the bad control transfer (RET, JP (HL) or a jump into
     non-code);
  3. find where its target value came from, through the stack and memory
     writes;
  4. map those addresses to source.

  This must work and be tested **without** any model. The AI adds the
  words.
* **Playing** uses S5's robot strategies, plus the AI choosing what to
  try when it's stuck (screenshots and input through the tools).

**Rules.**
* **No live model calls without the user's approval** (they cost money).
  The deterministic parts work without a model. Tests use a mock model
  with recorded answers.
* Reports are local files.

**Units.**

| Unit | What | Hours |
|---|---|---|
| S8a | The crash walk-back engine with tests on constructed crashes | 0.75 |
| S8b | Tools and MCP | 0.5 |
| S8c | The play report from S5 and S1 data | 0.5 |
| S8d | The UI ("Why did it crash?" and the report view) | 0.25 |

**Tests and acceptance.** Three constructed crash programs (C array
overrun into a return address; an asm stack imbalance; a bad bank paging
before a jump), each traced to the right source line without a model.
A play report on Swarm from a seeded S5 run, deterministic. Screenshots
in `docs/studio/ux/s8/`.

**Out of scope:** the AI changing the user's code by itself (it may
propose a fix as a diff, as everywhere else).

**Done 2026-12-08** (all four units; docs/studio/S8.md).

* **S8a, the crash walk-back** (crate `zx-crash`). Deterministic and
  tested without a model. It finds the bad entry and its transfer, then
  traces the cause through S4's write searches to a source line. The
  constructed crashes, each traced to the right line:
  * the C overrun, to `overrun.c:20 enemies[i] = 0;` (element 9 of 8,
    over the return address);
  * the asm stack imbalance, to `imbalance.asm:22 push hl`;
  * the bad bank paging, to `paging.asm:17 ld a,3`.

  JP (HL), DI+HALT and `jp 0` (48K and 128K) are covered too.
* **S8b, tools.** ferrite-ai has `explain_crash`, `source_of`,
  `who_wrote_at` and `play_report` (MCP serves them). They are tested,
  including against a mock model with recorded replies.
* **S8c, the play report** (crate `zx-playreport`). It is built from
  S5's session, watch runs (lives, area and score from the debug info)
  and S1's PerfFrames for the overruns' causes, with U5.2's clash
  numbers via S5. It is written to the project's
  `tmp/play-report/report.md`, and is deterministic on Swarm.
* **S8d, the UI.** The "Why did it crash?" banner and window: evidence
  links to history moments and to Editor lines. The Play report window
  (Tools). Screenshots in `docs/studio/ux/s8/`.

Left (S8.md section 7): the walk-back on S5's saved replays, "ask
anything about the run", and the AI steering stuck robots. There is no
shadow stack yet: a RET into ROM code, and IM2 detail, are not caught.

---

## Suggested order

1. **S6 and U5.1:** done 2026-12-08. Their leftovers are listed under each.
2. **U5.2 and U5.3,** then U5.7 (create from a prompt, which uses them
   all).
3. **S1 phases 2-3:** capture and A/B help every later stage measure
   itself.
4. **U4.1's D15** (the playable release page, small, user-visible), then
   D9-D14.
5. **S8** (done 2026-12-08), then S7.
6. **U6,** in its own order (above).

At most two heavy stages run at once. Each stage ends with its tests,
looked-at screenshots, its records, and `tools/verify-all.sh` at the end
of each wave.
