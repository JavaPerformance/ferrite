# Ideas for later

Ideas the user wants to come back to. Nothing here is planned or scheduled.

## Native game export (noted 2026-12-06)

Revisit the Z80→native recompiler (`crates/z80-jit`), and add an export
that ships one game as a single native executable for the target platform.
The executable holds the game, the ROM if it needs one, and everything
else required to run.

Possible levels, from simple to ambitious:

1. **Player export.** The emulator core, the game and the ROM in one
   binary, with no studio UI. Exact, because it runs the interpreter, and
   the cheapest to build. The same idea fits the existing ports: a single
   web page (`ports/web`) or an ESP32 firmware image with the game built in
   (`ports/esp32`).
2. **JIT player.** The same, but running on the LLVM recompiler for speed,
   with the interpreter kept for timing-critical code.
3. **Static recompilation (AOT).** Translate the game's Z80 code to native
   code ahead of time, and fall back to the JIT or interpreter for code
   that wasn't found or is modified while running.

**Ferrite's advantage:** a game built with Ferrite's own toolchain (z80-asm,
zxc, the Game Kit) comes with exact knowledge of what is code and what is
data:

- symbols and `.fdbg` debug info from zxc and z80-asm;
- routine contracts (`;@`);
- self-modifying code declared in routine headers (Kit 2 rule).

That removes most of the guesswork that makes static recompilation hard.
Unit tests and attract-mode replays can supply traces of which code runs.

**Questions to settle then:**

- Which targets: Linux, Windows and macOS executables, the web, the ESP32
  board?
- How exact must timing be (raster effects, contention, beeper and AY
  sound)?
- Code generator: LLVM is optional in Ferrite and not in the shipped
  packages (about 190 MB as a shared library). An export feature for every
  user would need LLVM shipped, or a pure-Rust generator such as Cranelift
  (much smaller), or the export done as a separate tool.
- Licensing of anything bundled:
  - the Sinclair ROMs (Amstrad's permission for emulators; check its terms
    for shipped games);
  - bare-runtime games that need no ROM;
  - open replacement ROMs.

## Genre packs for the Kit (noted 2026-12-06)

The user asked to think about Kit support for standard game types; not
planned or approved yet. Kit 2 already covers platform (K3/K4),
horizontal shooter (K6), flight (K7), isometric (K8) and 3D space (K2).

**Possible extras inside existing milestones** (K3/K4/K6 not started):
platform physics (variable jump, coyote time, slopes, ladders, carrying
platforms); vertical scrolling, bullet patterns and scripted waves for
shooters.

**Possible genre packs** (each: module, AI designer template, original
demo, tests), in a suggested order:

1. Maze chase, bat-and-ball, puzzle (falling blocks, match-3, push/slide
   with undo): cheap, good templates.
2. Top-down city/driving: 8-way scrolling (8-pixel steps redrawn from the
   tile map, pre-shifted 2/4-pixel steps, or a smaller window at 25 fps),
   16-direction vehicles with grip and skids, lane-network traffic,
   pedestrians, minimap, trigger zones, banked map streaming.
3. Pseudo-3D (2.5D) racer (`road_`), **scheduled as Kit stage K10 (user, 2026-12-06; docs/kit2/PLAN.md §4.15)**: per-line road from a course list (curves,
   hills, distance stripes), pre-scaled sprites at ~6 sizes; 25 fps 128K,
   ~17 fps 48K; course editor.
4. Text and graphic adventures: our own authoring format compiled to
   bytecode, compressed text, sentence parser, save/restore; pictures as
   drawing commands (100-300 bytes each) with a studio picture editor.
5. RPG: first-person grid dungeon from pre-drawn wall pieces at 3-4
   depths, overworld reusing top-down scrolling, turn combat, stats,
   inventory, dialogue trees.
6. Sports (ball with height and shadow, player switching, formations,
   meters), beat-'em-up (big masked sprites, per-frame hit boxes, move
   buffer, depth lanes), strategy (hex/square maps, fog of war, turn
   engine, influence AI, UI-heavy).

**Shared modules they would want:** `cam_` (follow, dead zone,
look-ahead, shake), `path_` (grid distance maps, lane graphs), `scr_`
(bytecode for waves, cutscenes, dialogue and events, written as data),
`txt_` (compressed text, wrap, dialogue boxes), `fsm_` (state tables),
`inv_` (inventory).

**Open question:** before or after the programmer's guide (the packs
would make good genre chapters).

**Status (user, 2026-12-07): scheduled** as Kit stages K11-K17 (packs 1, 2, 4, 5 and 6; pack 3 is K10), with the in-milestone extras moved into K4 and K6; see docs/kit2/PLAN.md §4.16.

**Two arcade shooters the user wants (noted 2026-12-06, after seeing the
Kit demo at 50 fps on Retro Games' "The Spectrum"):** "the perfect
Spectrum" formation shooter and side-scrolling planet-defence shooter.
Original designs only: the genres and general mechanics, never another
game's name, ships, enemies, sounds, level layouts or look, and none of
the classics' signature tricks copied as-is (each gets our own twist).

* *Formation shooter:* a fixed screen, an enemy formation that assembles
  in flight paths and breaks off in diving attacks, waves and bonus
  stages. Formation enemies drawn as character-cell tiles (cheap, many),
  only the divers as Kit sprites; 50 fps on 48K and 128K. Needs K3
  (sprites, animation, collision), K5 (title, hi-scores, attract) and
  `scr_` wave scripts written as data.
* *Planet-defence scroller:* a wide wrap-around world on a black sky, a
  terrain line, a scanner showing the whole world, fast thrust and turn,
  something on the ground to protect. The sparse playfield means no
  full-screen scroll: only objects, the terrain line and stars are
  redrawn, so 50 fps is plausible. Needs K3, K5 and `cam_`; K6's scroller
  helps but is not required.

Status: **scheduled** (user, 2026-12-06) as K3's demo (*Swarm*) and
K6's demo (*Low Orbit*), replacing *Arcade room* and *Scroller*; see
docs/kit2/PLAN.md §7-§8. K5 completes *Swarm* with title, hi-scores and
attract mode.

## A first-class code editor in the studio (noted 2026-12-06)

**Status (2026-12-07):** scheduled as U7 in `docs/studio/UPLAN.md`.

The user wants the studio's editor to be "as good as VS Code". Today it
is an egui `TextEdit` with simple asm/BASIC highlighting
(`crates/ferrite/src/ui/assembler.rs`). Not planned yet.

**Shape:** one language engine, two front ends.

- `ferrite-lsp`: a Language Server for Z80 asm, C (zxc), BASIC
  (zxc-basic) and the manifest, built on the real assemblers and
  compilers (not regexes), plus a Debug Adapter (DAP) on the emulator.
- The studio's own editor is a client of that engine; VS Code, Zed,
  Neovim and others get the same features through LSP/DAP for free.

**Editor basics to match:** a proper buffer (rope), multi-cursor and
column selection, undo history, regex find/replace across the project,
folding, minimap, bracket matching, outline, command palette, go to
symbol, split views, keybindings.

**What only Ferrite can offer** (the reason to build it):

- T-states per line in the gutter and per routine, as a share of the
  frame; contended-memory warnings.
- Hover on a call: the routine's `;@` contract, cost and stack; live
  contract-checker errors as you type.
- Go to definition, references and rename across asm, C and BASIC.
- Compiled C/BASIC lines shown with their generated Z80 side by side.
- Profiler heat map in the gutter from the running game; breakpoints,
  current line and register/memory values on hover while debugging
  (via `.fdbg`).
- Sprite, tile and colour data shown inline as pictures and swatches;
  click to open the sprite/tile editor.
- Save → reassemble → live reload into the running machine.
- The AI designer working on a selection, with its edits shown as
  inline diffs to approve.

**To check then:** reuse editor-core crates (rope, tree-sitter
grammars, possibly a library editor core) against writing our own on
egui, and their licences.

## Per-object update rates in 3D (noted 2026-12-06)

**Status:** done in K2.5 (2026-12-06): periods and phases per instance
(flags), cache slots, shifted redraws with a scale check, `w3_period`,
an adaptive lag, planets; see `docs/kit2/PROGRESS.md` "K2.5". Open:
rotating the cached points by the camera's roll, distance LOD helpers.
(Was: scheduled as Kit stage K2.5, straight after K2.)

The user's idea: a distant planet or a mothership doesn't need updating as
often as a close, fast fighter (the Gauges multi-rate idea applied to 3D).

- Each instance gets an update period and phase, staggered like the K1
  scheduler's tasks so slow objects' work spreads across frames.
- The period is picked from apparent motion: screen-space movement per
  frame from relative speed, the object's own turn rate times its radius,
  over distance. Below about a pixel a frame, update every 2nd/4th/8th
  frame.
- Between updates, redraw the cached projected edge list (REDRAW mode
  already keeps one) instead of transforming again; the vertex maths is
  most of a ship's cost.
- The camera's own turning moves everything on screen. For distant objects,
  shift the cached 2D points by the camera's screen offset instead of
  transforming again.
- Pairs with distance LOD: simpler models far away, a dot at the limit;
  planets as a projected centre and radius (`gx_circle`/`gx_disc`).
- Pairs with an adaptive frame rate (`fr_spare`): drop the rate when
  crowded; movement already scales by elapsed frames.

## A first-class graphics editor, fully AI-pluggable (noted 2026-12-06)

**Status (2026-12-07):** scheduled as U5 in `docs/studio/UPLAN.md`.

The user's idea, for much later: an industry-leading editor for tiles,
sprites, loading screens and arbitrary bitmaps, which AIs can drive fully,
e.g. "create a character and its animations". Not planned yet.

**Starting point:** Tools > Graphics studio (`crates/ferrite/src/ui/studio`:
converter, sprite editor, tile cutter, font editor, export) on `zx-gfx`,
and the AI tools `convert_image` and `make_graphics` (ASCII art to data).
The bar to beat: Aseprite for pixel art and animation, and the Spectrum
editors (SevenuP, ZX-Paintbrush, Multipaint) for hardware specifics.

**Shape:** like the code-editor idea, one asset engine with two front
ends. A structured asset format in the project (text-friendly, diffable),
edited through one API used by the egui editor and by AI tools (the
in-app MCP server, so Claude Code and Codex get it too). Every AI edit is
an undoable proposal with before/after pictures for approval.

**Spectrum truth:**

- Preview rendered by the emulator's own ULA: attribute clash shown live,
  per-cell ink/paper locks, a clash-free mode, auto-fix suggestions;
  Timex hi-colour, ULAplus and the K9 multicolour modes.
- Every asset shows its bytes, ZX0-compressed size, bank, and draw cost in
  T-states from the Kit's cost model, plus which Kit routine draws it.
- Loading screens: the converter plus hand editing, previewed loading in
  the Spectrum's interleaved line order with border stripes.
- Save, then live reload into the running game.

**Editing:** layers and reference images (merged to bitmap + attributes at
export), pixel tools (lines, shapes, fills, dither brushes, symmetry,
shift/flip/rotate), automatic masks and outlines, pre-shifts.
Animation: timeline, onion skin, per-frame hotspots and hit boxes (K3
collision), named sequences (walk, jump, attack) with timings, played at
the real frame rate in the emulator. Tiles and maps: flags (solid,
ladder), metatiles, auto-tiling rules, duplicate detection including
flips, the K4 room editor, memory budgets.

**What makes it AI-pluggable (the hard part is consistency):**

- Structured tools: create an asset, draw by ASCII rows or primitives
  (lines, ellipses, fills, polygons), copy/derive/flip frames, set
  attributes, and always a rendered preview back so the AI can look at
  its result and correct it.
- Critique tools: clash count, legibility at 1x, silhouette, mask
  errors, frame-to-frame pixel change (animation smoothness), memory and
  draw cost.
- A simple 2D rig (head, torso, limbs as pixel parts) so walk, run, jump
  and attack cycles are posed rather than redrawn: consistent frames,
  then touch-ups.
- A per-project style sheet (sizes, outline style, light direction,
  colours) that AIs read so assets match.
- Optional generator plug-ins (for example a local image model), output
  forced through the converter's palette and clash constraints. Anything
  hosted would need the user's approval (publishing/privacy rules).

**Ties in with:** the code editor (inline pictures; click to open here),
genre packs (templates ship with assets), the manual (a chapter).

## A first-class music editor/tracker, fully AI-pluggable (noted 2026-12-06)

**Status (2026-12-07):** scheduled as U6 in `docs/studio/UPLAN.md`.

The user's idea, for much later: an industry-leading tracker and sound
effect editor, with AIs able to create full scores and effects. Not
planned yet.

**Starting point:** Tools > Music studio (`crates/ferrite/src/ui/music`:
AY tracker on `zx-music`, PT3/Vortex compatible, sample and ornament
editors, beeper effects, export), and the AI tools `music` (zx-music's
text song format) and `sound_effect` (beeper). The bar to beat: Arkos
Tracker and Vortex Tracker for AY, Beepola and 1tracker for beeper music.

**Shape:** the same one engine, two front ends: the song format stays the
text, diffable source; the editor and the AI tools work on it through one
API; AI edits are undoable proposals with an audio preview to approve.

**Editor:** pattern/tracker view plus a piano roll of the same data, order
list, instruments (samples, ornaments, envelopes), arpeggios, portamento,
vibrato, noise drums, AY hardware-envelope bass, TurboSound (2 AY),
MIDI keyboard input, MIDI import/export.

**Spectrum truth:**

- Played through the emulator's own AY and beeper renderers; AY clock and
  tuning per model (128K vs Pentagon), stereo modes (ABC/ACB).
- The player's cost shown per frame in T-states and stack bytes (it runs
  in the interrupt: ties in with the Kit's ISR budget and GX_GUARD),
  plus song size and bank.
- Engine targets: interrupt-driven AY, AY on a 48K interface, beeper
  engines (whole-CPU for title screens, or light interrupt engines).

**Game integration:** music states (title, level, boss, game over) with
transitions; adaptive layers (channels added or dropped by intensity);
jingles; a sound effect bank with priorities that borrows a channel and
gives it back; the Kit's `sound.asm` API.

**What makes it AI-pluggable (the hard parts are structure and the AI
not hearing):**

- A score language above the tracker (sections, chords, melody in note
  names, drum patterns, named instruments, in the spirit of MML),
  compiled to patterns; people can edit either level.
- Composition tools: song form (intro, verse, chorus, bridge), key and
  scale, chord progressions, motif variation (transpose, invert,
  re-rhythm), three-channel arrangement (bass, lead, arpeggiated chords).
- Analysis tools in place of ears: a piano-roll image, notes outside the
  key, channel balance and usage, repetition measures, a spectrogram,
  player cost.
- A tested library of named instruments and drum kits, and parametric
  sound effect templates (jump, coin, laser, explosion, hit, power-up:
  pitch sweep, noise, length) so the AI picks and tunes rather than
  designing blind.
- A per-project music style sheet (tempo, mood, key, instruments).
- Original music only: no reproducing existing tunes.

**Ties in with:** the graphics editor (same AI pattern), the genre packs
(templates ship with music and effects), the manual (a chapter).

### The user's vision for the music studio (2026-12-07)

A Spectrum music workstation: compose like a modern groovebox, play from a
MIDI keyboard or the computer keyboard, read it as a tracker, piano roll or
notation, and hear and see it exactly as each machine will play it, with
the AI as a co-composer. Every result is a game-ready asset with its size,
bank and CPU cost per frame. Proposed as U6, split into parts:

1. **Play and hear (core):** an on-screen piano showing the AY's playable
   range and each note's tuning error for the machine's AY clock; a
   computer-keyboard piano (tracker layout) and fully rebindable keys with
   tracker-style presets; tracker and piano-roll views of one song;
   playback through the real Z80 player per machine (AY 128K, AY on a 48K,
   Pentagon clock, TurboSound's 6 voices, the 48K beeper version from the
   converter) with A/B, mute/solo and stereo; per-channel oscilloscopes,
   spectrum analyser and spectrogram, the live AY register view and
   envelope shapes, and meters for player T-states per frame, song size
   (compressed) and bank; PT3, MIDI file and WAV import/export.
2. **MIDI live:** MIDI in (velocity to volume, step and real-time record
   with quantise), MIDI learn for parameters, MIDI clock in/out to sync
   with external grooveboxes, MIDI out (the three AY channels as MIDI
   channels, or the song to external synths).
3. **Notation:** a staff view with proper engraving (clefs, keys, ties,
   tuplets), print/PDF, MusicXML import/export.
4. **Groove engine** (inspired by the custom groovebox firmwares for the
   M-VAVE FM-1, e.g. Groove OS's eight tracks each looping at its own
   length): polymetric tracks up to 64 steps, per-step probability and
   conditions, ratchets, swing, Euclidean rhythms, per-step parameter
   locks, pattern chains and scenes, and seeded (reproducible) automatic
   groove generation within a key/scale and density, all mapped onto the
   AY's three voices plus noise and envelope by a voice allocator (drums
   interleaved on a shared channel, as Spectrum musicians did).
5. **AI co-composer** (MCP tools, edits as diffs to accept): compose or
   continue from a prompt, vary, harmonise, add drums or bass, restyle,
   fit to a budget ("2 KB, 1,500 T a frame"), explain; it "listens"
   through the analysis views.
6. **Game music:** cues, stingers, layers by game state, loop points and
   transitions; export to the Kit (PT3/Kit format, the beeper version)
   with C/BASIC bindings; the beeper sound-effect designer with the same
   views.

Rough size: 11-14 units (core 4, MIDI 1-2, notation 2-3, groove engine 3,
AI 1-2). Not scheduled; the user decides the order.

## What else could make us the best (2026-12-07)

The answer to the user's "muse for 5 minutes", now scheduled (the user
took the recommendations; `docs/ROADMAP.md`):

1. Prove it with numbers: a nightly compatibility sweep with a contact
   sheet and every public test suite in one table: **S3, 1.0**.
2. Whole-session time travel: **S4, 1.x**.
3. A robot playtester: **S5, 1.x** (and U5.4's reachability checks).
4. A memory budget view: **S6, 1.x**.
5. A Release button that ends in a physical object: **U2, 1.0**.
6. Learning from the masters: **S7, 1.x**.
7. Make the speed visible ("one line, three ways", lessons, templates):
   **U3, 1.0**.
8. An AI that plays and explains: **S8, 1.x**.
9. Feel and first impressions (input latency, 50.08 Hz pacing, the first
   five minutes, Windows/macOS builds): **U0/U1, 1.0**, and the release
   checks.

## The Spectrum Next, after release (noted 2026-12-07)

The user's next project once Ferrite is complete and published: the ZX
Spectrum Next. Not planned or approved yet. Natural parts: emulating the
Next (Z80N instructions, 28 MHz, hardware sprites, Layer 2, the tilemap,
the copper, the extra memory and DivMMC/esxDOS/NextZXOS), a Next target for
zxc (Z80N instructions in isel, banking), and a Kit for the Next (hardware
sprites remove colour clash entirely). Glimmerwood 2 (K18) would make a
natural first Next port.
