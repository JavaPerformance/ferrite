# The U track: user interface and experience

Added by the user on 2026-12-07: "add all of that to U* and start U0".

U stages are about how Ferrite looks and feels, and the editors people
work in. Two related tracks:
* **S stages** build studio engines and tools. S1 (the performance view)
  and S2 (the hardware test tape and WAV export) are done.
* **K stages** build the Game Kit. The editors that ship with a K stage
  (animation editor in K3, room editor in K4, course editor in K10, ...)
  stay in that stage, but follow U0's style guide.

## Stages

| Stage | What | Size | Status |
|---|---|---|---|
| U0 | **UX audit and UI style guide** (done 2026-12-07: `docs/studio/UX.md`, 35 screenshots in `docs/studio/ux/`). Screenshots of every panel and dialog, headless. A newcomer's first five minutes: play a game, then get a sprite of your own moving. Consistency of terms, layout and shortcuts; discoverability; error messages; HiDPI; keyboard-only use; accessibility (contrast, colour blindness, text size). The Hardware menu (grouping, explanations, what detection turned on and why, per-game memory; `docs/HARDWARE.md`). Comparison with other Spectrum emulators and tools. Output: `docs/studio/UX.md`, with ranked fixes, the U1 fix list and a style guide for every editor to come | 1 | done |
| U1 | Polish pass: the Must items of UX.md §11 (U1-1 to U1-8, U1-13 to U1-15): keyboard focus, a shortcut registry with debugger keys, theme tokens and colour-blind-safe colours, a messages list, layout defaults, the embedded Kit and templates, AI proposals as diffs, sprite-to-editor link, headless UI scripting, the Hardware menu regrouped, settings that stay with their game | 2.8 | started 2026-12-07 |
| U1-17 | (added by the user, 2026-12-07) Mouse as joystick (relative or position style, routed to the game's joystick, pointer capture that works with the menus) and bindable mouse buttons (fire, any Spectrum key, or any command such as Rewind (hold)); the same binding model for gamepad buttons | 0.3 | in U1 |
| U1b | The Should items of UX.md §11 (U1-9 to U1-12, U1-16): assembler Save/Find/go to line, words and menus, discoverability, AccessKit and text size, the Hardware tab and per-game profiles | 1 | |
| U1.3 | (the user's idea, approved 2026-12-08: "ok schedule that") **Swap the screen and the Editor**: one key (Ctrl+`) and ⇄ buttons put the Editor in the centre and the screen at the top of the left dock as a live mini-view, and back exactly; studio only; keys follow clicks (below) | 0.2 | done 2026-12-08 (below) |
| U2 | Release experience: one "Release" button making the TAP, a turbo TZX, the WAV, a web page, a DivMMC folder, disk images for the +3 (`.dsk`) and Beta/TR-DOS (`.trd`), "copy to The Spectrum's USB stick" (with the device checks), and a printable 1980s-style cassette inlay | 1-2 | done 2026-12-08 (below): core 2026-12-07; web page, DivMMC folder, USB stick and inlay 2026-12-08. Disks for bank-block and low-loading games still to come |
| U3 | Onboarding: start page, "new game from template" for each genre pack, lessons inside the studio checked by zx-unit tests, "one line, three ways" (ROM BASIC, zxbc, zxc with their code and T-states) | 2-3 | done 2026-12-07 (below); more template languages to come |
| U4 | Display, from the research in `docs/studio/CRT.md` (§12, units D0-D8): GPU timing first, a multipass skeleton, GigaScreen flicker blending, presets (portable TV via RF, family TV, composite monitor, 128K/+2 on RGB SCART, aperture-grille monitor, aperture-grille TV "Trinitron style" (user, 2026-12-07), professional monitor, clean modern, upscaler scanlines), mask sized to the screen, beam and halation, PAL TV v2 (a real subcarrier, per-model dot crawl, cheaper than today), geometry and convergence, persistence; optionally, colour levels calibrated from a composite capture of the user's own Spectrum running the hardware test tape | 2-4 | research done |
| U4.1 | Display, 1.x (CRT.md units D9-D14): rolling-scan beam simulation and black frame insertion at 100-240 Hz, VRR-aware 50 Hz on 60/120/144 Hz screens, HDR on Wayland (opt-in), our own procedural bezels and reflections, the web port, user docs | 3-4 | |
| U5 | Graphics studio (below): a shared core, then pixel, clash, animation, map, isometric and vector editors, and whole objects from a prompt | 20-24 | U5.0 next after K3; U5.1, U5.2 and U5.3 done 2026-12-08 (below) |
| U6 | Music studio (below) | 11-14 | |
| U7.0 | (added by the user, 2026-12-07: "I can't open main.c because there are multiple demo assembler files open and we dont have a tabbed editor") **The Editor's basics**, a slice of U7 done in 1.0 part A: tabs, quick open, find in files, symbols, history, persistence, C colouring (below) | 0.5 | done 2026-12-07 |
| U7 | Code editor "as good as VS Code": a language server for asm, C and BASIC (T-states per line, contracts on hover, live contract errors, rename across languages) used by the studio and by VS Code, Zed and others, plus a DAP adapter on M5's engine (`docs/IDEAS.md`) | 6-8 | U7.1 (CodeView, the hooks for U7.3), U7.2 (several cursors, folding, the minimap, split views), U7.3a (the language service, `crates/zx-lang`) and U7.3b (the service in the Editor) done 2026-12-07, U7.4 (speed, signature help, quick fixes, word wrap, four views) done 2026-12-08 (below), U7.5 (the service over LSP for VS Code, Zed, Neovim, Helix and Emacs: `zx-lang-server`, `editors/vscode`, docs/studio/EDITORS.md) and U7.6 (the DAP adapter, `ferrite --dap`, docs/studio/DAP.md) done 2026-12-08 (below); left: a Zed extension with asm and BASIC grammars, and the set-ups tried in the real editors |

**Release 1.0** (accepted by the user, 2026-12-07; see `docs/ROADMAP.md`):
U0-U4, plus the U5 parts that the Kit stages up to K10 need (U5.0, U5.4,
U5.5, U5.6). The rest of U5, U6 and U7 arrive as 1.x updates.

## U1.3: swap the screen and the Editor (done 2026-12-08)

The user's idea: while editing, the **Editor in the centre** and the
**screen at the left**, swapped back and forth with one key and a button.

Done:
* **The key: Ctrl+`** (⌘` on macOS), `Command::SwapEditor` in
  `ui/keys.rs`. It is the physical key left of 1, so it is there on every
  layout (a German ^, a French ²); \` is no Spectrum key, so it acts
  whoever has the keys, also while the debugger has stopped the machine
  (Ctrl itself still reaches the game as SYMBOL SHIFT first, as with
  Ctrl+L). Listed in the Keys tab, the command palette ("View > Swap screen
  and Editor", with its key), View > Swap screen and Editor, UX.md §12.11
  and the README.
* **The buttons:** ⇄ in the Editor's tab strip (docked or centred), and ⇄
  in the top-right corner of the mini-view, shown on hover.
* **Swapped:** the Editor fills the centre; the screen is a live view at
  the top of the left dock, the dock's tabs (Project, Library) below it.
  The GPU draws the picture there (`Ui::central` is the band), so it has
  the user's display filter and border; its height is the largest scale
  that fits the dock's width with the right aspect (whole multiples once
  at 1x with integer scaling). Its context menu: Swap back, "Widen the
  dock to 1x / 2x" (disabled when the window is too narrow), and the pause
  setting. A folded or empty left dock opens for it; swapped, the left
  dock may take 45 % of the window (32 % otherwise).
* **Exactly back:** the Editor never leaves its dock's tab list: each
  frame it is lifted out before the docks are drawn and put back after
  (`ui/swap.rs`), so its place, every dock's tabs, order, active tab and
  fold come back as they were; the left dock's size (changed by "Widen" or
  a drag) is kept in `[ui.layout.swap]` and put back. A closed Editor opens
  in its home dock for the swap and goes back there.
* **Studio only:** play mode and full screen show the screen in the
  centre; back in the studio, swapped again. Ctrl+` in play mode goes to
  the studio, swapped. The swap is saved with the layout and survives a
  restart; Reset layout ends it.
* **Keys:** after the swap the Editor has them, and typing never reaches
  the Spectrum (the game keeps running). A click on the mini-view gives the
  game the keys: a 2-pt accent outline (`theme::ACCENT_TEXT`, with a dark
  line inside it for light borders) and, for two seconds, "⌨ The game has
  the keys (Esc: the Editor)". Esc or a click in the Editor gives them
  back (the outline moves to the Editor); swapped, Esc never reaches the
  game. Swapping back gives the keys to whoever had them before.
* **Settings > Studio > "Pause the game while the Editor has the keys"**
  (`studio.pause_while_editing`, off by default; also in the mini-view's
  menu): the game pauses while the Editor has the keys and runs again when
  the mini-view gets them or the swap ends (a pause of the user's own is
  left alone).
* **The debugger:** while swapped, each stop with a source line (a
  breakpoint, a step) opens that line in the centred Editor, once per
  stop. Build & Run and live reload run in the mini-view; the swap and the
  keys stay where they are.
* Other panels (debugger, memory, sound) stay where they are.

Code: `ui/swap.rs` (new), small hooks in `ui/mod.rs` (`draw`: four calls,
the View menu item, the icon list), `ui/dock.rs` (the band at the top of
the left dock, `LayoutCfg::visible` for the centred Editor), `ui/focus.rs`
(Esc while swapped), `ui/keys.rs`, `config.rs` (`LayoutCfg::swap`,
`StudioCfg::pause_while_editing`), `ui/assembler.rs` (the ⇄ button,
`focus_text`), `ui/palette.rs`, `ui/settings.rs`.

Tests (`cargo test --bins`): `ui::swap::tests` (the round trip restores the
layout exactly, also with folded docks and the Editor active or not; a
closed Editor; a config save and load; play mode unaffected; keys to the
Editor until the mini-view is clicked, Esc back; the pause setting; the
buttons and the View menu; a debugger stop opens in the centred Editor;
the icon and the note in the fonts; the band's aspect),
`ui::keys::tests::swap_key` (and `no_conflicts`, `names_round_trip`).

Screenshots (`docs/studio/ux/u13/`, made by `ux/u13/scripts/run-u13.sh`:
headless, isolated, a layout like the user's in `scripts/layout.toml`,
Glimmerwood running), at 1920x1080 and 1366x768 (`-1366`):
[u13/u13-01-before], [u13/u13-02-swapped],
[u13/u13-03-game-has-the-keys] (and the `-crop` of the left dock),
[u13/u13-04-mini-view-menu], [u13/u13-05-play-mode],
[u13/u13-06-swapped-back].

Left: the game's mouse (Kempston mouse, light gun, mouse joystick) is not
taken from the mini-view (clicks there give the keys); the swap is the
left dock only (no choice of dock).

## U2: the Release button (progress, 2026-12-07 and 2026-12-08)

Done:
* **📦 Release** in the Project tab, Project > Release in the command
  palette, and `ferrite --release DIR` (exit 0 every check passed, 1 a
  check failed, 2 no release). Code: `crates/ferrite/src/release.rs`, the
  panel `ui/release.rs` (a worker thread; its steps, then the folder, the
  files and each check with ✔ or ✖; a toast).
* The files, in `DIR/release/<date>` (`-2`, `-3`, ... the same day):
  `.tap`; `.tzx` (turbo as the manifest says, archive info, the hardware
  block); `.wav` (the `.tap` as audio, the manifest's `wav_rate` and
  `wav_bits`); `.dsk` for the +3 (+3DOS, booted by the menu's Loader:
  file `DISK`); `.trd` for TR-DOS (file `boot`); `README.txt` (machines,
  what it uses, controls, files, how to load, the checks).
* **The checks:** every file loaded into a fresh machine as a player would,
  passing when the program reaches its entry point and then keeps running
  for 3 s (no reset, no DI+HALT): the tape on every machine of `models`,
  the TZX on the target and on `best`, the WAV on the target (the audio
  decoded as from a cassette), the `.dsk` on the +3 through its menu, the
  `.trd` on the Pentagon through TR-DOS when the user has chosen a TR-DOS
  ROM (otherwise its catalogue). Swarm, Glimmerwood and Dodge release with
  every check passed (Glimmerwood's WAV loads in 3:52 of emulated time; the
  whole release takes 2 s).
* **`[hardware]`** in `ferrite-game.toml` (zx-pack `manifest.rs`): `ay`,
  `turbosound`, `ulaplus`, `mouse`, `joystick` (a name or a list; the first
  is what gamepads act as). The TZX hardware block gets the AY (sound 0,
  uses), the joysticks (type 4: the first "uses", the others "runs with")
  and the Kempston mouse (mice 1); TZX 1.20 has no entry for TurboSound or
  ULAplus, so the README names them. Tests: `zx-pack/tests/hardware.rs`
  `hardware_section`.
* Tests: `release::tests` (the +3DOS header, the disk layout read back by
  the +3, a Minimal project released with every check, a program that
  stops or resets fails, TR-DOS booting, `[hardware]` in the README and the
  TZX), `ui::release::tests::release_button`; screenshot
  `docs/studio/ux/u2/u2-release.png` (script `ux/u2/scripts/u2-release.txt`).

### U2 extras (2026-12-08)

Each one a checkbox under the button ("Release also makes: Web page,
DivMMC folder, Cassette inlay, Then copy to the USB stick"), kept in the
settings (`[release]` in ferrite.toml: `web`, `divmmc`, `inlay`,
`usb_after`); `ferrite --release DIR` follows them, or
`--release-outputs web,divmmc,inlay|none`. Code in
`crates/ferrite/src/release/`. The manifest has a new key,
`description` (a line or two for the page and the inlay; zx-pack).

* **The web page** (`release/web.rs`): `web/index.html`, `picture.png`
  and `files/` (the TAP, TZX, WAV, disks and the inlay PDF). It shows the
  title, author, the picture (the loading screen, or else the screen 3 s
  after the game starts from its tape), the description (or a line from
  the machines), the controls, the machines and what the game uses,
  download links and how to load (emulators, 48K, 128K, +3 disk, TR-DOS,
  DivMMC, The Spectrum). Plain HTML and CSS in the Spectrum's colours,
  system fonts only, no script; alt text, a skip link, visible focus,
  headings and table headers, contrast at least 4.5:1 (light grey on
  black, cyan links, black on grey headings). The hook for the web port
  (U4.1): `<section id="play" data-ferrite-play data-tape=... data-model=...>`.
  It works from `file://` and Ferrite never puts it online.
  **Check:** every `href`/`src`/`data-tape` is a file of the folder (or a
  `#part` of the page), and there is no `http:`, `https:`, `//`, `url(`,
  `@import`, `<script>`, `<link>` or `<iframe>`.
* **The DivMMC folder** (`release/divmmc.rs`): `divmmc/NAME/NAME.TAP`
  (upper-case 8.3, NAME from the output name: `GLIMMERW`). Only the TAP:
  esxDOS 0.8's tape emulator reads TAP files and a turbo TZX cannot load
  through its ROM traps. **Check:** with the user's esxDOS (the DivMMC
  firmware chosen in the settings, with SYS/ and BIN/ beside it, as the
  esxDOS download has them; never bundled) a 64 MB card is made of esxDOS's
  files and the folder, a 48K with a DivMMC boots it, `.tapein
  NAME/NAME.TAP` and `LOAD ""` are typed as a player would, and the
  program must start and keep running. Without esxDOS: the names, the TAP
  as released, and it loads as a tape.
* **Copy to The Spectrum's USB stick** (`release/usb.rs`): a button after
  a release (and the "Then copy" checkbox opens it by itself). The drives:
  removable mounted filesystems from `/proc/mounts` and
  `/sys/block/*/removable` (or a USB device path), the label and the FAT
  version from udev's records (`/run/udev/data`), the free space from
  `df`; nothing is read from the drive. Refused: not FAT32 (exFAT, NTFS,
  FAT16, or a FAT version not known), not enough free space, names that
  are not upper-case 8.3. A drive is preselected only when it is the only
  usable one. **Confirmation:** a dialog names the drive (label, size,
  filesystem, free space, mount point, model and device) and every file
  (`GLIMMERW.TAP`, `GLIMMERW.TZX` at the top level, and "replaces the
  file there" when one exists); nothing is written before **Copy 2
  files**. Each file is written under a temporary name, flushed, renamed
  and read back. CLI: `ferrite --usb` lists the drives;
  `ferrite --release DIR --usb MOUNT` says what it would write and exits 3;
  with `--yes` it copies. `FERRITE_USB_STANDIN=DIR` adds a folder standing
  in for a stick (never under /media, /mnt or /run/media); the tests only
  ever write to such a folder (an assertion in `usb::write` under test).
  What we know of The Spectrum's rules locally is only "TAP/TZX from USB"
  (HWTEST.md), so the names are kept conservative.
* **The cassette inlay** (`release/inlay.rs`): a standard J-card, 4 in
  (101.6 mm) tall: back flap 15.875 mm, spine 12.7 mm, front 63.5 mm
  (92.075 mm across), the front upright as Spectrum inlays are; with
  corner cut marks and dashed fold marks outside it, on an A4 page. A
  second card is the inside (controls, loading, machines and what it
  uses) in mirror order, to glue back to back. Our own budget style: a
  yellow title band, a cyan and magenta checked strip, the picture in a
  white frame, the blurb, the author, a red machines band, a yellow spine
  with the title reading upwards and the machines in a black block; all
  text in the Spectrum's ROM font (from the 48K ROM the emulator carries).
  As SVG (millimetres, glyphs as symbols, the picture embedded, a title
  and description for screen readers), a 300 dpi PNG (2480 x 3508, with
  its resolution) and a PDF (A4, the PNG at actual size; written by hand
  with miniz_oxide's zlib, no new crates). The SVG renders the same in
  rsvg-convert and the PDF in pdftoppm. **Check:** the PNG read back at
  2480 x 3508.
* **Results:** Swarm, Glimmerwood and Dodge release with every check
  passed (10, 10 and 9 checks; the DivMMC folder of each booted through
  esxDOS 0.8.9 from `third_party`; the TR-DOS disks booted with the
  TR-DOS ROM), from copies in a scratch folder.
* **Tests:** `release::web::tests::web_page_is_self_contained` (links
  resolve, nothing from elsewhere, escaping, the hook; a missing file and
  an `https:` link are caught), `release::divmmc::tests::divmmc_names`,
  `release::tests::divmmc_folder_loads_through_esxdos` (structural, then
  esxDOS when `third_party` has it; a tape that never starts fails),
  `release::usb::tests::usb_device_filter` (a `/proc/mounts` sample:
  the system's EFI FAT partition left out, exFAT and FAT16 refused, a USB
  drive that calls itself fixed kept), `release::usb::tests::usb_copy_needs_confirmation`
  (a temporary folder: nothing written without the confirmation, then the
  files; a full drive, a long name, a folder path and exFAT refused),
  `release::usb::tests::mount_escapes`, `release::inlay::tests::inlay_geometry`
  (panel sizes and positions, the SVG's millimetres and named panels, the
  PNG's size, resolution and pixels at the card's edges, the PDF's page)
  and `wrapping`; `ui::release::tests::release_button` now also clicks
  through the USB dialog with a stand-in folder (nothing written before
  Copy, then two 8.3 files).
* **Screenshots** (`docs/studio/ux/u2/`, scripts in `scripts/`):
  `u2-release.png` (the panel with the checkboxes and the 11 files),
  `u2-usb-choose.png` and `u2-usb-confirm.png` (`u2-usb.txt`, with
  `FERRITE_USB_STANDIN`; the script never presses Copy), `u2-web.png`
  (Glimmerwood's page in headless Chrome, run with no network:
  `unshare -n google-chrome-stable --headless ...`), `u2-inlay.png`
  (Glimmerwood's inlay PNG).

* **Disks for more games** (the "not yet" of 2026-12-07):
  * *Programs that load below $6000* (where the loaders' BASIC runs): the
    runs below $6000 are loaded last, into the bottom of the screen's
    pixels (a file ending at $57FF), and a stub (DI, an LDIR per run, the
    stack where the tape's CLEAR puts it, EI, JP entry) moves them into
    place and starts the game; the loader's CLEAR is $5FFF meanwhile.
    Down to $5B00 (below that the runs would overlap the screen: tape
    only). For a moment the bottom third of the screen shows the bytes.
  * *128K bank blocks* on both disks: each block is a file loaded at
    $6000 (CLEAR $5FFF first) with a stub in front that pages its bank in
    at $C000, copies the data and pages back; then the program's own
    CLEAR. On the TR-DOS disk the stub uses the 48K ROM's paging ($10 +
    bank; TR-DOS runs under the 48K ROM, and BANKM is not kept there). On
    the +3 disk the stub pages as BANKM ($5B5C) says, and a first stub
    calls +3DOS's DOS SET 1346 (ROM 2 and RAM 7 paged in) to give its
    cache and RAM disk no buffers: they live in banks 1, 3, 4 and 6 and
    overwrote a block with the next file loaded (found in a test). Bank 0
    blocks are main memory. A bank 7 block gets no +3 disk (bank 7 holds
    +3DOS's workspace while the loader runs): the README and the panel say
    why, and the TR-DOS disk has it. *Rooms* (a bank 1 block) now releases
    with both disks, each booted in the check (before: tape only).
  * Tests: `release::tests::hardware_and_low_programs` (a program at
    $5E00: both disks start it, every byte in place and SP as the tape
    leaves it; one at $5A00: tape only) and
    `release::tests::bank_blocks_on_disks` (blocks in banks 1 and 6 found
    in their banks after the +3 disk and the TR-DOS disk load, and the
    program runs; a bank 7 block: the TR-DOS disk has it, no +3 disk).

Not yet:
* A bank 7 block on the +3 disk (it would have to be loaded after the
  last disk access, from a buffer the game does not use).
* The USB drive list on macOS and Windows (Linux only for now).
* The web page plays the game once the web port (U4.1) fills `#play`.

## U3: onboarding (progress, 2026-12-07)

A beginner goes from the first launch to their own game running in a few
clicks; nothing new is in an expert's way (the start page goes with any
key, never covers a game given on the command line, and "Show at start"
turns it off).

Done:
* **Start page** (`ui/start.rs`): *Play* (a file, the library, the demo,
  recent files), *Make* (a game from each template, New project…, Open
  project…, the AI designer, the studios), *Learn* (the next lesson, "one
  line, three ways"), What's new, the machine in one line (the status
  bar's chip; a click opens Hardware) and **Show at start**
  (`ui.start_page`, always shown the first time: no settings file yet).
  Help > Start screen shows it any time.
* **Templates** (`src/templates.rs`, data in `crates/ferrite/templates/`,
  embedded by build.rs): a template is a folder with `template.toml`
  (title, summary, order, kit, `[assets]`, `[notes]`), `common/` and one
  folder per language. Adding one (the K11-K17 genre packs) is adding
  files: no code. `[assets]` makes `gen/` when the project is made: the
  Kit font and tiles, `.art` sprites, `.anim` (Sprites 2), XOR objects,
  note tables, a `.zxa` map (its export and bank images).
  | Template | Languages | 48K | 128K |
  |---|---|---|---|
  | Empty game (Kit set-up, frame loop, a sprite) | asm, C, BASIC | runs | runs |
  | Arcade shooter (Swarm's structure: actors on paths, Sprites 2, collide, particles, frame) | asm, C, BASIC | runs | runs |
  | Flick-screen platformer (K4's Rooms: maps, rooms, platform physics, a bank) | C, BASIC | runs (12 rooms) | runs (24 rooms) |
  | Gauges and HUD (maths, pixel, scheduler tasks) | asm, C, BASIC | runs | runs |
  | BASIC program without the Kit (PRINT AT, UDGs, INKEY$, BEEP) | BASIC | runs | runs |
  The New project form lists them (START FROM) with a language each; the
  start page's buttons open it with one chosen.
  Test: `templates::tests::every_template_builds_and_runs` (each template
  and language made, built, loaded from its tape and run 3 s as a player
  would on the 48K and the 128K, then something on the screen).
  `templates::tests::every_template_plays` (2026-12-08): each template
  and language played on both machines with scripted keys (PLAYS: the
  same keys for every language), then still running (never at 0, no
  HALT with DI, the main loop going round in the last second) and the
  expected text on the screen; it prints the size and speed table
  (`-- --nocapture`). `play_dir` (ignored) plays a project folder while
  working on a template. The asm versions use `[kit]` for the options
  and layout (build/kit.asm) and include the modules themselves. Every
  language plays the same game; the BASIC platformer's front-end record
  is in its cold.asm (BASIC cannot give a string's address in a record
  initialiser), as Skerry's BASIC does. The New project form shows the
  chosen language's note under the summary. Screenshot:
  `docs/studio/ux/u3/u3-13-new-project-languages.png`.
* **Lessons** (`src/lessons.rs`, data in `crates/ferrite/lessons/`, the
  Learn tab `ui/learn.rs`): 11 lessons, each `lesson.md` (front matter +
  the text), `start/`, `answer/` and `check.toml` (zx-unit `[[test]]`s,
  `[[run]]`s: the program run with keys or a joystick held and the
  screen text, pixels, colours, memory, beeper or AY looked at,
  `[[manifest]]` and `[[release]]`), each check with a hint in plain
  words. 1 PRINT and PLOT, 2 a moving sprite, 3 keyboard and joystick, 4
  collisions, 5 the beeper, 6 the AY (128K), 7 colour cells and clash, 8
  double buffering on the 128K (Kit), 9 profiling a frame (Tools >
  Performance, Tools > Profiler; `max_cost`), 10 a breakpoint and step
  back (a UByte score that wraps), 11 releasing (title, author, the
  Release button). *Start lesson* makes the project in
  `~/ferrite-games/lessons/<id>` and opens the file; *Check* runs in the
  background and says "Done!" or what is wrong; *Show the answer*; the
  lessons done are kept (`ui.lessons_done`).
  Test: `lessons::tests::every_lesson_checks_its_answer` (every check
  passes on the answer and fails, with words, on the starting code).
* **One line, three ways** (`src/three_ways.rs`, tab `ui/three_ways.rs`,
  Help > One line, three ways): a line as the 48K ROM runs it (the line
  as stored), as zxbc compiles it (only when `target/zxbc-venv` or
  `$ZXBC` has it; said so otherwise) and as zxc compiles it (its
  listing with T-states per instruction), each measured between two
  marker POKEs on the emulated 48K after one untimed run. Four examples
  and any line typed. `FOR i = 1 TO 100: LET s = s + i: NEXT i`: ROM
  2,712,732 T, zxbc 12,970 T, zxc 5,702 T. Tests: `three_ways::tests`.
* **Settings** (F15; `ui/settings.rs`, File > Settings, the palette): 45
  settings from every menu in one tab, grouped (Machine, Video, Audio,
  Tape, Controls, Speed, Studio), each explained, searched by name,
  explanation or other words, ↺ back to the default, and its source when
  a game, the library or detection set it. The machine's add-ons and the
  controls link to the Hardware and Controls tabs instead of a second
  editor. Test: `ui::settings::tests`.
* Headless: `--open-window learn[:ID]`, `three-ways[:N]`,
  `settings[:WORDS]`; the headless runner now does ProjectCreate,
  ProjectOpenPath, AsmOpenAt and ShowTab for scripts.
* UI scripts and screenshots: `docs/studio/ux/u3/` (scripts and
  `run-u3.sh` in `scripts/`): first launch → start page → a template →
  Create → Build & Run; lesson 1 started, checked (what is missing),
  typed, saved, checked (Done!); one line three ways; settings searched.

To come: the platformer in asm; screenshots at 200 % and in a narrow
dock.

## U7.0: the Editor's basics (done 2026-12-07, release 1.0 part A)

The user could not open `main.c` from the project tree: the assembler
window held one document and refused to switch while it had unsaved
changes ("The assembler has unsaved changes in the current text: save
them first"), an untitled buffer (a graphics insert) blocked every file,
and New threw text away. Code: `crates/ferrite/src/ui/assembler.rs` (the
window, still `TabId::Assembler` inside, so old layouts and settings keep
working) and `ui/assembler/nav.rs` (quick open, find in files, symbols).

Done:
* **Tabs**, one per document (a file or "Untitled N"), each with its own
  text, path, saved text, cursor, scroll, find bar, gutter and undo.
  **Opening never fails** for other tabs' changes: a new tab, or the tab
  that has the file comes to the front (the same file by another path
  too). That covers the Files tree, build errors, test failures, the
  debugger's gutter, lessons, AI proposals (into the file's tab when it
  has no changes of its own, else beside it; Save then asks where,
  offering the file) and graphics or music inserts (into the asm tab in
  front, else a new tab). Tabs show ● while changed, ✖ closes, a middle
  click closes; right click: Close, Close others, Close saved, Copy path,
  Reveal in project. **Closing a changed tab asks** Save / Don't save /
  Cancel (Close others asks for each, Cancel stops). **New** opens an
  untitled tab and never discards; the example is "New from the example"
  in the ⌄ list. Tabs wrap onto more rows in a narrow pane; ⌄ lists them
  all. Same names get their folder ("main.c — sub").
* **The window is "Editor"** (asm, C, BASIC). The toolbar follows the
  language: Assemble / To memory / Run / Save .tap / Listing for asm (and
  BASIC outside a project); Build and Build & Run for a project's files;
  in a narrow pane the file buttons fold into ☰ File. A small status
  line: language, path, line and column.
* **Navigation:** Ctrl+P quick open (the project's text files, then recent
  files, fuzzy; "(open)" and "(recent)" marked), Ctrl+Tab /
  Ctrl+Shift+Tab most-recently-used switching (hold Ctrl), Ctrl+W close,
  Ctrl+N new, Ctrl+Shift+F find in files (the project's text files, with
  the open tabs' unsaved text; a result opens at its line with the match
  selected), Ctrl+Shift+O go to symbol (asm labels, locals as
  `parent.local`, EQU constants; C functions, structs, `#define`s; BASIC
  labels, SUB / FUNCTION and the lines a GO TO / GO SUB goes to), Alt+Left
  / Alt+Right back and forward through the cursor history. All in the key
  registry (`ui/keys.rs`, Tools section: only while a tool has the keys,
  so Ctrl stays SYMBOL SHIFT for the Spectrum; also while the debugger
  has stopped; no debugger key taken) and so in the command palette and
  the Keys tab. The focus filter takes them out of egui's input so egui's
  own Ctrl+W (delete a word), Ctrl+Tab (type a tab) and Alt+Left (word
  left) don't also act.
* **The Files tree** shows open files in the accent colour, ● with
  unsaved changes. **Save all** in the File menu, the toolbar and the
  palette. **Before a build** (any: the Project tab's buttons, Ctrl+B /
  Ctrl+R, the Editor's) the Editor's changed project files are asked
  about (Save and build / Build without saving / Cancel) or, with
  "Always save before building" (the question's checkbox, Settings >
  Studio), saved.
* **Persistence:** the tabs, the one in front, cursors, recent files and
  unsaved text (autosave files `editor/tab-N.txt` in Ferrite's data
  folder, the existing `assembler.asm` mechanism made per tab) come back
  after a restart; the user's files are only written by Save. Settings
  from before tabs (`asm_file` + `assembler.asm`) open as one tab.
* **Colouring:** C added (keywords, types, strings and characters,
  numbers, both comments, preprocessor lines, calls); BASIC and asm as
  before; other text plain.
* Symbols the proportional font lacks (● ⌄ ▾ ▼) now come from the
  monospace font (`ui::style`) instead of tofu boxes.

Tests: `ui::assembler::tests` (opening is never refused with changed
tabs, the close question, New never discards, MRU order and history,
persistence round trip, save before building, the pane at 320, 560 and
1200 px without overlap or overflow, C colouring, the earlier find /
go-to-line / BASIC / proposal tests), `ui::assembler::nav::tests` (quick
open matching, find in files, asm / C / BASIC symbols),
`ui::keys::tests::editor_keys`, `ui::palette::tests::fuzzy_order`.
Screenshots: `docs/studio/ux/editor/` (scripts and `run-editor.sh` in
`scripts/`): several tabs with one changed, the close question, Ctrl+P,
find in files, go to symbol, C in colour, in a 260 px pane (`-narrow`), a
420 px pane (`-1920`) and a 1070 px pane (`-wide-`).

Left for U7 (part B): the language server (hover, completion, live
errors, T-states per line, rename), split views and drag-to-reorder tabs,
a periodic autosave (today: at quit), find and replace (also across
files), multiple cursors, folding, the minimap, syntax colours as theme
tokens (the editor's own constants today), horizontal scrolling of long
lines (clipped today).

### U7.1-U7.3: the full editor (user, 2026-12-07 20:40: "pause the game work and continue with M9 and the editor all the way up to the language server")

These stages are brought forward from part B into the 1.0 path. Three stages:

* **U7.1: the editor's own widget.**
  * **Why:** egui's `TextEdit` cannot do multiple cursors, folding, a minimap, inline diagnostics or per-line gutter columns, so the widget becomes `CodeView`: a line buffer, its own cursors and selections, virtualised drawing, and horizontal scrolling.
  * **Also in this stage:**
    * undo grouping;
    * the clipboard and IME;
    * find and replace (in the file and across files, with a preview);
    * periodic autosave;
    * drag to reorder tabs;
    * syntax colours as theme tokens.
  * **Hooks for U7.3:** decorations (styled spans), gutter columns, popups at a position, and hover and completion callbacks.
  * **Kept:** every U7.0 behaviour and test.
* **U7.2: on the new widget.** Multiple cursors (Alt+click, Ctrl+D), folding (asm `;region`, C braces, BASIC SUB/FUNCTION), the minimap, and split views (the same file or another, side by side).
* **U7.3: the language service.**
  * **Where:** a crate `zx-lang` with no UI, for asm, C and BASIC, built on the real assembler and compilers.
  * **What it gives:**
    * symbols with definitions and references;
    * hover: type or value, the `;@` contract for Kit routines, doc comments, T-states;
    * context-aware completion: locals, globals, the Kit API, keywords, mnemonics and registers;
    * live errors and warnings, run in the background and debounced;
    * cycle counts per line: asm from the Z80 timing table, with taken and not-taken; C and BASIC from the compiled build's line map;
    * project-wide rename with a conflict check and a preview.
  * **Then wired into the editor:** squiggles, hover popups, the completion list, a T-states gutter column, F12 go to definition, Shift+F12 references, F2 rename.

#### U7.1: CodeView (done 2026-12-07)

`crates/ferrite/src/ui/code/` (`mod.rs`: the widget and the hooks, the
module doc being the API reference; `buffer.rs`: lines, cursors, undo;
`find.rs`: the matcher). It replaces `TextEdit` in the Editor. Done:
* **The widget:** a line buffer, selections built for several cursors
  (one shown for now), grouped undo per tab (typing and deleting merge
  within 1 s, a newline or a caret jump starts a new step, Replace all is
  one step). Keys: arrows, Ctrl+arrows by word, smart Home/End,
  Ctrl+Home/End, PgUp/PgDn, Shift to select, Tab/Shift+Tab indent and
  outdent, Ctrl+A, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z, Enter keeps the
  indentation. Mouse: click, drag (scrolls at the edges), double click a
  word, triple click a line, Shift+click, the wheel (Shift: sideways), the
  scroll bars, a context menu. The clipboard and the IME (preedit drawn
  underlined, commit) come through egui events.
* **Virtualised drawing:** only the lines on screen are laid out. With
  20,000 lines in a 900x700 view (dev profile) scrolling takes 0.54 ms a
  frame with at most 49 lines laid out. Asm and plain text are coloured a
  line at a time, on screen only: 3.2 ms for the first frame and 0.23 ms
  a key while typing. C and BASIC carry state from line to line, so their
  whole text is coloured again after each change: 24 ms for the first
  frame and 18 ms a key. Long lines scroll sideways, with a horizontal
  bar. Colours are theme tokens (`SYN_*`, `CODE_*`, `BREAKPOINT*`), all
  checked for contrast on the code background and on the current line.
* **Gutter as in U7.0:** line numbers, breakpoints (click), the PC line,
  and build errors (a ✖ with the message as a tooltip).
* **Find and replace in the file** (Ctrl+F, Ctrl+H, new command
  `Replace`): match case, whole word, regex (`regex-lite`, already in the
  lock file; `$1` and `${name}` in the replacement; a bad pattern shows
  ✖ and its reason), Replace (also Enter) and All.
* **Across files** (Ctrl+Shift+F, then "Replace"): a preview of every
  change (old text struck out, new text underlined), a tick per file and
  per change, "Replace N" writing through the tabs (unsaved, files opened
  as tabs as needed), "↩ Undo" restoring every touched tab.
* **Autosave** every 30 s while there are changes, and at quit, to U7.0's
  session/autosave files (`autosave_due`, `save_editor_session` in
  `app.rs`). The user's files are only written by Save.
* **Tabs** reorder by dragging (an insertion bar is drawn); the order is
  kept in the session.
* **Hooks for U7.3** (`CodeProvider`, below), with `DemoProvider` as the
  test provider (`FERRITE_EDITOR_DEMO=1` puts it into the Editor).
* **Accessibility:** an AccessKit node with role `MultilineTextInput`,
  label "Editor: NAME", value = the current line, and as description the
  line, the column, the line count and the selected text.
* **Tests** (336 in the crate pass, 4 ignored as before): `ui::code::tests` (buffer
  round trip, multiple cursors, word and line selection, undo grouping,
  IME commit, the clipboard, find and replace incl. regex, hooks and the
  demo provider, hover reaching the provider, the 20,000-line scroll and
  typing timings, long lines scrolling sideways, decorations drawn and
  the AccessKit node). In `ui::assembler::tests`: replace in the file
  (Replace all is one undo step), the across-files preview with its ticks
  and undo, autosave timing, tab reorder persistence, and typing and undo
  per tab. `responsive_tabs` now also covers the replace bars and a
  600-character line, at 320, 560 and 1200 px. Every U7.0 test still
  passes, including `nav`, `keys::tests::editor_keys` and `palette`.
* **Screenshots:** `docs/studio/ux/editor/u71-*-{1920,narrow,wide}.png`
  (`scripts/run-u71.sh`, scripts `u71-tour.txt` and `u71-wide.txt`). They
  show long lines scrolled, find and replace, Replace all, the across-files
  preview, reordered tabs, the completion popup, and the decorations with
  the hover popup.

Left:
* U7.2 (multiple cursors in the UI: Alt+click and Ctrl+D; folding; the
  minimap; split views). The buffer, the edits and undo already take
  several cursors. (Done: U7.2 below.)
* Incremental colouring for C and BASIC (18 ms a key at 20,000 lines in
  the dev build).
* AccessKit text runs and selection ranges: a screen reader gets the
  current line and the selection, but cannot walk the text by character.
  The windowed app builds egui-winit without its `accesskit` feature, so
  the node reaches only the tests and the headless tree.
* The IME candidate window is placed through `IMEOutput`, but it has not
  been tried with a real IME.
* Word-wrap mode and bidirectional text (a line is one row; columns are
  byte offsets, drawn by glyph).

**Hooks API for U7.3b** (`ui::code`; positions are `Pos { line, col }`,
0-based, `col` a byte offset in the line; `doc` is the tab's id, stable
while it is open):
* `CodeView::new(id, &mut CodeState).provider(&mut dyn CodeProvider, doc)`.
* `decorations(doc, buf, lines, out)`: `Decoration { start, end, style:
  Squiggle | Underline | Background, color, tooltip }`, asked for the
  lines on screen each frame. A tooltip shows on hover, and in the hover
  popup above the hover text.
* `gutter_columns(doc) -> Vec<GutterColumn { name, chars }>` and
  `gutter_cell(doc, buf, column, line) -> Option<GutterCell { text, color,
  tooltip }>`: columns left of the line numbers (the T-states column).
* `event(doc, buf, &CodeEvent) -> Option<Popup>` with `Hovered(pos)` (the
  pointer resting 0.5 s), `CursorMoved(pos)`, `Changed(Vec<Edit>)` (the
  edits in the order applied, undo and redo included, each with `start`,
  `old_end`, `new_end`, `old_text`, `new_text`), and
  `CompletionRequested(pos)` (Ctrl+Space, and again on each letter,
  digit or Backspace while the list is up; any other character closes
  it). The answer is `Popup { kind: Hover | Completion,
  at, text, items: Vec<PopupItem { label, detail, insert }>, selected,
  from }`. While a completion list is up it takes Up, Down, Enter, Tab
  (insert, replacing `from..caret`) and Esc.
* The widget also returns its events in `CodeOutput::events`, for a host
  that talks to the service over a channel instead of implementing the
  trait on the UI thread.

#### U7.2: several cursors, folding, the minimap, split views (done 2026-12-07)

In `crates/ferrite/src/ui/code/` (`mod.rs`, whose module doc has a U7.2
section; `fold.rs`: the regions and the folds) and, for the split, the
Editor (`ui/assembler.rs`). Done:
* **Several cursors:** Alt+click adds a caret (on a caret: removes it),
  Alt+Shift+drag a column box (short lines: to their end), Ctrl+D the word
  at the caret, then each next match (whole words when it started from a
  word; wraps; never one twice), Ctrl+Shift+L every match, Alt+Shift+Up /
  Down a caret on the line above / below, Esc one caret. Typing,
  Backspace, Delete, Enter, Tab / Shift+Tab, cut, copy (a line a
  selection) and paste (a line a caret when the counts match) act at every
  caret, each one undo step; every caret and selection is drawn, and the
  minimap marks them.
* **Folding:** asm `;region` / `;endregion` and a global label's block (to
  its last line of code before the next global label: the comments above
  a label are its own); C braces over lines, block comments and `#if` …
  `#endif`; BASIC `SUB` / `FUNCTION`, a block `IF … THEN`, `FOR` … `NEXT`,
  `DO` … `LOOP`, `WHILE` … `WEND` (one-line forms and strings don't
  count). ▾ / ▸ right of the line numbers (click), Ctrl+Shift+[ / ],
  Ctrl+Shift+- fold all, Ctrl+Shift+= unfold all (also in the right-click
  menu), and "… 12 lines" after a folded line (red with an error inside;
  a click past it opens it). Up / Down / Left / Right go over a fold.
  Folds are anchored to lines and move with edits; an edit inside one, a
  caret moved into one (a find match, a jump, undo, Ctrl+D) and a new
  debugger stop inside one open it; a one-line edit on its own line keeps
  it. They are kept per tab in the session (`EditorTabCfg::folds`).
  The regions are recomputed once typing pauses (0.35 s; the old ones
  move with the edits meanwhile), so typing in a long file stays fast.
* **Through folds,** the view draws rows: line numbers, breakpoints, the
  PC line, build errors, the provider's gutter cells and decorations are
  on their lines' rows. The hook API is unchanged and in buffer positions
  (additions only: `CodeView::folding`, `CodeView::minimap`, `KEYS`,
  `ViewState`); `decorations` is asked once per run of lines on screen,
  `gutter_cell` only for lines shown.
* **Minimap:** a 76 px strip on the right: token colours (1 px a
  character, 3 px a row), the box of the lines on screen, a click or drag
  to scroll (a short text: the row clicked to the middle; a long one: by
  its place in the text), marks at its right edge for errors,
  breakpoints, find matches and carets. Off in a view narrower than
  500 px; the setting is the ⌄ list's "Minimap" (kept in the session).
* **Split views:** Ctrl+\ (new command `SplitEditor`, the ⌄ list's "Split
  the editor") shows the tab in front twice: one text and undo, each view
  its own cursors, scroll and folds (`ViewState`, swapped in to draw; each
  follows the other's edits). A click in a view brings its tab to the
  front (the toolbar and keys act on it); a tab clicked in the strip goes
  to the side in front; a tab dragged onto a side shows there (onto the
  far half of one view: a split). Each side's header: its tab's name, ✖
  closes that side, ↔ / ↕ side by side or top and bottom; a pane under
  640 px stacks them. Kept in the session (`EditorCfg::split`: the other
  tab, the layout, its own cursor and folds).
* **Keys tab:** Ctrl+\ in the Tools section (from the registry, so in the
  palette too); a new "Code editor" section lists the widget's own keys
  (`code::KEYS`). Scripts: `click alt …` and `drag alt+shift A B [N]`
  (modifiers on the press), and `[`, `]`, `\` as key names.
* **Speed** (20,000 lines, 900x700, dev build, the same test as U7.1):
  asm first frame 3.3 ms, scrolling 0.56 ms a frame, typing 0.25 ms a key
  (U7.1: 3.2, 0.54, 0.23); C/BASIC 23 ms, 0.54 ms, 18.6 ms (24, 0.54,
  18). With the minimap and asm folding on: 0.60 ms a frame and 0.29 ms a
  key; with every block folded 0.12 ms a frame.
* **Tests:** `ui::code::tests72` (multi-cursor editing, Ctrl+D and
  Ctrl+Shift+L, Alt+Shift+Up/Down, column selection, undo as one step,
  fold regions of `games/kit/util.asm`, `kit/demo-c/main.c`,
  `dodge/main.bas` and `skerry-bas/main.bas` read only, folds following
  edits, marks / decorations / gutter cells mapped through a fold, the
  column drag and Alt+click in the view, minimap clicks, the timings with
  the minimap and folds, a second view following edits); in
  `ui::assembler::tests`: a split of one file (an edit shows in both,
  focus, one undo, a tab dropped on a side), a tab dragged from the strip
  onto a side (pointer events), the session with folds and
  the split, and the pane with a split, folds and the minimap at 320, 560
  and 1200 px.
* **Screenshots:** `docs/studio/ux/editor/u72-*-{1920,narrow,wide}.png`
  (`scripts/run-u72.sh`, scripts `u72-tour.txt` and `u72-wide.txt`):
  several cursors (Ctrl+D; Ctrl+Shift+L wide), a column selection, folded
  asm, C and BASIC, the minimap with find marks (wide), a split of one
  file, a split of two files, stacked in the narrow docks.

Left:
* Folds are per view; a second view's folds are checked against the
  regions only while it is drawn. Folding by indentation (plain text) and
  a "fold this selection" command.
* Box selection over tabs counts a tab as one column; Alt+Shift+arrows
  extend lines, not a box (no Ctrl+Alt+Shift+arrows).
* The split's other side shows the debugger's marks only for the same
  file as the tab in front (the marks are the front file's).
* More than two views; dragging the divider between them.

#### U7.3a: the service (done 2026-12-07)

`crates/zx-lang` (README.md there: the API, keys, rules, speed). Done:
* **Project model:** documents and overlays (`set_text`/`clear_text`),
  `ferrite-game.toml` (`sources`, includes, `[kit]`, `[compile]`), the
  Kit resolved by `zxc::kit::prepare` as the build does, the generated
  `kit.h`/`kit.bas`/`asm.h`/`asm.bas`/`build/kit.asm` served as files.
* **Symbols** across files and languages, on the real front ends (C:
  `zxc-c`'s new opt-in name index; BASIC: its parser; asm: `z80-asm`'s
  new `tooling` line reader): asm labels, `parent.local`, EQU, includes,
  `;@` names; C functions, globals, locals, params, structs/fields
  (designated initialisers too), typedefs, macros, enum constants;
  BASIC SUB/FUNCTION, variables, CONST, labels/line numbers, TYPE
  records and fields (through the variable's TYPE). A Kit binding and its
  asm routine are one symbol (`kit_spr_set` = `spr_set`).
* **Hover, completion, check, build, line costs, definition,
  references, rename** (conflicts refused with the reason; Kit names
  refused from a game's files), the asm instruction timing from the
  emulator's Z80 core (taken/not taken, flags, contention), C/BASIC line
  costs from the build equal to `Build::listing`, a live `;@` contract
  check of the game's own asm routines.
* Speed (glimmerwood2 `main.c`): check 13 ms cold, 0.12 ms unchanged;
  completion 0.4 ms; hover 0.2 ms. 17 tests in `crates/zx-lang/tests/`.

Left: asm macros (z80-asm has none); C enum tags and `goto` labels;
BASIC implicit variables (defined at first use); banking and stack-depth
findings only from `build()`.

**API for U7.3b** (all positions 0-based line and column in characters,
spans also with byte offsets; the `Project` is not `Send`: make it on
the editor's worker thread and talk over a channel):
* on open/edit: `set_text(path, text)`; on save/close: `clear_text`;
  after the manifest or `;@` lines change: `reload()` (`set_text` on the
  manifest does it).
* squiggles: `check(path) -> Vec<Diagnostic>` debounced while typing
  (cached per text), `build() -> BuildResult` on save (all files; also
  refreshes addresses and line costs).
* hover popup: `hover(path, pos) -> Option<Hover { span, title, lines }>`.
* completion list: `complete(path, pos) -> Completions { replace, items }`
  (label, insert, detail, kind, rank; best first, never re-parses).
* T-states gutter: `line_costs(path) -> Vec<LineCost { line, bytes, t,
  t_not, contended, text }>`.
* F12 `definition(path, pos)`, Shift+F12 `references(path, pos)`
  (`Vec<Location>`), outline `symbols(path)`.
* F2 `rename(path, pos, new) -> Result<Vec<TextEdit>, String>`: the edits
  are the preview; `Err` is the reason to show.

#### U7.3b: the service in the Editor (done 2026-12-07)

`crates/ferrite/src/ui/code/lang.rs` (`LangService`, the Editor's
`CodeProvider`; its module doc has the design) and
`ui/assembler/lang_ui.rs` (the Editor's side). Done:
* **Worker:** a thread (`ferrite-lang`) owns a `zx_lang::Project` per
  root (it is not `Send`) and talks over channels. The root is the open
  project when the file is in it or beside it (`../kit`), else the
  file's folder. Texts go 150 ms after the last key, at once before a
  hover, completion or navigation. Requests of one kind for one document
  replace older ones; every answer carries the `Buffer` version and
  older ones are dropped; each answer asks for a repaint. The UI thread
  never waits: older errors stay on screen, moved with the edits, until
  the next check.
* **Live errors:** squiggles and the gutter's ✖ from `check` while
  typing, `build`'s after a save or a studio build (at most once a
  second); the message on hover (alone when nothing else is known
  there); a problems chip in the status line (click: the next one).
* **Hover** after U7.1's rest: the title and lines (a Kit routine's
  `;@` contract and comment, an instruction's T-states, bytes, flags and
  address).
* **Completion:** Ctrl+Space, and by itself after `.`, `->` and two
  letters of a word (not in comments or strings; Settings, "Editor:
  complete while typing"); each item with its detail; Insert replaces
  the `replace` span; the list is refiltered at once while an answer is
  on its way.
* **T-states column** (toolbar ⏱ T-states, Settings "Editor: T-states
  column", off by default): T-states (taken/not taken, `*` contended)
  and bytes per line from `line_costs`; C and BASIC after a build;
  yellow at 20 T (asm) or 150 T (C/BASIC) a line, red at twice that.
* **Navigation:** F12 opens the definition in a tab at its span and
  joins the Alt+Left/Right history (a list when there are several,
  generated text in a "(generated)" tab); Shift+F12 lists the references
  like find in files; Ctrl+Shift+O uses the service's symbols (U7.0's
  finder when there are none, its test kept).
* **F2 rename:** a dialog with the new name and U7.1's per-file
  preview; applied through the tabs (unsaved, one undo each); the reason
  shown when refused.
* **Keys:** F12, Shift+F12, F2, Ctrl+Space in `ui/keys.rs` (Tools, a new
  `When::Editor`: only while the Editor's text has the keys), so they are
  in the command palette and the Keys tab; with the Spectrum or another
  tool they keep their old meanings.
* **zx-lang fix:** `line_costs` gave data lines (`db 1,2,3`) the
  T-states of the bytes decoded as code (LD BC,$0302, 10 T); now bytes
  only (test `data_lines_cost_only_bytes`).
* **Measured** (dev build): keystroke to squiggle 156 ms on the Kit's C
  demo (150 ms rest + 2.1 ms check), 160 ms on a BASIC game (7.2 ms
  check), glimmerwood2's check 10 ms; completion after `->` 10 ms (60 ms
  for the first); hover 14 ms (65 ms for the first). While the worker
  checks a 36,000-line asm file (7.1 s) the Editor draws 3,500 frames,
  the slowest in 3.5 ms.
* **Tests:** `ui::code::lang` (a squiggle at the right span after a
  deliberate error in copies of kit/demo-c, glimmerwood2 and a BASIC
  game; a Kit routine's hover and an asm instruction's T-states;
  completion after `->` with stale answers dropped; the column for known
  asm lines; the frame-time bound; paths) and `ui::assembler::lang_ui`
  (F12 opens the right file and line and Alt+Left comes back; the
  references list; rename refused, previewed, applied, undone and
  redone, then the build is identical but for the name; the pane at
  320, 560 and 1200 px with the popups, the list and the column), and
  `keys::tests::language_keys`.
* **Screenshots:** `docs/studio/ux/editor/u73-*-{1920,narrow,wide}.png`
  from `scripts/run-u73.sh` (headless, isolated, a copy of the Kit).

Left: the asm check grows faster than the file (9,000 lines 26 ms,
36,000 lines 7.1 s; in the worker, so the Editor does not wait); no
signature help or quick fixes; completion items wrap in a very narrow
pane (U7.1's list); C/BASIC line costs only after a build.

#### U7.3c: untitled tabs (done 2026-12-07)

The user's bug: an untitled tab holding the Kit demo's C (restored from
the old single buffer, `assembler.asm`) was Z80 assembler, because an
untitled text always was: 74 asm errors, a ✖ on every gutter row.

* **Detected from the text:** `Lang::sniff` scores the first 200 lines
  (C: preprocessor lines, comments, braces, `;` ends, keywords and
  types; BASIC: numbered lines, upper-case statements, `'`/REM; asm:
  indented mnemonics, `label:`, `;` comments, `org`/`equ`/`db`); prose
  or nothing is Text. `Doc::lang` uses it for an untitled tab (cached by
  the buffer's version; a new or nearly empty text stays assembler); a
  file's language is still its name's. Colours, folding, the toolbar
  (Assemble compiles untitled BASIC with zxc), Ctrl+Shift+O and the
  service follow it.
* **Chosen:** the language in the status line (untitled tabs: "C
  (detected) ⏷") opens a menu: Z80 assembler, C, BASIC, Text, "Detect
  from the text". The choice is kept in the session (`EditorTabCfg.lang`,
  optional: old sessions load); Save as with an extension takes over.
* **The service:** `LangService::sync` gets the untitled tab's language:
  its name is `untitled-N.asm`/`.c`/`.bas` (Text: `.txt`, no checks); a
  change drops the old diagnostics and the worker's old text and checks
  again. An untitled text has no game project, so `kit.h`/`asm.h` can't
  be read: their errors become one ("kit.h, asm.h: an untitled text has
  no game project ... Save it in the game's folder").
* **Flood guard:** errors on at least 15 lines and on more than half of
  the non-blank lines (`code::lang::flooded`): only the first 5 are
  squiggled and in the gutter, and the status line says "Many errors: is
  this Z80 assembler? Choose the language" (a click opens the menu; a
  file's: "Many errors").
* **Headless runs** start the Editor as the app does
  (`Assembler::at_start`: the session, else `assembler.asm`; read only).
* **Tests:** `ui::assembler` `sniff_real_files` (main.c, skerry-bas's
  main.bas, sprites.asm, the Kit's README, and all 131 C/BASIC/asm/md
  files of `games/` as their names say), `untitled_c_tab` (C colours,
  folding, symbols, one diagnostic through the Editor's frames; chosen
  asm floods and marks at most 5 rows; Text: no checks; Save as),
  `session_round_trip` (the choice kept; an old tab entry loads);
  `ui::code::lang` `untitled_language_changes_recheck`, `flood_guard`.
* **Screenshots:** `docs/studio/ux/editor/u73c-*-1920.png` from
  `scripts/run-u73c.sh` (the untitled C tab, the menu, the flood guard,
  the hint opening the menu).

#### U7.4: the Editor's extras (done 2026-12-08)

Speed, signature help, quick fixes, word wrap and up to four views.
`crates/zx-lang` (`sig.rs`, `actions.rs`, `project.rs`), `ui/code/`
(`mod.rs`, `wrap.rs`, `lang.rs`), `ui/assembler.rs`,
`ui/assembler/lang_ui.rs`; small edits to `config.rs`, `ui/keys.rs` and
`ui/focus.rs`.

* **1a. The asm check is about linear.** Every diagnostic's span (and
  `diag_at`) split the whole text into lines again: O(lines x
  diagnostics). `Project` keeps each text's line table now. Test
  profile (`asm_check_scales`, ignored): 1,000 lines 3.3 ms, 10,000
  32.1 ms, 36,000 132 ms (3.3, 3.2 and 3.7 ms per 1,000 lines, 39,520
  diagnostics; was 17.6 s at 36,000); a file that assembles: 1.8, 17.1
  and 61.1 ms. After an edit the same. Table in `crates/zx-lang/README.md`.
* **1b. C and BASIC colour incrementally.** The highlighters colour a
  line from a state (C: code, in a block comment, in a continued
  preprocessor line; BASIC: in an ASM block); `CodeState` keeps each
  line's start state and its colours, and an edit re-colours from its
  line until a line's start state is what it was. 20,000 lines of C,
  900x700, minimap and folding (`incremental_colouring_speed`, ignored):
  a key 6.6 ms a frame before, 0.094 ms now (a frame without a key
  0.044 ms; the colouring of the key alone 0.58 µs, one line); first
  frame 11.2 ms before, 2.9 ms now. The colours are the whole text's,
  byte for byte (`incremental_colouring_matches_whole_text`, over edits
  that open and close comments and ASM blocks).
* **2. Signature help.** On `(` and `,` in a call, and Ctrl+Shift+Space:
  the callee's parameters above the line, the one at the caret
  underlined; a Kit routine's (or any asm routine's) `;@` contract
  under it (in, out, clobbers, cost, file). In asm, on `call <routine>`:
  its contract's inputs. It closes on `)`, Esc, or when the caret leaves
  the line; it follows typing. `zx_lang::Project::signature_help`.
* **3. Quick fixes** (Ctrl+., or a click on the lightbulb in the gutter
  on the caret's line when it has fixes): a list (the preferred one starred),
  the change previewed as a diff (- / + lines, every file), Enter
  applies it as one undo step per tab ("Ctrl+Z takes it back"). The set
  (`zx_lang::Project::code_actions`): an unknown name: "Did you mean
  ..." (names in scope within an edit distance; C, BASIC, asm); C: a
  `kit_*` name without `#include "kit.h"`: add it; BASIC: `@rec` passed
  to a `T PTR` parameter: remove the `@` (M10b passes a record by
  address); asm: an unused local label: remove it; a contract's clobber
  warning on a `call`: push/pop the registers around the call (those
  the callee clobbers and does not return), or add them to the `;@
  clobbers` line. Where none is right, none is offered.
* **4. Views.** Word wrap (Alt+Z, the ⌄ menu "Word wrap (this tab)",
  kept per tab in the session): long lines go on over rows, breaking
  after a space in the row's second half, else at the view's width; no
  sideways scrolling; cursors, clicks, selections, find matches,
  decorations, folds, the gutter, popups and the minimap work by rows;
  Up/Down move by rows (keeping the column within the row). 20,000 lines of asm (one in eight a
  long comment), 900x700, minimap: a key 0.16 ms a frame without wrap,
  1.05 ms with it (the row table is rebuilt for the new text); a frame
  without a key 0.075 ms either way (`word_wrap_speed`, ignored).
  **Up to four views:** Ctrl+\ splits; "Add a view (n of 4)" in the ⌄
  menu or + on the last view's header; the fourth makes a 2x2 grid;
  side by side, top and bottom or a grid (the last view's header button
  turns it; the menu has ↔ ↕ ⊞); the dividers drag (at least 120 px a view); each view has a
  header (number, name, ✖ closes it); a tab dropped on a view shows
  there; Ctrl+1..4 or a click moves the keys to a view (its tab comes to
  the front). Several views of one tab keep their own cursors, scroll
  and folds, and every edit shows in all of them. The session keeps the
  views, their tabs, carets and folds, the layout and the dividers
  (`EditorSplitCfg.views`, ...; U7.2's two-view fields are still written
  and read).
* **Keys:** Ctrl+Shift+Space (signature help), Ctrl+. (quick fixes),
  Alt+Z (word wrap), Ctrl+1..4 (views), all `When::Editor` in
  `ui/keys.rs` (the palette and the Keys tab list them).
* **Tests:** zx-lang `signature_help`, `quick_fixes`,
  `asm_check_scales` (ignored, the table); `ui::code::tests74`
  (`incremental_colouring_matches_whole_text`, `word_wrap_rows`; ignored
  `incremental_colouring_speed`, `word_wrap_speed`),
  `ui::code::wrap::tests` (where rows break, Up/Down by rows, the
  index mapping), `ui::code::lang` (`signature_help_follows_the_call`,
  `lightbulb_and_quick_fixes`), `ui::assembler::lang_ui`
  (`quick_fix_preview_apply_undo`: the preview, apply, one undo),
  `ui::assembler` (`four_views_grid_divider_focus`: four views, the 2x2
  rects, a divider dragged 150 px, a tab dropped on view 3, Ctrl+3/4,
  an edit shown in every view of its tab, word wrap and the views
  through the session, closing views; U7.2's split tests on the new
  model), `keys::language_keys`. All: ferrite 383 passed, 7 ignored;
  zx-lang 20 passed, 1 ignored.
* **Screenshots:** `docs/studio/ux/editor/u74-*.png` from
  `scripts/run-u74.sh` (headless, isolated, a copy of the Kit):
  signature help, the lightbulb, the quick-fix preview and the fixed
  line, word wrap in the right dock, the 2x2 split.

Left: Home/End and Page Up/Down move by lines, not wrapped rows; a column
selection over wrapped lines uses the first row's columns; the row
table for word wrap is rebuilt on each edit (about 1 ms at 20,000
lines); quick fixes only for the diagnostics above (no "extract", no
fixes on BASIC type errors); signature help for C function pointers
and BASIC FUNCTIONs through variables is not known.

#### U7.5: the service for other editors, over LSP (done 2026-12-08)

(The user, 2026-12-08: "continue with U and S"; U7's leftover "serving
it to VS Code, Zed and others (LSP)".) `crates/zx-lang-lsp` (the binary
`zx-lang-server`, not in the studio's binary), `editors/vscode/`,
[EDITORS.md](EDITORS.md) (features, projects, every editor's set-up);
small edits to `crates/zx-lang` (`prepare_rename`, `.z80s` is asm).

* **The server:** LSP 3.17 on stdio, JSON-RPC by hand on `serde_json`
  (no new crates). A reader thread applies `didChange` (incremental, in
  UTF-16 or UTF-32 as negotiated) at once and records `$/cancelRequest`;
  a worker thread owns the `zx_lang::Project`s (one per game folder; not
  `Send`) and answers requests in order on the text each was sent with,
  so a slow request never holds up typing. Diagnostics 150 ms after the
  last change, with the version checked, when no request waits; the
  other open files of the project checked again (republished when
  changed). A save builds the project in memory (at most once a second):
  build errors for every file, then C and BASIC line costs and
  `workspace/inlayHint/refresh`. A panic in the service is an error
  answer and the project is read again.
* **Features:** `initialize` with only what it does; `didOpen`,
  `didChange`, `didSave`, `didClose`; `publishDiagnostics`; `hover`
  (Markdown: the declaration as code, the contract and T-states as
  text); `completion` (`.`, `->`, `#`); `signatureHelp` (parameter
  offsets, the active one, the contract); `definition`; `references`;
  `prepareRename` and `rename` (one `WorkspaceEdit` across files and
  languages; refusals carry zx-lang's reason); `documentSymbol` (nested)
  and `workspace/symbol`; `codeAction` (zx-lang's quick fixes);
  `inlayHint` (T-states at each line's end, not `codeLens`: every editor
  here shows inlay hints); `$/cancelRequest`; `shutdown`/`exit`.
* **Projects** as the studio's Editor finds them: the nearest folder with
  `ferrite-game.toml`; the Kit beside a known project belongs to it;
  `kit.h`, `asm.h`, `kit.bas`, `asm.bas` made in memory by
  `zx_lang::Project::open` as the studio makes them, and written to a
  cache folder only when a location points into one (opened there, it
  maps back to the project's file). Files outside a project are checked
  alone in their folder, and `untitled:` documents in an empty project,
  with the studio's one error for the missing headers (U7.3c).
* **Editors** ([EDITORS.md](EDITORS.md)): VS Code (`editors/vscode/`,
  plain JavaScript, no npm: `client.js` speaks JSON-RPC, `extension.js`
  registers the providers; languages `zx-asm` and `zx-basic` with small
  grammars; C served only in Ferrite projects; the `ferrite` debugger
  type running `ferrite --dap`); Zed (settings and an extension sketch,
  not built: it needs crates.io and a WebAssembly target); Neovim (0.11
  `vim.lsp.config`, 0.10 `vim.lsp.start`, lspconfig); Helix
  (`languages.toml`, C per game in `.helix/`); Emacs eglot. Each sends C
  only from Ferrite projects. Nothing was installed in any editor.
* **Tests:** `crates/zx-lang-lsp/tests/lsp.rs` (8, the real binary on
  copies of the Kit's demos in scratch; every server shut down or
  killed): `c_session`, `asm_session`, `basic_session` (each feature's
  answer, an edit's diagnostics at its version, quick fixes applied, the
  build on save and its inlay hints), `rename_across_files_and_languages`
  (a C call of a game's asm routine renamed in `main.c` and `data.asm`
  with its `;@` line, conflicts and Kit names refused, then the project
  builds), `cancellation_and_a_slow_request` (a running request and a
  queued one cancelled: `RequestCancelled` within 2 s of a 5 s request;
  50 edits written in 0.3 ms while a 700 ms request runs, the hover
  after them sees the new text, the diagnostics are version 51's),
  `ten_thousand_lines_two_hundred_changes` (200 incremental changes to a
  10,000-line asm file written in under 1 ms; version 201's diagnostics,
  67 errors, 0.19 s after the first change, equal a fresh
  `Project::check` of the final text), `files_outside_a_project_and_untitled`,
  `protocol_encodings_and_lifecycle` (refused before `initialize`, UTF-16
  and UTF-32 positions and edits after an emoji, refused after
  `shutdown`, exit codes 0 and 1); 3 unit tests (framing, columns,
  URIs). `node editors/vscode/test/smoke.js` loads the extension against
  a stand-in `vscode` module and drives every provider with the real
  server (13 steps). zx-lang 20 passed, 1 ignored; ferrite 390 passed,
  7 ignored.
* **Tried in an editor:** Vim 9.2's LSP channel mode, headless
  (`editors/vim/smoke.vim`): initialize, diagnostics, hover, definition,
  completion, rename, an edit's diagnostics and quick fix, inlay hints,
  shutdown and exit, all as expected. Neovim, Helix, Emacs and Zed are
  not installed here; VS Code is, but starting it would have used the
  user's profile.

Left: a Zed extension with tree-sitter grammars for asm and BASIC
(built where crates.io is reachable); the set-ups tried in the real
editors; semantic tokens (the studio's colouring) and folding ranges
over LSP; `workspace/didChangeWatchedFiles` (a file changed outside the
editor is read again at its next analysis, but the project's labels,
`;@` contracts and generated headers follow only when it reloads, after
an asm or manifest save in the editor).

#### U7.6: the Debug Adapter, `ferrite --dap` (done 2026-12-08)

(The user, 2026-12-08: "continue with U and S"; U7's leftover "the DAP
adapter on M5's engine".) `ferrite --dap` serves the Debug Adapter
Protocol on stdin/stdout; editors launch a game project (built as the
studio builds it), or a tape or snapshot with its `.fdbg`, on a headless
machine and debug it at source level in asm, C and BASIC. Full reference
and editor set-ups: `docs/studio/DAP.md`.

* **Where:** `crates/ferrite/src/dap/` (`mod.rs` the wire and the serve
  loop, `adapter.rs` the session and requests, `launch.rs` building and
  loading, `vars.rs` scopes, variables and evaluate, `util.rs`,
  `tests.rs`); small edits to `main.rs`/`cli.rs` (`--dap`) and
  `Cargo.toml` (`serde_json` no longer optional; no new crate). JSON by
  hand with `serde_json`.
* **The engine is M5's, not a copy:** `zxdb` was already UI-free (the
  Source tab and the AI tools drive it), so nothing in `ui/debug/` or
  `zxc-debug` needed factoring out: breakpoints by line with source
  conditions lowered to the emulator, data breakpoints, stepping by line,
  the call stack with arguments through banked far returns, typed locals,
  globals and expansion all come from `zxdb`/`zxc-debug`. The adapter adds
  what is protocol-shaped: function, instruction and exception
  breakpoints (merged with the engine's per address), DI+HALT and
  jump-to-0 stops, registers and flags, `setVariable`, memory,
  disassembly, and an asm stack heuristic above the first asm routine.
* **Launch:** `program` (project folder, `.tap`/`.tzx`, `.z80`/`.sna`/
  `.szx` with `.fdbg`), `machine` (48k, 128k, +2, +2A, +3, pentagon),
  `stopOnEntry` (the first statement of user code: an asm entry label,
  C's and BASIC's `main`), `pacing` (realtime, fast), `fdbg`,
  `sourceRoot`, `entry`, `noWrite`, `noDebug`. Build errors go to the
  Debug Console with file, line and column. A window: not available yet
  (headless; the adapter says so).
* **Requests:** initialize, launch, setBreakpoints (moved to the next
  line with code, or unverified with the reason), breakpointLocations,
  setFunctionBreakpoints, setInstructionBreakpoints,
  setExceptionBreakpoints (`halt`, `reset`), dataBreakpointInfo and
  setDataBreakpoints (memory watchpoints on a variable's bytes),
  configurationDone, continue, pause, next/stepIn/stepOut (C and BASIC
  by line, asm by instruction, `granularity: instruction` anywhere),
  threads, stackTrace (`[bank N]`, `[inlined]`), scopes (Parameters,
  Locals, Registers, Globals, Kit), variables (records, arrays, pointers
  expand), setVariable (registers, flags, whole-number variables and
  fields), evaluate (`(addr)`, source expressions, registers, symbols,
  the emulator's expressions; hover), readMemory, writeMemory,
  disassemble, loadedSources, source, terminate, disconnect.
* **Events:** initialized, process, output, loadedSource, breakpoint,
  stopped (entry, breakpoint, function/instruction/data breakpoint,
  step, pause, exception for DI+HALT and a jump to 0), invalidated,
  exited, terminated.
* **Editors (DAP.md):** VS Code `launch.json` with type `ferrite` (the
  U7.5 extension declares it and runs `ferrite --dap`), Neovim nvim-dap
  (`type = 'executable'`, `command = 'ferrite'`, `args = {'--dap'}`), Zed
  `.zed/debug.json` (adapter `ferrite` from an extension; Zed's side not
  tried here).
* **Tests** (`dap::tests`, in process, on copies of the Kit's demos; C and
  BASIC with the debug profile): `c_demo_session`, `basic_demo_session`,
  `asm_demo_session` (each: a breakpoint on a line, the stack, a local
  (asm: a register), step over and into a call, step out, a register
  write, reading memory, the next hit, terminate; plus moved/unverified
  breakpoints, function, data and instruction breakpoints, the Kit's
  sprite records expanded and set, disassembly, pause),
  `banked_call_frames_on_the_128k` (`move_balls` in bank 3: the stack
  `move_balls [bank 3]` <- `main` at the call's line),
  `exceptions_and_build_errors`, `serve_ends_at_disconnect_and_at_eof`;
  `dap::util`, `dap::vars` unit tests. The binary driven over stdio by a
  script: exit 0 at once on `disconnect` (stdin still open) and when
  stdin closes; no process left. All (2026-12-08): ferrite 392 passed,
  7 ignored (with the DAP tests; another agent's new `ui::swap` tests,
  in progress then, left out); zxc-debug 8 passed; clippy clean in `dap/`.

Left: a window for the launched machine (the studio's own debugger
shows it today); the program's printed text as `output`; bank-exact
breakpoints in banked code (needs `.fdbg` pages, M8.1); data breakpoints
resolved in an outer frame; hit-count conditions; step back through the
studio's history; restart.

#### S6 in the Editor (done 2026-12-08)

* **▦ Bytes:** a toolbar toggle beside ⏱ T-states (Settings, "Editor:
  bytes column") for a bytes column alone; with the T-states on, bytes
  is their second column, as before. asm, C and BASIC, after a build.
  The header gives the file's total; the cell's tooltip gives the line,
  its function's total, address and lines, and the file's
  (`zx_lang::FileBytes` in `BuildFacts::bytes`, from
  `zxc::memmap::source_bytes`; `Resp::Checked`/`Resp::Costs` carry it;
  `DocState.bytes` moves with edits like the costs).
* **Context menu:** "🗺 What would moving this to a bank save?" on asm, C
  and BASIC documents (`CodeState::menu_extra`/`menu_chosen`, a small
  hook any provider can use) opens the Memory budget tab with the
  analysis of the function under the pointer (docs/studio/MEMORY.md).

## U5: the graphics studio (the user's vision, 2026-12-07)

The user's words: the editors already described in `docs/IDEAS.md` with
the AI able to drive them fully; animation editors like modern animation
tools (keyframes, interpolation, AI-assisted); colour-clash ("colour
bleed") and attribute optimisation that links back to the sprite engine;
exploiting what each Spectrum model can do; a vector editor and optimiser
for our vector unit; an AI-assisted isometric editor; platform and
top-down editors; "if any of the above is common then make it common".

**Principles.**
* **One studio, many editors.** Everything common is built once in the
  core (U5.0); each editor is a plug-in on it. The editors planned inside
  K stages (K2 object import, K3 animation, K4 room, K7 world and panel
  layout, K8 iso room, K10 course and `make_scaled` strips) become
  plug-ins too: the K stage builds what its game needs, U5 makes it
  first-class. Some K units move here rather than adding.
* **Author once, derive for each machine.** As the beeper converter
  derives a 48K version of AY music, the studio keeps one source and
  derives each model's best version (48K attributes, 8x2 multicolour,
  Timex 8x1 hi-colour and hi-res, ULAplus palettes, 128K double
  buffering, later the Next), shown side by side.
* **The AI drives everything the user can.** One asset API serves the
  egui editors and the MCP tools; every AI edit is an undoable proposal
  with before/after pictures; critique tools give the AI eyes.
* **Spectrum truth.** Previews come from the emulator's own ULA (with the
  U4 TV/CRT look on request); every asset shows its bytes, ZX0 size,
  bank and draw cost in T-states from the Kit's contracts.

| Part | What | Size |
|---|---|---|
| U5.0 | **Core.** One text-friendly, diffable asset format and one asset API (editors and MCP). One canvas: zoom, pan, grids (pixel, 8x8 attribute cells, 8x2/8x1 colour cells, tiles), layers, reference images, selection and transforms, undo history with visual diffs. One timeline, shared by animation, tile animation, attribute effects and cutscenes. The machine-target switcher and per-model preview. The cost bar (bytes, ZX0, bank, T-states, frame budget). The per-project style sheet. Critique tools (clash count, legibility at 1x, silhouette, mask errors, frame-to-frame change). Live reload into the running game, and grabbing a screen region from the running game into the editor (own projects). A colour-blind preview | 3 |
| U5.1 | **Pixel editor**: sprites, masks and outlines, pre-shifts, tiles, fonts, loading screens (previewed loading in the Spectrum's line order with border stripes), an image converter with clash-aware dithering. Today's Graphics studio rebuilt on the core. **Done 2026-12-08** (release 1.0 part B; below, and docs/studio/U5.md "U5.1 status"; ui/gfx/pixel.rs, zx-assets `pixel.rs`, zx-gfx `loading.rs`, `gfx_edit`/`gfx_pixel_info`; screenshots docs/studio/ux/u51/). The old studio's tabs stay beside the new editor until the last of their options move | 2-3 |
| U5.2 | **Clash studio**, linked to the sprite engine. A live clash overlay with per-cell colour locks. An optimiser that chooses colours, colour ownership and layout to minimise clash for the game's sprites and backgrounds: re-colour suggestions, playfield/HUD splits, a monochrome playfield with a colour HUD, and the Sprites 2 ownership rules (who colours a shared cell). It writes the result straight into the Sprites 2 settings, so editor and engine agree. A **clash heat map from real play**: record a session and see where and how often clash happened, and which sprites caused it. Per-model upgrades from the same source: 8x2 multicolour zones (K9, K18), Timex 8x1, ULAplus palettes, GigaScreen blends (with a flicker warning). A **ULAplus palette editor**: 64 colours chosen from 256, four colour sets, a live preview, and the fallback to the standard 15 colours (`docs/HARDWARE.md`). **Done 2026-12-08** (below, and docs/studio/U5.md "U5.2 status"; ui/gfx/clash.rs, zx-assets `clash.rs` and `ulaplus.rs`, ferrite-ai `clash_report`/`propose_colour_plan`/`ulaplus_palette`; screenshots docs/studio/ux/u52/). Tried on a copy of Swarm only | 3 |
| U5.3 | **Animation studio.** A timeline with keyframes; interpolation of position, path, speed, colour and frame; easing curves; motion paths drawn as curves that compile to K3's actor flight paths and wave tables, so enemy formations are animated in the editor. Frame-by-frame pixel animation with onion skin, named sequences, durations, hotspots and hit boxes (K3 collision). Cut-out characters built from parts (head, torso, limbs) posed on keyframes, baked to frames or kept as parts for big sprites (K16). AI assist: in-betweens from two key poses, whole cycles (walk, run, jump, attack) from the rig, smoothing, consistency critique. Preview at the game's real update rate (50, 25 or 16.7 fps) on each model, with memory and draw cost per sequence. **Done 2026-12-08** (below, and docs/studio/U5.md "U5.3 status"; ui/gfx/anim.rs and rig.rs, zx-assets `anim.rs`, `path.rs` and `rig.rs`, ferrite-ai `make_inbetweens`/`make_cycle`/`smooth_path`/`formation`/`critique_animation`; screenshots docs/studio/ux/u53/). Tried on a copy of Swarm only | 3-4 |
| U5.4 | **Map studio** (platform, top-down, rooms, scrolling): tiles and meta-tiles, auto-tiling, flags (solid, ladder, hazard), duplicate detection including flips; flick-screen rooms and their links (K4), big scrolling maps (K6), top-down city and roads (K12), the road course (K10) as a specialisation; an entity layer (spawns, actors, triggers, exits, items); **jump arcs** drawn from the game's own physics constants to show what is reachable, and the robot playtester checking every room can be completed; "play from here"; bank and memory budgets. AI: rooms from a description and the style sheet, decoration, difficulty and reachability checks | 3-4 |
| U5.5 | **Isometric studio** (with K8): 3D grid, block palette, heights and objects in the Kit's projection; depth-sort and mask checks; draw cost per room. AI: a room from a description in the project's style, path checks. **Done 2026-12-07** except the path checks (docs/kit2/PROGRESS.md, K8; ui/gfx/iso.rs, `make_iso_room`; screenshots docs/studio/ux/iso/) | 2 |
| U5.6 | **Vector studio** (with K2, K7, K13): 3D wireframe models (import, edit vertices, edges and faces, test in the Kit's engine); an **optimiser for our vector unit**: merge vertices, drop hidden and duplicate edges, order edges for fewer pen moves, check fixed-point precision, make levels of detail, report T-states per update and bytes. 2D vector pictures as drawing commands for adventure pictures (K13) and title screens, tiny next to bitmaps, with AI-assisted tracing from an image and a drawing-speed preview. K7's world editor and panel layout tool share it. **Done 2026-12-07** except an MCP tracing tool (the tracing is an editor hook; docs/studio/U5.md, "U5.6 status"; ui/gfx/vector*.rs, games/kit/vecpic.asm `vp_draw`; screenshots docs/studio/ux/vector/) | 2-3 |
| U5.7 | **Create from a prompt** (the user, 2026-12-07: "create character", "create bomb"). The AI makes a whole game object from one request: sprites in the project's style sheet, masks, colours that fit the clash plan, animation sequences (a character's idle, walk, jump and attack; a bomb's fuse, flash, explosion and debris particles), hit boxes, sound effects (AY and beeper versions), the object's behaviour as an actor in the project's language (C, BASIC or asm, on the Kit), and a test scene to try it in the emulator, with its total bytes and T-states. One proposal, accepted whole or piece by piece; "three more like this" gives variants. Uses U5.0, U5.1, U5.3, the U6 sound-effect designer and K3's actors; a first version can come earlier on today's AI tools (`make_graphics`, `convert_image`) | 2 |

**Order (the user accepted these recommendations, 2026-12-07):** U5.0
straight after K3, before K4, so the K4 room editor is the first plug-in
on the core rather than a one-off to move later. U5.4 goes with K4/K6,
U5.5 with K8 and U5.6 with K7/K13. U5.1-U5.3 and U5.7 are their own
stages, in 1.x.

## U5.1: the pixel editor (done 2026-12-08, release 1.0 part B)

The user approved the wave ("ok do that"). Details, tests and resume
notes: docs/studio/U5.md, "U5.1 status".

* **Built**: a Pixel plug-in on the U5.0 frame for tile sets (8 to 32
  pixels, duplicates with flips, remove them, cut a screen into tiles, the
  attribute per cell), fonts (96 characters, sample text fixed or
  proportional, bytes; from the ROM, a file or a picture) and screens
  (SCREEN$ save and read, byte-exact; a loading preview in the ROM's line
  order with border stripes at ×1-×16, and the real load in the emulator).
  Sprites gain masks four ways or by hand and the pre-shifted copies with
  their bytes in Sprites 1 and 2. Every canvas tool works on every kind,
  plus a colour tool (INK, PAPER, BRIGHT, FLASH per cell), fill in a cell
  and shift with wrap; every edit is one undo step, and History shows
  each step before and after. An image converter (PNG, GIF, JPEG;
  brightness and contrast; 48K, Timex 8x1, ULAplus; dither chosen per
  cell among plain, ordered and diffusion; before/after; a worker thread,
  big pictures reduced first). The AI reaches it all through
  `gfx_pixel_info` and `gfx_edit` (approved like `gfx_propose`).
* **The old studio**: kept beside the new editor (its tab is now
  "🎨 Editor"). Its functions are on the core, and its export dialog opens
  from the new editor on every kind ("📝 Export…"). Left before the old
  tabs go: the converter's presets and colour options, a tile map kept
  when a screen is cut into tiles, a sprite from a region of a picture.
* **Tests**: zx-assets `tests/pixel.rs`, zx-gfx `loading.rs` and
  `tests/{loading,auto_dither}.rs`, ferrite `ui/gfx/pixel_tests.rs`,
  ferrite-ai `pixel_editor_operations`. Screenshots in
  docs/studio/ux/u51/ (`scripts/run-u51.sh`, original demo art).

## U5.2: the clash studio (done 2026-12-08)

Built in one session (all four units, a to d). Details, numbers, gaps
and resume notes: docs/studio/U5.md, "U5.2 status".

* **The plan is what the engine reads.** The colour plan is a project
  source, `colours.asm`, assembled with the game: `CP_*` equates (HUD
  rows and colours, the playfield's PAPER and INK, each sprite class's
  INK and Sprites 2 ownership mask) and a `cp_locks` table, exported to C
  with `;@ const` and `;@ var`. The plan page edits the values in place
  (every other line is kept). The Kit's configuration has no colour
  settings, so a game reads the plan in its own code: the Swarm copy's
  `plan_paint` calls `kit_spr_paint` with them (the edits:
  docs/studio/ux/u52/demo/swarm-plan.edits). No Kit code changed.
* **No hook in the game.** A headless probe stops at the Kit's
  `spr2_xor_on` (the engine has drawn) and reads the Sprites 2 table, the
  background, the owner maps and the attributes from RAM, by the build's
  symbols.
* **Pages**: Plan (regions, INK and ownership per class, locks, a live
  view over the running machine's memory with clashing cells outlined;
  a click locks a cell), Heat map (60 s recorded headless as an S4
  `.fzr`, replayed with the probe: where, how often, who; "⏩ Jump there"
  opens the session at that frame), Optimise (coordinate descent over
  INK and ownership per class, playfield PAPER and INK, HUD rows; three
  plans with before and after pictures; "✔ Apply" is one undo step),
  Machines (48K, 8x2, Timex 8x1, ULAplus, GigaScreen: clash, bytes,
  T-states, warnings), ULAplus (64 of 256 colours, four sets, the
  standard-colour fallback, a preview, the live poke, `palette.asm`).
* **Measured on a copy of Swarm** (60 s of its attract mode): the model
  agrees with the machine on 99.9 % of sprite-coloured cells; the
  optimiser scored 332 plans in 1.7 s; the best plan's clash is 0 in the
  model, and the rebuilt copy measured 1906 → 40 clashing cell-frames
  (983 → 26 frames).
* **Tests**: zx-assets `tests/clash.rs` (7), ferrite `ui/gfx/clash_tests.rs`
  (4, two on the Swarm copy), ferrite-ai `tests/clash.rs` (3).
* **Left**: 128K double-buffered screens, a per-class drawing priority
  (needs engine code), locks against sprites (the engine still colours a
  locked cell a sprite covers), the live ULAplus poke on a real game,
  a Glimmerwood copy.

## U5.3: the animation studio (done 2026-12-08)

Built in one session (all five units, a to e). Details, numbers, gaps
and resume notes: docs/studio/U5.md, "U5.3 status".

* **The editor writes what the engine reads.** A motion path (`path`
  item: Bezier nodes, a speed profile, the end, a formation) is fitted
  to K3's `PATH_VEL` and `PATH_TURN` steps by simulating the engine's
  own arithmetic, and
  exported as C (`kit_path_step`, `kit_wave_step`) or asm tables. The
  Paths view draws the engine's replay over the curve.
* **Pages** (the "🎬 Motion" toggle): Keyframes (tracks x, y, path,
  speed, colour, visible on the U5.0 timeline; hold, linear, in, out,
  in-out and cubic Bezier eases; templates idle, walk, jump, attack,
  die), Paths (drag nodes and handles, smooth, speeds, tolerance, stop
  or fly home, the formation, the tables and "🔨 Check in the engine"),
  Frames (onion skin before and after, a light table, painting, the
  consistency critique), Rig (cut-out parts on bones, poses on the
  timeline, in-betweens, cycles, baking with "fix pixels", baked against
  parts). The preview plays at 50, 25 or 16.7 updates a second; the
  cost bar shows bytes as exported and T-states an update.
* **Measured on a copy of Swarm** (the demo's 8-actor mirrored
  formation, 120 s headless, 48K and 128K): the drawn pixel within
  0.844 px of the curve (mean 0.410) over 1,384 actor-updates, one path
  update a frame; the studio's engine model matches exactly. Tables 34 +
  35 steps (136 + 140 bytes), the wave 65 bytes.
* **Tests**: zx-assets `tests/anim.rs` (12) and unit tests in `path.rs`
  and `rig.rs` (4), ferrite `ui/gfx/anim_tests.rs` (6), ferrite-ai
  `tests/anim.rs` (4).
* **Left**: a better fit than greedy (TURN saves only 2 of 36 steps on
  the swoop), a live per-model
  preview in the emulator (the engine check covers the models), pose
  offsets and a part editor for rigs, a K16 parts export, a frame track.

## U6: the music studio (the user's vision, 2026-12-07)

A Spectrum music workstation: compose like a modern groovebox, play from
a MIDI keyboard or the computer keyboard, read the music as a tracker, a
piano roll or notation, and hear and see it exactly as each machine will
play it, with the AI as a co-composer. Every result is a game-ready asset
with its size, bank and CPU cost per frame.

| Part | What | Size |
|---|---|---|
| U6.1 (done 2026-12-08, most of it: see "U6.1" below) | **Core.** An on-screen piano showing the AY's range and each note's tuning error for the machine's AY clock; a computer-keyboard piano (tracker layout) with fully rebindable keys and tracker-style presets; tracker and piano-roll views of one song. Playback through the real Z80 player per machine, with A/B, mute/solo and stereo: AY 128K, AY on a 48K, Pentagon clock, TurboSound's 6 voices (folded to 3 for one AY), Specdrum/Covox drum samples, and the 48K beeper version from the converter. Per-channel oscilloscopes, spectrum analyser and spectrogram, the live AY registers and envelope shapes. Meters for player T-states per frame, compressed song size and bank. PT3, MIDI file and WAV import/export | 4 |
| U6.2 | **MIDI live.** MIDI in (velocity to volume; step and real-time recording with quantise), MIDI learn, MIDI clock in and out (sync with external grooveboxes), MIDI out (the AY channels as MIDI channels, or the song to external synths) | 1-2 |
| U6.3 | **Notation.** A staff view with proper engraving (clefs, keys, ties, tuplets), print/PDF, MusicXML import/export | 2-3 |
| U6.4 | **Groove engine**, inspired by the custom groovebox firmwares for the M-VAVE FM-1 (for example Groove OS: eight tracks, each looping at its own length). It provides: polymetric tracks of up to 64 steps; per-step probability, conditions and ratchets; swing; Euclidean rhythms; per-step parameter locks; pattern chains and scenes; and seeded, reproducible automatic groove generation within a key, scale and density. A voice allocator fits all of it onto the AY's three voices plus noise and envelope, with drums interleaved on a shared channel as Spectrum musicians did | 3 |
| U6.5 | **AI co-composer** (MCP tools; edits as diffs to accept): compose or continue from a prompt, vary, harmonise, add drums or bass, restyle, fit a budget ("2 KB, 1,500 T a frame"), explain. It "listens" through the analysis views | 1-2 |
| U6.6 | **Game music** (inside the parts above): cues, stingers, layers by game state, loop points and transitions; export to the Kit (PT3/Kit format and the beeper version) with C and BASIC bindings; the beeper sound-effect designer with the same views | - |

Order (accepted by the user, 2026-12-07): U6.1 and U6.2 first (already
the best Spectrum music tool), then U6.4 and U6.5 (what makes it
unique), then U6.3.

Builds on: `crates/zx-music` (Song model, PT3, renderer, Z80 player), the
48K beeper converter and `b2_` engine plus `snd_ay48` (2026-12-07,
`docs/kit2/BEEPER.md`), and the studio's music preview.

## U6.1: the music studio's core (done 2026-12-08, most of it)

Built by a Claude agent, 15:01-15:30. Everything plays into buffers: no
sound device is touched by the tests or the screenshot runs.

**Built:**
* **One song, two views.** `zx_music::roll` reads notes (start, length)
  from the pattern cells and edits them (draw, move, delete); the new
  *Piano roll* tab (`ui/music/roll.rs`) draws the tracker's position and
  edits through the same undo. A note drawn in the roll is the tracker's
  cells, a note typed in the tracker is the roll's (test).
* **The on-screen piano** (*Piano* tab, `ui/music/piano.rs`,
  `zx_music::tuning`): 96 keys, the AY's range on the clock (128K
  1.7734 MHz, Pentagon 1.75 MHz, an AY on a 48K at a user-set clock),
  each key's error in cents for the song's note table (colour bar, A of
  each octave printed, hover: period, Hz, cents, and the best period on
  that clock). The old AY meter named notes an octave too high: fixed.
* **The computer-keyboard piano** (`zx_music::keymap`): presets *Pro
  Tracker style*, *Vortex Tracker style* (the old behaviour), *Musical
  typing (one row)*; every note, note off and octave key rebindable
  (click an action, press the key); the tracker takes its note keys from
  it; the keys are printed on the on-screen piano; copy as text.
* **Playback through the real Z80 player in a headless machine**
  (`zx_music::studio`, *Machines* tab, `ui/music/machines.rs`): the
  player assembled and run on an emulated 128K, a 48K with an AY
  interface, a Pentagon, a 128K with TurboSound (two players, chip
  selects; AY 2 = a loaded TurboSound file's second module, or an echo of
  channel A), and the 48K beeper version (the converter's song on the
  Kit's `b2_` engine). The player's T-states per frame come from the
  machine's perf probes (CALL to RET); every AY write is recorded with its
  T-state. `render_mix` replays the writes through the same AY and
  band-limited synthesis with channels muted or soloed and ABC / ACB /
  mono stereo: unmuted, it equals the machine's audio sample for sample.
  A/B between any two targets, mute and solo per channel (six on
  TurboSound), *Fold 6 → 3 into the editor* (`zx_music::turbosound`:
  AY 2's notes take AY 1's silent channels, lost notes counted).
* **Meters:** player T-states per frame (min / avg / max, % of the frame,
  a graph over the frames), init cost, song size and its ZX0 size
  (`zx-pack`), player size, the bank it fits.
* **Analysis** (*Scopes* tab, `ui/music/scopes.rs`, `zx_music::analysis`):
  per-channel oscilloscopes (each channel rendered alone), a spectrum
  analyser (own FFT, log frequency), a spectrogram (whole run, playhead),
  the AY registers at the frame (periods as notes with cents, mixer,
  volumes, envelope), the envelope shape drawn and all sixteen.
* **Import and export:** MIDI files (`zx_music::midi`: own SMF reader,
  formats 0 and 1; tracks to channels by a voice allocator, highest notes
  first; lost notes, drums, tempo changes, transposed notes all warned;
  *Open…* takes `.mid`), TurboSound `.pt3` (two modules) on open, WAV of
  the heard version (the emulator's audio, with the mutes and stereo).
  PT3 round trip byte-exact (test).

**Measured** (demo song, 600 frames; `tests/studio.rs` prints them):

| Target | `pt3_play` T a frame (min / avg / max) | Song | ZX0 | Player |
|---|---|---|---|---|
| AY 128K | 3549 / 4830 / 9262 (5.0 / 6.8 / 13.1 %) | 681 | 373 | 1879 + 398 vars, one 16K bank (18 %) |
| Pentagon | 3549 / 4830 / 9262 (12.9 % max) | 681 | 373 | the same |
| AY on a 48K | the same T (uncontended RAM) | 681 | 373 | in main RAM |
| TurboSound (demo + echo) | 5194 / 7541 / 13589 | 1182 | 469 | 3758 + 796 vars |
| 48K beeper | the whole CPU (b2_play, interrupts off) | 761 | 375 | engine 899 |

`pt3_init` 22129 T (44316 T for two). The meter's per-frame T-states
equal, frame by frame, those of the player's breakpoint harness
(`tests/common`). **The Kit has no `;@ cost` line for its PT3 player**
(`pt3_play` is zx-music's; `sound.asm` documents only `mus_external`
58..76 T and `ay_out` 561 T, and the Kit README measures the title ISR at
4872 avg / 7991 max T): the test checks the documented range instead.
Game work is paused, so no line was added to the Kit.

Tuning error of the ASM/PSC table (Vortex Tracker's default), C-1..B-8:
on the 128K -14.2..+131.6 cents (about +20..+27 cents through octaves
1-7: the table is made for 1.75 MHz); on the Pentagon and a 48K AY at
1.75 MHz -37.2..+108.5 (within rounding up to B-5); a 48K AY at 2 MHz
+193.9..+339.7. The large values are the top octave (periods 13-15).

**Tests:** zx-music: 11 new unit tests (tuning, keymap, roll, midi,
analysis, turbosound) and `tests/studio.rs` (9: WAV equals the machine's
audio on three machines; T-states per frame equal the harness; pitch per
clock (A-4 445.1 Hz on the 128K, 439.3 Hz on the Pentagon and 48K AY);
mute and solo; TurboSound six voices and the fold; the beeper version;
the cents against the formula on four clocks and seven tables; PT3 round
trip byte-exact on 8 songs; MIDI import of a file written in the test,
known notes and one lost). Studio: `roll::tests::tracker_and_roll_show_the_same_edit`,
`machines::tests::runs_meters_and_mutes`, rebinding in
`tracker::tests::typing_notes_and_fields`. All test songs are original.

**Screenshots** (`docs/studio/ux/u61/scripts/run-u61.sh`, headless,
`--no-audio`, HOME/XDG in scratch; `--open-window music:VIEW`):
`u61-tracker.png` and `u61-roll.png` (the same drawn note, channel B row
6), `u61-piano.png` (128K, Pro Tracker keys), `u61-piano-48k.png` (a 48K
AY at 2 MHz, musical typing keys), `u61-machines.png` (128K against the
beeper version), `u61-machines-ts.png` (TurboSound against the
Pentagon), `u61-scopes.png` (frame 300).

**Left:**
* Specdrum / Covox drums: Ferrite's PT3 player plays no samples (the
  Kit's `drums.asm` `dr_play` does); needs a player with sample drums.
* An AY on a 48K at a user-set clock plays at the emulated interface's
  1.75 MHz (zx-sound's integer clock divider); the user-set clock drives
  the piano's tuning only.
* The key map is per session (copy as text); saving it in the settings.
* MIDI export, MIDI tempo changes and drums (U6.4 maps drums), and
  writing TurboSound `.pt3` files; editing AY 2's part in the editor.
* The Scopes do not follow the sound output's playhead while playing (a
  frame slider); AI tools for the new views (`ferrite-ai` tools/music.rs).

## Decisions

* **2026-12-07 (user):** the track is called U*; all of the above added;
  U0 started.
* **2026-12-07 (user):** the graphics studio vision added as U5 (above):
  a common core first, then pixel, clash, animation, map, isometric and
  vector editors. Then "create character", "create bomb": U5.7.
* **2026-12-07 (user): "I will take your recommendations":** U5.0 after
  K3 and before K4; U5 parts alongside their K stages; the U6 order;
  the 1.0/1.x split in `docs/ROADMAP.md`.
* **2026-12-07, about 04:15 (user): "fold 1.x into 1.0".** Everything in
  this track ships in 1.0. The old 1.0/1.x split is now the order of work
  (`docs/ROADMAP.md`, parts A and B).
* **2026-12-07:** the CRT research is done (`docs/studio/CRT.md`). U4 is
  its units D0-D8, for 1.0; U4.1 is D9-D14, for 1.x. This follows the
  recommendation, which the user takes.
