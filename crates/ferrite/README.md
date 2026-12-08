# Ferrite (desktop application)

The desktop frontend of Ferrite, a ZX Spectrum emulator: a Vulkan renderer
with display filters, sound-paced emulation with dynamic rate control,
rewind, a debugger, tape browser, RZX, +3 disks and cheats. It runs on Linux
(X11 and Wayland), Windows and macOS (MoltenVK).

The emulation itself lives in the `zx` crate (`../zx`); this crate only uses
its public API. It is a separate cargo workspace so that its platform
dependencies and `Cargo.lock` stay out of the emulation crates.

## Features

- **Models**: 16K, 48K, 128K, +2, +2A, +3, Pentagon 128, Timex TC2048 with
  its 512x192 hi-res modes (Machine menu, `--model`). Reset, hard reset, NMI.
  Machine > Hardware: TurboSound (second AY), an AY on the 16K/48K, Specdrum
  and Covox sample DACs, ULAplus, Kempston mouse, Issue 2 keyboard, late ULA
  timings; open a `.rom` file for a custom ROM ("Remove custom ROM" goes
  back).
- **Disk and other interfaces** (Machine > Hardware; firmware and ROMs are
  supplied by the user, Ferrite ships none of them; everything is
  re-attached at start):
  - *DivMMC* with esxDOS (get `ESXMMC.BIN` from esxdos.org): 128/512 KB,
    two SD slots taking raw `.img/.mmc/.hdf/.vhd` images or a card made from
    a folder (FAT16/32, 32 MB-1 GB; put esxDOS's `BIN` and `SYS` in it), save
    and eject with a prompt for changed cards, Next-style automap, NMI button
    (Shift+F6). Opening an image file inserts it in slot 0.
  - *Beta 128* with a 16 KB TR-DOS ROM: drives A:-D: (`.trd/.scl/.fdi/.udi`),
    catalogues, a drive light, save/eject with a prompt, the magic button
    (Shift+F6), autoboot. Opening a `.trd`/`.scl` boots it.
  - *Interface 1* with its 8 KB ROM: Microdrives 1-8 (`.mdr` or blank, save
    and eject with a prompt; opening a `.mdr` inserts it in drive 1) and an
    RS232 terminal. While it is attached the CPU uses the interpreter (turbo
    still works, the LLVM engine does not).
  - *ZX Printer / Alphacom 32*: the paper grows live in a window; save it as
    PNG, tear it off.
  - *Light guns* (Magnum, Defender, Stack, Gunstick...): the mouse aims
    through the letterbox, the left button fires, a crosshair shows over the
    picture.
- **Files**: SZX, Z80, SNA snapshots; TAP, TZX, PZX, CSW, WAV tapes; RZX
  input recordings; +3 DSK disks; SCR screens; POK cheats. Open from the File
  menu, the command line, the recent-files list, or by dropping files on the
  window. Snapshots can be saved as SZX/Z80/SNA, what a program SAVEs to tape
  can be written out as a TAP, the screen as PNG (F12) or .scr. File >
  Export > Tape as audio (WAV) writes the inserted tape, or the open
  project's, as audio for a real Spectrum's EAR socket (44.1/48 kHz,
  8/16-bit).
- **Display**: Vulkan, letterboxed, three filters:
  - *Sharp*: nearest neighbour.
  - *Smooth* (default): sharp-bilinear, i.e. nearest inside each Spectrum
    pixel and a one-pixel blend at the edges, so non-integer scales stay
    crisp without uneven pixel widths. Identical to Sharp at integer scales.
  - *CRT*: Gaussian scanlines whose width follows brightness, aperture
    grille / slot / shadow mask, a soft glow, optional curvature and vignette,
    all in linear light; scanlines and mask fade out in small windows to
    avoid moiré. Adjustable in Video > CRT settings.
  - *PAL TV*: the composite signal decoded as YUV with a narrow luma and a
    wide chroma filter (colour bleeds a couple of pixels, text stays sharp),
    the PAL delay line averaging chroma with the previous line, optional RF
    snow and ghosting, then the CRT tube. Video > PAL settings.

  The TC2048's 704-pixel-wide framebuffer is shown with the same shape and
  border cropping (the texture is recreated when the size changes).

  Options: integer scaling, PAL pixel aspect (1.054:1 on a 48K, from the
  14.75 MHz PAL square-pixel clock) or square pixels, border full (48 px) /
  normal (32) / small (16) / none, borderless fullscreen, vsync mode
  (FIFO, Mailbox, Immediate), and **sync to display** (below).
- **Sound**: the default output device at its own rate and sample format
  (f32, i16, u16, ... converted in the callback), any channel count. Master,
  beeper and AY volume, AY-3-8912/YM2149, mono/ABC/ACB stereo, adjustable
  latency (default 40 ms of queued sound).
- **Speed**: pause, 100/200/400 %/unlimited, fast-forward while F7 is held
  (or toggled), automatic fast-forward while a program loads from tape. Above
  100 % the sound is muted or played as normal-pitch fragments (Machine >
  Speed). Fast-forward emulates every frame but only draws the ones shown.
- **CPU speed (turbo)**: Machine > CPU speed: Real (1x, cycle-exact), 2x,
  4x, 8x, 16x, 64x, 256x or Max. The CPU gets that many times the T-states
  per frame (no contention); picture, sound and interrupts stay at 50 Hz, so
  BASIC, compilers, demos that draw and tape loaders run faster while games
  that wait for the frame do not. *Max* adapts the multiplier every frame (up
  to 4096x) so that emulation uses at most ~70 % of the frame time; the
  effective clock ("3.5 MHz", "1386 MHz") shows in a badge, the title and the
  statistics. Shift+F9 (⌘T) toggles between 1x and the last turbo speed.
  RZX playback/recording always runs at 1x. Turbo and fast-forward are
  independent and combine.
- **CPU engine**: builds with `--features llvm` add "Engine: Interpreter /
  LLVM (warp)" to the CPU speed menu, using the LLVM recompiler from
  `crates/z80-jit` for turbo (it compiles hot code on background threads;
  one engine lives as long as the machine, through model changes, resets
  and snapshot loads). The badge then reads "WARP" with the effective clock.
  It only matters above 1x: at 1x the machine is cycle-exact on its own
  path, and with an Interface 1 it always interprets. bench.tap at Max:
  1.73 s with the interpreter, 0.72 s with LLVM; z80test (full) passes under
  it. The default build uses the interpreter and needs no LLVM.
- **Native BASIC** (`--features llvm`, Machine > Run BASIC natively,
  off by default): when the 48K BASIC ROM enters RUN, the program is
  compiled to native code (`crates/zx-basic`) and runs on the Spectrum's
  screen, keyboard and sound while the CPU is held; BREAK (Esc) works, the
  report and variables are the ROM's, and the editor carries on afterwards.
  "Exact ROM arithmetic" uses the ROM's 5-byte floating point (bit-identical,
  slower) instead of f64. A program the compiler does not take (LPRINT,
  USR...) runs on the ROM with a note in the status line. The badge shows
  "BASIC native" and then the measured speedup: a copy of the machine runs
  the same program on the emulated ROM (CPU speed 4096, at most 4 s) on a
  worker thread. A typed-in Mandelbrot with PLOT: the ROM needs 972 s
  (3.4 s at Max), native exact 10 ms (×94 000), same screen. Off during
  netplay and RZX.
- **Run-ahead** (Machine > Run-ahead, 0-3 frames): each frame the machine
  runs that many frames ahead with the current input (drawing only the last),
  shows that, and restores its state, hiding a game's own input lag. Off
  during RZX, faster than 100 % and while debugging, and suspended
  automatically when it would not fit the frame; its cost is shown (about
  0.2 ms per frame for 2 frames on a 48K here).
- **Rewind**: hold F8. Every frame's machine state is kept for the last 20 s
  (configurable, memory-bounded at 256 MiB; states are delta-compressed
  against periodic keyframes, a few hundred bytes per frame typically).
  Works while paused. Off while an RZX plays or records.
- **Quick save** slots 1-4 (F2/F3, Shift+F2 picks the slot), kept in memory
  and in the data directory.
- **Input**: two keyboard modes (below), keyboard joystick (arrows + a
  configurable fire key as Kempston, Sinclair 1 (Interface 2 left port,
  keys 6-0), Sinclair 2 (right port, keys 1-5), Cursor or Fuller),
  gamepads (d-pad, left stick with dead zone, face buttons/triggers fire;
  Start = ENTER, Back = SPACE) with an interface per pad, Kempston mouse with
  pointer capture.
- **Netplay** (File > Netplay…, or `--host [PORT]` / `--join HOST[:PORT]`):
  two players on two computers over UDP with rollback (zx-netplay). Host:
  port, both players' joystick interfaces; join: address. Input delay and
  rollback window are adjustable; a badge shows the state and ping, the
  statistics overlay rollbacks, checks and desyncs. During a session the
  machine is driven only through the session: no rewind, run-ahead,
  fast-forward or debugger stepping/breakpoints; only the host loads games
  (a snapshot resyncs at once, a tape suspends play until Resync). Forward
  the UDP port (default 7777) on the host's router for internet play.
- **Tools menu** (developer tools, each a tab; all of them read a 64K
  memory image the emulation thread publishes, so browsing never stalls
  the machine):
  - *Debugger* (F6): registers, flags, stack with labels; disassembly that
    follows PC or scrolls freely (wheel, go to address/label), labels from
    the symbol table; breakpoints with conditions (`A == 0 && (HL) > $80`,
    syntax of `zx::Condition`, errors shown inline), memory and port
    watchpoints; Run/Break, Step, Step over, Step out, Run to cursor, and
    **step back** one instruction or one frame (a state is kept every frame
    while the debugger is open). The stop reason ("Watchpoint: write $5C78 =
    $12 by the instruction at $0045") is shown and toasted.
  - *Frame budget* (for game developers): busy / halted / lost to
    contention per frame, a 3-second history, and the busy T-states of every
    scanline; optionally an always-on bar at the right edge of the picture,
    each row against its own scanline (the border-colour timing trick, exact).
    The **frame timeline** below it: the last 150 frames, 10 at a time, each
    a strip across its T-states (top border, picture, bottom border)
    coloured by busy, contended, in the interrupt, halted and the Kit's
    deliberate wait, with marks for the interrupt, screen flips, a Kit
    update's start and end, border, beeper, AY and paging writes, and a band
    of the Kit scheduler's tasks coloured by name. The wheel or Older/Newer
    scroll back; hovering or clicking a point names the beam line, the state,
    the routine (symbols) and its source line (the project's `.fdbg`).
  - *Source* (compiled C and BASIC, and asm, by source line; the
    project's `.fdbg`, sent again on every build and live reload):
    breakpoints by a click in the gutter (also in the code editor) with
    conditions in the file's language (`dx == 5 && p->x > 10`,
    `lives = 0 AND x > 10`) tested by the emulator at full speed; data
    breakpoints on variables; step into / over / out / back by line, run to
    the clicked line; the call stack with arguments, typed locals, globals
    and watches (records, arrays, pointers expand; "optimised out" where a
    release build has no value), the value under the mouse; a mixed view of
    source lines and their Z80 code; the source profile (exact T-states and
    executions per line and per function, per frame) as a heat map.
- **Performance view** (docs/studio/PERF.md): the Statistics tab (and its
  play-mode overlay, Shift+F12) leads with three lines: *Machine* (emulated
  refreshes per second against the model's rate, % of real speed), *Game*
  (updates/s and pictures shown/s, and the cadence: "updates every 3
  frames, late in 6 %") and *Budget* (work against the T-states an update
  may take: average, worst 1 %, worst; the deliberate waits apart); the
  host's presents/s follow. The tab adds the cadence histogram with a
  target (the frame module's rate, or set) and PASS/FAIL, interrupt health
  (routine length, start jitter, lost interrupts), stack high-water marks
  (the main stack against the declared one, the deepest interrupt against
  GX_GUARD), contention (T a frame lost, by routine and by the memory
  accessed, with the screen, the 128K bank, the waits' share apart and a
  hint when moving one block would help), beam races (screen writes on the
  line the beam is drawing, also painted red over the picture), the
  routines with a `;@ cost` timed live against it (contention apart) and
  the scheduler's tasks
  (runs/s, cost, overruns). Updates and
  tasks come from Kit telemetry (`fr_stats`, found through the symbols and
  the `.fdbg` of asm, C and BASIC Kit projects); pictures from any 128K
  game's screen flips ($7FFD); other games get a per-frame budget. The
  machine records only while one of these views is on screen
  (`crates/ferrite/src/perf.rs`, `zx::Machine::set_perf`), and recording
  never changes emulation.
  - *Memory*: hex editor over the CPU view or any 128K RAM bank (both
    editable), and a memory map (64K as 256x256 pixels: brightness =
    contents; blue = read, red = written, green = executed recently, from
    the machine's access tracking; ROM and screen tinted; click to jump).
  - *Trace*: the last 1k/10k/100k instructions with registers, savable.
  - *Profiler*: T-states per instruction and per routine (by label, or 256
    byte blocks without symbols), with percentages.
  - *Graphics viewer*: memory as 1-bit graphics, linear (width in bytes,
    height) or Spectrum screen layout, stepping by byte/row/page or wheel,
    zoom, grid, invert, export PNG: a sprite finder/ripper.
  - *Sound chip*: AY (and TurboSound's second AY) registers decoded per
    channel: period, frequency, note, volume/envelope, tone/noise mixer,
    noise and envelope period and shape.
  - *Assembler*: an editor with syntax highlighting and line numbers
    (the `z80-asm` crate: Pasmo/sjasmplus-style syntax). Assemble (errors
    with line:column, click to jump; listing), *To memory* (writes the code
    into the machine), *Run* (writes it, then calls the entry point as if
    with CALL from wherever the machine is: a final RET returns there, e.g.
    to BASIC; keep IY and HL' as for any routine called from BASIC), *Save
    .tap* (a tape with a BASIC loader). A `.bas` file (Boriel ZX BASIC)
    is highlighted as BASIC (ASM blocks as assembler) and compiled with
    zxc for the same buttons, errors at their line. Its labels go into the
    debugger's symbol table. The buffer and the last file are remembered; the first run
    shows a small example (prints a greeting, cycles the border, returns).
  - *Symbols*: load symbol files (`LABEL EQU $1234`, sjasmplus `--sym`
    `LABEL: EQU 0x00001234`, `LABEL = 1234h`, `$1234 LABEL` / `1234 LABEL`
    lists); each source can be removed; files are reloaded at start.
  - *Cheats* (.pok trainers).
  - *Record*: animated GIF (50 or 25 fps, palette-exact, only changed
    rectangles stored), video through an external **ffmpeg** on the PATH
    (H.264 with pixels doubled so 4:2:0 chroma stays sharp, sound muxed as
    AAC; a clear message if ffmpeg is missing), and WAV. Encoding runs on
    worker threads; recordings capture every emulated frame.
- **Tape browser** (F4): blocks with the current one highlighted, click to
  seek, play/stop/rewind/eject, fast load / auto play / accelerate / tape
  sound / fast-forward while loading.
- **RZX**: playback of loaded .rzx files with a progress badge (desyncs
  shown), recording (File > Record input), Machine > Stop RZX playback.
- **+3 disks**: a Disk menu on the +3 with drives A: and B: (insert, blank,
  save, eject, write protect), a drive light, and a prompt to save modified
  disks before eject, model change or quit.
- **Cheats**: Machine > Cheats loads a .pok (one next to the game with the
  same name is loaded automatically); tick a trainer to apply it, untick to
  revert.
- **Game library** (File > Game library…, Ctrl+L / ⌘L; cargo feature
  `library`, on by default): search ZXDB through the ZXInfo API by title,
  publisher or author with filters (machine, genre, years, only
  downloadable) and sorting, or ask for random games. Results show their
  loading screens; the details pane has year, publisher, authors, genre,
  machine, controls, hardware, availability, score, both screens, remarks.
  **Play** downloads the best file (tape, snapshot, +3 or TR-DOS disk),
  switches to the recommended model, points gamepads and the arrow keys at
  the game's joystick, offers to switch on hardware it needs (Kempston
  mouse, AY on 48K, ULAplus, Interface 1, printer, light gun, Beta 128) and
  warns about what is not emulated, then loads it. Also: instructions as
  text, POKEs into the Cheats window, any other file (load or save), the
  game's web page, recent games and favourites (kept in the settings).
  Titles whose rights holders do not allow distribution are never
  downloaded: the window shows the reason and opens the web page instead.
  Everything is cached (platform cache directory, `…/ferrite/library`), so
  it works offline from the cache, and an "Offline" switch stops all
  network use. The network is only used after a user action, on worker
  threads (the UI and emulation never wait). Data: ZXDB via ZXInfo; files:
  Spectrum Computing / World of Spectrum / ZXInfo (credited in the window).
  Ctrl is also SYMBOL SHIFT in positional mode: Ctrl+L opens the library,
  Right Shift+L still types `=`.
- **Graphics studio** (Tools > Graphics studio…, `crates/zx-gfx`):
  - *Image converter*: PNG, JPEG, GIF or .scr to a standard screen, Timex
    hi-colour (8×1 attributes) or ULAplus (64-colour palette), with a live
    preview (conversion on a worker thread, latest settings win): framing
    (fit, fill, stretch, 1:1, custom crop), resampling filter, background,
    brightness/contrast/saturation/gamma, dithering (ordered 2/4/8,
    Floyd–Steinberg, Atkinson; noise penalty, diffusion), colour distance
    (Oklab, CIELAB, sRGB), BRIGHT and ink rules, allowed colours, fixed ink
    or paper, one attribute for the whole screen; presets for photos, pixel
    art, game screens and monochrome. Views: result, source, side by side,
    zoom 1-4×, grid, clash cells of the source, worst-matched cells; the
    perceived error (ΔE). Send to the emulator (screen memory; hi-colour
    on the TC2048 and the ULAplus palette are set through the CPU), save
    .scr / PNG, export as source, cut into tiles, take sprites from it.
  - *Sprites*: several sprites with names; pen, flood fill, mask and
    attribute tools (left/right button), undo/redo (Ctrl+Z/Y), clear,
    invert, flips, rotations, scrolling, resize, masks from ink / filled /
    outline, pre-shifted copies (2/4/8) preview, animation preview, import
    from a picture region (frames across and down, ink / mask / transparent
    colours, tolerance, double-size pictures, attributes) or from the
    converter's screen.
  - *Tiles*: a picture or screen cut into 8-32 pixel tiles, deduplicated
    with mirrored copies, with the map, statistics (unique tiles, bytes),
    the tile sheet and the picture rebuilt from the tiles; a tile can be
    edited as a sprite.
  - *Font*: the ROM font, a 768-byte file or a picture of one; an 8×8
    editor with shifts, flips, bold, copy/paste and a text preview.
  - *Export*: label, byte order (rows, columns, cells, screen order,
    zigzag), mask placement and polarity, attributes, pre-shifts, map
    flags, number format; the source is checked with Ferrite's assembler
    ("assembles to exactly the binary"); copy to the clipboard, insert into
    the assembler window, save .asm or binary.
- **Music studio** (Tools > Music studio…, `crates/zx-music`): an AY
  tracker compatible with Pro Tracker 3 / Vortex Tracker II. Song settings
  (title, author, speed, PT3 version, tone table, Vortex header), a
  position list with loop point (insert new / repeat / copy patterns,
  pattern number and length), and the pattern grid: envelope period and
  noise per row, then note, sample, envelope, ornament, volume and effect
  (C D P P, Vortex numbering) for channels A-C. Keyboard entry in the usual
  tracker layout (Z S X … and Q 2 W … over two octaves, A = note off,
  hex / base-32 digits for the other fields, Insert / Backspace rows,
  Space plays from the cursor, Ctrl+Z / Ctrl+Y); entered notes are heard at
  once. Sample editor (per-tick tone/noise/envelope switches, tone and
  noise/envelope offsets with accumulate, amplitude, volume slide, loop
  marker) and ornament editor (offsets, loop, "0 4 7" entry). Play the
  song, the pattern or from the cursor row: zx-music's reference player and
  AY renderer feed a second input of the sound output, mixed over the
  emulator (running or paused); the playing row follows in the grid and
  live meters show each channel's note, volume / envelope, tone / noise.
  Open .pt3 (tolerant import, its notes listed) or the text format, save
  both; export the Z80 player + song (`music_asm`) or the song alone as
  source (copy, insert into the assembler, save), a WAV of one pass, or a
  demo tape that is loaded straight into the emulated 128K ("Try it on the
  128K"). Beeper effects (48K): presets, segments (tone with frequency and
  duty slides, noise with period slide, pause) with Hz shown, builders
  (tone, sweep, noise, pause in Hz/ms), a preview rendered exactly as the
  Z80 engine plays it, and export of the engine plus all effects
  (`beeper_asm`) or the data alone (`effects_asm`).
- **Game project** (the Project tab, File > New / Open game project…,
  `crates/zx-pack`): open a `ferrite-game.toml` (or its folder; also
  `ferrite path/to/project` on the command line, which opens it in the
  studio) or create one with the inline **New project** form: the name
  (it is the tape's program name, so at most 10 characters: the form says
  so and offers a shortened one, e.g. "My First Game" -> "MyFrstGame"),
  the folder (`~/ferrite-games/<name>` by default, made for you; Change…
  picks another place), the template (the Game Kit demo with a copy of the
  kit and its generated assets when the repository has `games/kit`, or a
  minimal one-file program) and the model (48K / 128K). Recent projects
  are kept in the settings (File > Recent projects, the start screen, the
  Project tab). The manifest's `[controls]` show in the Controls tab.
  **Build** assembles
  (`include "file"` lines expanded, errors mapped back to their file and
  line) and compiles the project's C and BASIC (`crates/zxc`; `.c`, `.h`,
  `.bas`, `.bi` are sources in the Files tree) and writes `build/<name>.tap/.tzx`, with the report: blocks
  (address, size, on tape, packing, load address, decompression time),
  entry, CLEAR, boot code, tape playing times and the BASIC loader (in the
  Build output tab, which opens in the bottom dock after a build).
  Errors are links that open the file at the line in the assembler tab.
  **Build & Run** loads the tape into the machine of the manifest's model
  with fast loading on. **Live reload**: the project's sources (every
  included file and the manifest) are watched; on save they are assembled
  again and only the bytes that changed are written into the running
  machine, keeping its state (optionally restarting at the entry point);
  the new symbols go to the debugger.
  **Tests** (below Files, `crates/zx-unit`): the project's Z80 unit tests
  (`tests/*.toml`). Run all builds the current sources on a background
  thread and runs each test from the same freshly loaded machine; the
  list shows ✔/✖, the T-states (red over `max_cost`) and the name; click a
  test for what did not match (expected vs actual) with links that open
  the test file at that test or the routine in the assembler tab. "New
  test for…" lists the routines of the sources and appends a skeleton
  test to `tests/<source>.toml`. "after each build" (off by default,
  saved as `studio.run_tests_after_build`) runs them after every Build.
  Kit projects start with the Kit's own `tests/kit.toml`. Headless:
  `ferrite --test-project DIR [--test-filter TEXT] [--update-snapshots]`
  prints the results and exits 0 / 1 (a test failed) / 2 (no build).
- **AI game designer** (the AI designer tab, Tools > AI game designer, cargo feature `ai`,
  `crates/ferrite-ai`): a chat with Claude bound to the open game project.
  The designer drives the machine on screen with Ferrite's tools (build,
  run, type, screenshot, read memory, debug, graphics, music...): when a
  message is sent the emulation pauses and lends its state to the
  designer's workspace, the window shows the designer's machine while it
  works (read with `try_lock`, the UI never waits), and the state comes
  back when the reply is done. Replies stream with simple markdown (headings,
  lists, code blocks, bold/italic/code), the reasoning summary folds away,
  tool calls show as cards (name, input, result, screenshot thumbnails that
  open full size in the card), with the running cost and token totals, a
  Stop button, and the question when it wants to write files or make a
  long run: shown in the tab above the message box (the tab comes up when
  a question arrives, and its tab title gets an orange dot) and as a badge
  in the status bar (in play mode over the picture) that leads to it. It
  is never a window that something could cover. Settings:
  model (default claude-opus-5-5), effort, budget per message, API key
  (from `ANTHROPIC_API_KEY`, or typed in and kept in the OS keyring —
  Secret Service / Keychain / Credential Manager — or for the session only;
  never in the settings file). Nothing is sent before Send; the panel says
  that messages, project files the AI reads and screenshots go to
  Anthropic and are billed to the user's key. The conversation is kept in
  the project (`.ferrite/`) and resumes.
- **Play mode and studio mode** (F1, View menu): *play mode* is the
  picture alone, filling the window; the menu bar appears when the pointer
  reaches the top edge (View > Keep the menu bar keeps it), and the
  statistics (Shift+F12) and status badges show over the picture. *Studio
  mode* is a docked IDE: the menu bar, a status bar (model, speed, CPU
  clock, tape and drive activity, recording, netplay, the AI designer's
  question, a Play mode button), the picture in the middle, laid out in
  what is left, and three docks (left, right, bottom) holding every tool
  as a tab. There are no floating tool windows. Tabs are dragged between
  docks and reordered (or moved with their right-click menu), closed (✕,
  middle click) and opened again from the menus (a menu item opens or
  brings up its tab); docks are resized by their inner edge and fold to a
  rail (their ⏴ ⏵ ⏷ button or a double-click on the edge). The layout,
  the open tabs, the sizes and the mode are saved in the settings
  (`[ui.layout]`); View > Reset layout restores the default: left =
  Project + Library, right = AI designer + Assembler, bottom = Build output
  + Debugger, folded until used (a build or a breakpoint opens it). Opening
  a game project or the AI designer switches to the studio; opening the
  library (or another player's tab) in play mode does too, and playing a
  game from it goes back to play mode; loading a file in play mode stays
  there. A tab that needs more room than its dock gives says so and offers
  the bottom dock. The picture's Vulkan viewport, the light gun, the
  Kempston mouse capture, the cursor hiding and the overlays all use the
  same rectangle (letterboxed in the area the docks leave, in physical
  pixels); screenshots and recordings stay the emulator's picture.
- **Start screen**: when Ferrite starts with nothing to load, a card over
  the (running) Spectrum offers *Play* (open a file, the game library,
  Glimmerwood, recent files) and *Make* (new or open project, recent
  projects, the AI designer, the graphics and music studios). Any key, a
  click beside it or loading anything dismisses it (Help > Start screen
  brings it back).
- **Controls tab** (Shift+F1, Help > This game's controls): *this game's*
  controls (the project's or the built-in demo's manifest `[controls]`, or
  ZXDB's for a library title, with its instructions), *what it reads now*
  (the keyboard half-rows and the Kempston / Fuller ports the program read
  in the last seconds of play, from zx's input probe, on a drawn Spectrum
  keyboard with the keys held lit; "use the arrow keys as Kempston" in one
  click; the ROM's editor, which reads every row, is recognised) and *your
  keyboard* (how the PC's keys reach the Spectrum in the current mode, lit
  while held; the keyboard mode, arrow-key joystick and fire key). When a
  game starts (a tape finished loading, a snapshot loaded) a short hint
  names its controls for a few seconds: over the picture in play mode, in
  the status bar in the studio.
- **UI**: egui, with one accent colour and sizes in points (crisp at any
  scale, e.g. 4K at 120 %). Toasts report load results and errors.
  Questions about unsaved disks, cards and cartridges (before quitting,
  ejecting, a model change...) are a centred dialog above everything, with
  Save… / Don't save / Cancel. Settings are saved automatically.
- **Built-in demo game** (Help > Play Glimmerwood): *Glimmerwood*, the Game
  Kit showcase (`games/showcase`, an original 48K/128K game: Pip the
  firefly relights the lanterns of eight night gardens), is built into the
  binary. The menu item powers on a 128K (the AY plays the music; disks
  are confirmed as for a model change), turns on fast loading, tape
  auto-play and full speed while loading, and loads the tape as an opened
  file. The turbo blocks still play in real time (~45 s emulated), at full
  speed that is about 4-5 s to the title page.

## Keys

| Key | Action |
| --- | --- |
| F1 | Play mode / studio mode (the menu bar in play mode: View > Keep the menu bar) |
| Shift+F1 | Controls tab (this game's keys) |
| F2 / Shift+F2 | Quick save / next slot |
| F3 | Quick load |
| F4 | Tape browser tab (again: close it) |
| F5 | Tape play / stop |
| F6 | Debugger tab (again: close it) |
| F7 (hold) / Shift+F7 | Fast-forward while held / toggle |
| F8 (hold) | Rewind |
| F9 / Shift+F9 | Pause / turbo (CPU speed) on-off |
| F6 / Shift+F6 | Debugger / DivMMC NMI or Beta 128 magic button |
| F10 / Shift+F10 | Reset / hard reset |
| F11, Alt+Enter | Fullscreen |
| F12 / Shift+F12 | Screenshot (PNG in the Pictures folder) / statistics (over the picture in play mode, a tab in the studio) |
| Ctrl+L (⌘L) | Game library |
| Ctrl+Alt | Release the captured mouse |
| macOS: ⌘O ⌘S ⌘Q ⌘P ⌘T ⌘R ⌘L Ctrl+⌘F | Open, save snapshot, quit, pause, turbo, reset, library, fullscreen |

Spectrum keyboard:

- **Symbolic** (default): what you type is what the Spectrum gets, on any
  host layout: `"` sends SYMBOL SHIFT+P, `+` SYMBOL SHIFT+K, `(` SYMBOL
  SHIFT+8, capitals CAPS SHIFT+letter. The host Shift used to type a symbol
  is masked so it does not add a CAPS SHIFT. Characters the Spectrum has no
  key for fall back to the key's position.
- **Positional**: keys map to the Spectrum's physical layout; Left Shift is
  CAPS SHIFT, Right Shift and Ctrl are SYMBOL SHIFT.
- Both: Backspace = DELETE (CAPS+0), arrows = cursor keys (CAPS+5-8, unless
  the keyboard joystick is on), Esc = BREAK (CAPS+SPACE), Tab = EXTENDED MODE
  (CAPS+SYMBOL), Enter, Space. Each key remembers what it pressed, so
  releasing keys in any order never leaves a key stuck; everything is
  released when the window loses focus.

## Files and settings

| | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Settings | `~/.config/ferrite/ferrite.toml` | `%APPDATA%\Ferrite\config\ferrite.toml` | `~/Library/Application Support/Ferrite/ferrite.toml` |
| Quick-save slots | `~/.local/share/ferrite/states/` | `%APPDATA%\Ferrite\data\states\` | `~/Library/Application Support/Ferrite/states/` |
| Screenshots | Pictures folder (or the current directory) | same | same |

(`$XDG_CONFIG_HOME`/`$XDG_DATA_HOME` are honoured on Linux.) Every key has a
default, so a partial file is fine; a file that does not parse is renamed to
`ferrite.toml.bad` and the defaults are used. Command-line options apply to
the session only and are not written back.

## Command line

```
ferrite [FILE | PROJECT]... [OPTIONS]

  PROJECT                     a game project's folder or its ferrite-game.toml:
                              opened in studio mode

  --model <16k|48k|128k|plus2|plus2a|plus3|pentagon|tc2048>
  --tape-128k <auto|basic128|usr0>
                              how tapes start on the 128K models: auto (default:
                              128 BASIC only when the tape needs it, else USR 0),
                              always 128 BASIC, or always USR 0 (48K-compatible)
  --fullscreen
  --filter <sharp|smooth|crt|pal>
  --scale <N>                 initial window: N x the full-border frame (1-8, default 3)
  --integer-scaling
  --border <full|normal|small|none>
  --aspect <pal|square>
  --present-mode <fifo|mailbox|immediate>
  --no-audio                  no sound device; a timer paces the emulation
  --gpu <NAME>                GPU by name substring or index (see --list-gpus)
  --host [PORT]               host a netplay game (default port 7777)
  --join HOST[:PORT]          join a netplay game
  --list-gpus
  --test-project <DIR>        run a game project's unit tests (tests/*.toml), print
                              the results, exit 0 / 1 (a failure) / 2 (no build);
                              --test-filter <TEXT>, --update-snapshots
  --to-wav <WAV>              write the tape FILE (or the game project FILE's
                              tape, built) as audio and exit (0 / 2);
                              --wav-rate <44100|48000>, --wav-bits <8|16>
  --config <PATH>             use another settings file
  --validation                Khronos validation layer (default in debug builds)

Testing:
  --frames <N>                emulate N frames, then exit
  --screenshot <PNG>          with --frames: write the framebuffer to PNG and the
                              GPU read-back of the final image to <stem>-gpu.png
  --headless                  with --frames: render off-screen, no window
  --size <WxH>                off-screen size (default: the initial window size)
  --test-pattern              show a fixed test pattern instead of the Spectrum
  --test-ui                   show the menu bar and statistics (tests the overlay)
  --exit-after <N>            quit after N emulated frames (visible window)
  --resize-test               resize the window during --exit-after
  --open-tools                (hidden) open the debugger and sound chip tabs
  --open-window <W>           (hidden) open a tab or state: library, studio, studio-export,
                              music, music-play, project, project-build, project-tests
                              (runs the tests; one failure opened), new-project,
                              new-project-long, designer, designer-approval (a sample
                              conversation waiting for an answer; nothing is sent),
                              tab:<id> (any tab: debugger, controls, memory, tape...),
                              start (the start screen), play-mode, studio-mode,
                              reset-layout, help-menu (the Help menu, also with --headless)
  --ui-mode <play|studio>     (hidden) start in this mode (else the saved one)
  --ui-scale <F>              (hidden) with --headless --test-ui: pixels per point
                              (1.2 = a 120 % desktop)
  --studio-image [TAB=]FILE   (hidden) load a picture into the graphics studio
                              (converter; sprites=, tiles=, font=)
  --play-glimmerwood          (hidden) do what Help > Play Glimmerwood does; with
                              --headless the summary adds model=,
                              glimmerwood_title_frame= and glimmerwood_title=
  --test-library <QUERY>      (hidden) search the library, play the first
                              downloadable hit (network test); "id:N" plays entry N
  --library-cache <DIR>       (hidden) another cache directory for the library
  --ai-base-url <URL>         (hidden, ai) the designer's API URL (a local mock)
  --ai-test-send <TEXT>       (hidden, ai) send a message at start (127.0.0.1 only)
  --force-display-sync <K>    (hidden) lock to every K-th vertical blank whatever
                              the display rate, to test the display-sync path
```

Test runs never write the settings file. They print a summary line, e.g.
`ferrite-test: frames=500 speed_pct=100.0 ... audio_latency_ms=56.8 ...
underruns=0 validation_errors=0`, and exit with status 2 if the validation
layer reported an error. `RUST_LOG=ferrite=debug` adds a pacing log line per
second.

## Building

Rust 1.95 or newer (edition 2024). Features:

- `library` (default): the game library; HTTPS through ureq + rustls
  (ring), so building it needs a C compiler for the target (ring's
  assembly/C). `--no-default-features` builds without it and without
  network code.
- `ai` (optional, off by default): the AI game designer (ferrite-ai:
  tokio, reqwest with rustls/aws-lc, keyring). It cross-builds for Windows,
  but its aws-lc C code needs the macOS SDK even for `cargo check`, so the
  default build stays without it: `cargo build --features ai`.
- `llvm` (optional): the LLVM recompiler engine and native BASIC; needs
  LLVM 22, `/root/thingy/ferrite/.cargo/config.toml` sets
  `LLVM_SYS_221_PREFIX`. The default build and the Windows/macOS cross
  builds do not use it.

 The SPIR-V shaders are committed
(`shaders/*.spv`); `build.rs` recompiles them with `glslc` only when it is
installed and a `.glsl` source is newer, so normal builds need no Vulkan SDK.

### Linux

```sh
cargo build --release
./target/release/ferrite game.tzx
```

Needs a Vulkan driver (`libvulkan.so.1`: Mesa, NVIDIA, AMD), ALSA (cpal;
PulseAudio and PipeWire work through their ALSA plugins) and, at build time,
the ALSA and udev development headers (`alsa-lib`, `libudev`/`systemd`) for
cpal and gilrs. Both X11 and Wayland are supported; force X11 with
`WAYLAND_DISPLAY= ferrite`. For validation install the Khronos layers
(Gentoo: `media-libs/vulkan-layers`; Debian/Ubuntu:
`vulkan-validationlayers`).

### Windows

Native: `cargo build --release` with the MSVC or GNU toolchain. The Vulkan
loader (`vulkan-1.dll`) comes with every GPU driver. Release builds use the
Windows subsystem (no console window) but attach to the console they were
started from, so command-line output still appears.

Cross-compiling from Linux:

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

with a MinGW-w64 GCC (`x86_64-w64-mingw32-gcc`). Some MinGW builds (e.g.
Gentoo's `dev-util/mingw64-toolchain`) have no `libgcc_eh.a`, which rustc
always asks for; `build.rs` then links an empty stub (the unwinder is in
`libgcc.a` there) and says so in a build warning.

### macOS

```sh
cargo build --release
```

Vulkan on macOS is MoltenVK. Either:

- install the LunarG Vulkan SDK (`libvulkan.1.dylib` + MoltenVK ICD, also
  gives the validation layers), or `brew install molten-vk vulkan-loader`; or
- ship `libMoltenVK.dylib` next to the executable or in an app bundle's
  `Contents/Frameworks/` — Ferrite loads it directly when no loader is found
  (search order: `libvulkan.dylib`, `libvulkan.1.dylib`, `libMoltenVK.dylib`
  next to the executable, in `../Frameworks`, the default library path,
  `/usr/local/lib`, `/opt/homebrew/lib`).

The instance enables `VK_KHR_portability_enumeration` (with the portability
flag) and the device `VK_KHR_portability_subset` when present; the renderer
uses classic render passes and core Vulkan 1.0/1.1 only. On macOS the
function keys may need Fn; the ⌘ shortcuts above cover the common actions.
Cross-checking from Linux works with `cargo check --target
aarch64-apple-darwin` (linking needs the macOS SDK). With the default
`library` feature ring compiles C for the target, so `cargo check` needs an
Apple-capable C compiler: `CC_aarch64_apple_darwin=clang` plus the SDK's
headers (or, for a check only, stand-ins for `<TargetConditionals.h>`,
`<string.h>` and `<assert.h>` with `-ffreestanding`), or
`--no-default-features`.

## Architecture

```
src/
  main.rs          command line, logging, config, dispatch
  cli.rs           clap options, session-only overrides
  config.rs        TOML settings (serde), defaults, sanitising
  app.rs           winit ApplicationHandler: window, input routing, hotkeys,
                   dialogs, UI glue, rendering trigger, test modes
  emu.rs           the emulation thread: commands in, status/frames/events out
  pacing.rs        frame clock, audio watermarks, dynamic rate control (tested
                   with a simulated sound card)
  audio.rs         cpal output, format conversion, underrun handling
  ring.rs          lock-free SPSC sample ring (no unsafe)
  rewind.rs        delta-compressed state history
  headless.rs      --headless test mode
  demo.rs          the built-in demo game (Glimmerwood's tape, its settings)
  screenshot.rs    PNG writing, test pattern
  input/           keyboard mapping (both modes), gamepads (gilrs)
  emu/debug.rs     debugger commands, stepping back, the debugger snapshot
  emu/record.rs    GIF / ffmpeg video / WAV recorders (worker threads)
  emu/net.rs       netplay: the session drives the machine
  emu/periph.rs    DivMMC, Beta 128, Interface 1, printer, light gun
  emu/basic.rs     native BASIC (llvm): the RUN hook, the ROM comparison run
  library.rs       game library service: zx-library on worker threads
  music_preview.rs music studio previews into the sound output
  project.rs       game projects: includes, build, live-reload patches, templates
  designer.rs      AI designer worker (ai): session, machine hand-off, keyring
  emu/ai.rs        lending the machine to the AI designer
  imageio.rs       PNG / GIF / JPEG / .scr decoding
  symbols.rs       symbol tables and symbol file formats
  ui/              egui: menus, modes, tabs (tape, cheats, assembler...),
                   disks (DivMMC, Beta), periph (IF1, printer), netplay,
                   library (the game library window)
  ui/debug/        debugger, memory, trace, profiler, graphics, sound
  ui/studio/       graphics studio: converter, sprites, tiles, font, export
  ui/music/        music studio: tracker, samples/ornaments, beeper effects
  ui/project.rs    the Project tab (New project form) and Build output
  ui/project_tests.rs  the Project tab's Tests section (zx-unit)
  ui/designer.rs   AI game designer tab (ai)
  ui/dock.rs       the docks: tab strips, drag and drop, folding, layout ops
  ui/status.rs     the studio's status bar
  ui/start.rs      the start screen (Play / Make)
  ui/controls.rs   the Controls tab and the start-of-game hint
  video/
    vk.rs          loader, instance, device selection, memory helpers, validation
    swapchain.rs   surface format, present mode, (re)creation
    display.rs     the three filter pipelines
    egui_vk.rs     egui renderer (textures uploaded in the frame's command buffer)
    shaders.rs     embedded SPIR-V, pipeline helper
    mod.rs         Renderer: frames in flight, upload, letterbox, read-back
shaders/           GLSL sources and their SPIR-V
```

### Threads

- **Main thread**: winit events, egui, Vulkan. It never runs the machine.
- **Emulation thread**: owns the `zx::Machine` (created on the thread, so it
  need not be `Send`), the gamepads (polled right before each frame) and the
  producer side of the sound ring. Commands (keys, loads, settings, debugger
  requests) arrive on a channel and are applied before the next frame. After
  each frame it copies the framebuffer into a shared slot, updates a status
  snapshot and wakes the event loop through an `EventLoopProxy` (coalesced:
  at most one pending wake). Keeping the machine off the UI thread means the
  sound keeps flowing while a file dialog is open, the window is dragged, or
  a Wayland compositor stops sending frame callbacks to a hidden window.
- **Audio callback** (cpal's thread): pulls from the ring, converts and
  applies the volume. On an underrun it fades the last sample out instead of
  clicking, then waits until the ring is half the target full before fading
  back in, so a slow producer gives one clean gap rather than a crackle loop.

### Render loop

Each new emulated frame wakes the event loop, which redraws immediately
(egui also asks for redraws when the UI changes). A redraw waits for its
frame slot's fence (two frames in flight), acquires a swapchain image, copies
the *newest* framebuffer into the slot's host-visible staging buffer as late
as possible, records `vkCmdCopyBufferToImage` into the slot's
B8G8R8A8_UNORM image, then one render pass: clear, a full-screen triangle
with the filter shader in the letterboxed viewport (the border crop is a UV
rectangle in push constants), and the egui meshes. It presents with one
render-finished semaphore per swapchain image. With FIFO the present lands on
the next vertical blank; every emulated frame is shown once (the test runs
present 500 of 500). Out-of-date/suboptimal swapchains and resizes recreate
the swapchain; a zero-sized (minimised) window just skips drawing. A lost
device recreates the renderer.

### Pacing and rate control

The emulation runs on a steady frame clock (`1 / Model::frame_hz()`, 50.08 Hz
on a 48K), so frames are evenly spaced whatever buffer sizes the audio
driver uses. The audio queue paces it:

- the queue level is the ring plus the not-yet-played part of the device's
  last chunk (interpolated from the callback time, which removes the
  callback sawtooth);
- below the low watermark (35 % of the target) a frame runs at once; above
  the high watermark a frame's sound is dropped; when the device is starved
  (start, after pause or fast-forward) the queue is topped up with silence to
  the target and the clock restarts — no burst of catch-up frames, and no
  emulating ahead before the device has started;
- **dynamic rate control** nudges the sample rate given to `set_sample_rate`
  by at most ±0.5 %, proportionally to the smoothed queue error (plus a slow
  integral term that only integrates near the target, so start-up errors
  don't wind it up). It converges to the ratio between the sound card's clock
  and the system clock, so the queue neither drains nor grows and the
  watermarks stay idle;
- stalls longer than three frames are dropped from the clock instead of
  being caught up;
- without a sound device the frame clock alone paces the emulation.

`pacing.rs` has tests with a simulated sound card (skewed clocks of up to
±0.3 %, 480-2048 frame callbacks with jitter, a late start): the correction
converges to the skew within 0.04 %, the queue settles within 10 % of the
target, no underruns. On this machine (PulseAudio, 256-frame buffers) a
30-second run with Horace settles at 40.1 ms queued for a 40 ms target,
+-100 ppm correction, 0 underruns, ~56 ms total latency including the
device.

**Sync to display** (Video > Vsync, default *Automatic*): on a display
refreshing at 49-51 Hz, or a multiple (100, 150, 200 Hz), frames follow the
vertical blank instead of the clock: one emulated frame every `k` blanks,
so scrolling is perfectly smooth. The refresh rate comes from the platform
or, where it is not reported (Wayland), is measured from ~60 FIFO-paced
presents. While locked the renderer presents every blank and sends the
emulation thread a tick per blank; the thread runs the frame at once and
the renderer waits up to 5 ms for it, so the new frame goes out at that
blank. Rate control absorbs the difference between the display (e.g.
50.00 Hz) and the machine (50.08 Hz): 0.16 %, within the ±0.5 % range. The
audio watermarks still apply, and if the blanks stop (hidden window) the
frame clock takes over. A simulated test locks 50.00, 49.92 and 100 Hz
displays with one frame per k blanks, no guard frames, the correction
within 0.04 % of the needed value and no underruns. Needs FIFO; not used for
speeds above 100 %.

Speeds above 100 % run 2 or 4 frames per clock tick and play only the last
frame's sound (crossfaded with the previous fragment) or silence; unlimited
speed runs freely, muted, publishing a frame every 2 ms and drawing only
those (`set_frame_skip`).

## Testing

```sh
cargo test                                   # unit + emulation-thread tests
ferrite --frames 60 --headless --test-pattern --border full --aspect square \
        --filter sharp --screenshot /tmp/t.png   # writes t.png and t-gpu.png
ferrite --frames 2400 --headless --play-glimmerwood --test-ui \
        --open-window help-menu --screenshot /tmp/g.png   # title, Help menu open
# The studio at 4K and 120 %: Glimmerwood running, the debugger docked.
ferrite --frames 2600 --headless --test-ui --size 3840x2160 --ui-scale 1.2 \
        --ui-mode studio --play-glimmerwood --open-window tab:debugger \
        --config /tmp/none.toml --screenshot /tmp/s.png
# A project built and run (as its Run does), the frame timeline with a
# point picked once the game runs (tab:stats for the Statistics tab).
ferrite --frames 700 --headless --test-ui --ui-mode studio \
        --open-window project-run --open-window timeline-pick \
        --open-window tab:budget --config /tmp/none.toml \
        --screenshot /tmp/p.png games/gauges
# The Source tab stopped on a C line by a condition, the profile running
# from frame 350 (source-watch=EXPR adds a watch, source-mixed the mixed view).
ferrite --frames 700 --headless --test-ui --ui-mode studio \
        --open-window project-run --open-window source-profile=350 \
        --open-window source-after=600 --open-window source-break=stars.c:11 \
        --open-window 'source-if=v > 120' --config /tmp/none.toml \
        --screenshot /tmp/src.png path/to/c-project
```

The docks are tested without a window: the layout's operations (move,
reorder, remove, focus), its round trip through the settings file (unknown
tabs from a newer version dropped), a tab dragged by egui pointer events
from the left dock onto the right dock's strip and onto the empty bottom
edge, F-key toggles, Reset layout, play / studio switching (the library
goes back to play mode after loading), `ferrite <project>` opening the
studio, and the picture's rectangle inside the central area at 1280x900,
2560x1440 at 150 % and 3840x2160 at 120 % (letterboxed, centred, the same
pixels the Vulkan viewport and the window <-> framebuffer mapping use).
The New project form's name check (10 characters, suggestions) and a
128K project built from it, and the Controls tab's summaries, are tested
too.

The emulation-thread tests run the real machine: rewind steps back through
real states, quick save/load and SZX/Z80/SNA save → load → save are
byte-identical, RZX recording and playback (including a 25,470-frame
recording), cheats apply and revert, speed presets measure 200/400 %, fixed
and adaptive turbo (Max settles near 380x at 70 % of the frame budget),
conditional breakpoints, step out, five steps forward and back restoring the
exact CPU state, a watchpoint on FRAMES, the assembler example running from
BASIC and returning, run-ahead keeping the real timeline, GIF/WAV/MP4
recordings, the frame budget and access map, esxDOS booting from a card
made from a folder (its NMI browser lists the card), TR-DOS reading a disk
catalogue and booting it, Interface 1 with a Microdrive, a ZX Printer
printing `COPY`, two machines in a netplay session over localhost UDP
(same screens, state hash checks, no desyncs), and graphics studio pictures
in screen memory (standard on the 48K, ULAplus with its palette, Timex
hi-colour on the TC2048), each equal pixel for pixel to zx-gfx's render.
The library is tested offline: a cache holding real ZXDB records (the
zx-library fixtures) gives details, screens, settings and a download the
machine loads, with no network request; a denied title is refused. With
`--features llvm`: bench.tap at CPU speed Max is faster with the LLVM
engine, z80test (full) passes under it, and a Mandelbrot in BASIC runs
natively with the ROM's exact screen (both arithmetic modes), BREAK stops
a native loop, and LPRINT falls back to the ROM. The music studio's preview
thread plays the demo song into a ring a "sound card" drains (sound
heard, frames and AY registers follow); the tracker's entry and effect
digits round-trip. Game projects: the minimal template builds (tap and
tzx), errors in included files point at their file and line, the Game
Kit template builds, and Build & Run in the emulation thread followed by
an edit writes exactly the changed byte into the running program, which
shows it. Help > Play Glimmerwood on a 48K with fast loading off turns the
tape settings on, powers on the 128K and reaches the game's title page
(its tagline row of attributes) faster than real time. With `--features ai`: a send against a local mock of the API
(canned SSE) borrows the machine, runs a screenshot tool on it, streams
thinking, text and usage, gives the machine back running, and a file
write is asked for and, denied, not done. They
use the test files under `/root/thingy/spectrum` and
`/root/thingy/third_party` when present and skip those parts otherwise.
