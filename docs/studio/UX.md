# Ferrite UX audit and UI style guide (stage U0)

Written on 2026-12-07 for the U track (`UPLAN.md`). This file has three parts:

1. **The audit** (sections 1-10): ranked findings, the newcomer's first five minutes, consistency, discoverability, accessibility, responsiveness, a comparison with other tools, and the Machine menu's Hardware section.
2. **The U1 fix list**, sized (section 11).
3. **The UI style guide** (section 12). Every editor follows it, including the K-stage editors and the U5 graphics editors.

Screenshots are in `ux/`, referred to as **[ux/NN]**.

**What was audited**
- The binary is `target/agent-dock/release/ferrite`, built at **01:00 on 2026-12-07**, with the `library` and `ai` features and without `llvm`.
- The source is newer in places. These are not in the screenshots:
  - machine detection (`app/automodel.rs`, `ui/machine.rs`);
  - K3's animation editor;
  - the beeper preview;
  - M6's compiler work.
- The binary cannot read the newer manifests. `games/showcase` and `games/vector` fail with "unknown key 'models'" [ux/16].

---

## 0. Summary

**Ferrite already does things no other Spectrum tool does:**
- one window that is both a player and an IDE;
- the Controls tab, which shows the keys a game actually reads;
- live reload;
- the performance view;
- C and BASIC debugging by source line;
- an AI designer that drives the machine.

Its core is strong. The problems are mostly at the edges:
- **The keyboard has two owners and no rules for sharing it.** The Spectrum and the tools both want the same keys.
- **The first make-something path breaks outside a developer checkout.** The Game Kit template, the Kit demos and a path to edit a sprite are all missing or broken there.
- **Grey-on-grey text and colour-only signals** fail basic accessibility.
- **Errors and AI changes disappear or go unseen.** Toasts vanish after 5 s, and AI file changes are approved without a diff.
- **Automatic changes are hard to see and don't stay with their game.** Library and detection choices leak into the saved settings, and the Hardware menu explains nothing (§10).
- **The default studio layout squeezes the picture.**

### The ten most important findings

Full list: section 4. S1 = blocker, S2 = major, S3 = minor, S4 = polish. XS < 0.05 unit, S ≈ 0.1, M ≈ 0.25, L ≈ 0.5, XL ≥ 1.

| # | Finding | Sev. | Effort |
|---|---|---|---|
| 1 | In the studio, Tab (the Spectrum's EXTENDED MODE) moves egui's focus to a button. After that every Spectrum key is dropped until you click the picture. | S1 | M |
| 2 | The Game Kit template exists only in a source checkout: `kit_dir()` is a compile-time path. The Kit demos and Swarm in `games/` do not build when opened, because their generated `gen/` files are missing. | S1 | M |
| 3 | There is no path from a game's sprite to an editor. Changing the Kit demo's ship takes 13 or more actions and knowledge of the Kit's data format. | S1 | L |
| 4 | The debugger has no keys, and F10 (reset), F11 (fullscreen) and F5 (tape) sit where every IDE puts step over, step into and run. An IDE habit resets the machine. | S2 | M |
| 5 | Weak text is 2.6:1 contrast and inactive tab labels 2.7:1, and they carry the empty states, hints and help a newcomer reads. Colour alone carries meaning in the frame timeline, the memory map and the Statistics verdict; under deuteranopia and protanopia those colours merge [ux/22, ux/23]. | S2 | S (contrast) + M (colour) |
| 6 | The AI designer asks to change files without showing the change: a one-line summary and raw JSON. The start screen's "AI game designer" leads to "No game project: open or create one…" with no button. | S2 | M |
| 7 | Errors are toasts that last 5 s, cannot be clicked and leave no log. Many read `path: No such file or directory (os error 2)`. | S2 | M |
| 8 | The default docks are fixed at 360 + 500 pt. On the default 1113×888 window the picture gets 400 px (1.1×); on a 1280×800 laptop at 125 %, about 430 px. | S2 | S |
| 9 | Playing a library game changes the saved settings for good. Its hardware (Kempston mouse, TurboSound, ULAplus, AY on 48K) stays on for every later game, the default joystick is overwritten, every per-gamepad choice is cleared, and its model becomes the start-up machine. Machine > Hardware explains none of its options and hides conflicts, such as TurboSound doing nothing on a 48K without the AY (§10). | S2 | S |
| 10 | There is no screen-reader support (AccessKit is compiled out). Menus and dock tabs cannot be reached from the keyboard. | S2 | M |

### Newcomer step counts

Section 3 has the details.

| Goal | Path | Actions | Where people stall |
|---|---|---|---|
| Play a game | Start screen → Play Glimmerwood | **2** (click, then a key at the title) | Nowhere. This is the best path. |
| Play a game | Start screen → Open a file… → file dialog → open | **3-6** (drag and drop: 1) | A 48K-or-128K tape loads on the default 48K without AY music, and nothing says so (the binary predates machine detection). |
| Play a game | Start screen → Game library → search → result → Play | **7** | The library opens in a 360-pt side dock with the AI designer beside it. Play is below the list. Offline means nothing to show. |
| Find the controls | (automatic) | **0**: a 9-second hint names the keys and Shift+F1 | After the hint fades. In play mode the Help menu is hidden until the pointer reaches the top edge. |
| Make something | New project → Kit template → Create → Build & Run | **4** | In a release build the Kit template is missing, so only "Minimal" is left. |
| Change a line and see it | Files → main.asm → find the line → edit → Save | **+4** (11 total) | The assembler has no Find. Ctrl+S does nothing. F5 says "No tape inserted". |
| Change a sprite | Graphics studio → Sprites → draw → Export → match the Kit format → paste into `gen/sprites.asm` → Save | **≥ 13** | There is no link from the project to the editor, and the Kit format is undocumented in the UI. Most newcomers give up here. |

**U1 fix list:** 16 items, **about 3.75 units**. The Musts come to about 2.8 units, which fills U1's 2-3; the Shoulds (about 0.95) move to U3 or a U1b. Section 11.

**What only Ferrite does** (as far as the comparison found):
- the Controls tab's live view of what a game reads;
- live reload that patches a running game;
- run-ahead, and rollback netplay;
- an AI designer that drives the emulator;
- one-click library play with model, joystick and hardware set up;
- the performance view (cadence pass/fail, contention by routine, beam races, `;@ cost` contracts);
- built-in C and BASIC compilers, with breakpoint conditions written in the source language;
- a tracker and a beeper designer beside the emulator;
- a hardware test tape;
- play and studio in one window.

Section 9 has the details and the caveats. Klive IDE also has unit tests, reverse debugging, BASIC source debugging and templates.

---

## 1. Method and limits

### How the runs were done

- The binary ran headless only (`--headless --no-audio --test-ui`), under `nice -n 10`, one run at a time.
- **Sizes:**
  - the default window, 1113×888;
  - 1366×768 and 1280×800 at 125 %;
  - 1600×1000 and 1920×1080;
  - 2880×1800 at 200 %;
  - 3840×2160 at 150 %.
- **Isolation:**
  - Every run had its own `--config`, plus `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` and `HOME` under the scratch directory. Every run was therefore a true first run.
  - `PATH` was empty and D-Bus unreachable, so no AI CLI or keyring was touched. No `ANTHROPIC_*` variables were set.
  - Projects were built from copies of `games/` in scratch.
  - No network request was made. The library was only opened, never searched.
- **Hooks used:**
  - `--open-window`: `tab:*`, `start`, `help-menu`, `new-project`, `new-project-long`, `designer-approval`, `designer-claude-code`, `studio-export`, `music-play`, `project-run`, `project-tests`, `timeline-pick`, `source-*`;
  - `--play-glimmerwood`;
  - project folders and tapes on the command line;
  - `[ui.layout]` set in config files.
- **Contrast:** computed from the theme colours (`ui::style`, egui's dark defaults) and checked against pixels in the screenshots.
- **Colour blindness:** simulated with Machado et al. (2009) at full severity, in linear RGB. Differences are CIELAB ΔE.

### What could not be scripted headlessly

Each of these was audited from the code instead.

| Not scriptable | Why | Audited from |
|---|---|---|
| Menus other than Help | No hook opens them, and no pointer input | `ui/mod.rs` `menus()` |
| Clicks, typing, drag and drop of tabs, keyboard focus | `headless.rs` feeds no events | `app.rs` `key()` and `hotkey()`; egui 0.37 `memory/mod.rs` |
| Toasts, the unsaved-changes dialog, file dialogs | Raised only by `App` actions | `app.rs`, `ui/mod.rs` `confirm_modal` |
| Tape browser blocks, audio and CPU clock in Statistics | Headless never fills `Status::tape`, `audio`, `cpu_mhz` | `ui/tape.rs`, `overlay.rs` |
| `--studio-image` | Handled only by the windowed app | `ui/studio/*` |
| New project → Create | Needs a click | `project.rs` `create_named` |
| The memory map, graphics studio sub-tabs, the 3D model preview | Need clicks | `ui/debug/memory.rs`, `ui/studio`, `ui/model_preview.rs` |

### Proposal for U1: a small UI-scripting facility

This is item U1-13 in section 11. It is a proposal only and nothing was built.

- **`--script FILE` for `--headless` runs.** One step per line:
  - `click "Build & Run"`, `menu "File > Export > Tape as audio (WAV)…"`, `tab debugger`;
  - `key F5`, `key Ctrl+S`, `type "10 PRINT 1"`, `drag tab:library bottom`;
  - `wait 50` (frames), `wait-until text "Built in"`;
  - `shot NAME [crop=left|right|bottom|picture]`, `expect text "…"`, `expect focus picture`.
- **How it finds widgets.** Once AccessKit is on (U1-12), it looks them up by their AccessKit label. Until then it uses a label → rectangle map that `Ui` records each frame.
- **Input.** It feeds `egui::RawInput` events and the same `KeyEvent` path the app uses, so focus bugs like finding 1 are reproducible.
- **Status parity.** Headless runs fill `Status` with the emulation thread's own builder, so the tape, audio and CPU fields are no longer blank.

This lets the U1 checklist run as tests, and every future K or U editor can ship scripted screenshots.

---

## 2. Surface inventory

Each surface was seen at 1600×1000 unless the screenshot says otherwise. Empty means nothing loaded.

| Surface (how you reach it) | States seen | Shot | Notes |
|---|---|---|---|
| Start screen (first run; Help > Start screen) | play mode, studio, 1366×768 | 01, 06 | A clear Play / Make split. The footer lists F1, Shift+F1, F11, but not rewind (F8) or statistics. |
| Studio, first run | default window, 1366×768, 1280×800 at 125 %, 200 %, 150 % at 4K | 02-05 | HiDPI is crisp. The picture is small (F8). |
| Menu bar (File, View, Machine, Tape, Video, Audio, Input, Tools, Help; Disk on the +3) | Help menu only | 07 | No documentation link. Duplicated items: section 5. |
| Play mode with the controls hint, and the statistics overlay | loaded | 08, 09 | The hint is excellent. The overlay is developer-oriented. |
| Status bar | all states | 02, 17 | Model, speed, tape, badges, hint, Play mode. Every state has words, so it is colour-blind safe. |
| Controls tab (Shift+F1) | loaded game | 10 | Ferrite's best newcomer feature. The keycap labels go down to about 6 pt (F27). |
| Library (Ctrl+L) | empty, offline, wide, opened from play mode | 11, 12 | No network until you act. The narrow dock layout is cramped (F9). |
| AI designer | no project, approval waiting, Claude Code without the CLI | 13, 14 | Dead end without a project (F6); no diff (F6). |
| Project tab: New project, project, Files, Tests | empty, form, name too long, built, errors | 15, 16, 35 | The form is good (the 10-character check, suggestions). |
| Build output | empty, built (block table), error | 16, 17 | Errors link to file:line. |
| Assembler | example | 29 | No Find, no Ctrl+S, one file at a time. |
| Debugger (F6) | running | 19 | A good toolbar. The breakpoint column is clipped in the bottom dock. No keys. |
| Source | empty, stopped at a BASIC breakpoint with the profile on | 18, 26 | Excellent: call stack, locals, step back. The empty text says "C or BASIC" but asm works too. |
| Frame budget and frame timeline | Kit game | 21, 22 | Powerful. Colour-only categories (F11). |
| Statistics | Kit game, non-Kit game | 23, 24 | The verdict is in colour only. |
| Memory, Trace, Profiler | loaded, empty | 25 | Trace has no empty-state text. |
| Sound chip | AY playing | 26 | Clear. Volume bars are green only. |
| Graphics viewer, Printer | loaded, no printer | 32 | The printer icon is a missing glyph (tofu). |
| Graphics studio, sprite export | empty, export | 28 | Not connected to projects. |
| Music studio | demo song | 27 | "PT3 version 3. [6]" is an odd label. Undo and redo are icon-only. |
| Tape, Cheats, Netplay, DivMMC | empty | 30 | Good explanatory text. |
| Beta 128, Interface 1, Keys, About | empty | 31 | Keys is clipped in a 360-pt dock. About lists only 16K-Pentagon (no TC2048, no studio). |
| "This tool needs more room" | Music and Debugger in side docks | 20 | A good pattern. Keep it. |
| Hardware test tape | 48K result | 33 | Not reachable from the UI (F21). |
| Glimmerwood in the studio | loaded | 34 | |
| Machine > Hardware, the machine question, the Tape tab's "Machine:" line (newer than the binary) | code only | – | §10 |
| Unsaved-changes dialog, toasts, file dialogs, model preview | code only | – | |

---

## 3. The first five minutes

### 3.1 First run, with no configuration

- **What happens.** A 48K boots under the start screen card [ux/01]. The card offers:
  - **Play:** Open a file…, Game library, Play Glimmerwood;
  - **Make:** New project…, Open project…, AI game designer, Graphics studio, Music studio.
- **What works.** Any key or a click beside the card dismisses it. The copy is short and friendly, and it names the keys to remember.
- **Stall 1.** Pressing a key to dismiss the card is also the first thing a Spectrum owner does to "start" the machine. That works, but the key is swallowed (by design). Fine.
- **Stall 2.** The default window is 1113×888. If the user picks anything under Make, the studio opens and the docks take 860 of the 1113 points [ux/02]. The picture shrinks to 400 px, so the result looks broken rather than like an IDE.

### 3.2 Play a game

**A. Glimmerwood (2 actions).**
1. Click "Play Glimmerwood".
2. Press a key at the title.

In between, a 128K powers on and the tape loads at full speed (about 4-5 s). When the title appears, the hint "move O left, P right, Q up, A down · flare SPACE · pause H · Shift+F1: Controls" shows for 9 s [ux/08]. This is a model first experience.

**B. A tape file (3-6 actions, or 1 by drag and drop).**
1. Open a file….
2. Use the native dialog.
3. The tape auto-plays with fast load.

`hwtest.tap` and `vector.tap` ran on the default 48K [ux/33]. `glimmerwood.tap` loaded on the 48K, so the game runs without its AY music and nothing says so. The in-flight machine detection should cover this: check it against this flow in U1.

**C. The game library (7 actions).**
1. Game library. Play mode becomes the studio, with the library in the 360-pt left dock and the AI designer and assembler in the right dock [ux/11].
2. Click the search box.
3. Type a title.
4. Press Enter.
5. Click a result.
6. Scroll: in a narrow dock the details are below the list.
7. Click Play. The game downloads, the model, joystick and hardware are set up, and Ferrite goes back to play mode.

Stalls:
- The cramped layout, and a right dock full of developer tools beside a player's task.
- With no network or Offline mode, the empty list says only "Type a title and press Enter, or try Random." There is no offline catalogue or recent-games fallback until you have played something [ux/12].

### 3.3 Find the controls

- **Automatic (0 actions).** The start-of-game hint shows over the picture in play mode, or in the status bar in the studio, with "Shift+F1: Controls".
- **The Controls tab** [ux/10] has three sections:
  - this game's keys;
  - **what it reads now**: the half-rows and joystick ports the program polled, lit on a drawn Spectrum keyboard;
  - your keyboard's mapping.

  No other emulator found does this.
- **Stall.** After the hint fades there is no visible cue in play mode. The menu bar appears only when the pointer reaches the top edge. Help > This game's controls exists. Suggestion: the play-mode badge area shows a small "Shift+F1 controls" for games whose controls were found, until the first Shift+F1.

### 3.4 Make something

**Steps.**
1. Start screen → New project…. The studio opens with the form [ux/15].
2. Name. Optional; the form checks the 10-character tape limit and suggests a shorter name.
3. Create project. The project opens, and the toast "Created … in …" appears.
4. **Build & Run.** The tape loads into the machine with fast load.
5. Change a line:
   1. Files → main.asm. The Assembler tab takes the right dock.
   2. Find the line by scrolling: **no Find, no go-to-line**.
   3. Edit.
   4. Click Save. Live reload writes the changed bytes into the running game.

   That is 4 more actions, 11 in total counting the start screen and typing.
6. Change a sprite. The Kit demo's sprites are generated asm (`gen/sprites.asm`, made by `ferrite_games::demo::assets()`). The project's Files tree opens `.asm` in the assembler and says "Ferrite does not open this kind of file here" for images. The real path:
   1. Tools > Graphics studio.
   2. Sprites.
   3. Draw.
   4. Export.
   5. Set the label, pre-shifts, mask and byte order so they match the Kit's format.
   6. Insert into the assembler.
   7. Open `gen/sprites.asm`.
   8. Replace the block.
   9. Save.

   That is 13 or more actions, with format knowledge the UI does not give. **This is where newcomers stop.** K3's animation editor and U5.0's asset format are the real fix. U1 adds the link and the explanation (U1-8).

**Stalls along the way:**
- **No Kit template in a release.** `project::kit_dir()` reads `env!("CARGO_MANIFEST_DIR")/../../games/kit` (`project.rs:219`). On a user's machine the form shows "(the Game Kit is not in this build's repository)" and only "Minimal" remains.
- **The example projects don't build when opened.** `games/kit/demo`, `demo-c`, `demo-bas` and `games/swarm` fail with `gen/notes.asm: No such file or directory (os error 2) (included from data.asm:5)` [ux/16]. Only the template copies `gen/`.
- **Ctrl+S** in the assembler does nothing: the text edit has focus, so the app drops the key, and there is no save shortcut.
- **F5**, the IDE "run" key, toasts "No tape inserted" or toggles the tape.
- **The C and BASIC compilers have no template.** The Kit's C and BASIC demos exist, but the form offers only asm.

### 3.5 The AI designer as a first step

- **The dead end.** The start screen sells "AI game designer: Claude builds the game with you (your API key)". The tab then says, in orange, "No game project: open or create one in the Project tab." There is no button [ux/13].
- **The key.** With no key, the first clue is the Settings form ("API key: none (ANTHROPIC_API_KEY, or the Anthropic CLI's login)").
- **The data notice.** "Messages… are sent to Anthropic and billed to your API key. OK" is good: clear and up front.
- **Fix:**
  - "New project" and "Open project" buttons in the designer.
  - Let the first message create a project from the Kit template, after asking.
  - Make "Set up a key or log in" the empty state when no brain is configured.

---

## 4. Findings, ranked

Severity, then reach. Effort: XS < 0.05 unit, S ≈ 0.1, M ≈ 0.25, L ≈ 0.5, XL ≥ 1. "U1-n" is the fix item in section 11.

| ID | Finding | Sev. | Effort | Where in the code | Shot | Fix |
|---|---|---|---|---|---|---|
| F1 | **Tab steals the Spectrum's keyboard in the studio.** egui receives every key first (`app.rs` `window_event` → `on_window_event`). With nothing focused, Tab gives focus to the first focusable widget (egui `memory/mod.rs`, "nothing has focus and the user pressed tab"). From then on, `key()` drops every Spectrum key because `egui_wants_keyboard_input()` is true (`app.rs:509`). Tab is EXTENDED MODE (`input/keyboard.rs:181`), so typing BASIC in the studio silently stops working. Found in the code; confirm with U1-13. | S1 | M | `app.rs:475-514`, `input/keyboard.rs` | – | U1-1 |
| F2 | **The Game Kit template exists only in a dev checkout.** `kit_dir()` is a compile-time path. The Kit demos and Swarm in `games/` don't build when opened, because their generated `gen/` is missing; the error is a raw OS error. | S1 | M | `project.rs:211-222, 472-494`; `zx-pack/src/include.rs:107` | 15, 16 | U1-6 |
| F3 | **No route from a game's sprite to an editor.** The Files tree has no "edit in graphics studio", and the Kit's sprite format isn't explained anywhere in the UI (§3.4). | S1 | L | `ui/project_files.rs:42-51`, `ui/studio/*` | 28 | U1-8 now; K3/U5.0 for the full fix |
| F4 | **Debugger key conflicts and no debugger keys.** F10 = reset, F11 = fullscreen, F5 = tape, F9 = pause. Klive, VS Code and DeZog use those for step over, step into, run and breakpoint, so a reflexive F10 resets the machine mid-debug. Step, Over, Out, Back, To cursor and Frame are mouse-only. | S2 | M | `app.rs:541-590`, `ui/debug/mod.rs:240-270`, `ui/debug/source.rs` | 18, 19 | U1-2 |
| F5 | **Low-contrast text.** Weak text (empty states, hints, help lines, footers) is 2.6:1; inactive tab labels 2.7:1; disabled buttons 2.3:1; hint text in fields 2.7:1. 63 places combine `.small()` (11 pt) with `.weak()`. | S2 | S | `ui/mod.rs:1680` `style()` (no `weak_text_color`) | 02, 12 | U1-3 |
| F6 | **AI changes without a diff; the designer is a dead end without a project.** The approval card shows the tool name and a summary ("Replace main.asm (412 lines, now 437)…"). Tool cards show raw JSON input. "Always allow edits" sits next to Deny. | S2 | M | `ui/designer.rs:886-945`, `:803` | 13, 14 | U1-7, U1-6 |
| F7 | **Errors evaporate.** Toasts last 5 s, are not clickable, have no history, and show their level by colour only. Most errors are `{path}: {io error}` with no fix suggested (about 25 sites in `app.rs`). | S2 | M | `ui/mod.rs:384-395, 873-895`; `app.rs` `toast(Level::Error…)` | – | U1-4 |
| F8 | **The default studio layout starves the picture.** Docks are 360 + 500 pt whatever the window size, and the AI designer is open on the right for everyone. Picture widths: 400 px at 1113×888, 569 px at 1366×768, about 430 px at 1280×800 at 125 %. | S2 | S | `config.rs:814-840` | 02-04 | U1-5 |
| F9 | **The library is squeezed.** It opens in the 360-pt left dock: below 640 pt the list sits above the details, and Play is off-screen. The rest of the studio surrounds it with developer tools, even when opened from play mode. | S2 | S | `ui/library.rs:467`, `ui/dock.rs:76` (home Left) | 11 | U1-5 |
| F10 | **Colour-only meaning in the performance and memory views.** Timeline categories (busy, contended, update start and end, border, beeper) collapse under protanopia (minimum ΔE 7.9) [ux/22]. The memory map's read, write and execute are blue, red and green (write vs execute ΔE 13 under deuteranopia). The Statistics verdict (Game and Budget lines) is green, amber or red with no word [ux/23]. "Busy" is red in the bars and green in the timeline on the same tab. | S2 | M | `ui/debug/timeline.rs:24-34`, `budget.rs:25-29, 95-109`, `memory.rs:223`, `overlay.rs:18-20` | 21-23 | U1-3 |
| F11 | **No screen readers.** `egui-winit` is built with `default-features = false` and without `accesskit`, and egui's `accesskit` feature is off. Custom-painted widgets (dock tabs, the drawn keyboard, the timeline, the tracker grid, the canvas) set no `widget_info`. | S2 | M | `crates/ferrite/Cargo.toml:30-31`, `ui/dock.rs` | – | U1-12 |
| F12 | **Menus and tabs are mouse-only.** There are no menu mnemonics, F10 can't open the menu (it resets), and dock tabs are not focusable. From the keyboard you can reach F4 Tape, F6 Debugger, Shift+F1 Controls, Shift+F12 Statistics and Ctrl+L Library, and nothing else. | S2 | M | `ui/mod.rs:922`, `ui/dock.rs` | – | U1-2, U1-12 |
| F13 | **The assembler lacks editor basics:** no Find, no go-to-line, no Ctrl+S, one file at a time. (U7 is the full editor; these are table stakes now.) | S2 | S | `ui/assembler.rs:450-500` | 29 | U1-9 |
| F14 | **Build runs on the UI thread** (`ProjectWindow::build` → `p.build()`). Dodge builds in 18 ms, but the C and Kit builds and the AI's builds freeze the whole UI and the picture while they run. | S3 | S | `ui/project.rs:206-216` | – | later (with M6) |
| F15 | **No settings window.** Settings are spread over the Machine, Video, Audio and Input menus (sliders inside menus), the designer's Settings and the library toolbar. There is no search and no per-section reset (only the CRT/PAL "Defaults"). | S3 | M | `ui/mod.rs:1055-1480` | – | done (U3: File > Settings, `ui/settings.rs`) |
| F16 | **Duplicated and scattered menu items:** "Issue 2 keyboard" (Machine > Hardware and Input), "Kempston mouse" (both), the statistics overlay (View and Video, worded differently), "Controls" (Tools and Help), Netplay under File. | S3 | XS | `ui/mod.rs:1211-1213, 1387, 1465-1478, 1530, 1588, 1645` | – | U1-10 |
| F17 | **Terms differ for the same thing:** Project / Game project; AI designer / AI game designer; Library / Game library; Tape / Tape browser; Source / Source (C, BASIC); "window" for tabs. Table in §5.1. | S3 | S | many | – | U1-10 |
| F18 | **Strong features are hidden:** the "performance view" has no name in the UI; the hardware test is not in the UI; WAV export is two levels deep and disabled until a tape is in; step-back history only starts once the debugger is open; rewind is absent from the start screen. §6. | S3 | S | `ui/mod.rs`, `ui/start.rs` | 07 | U1-11 |
| F19 | **The Help menu has no documentation**, no keyboard reference by name (it's called "Keys"), and no "report a problem" or "what's new". | S3 | XS | `ui/mod.rs:1587-1612` | 07 | U1-10 |
| F20 | **Narrow docks clip without ellipsis.** The Keys table is clipped mid-word in the left dock; the debugger's breakpoint column in the bottom dock. | S3 | S | `ui/overlay.rs:747`, `ui/debug/mod.rs` | 19, 31 | U1-5 |
| F21 | **The hardware test tape is only a file in `games/hwtest`.** No menu runs it or writes it as WAV for a real machine. | S3 | XS | – | 33 | U1-11 |
| F22 | **Inconsistent ellipses.** "Game library…", "Netplay…", "Tape browser…" and "DivMMC…" open tabs (no further input), while "Record input (RZX)" starts at once yet shows "…" when disabled. | S4 | XS | `ui/mod.rs:936, 1026-1035, 1216-1234, 1264` | – | U1-10 |
| F23 | **A missing glyph.** The Printer tab's icon 🖨 (U+1F5A8) is in none of egui's fonts and shows as tofu. No test checks icon coverage. | S4 | XS | `ui/dock.rs:99` | 32 | U1-10 |
| F24 | **About is out of date:** "16K, 48K, 128K, +2, +2A, +3 and Pentagon". It omits the TC2048 and the studio, and has no build date, licences or credits list. | S4 | XS | `ui/overlay.rs:776-787` | 31 | U1-10 |
| F25 | **Undo is uneven.** Sprites and the tracker have Ctrl+Z/Y; the font editor has buttons only; tiles, the converter settings, the memory editor, "New test for…" (appends to a file) and AI edits have none. | S3 | M | `ui/studio/*`, `ui/debug/memory.rs`, `ui/project_tests.rs` | – | style guide §12.10; per editor |
| F26 | **Number formats vary:** "70908 T-states per frame" vs "70,908 T"; "100%" vs "100 %"; KB vs MiB; "2x" vs "×94 000". §5.6. | S4 | S | `ui/debug/budget.rs`, `ui/overlay.rs`, `ui/project.rs` | 21, 24 | U1-10 (formatters) |
| F27 | **Tiny text.** The drawn keyboard's multi-letter keycaps are `key × 0.24` (about 6-7 pt); the tracker uses 9 pt; the timeline 10 pt. | S3 | XS | `ui/controls.rs:383`, `music/tracker.rs:316`, `debug/timeline.rs:263-286` | 10, 27 | U1-3 |
| F28 | **egui's own Ctrl+= / Ctrl+− / Ctrl+0 UI zoom is live but undocumented and not saved.** In positional mode Ctrl is SYMBOL SHIFT, so Ctrl+0 (SYMBOL SHIFT+0, "_") also resets the zoom. There is no UI text-size setting. | S3 | S | egui `Options::zoom_with_keyboard` (default on) | – | U1-12 |
| F29 | **Unknown manifest keys are fatal** ("manifest line 11: unknown key 'models'"), so a project from a newer Ferrite won't open in an older one. Warn and ignore instead. | S3 | XS | `zx-pack/src/manifest.rs:578` | 16 | later (zx-pack owner) |
| F30 | **Trace has no empty-state text**; the Source empty state says "C or BASIC" but asm also works; Build output's empty state offers no button. | S4 | XS | `ui/debug/trace.rs`, `ui/debug/source.rs`, `ui/project.rs:441` | 25, 26 | U1-10 |

Findings H1-H8, on the Machine menu's Hardware section, are in §10.2. Four are S2 and rank with F5-F13: H2 (no explanations), H3 (silent conflicts), H4 (library and detection choices leak into the saved settings) and H5 (automatic changes are hard to see).

---

## 5. Consistency

### 5.1 Terms

| Concept | Names in the UI today | Use |
|---|---|---|
| A game project | Project (tab), Game project (Tools), New game project… (File), New project… (start screen), project (designer) | **Project** in tabs and buttons; "game project" only in prose where it's ambiguous |
| The AI | AI designer (tab), AI game designer (Tools, start screen), the designer (cards), Brain | **AI designer**; "Brain" → **Model** (Claude API, Claude Code, Codex) |
| The game library | Library (tab), Game library… (File, start screen) | **Game library** in menus, **Library** on the tab |
| The tape deck | Tape (tab), Tape browser… (Tape menu, F4), "📼 tape in" | **Tape** |
| Performance tools | Frame budget, Statistics, frame timeline, "performance view" (docs only) | One **Performance** group: Performance > Statistics, Performance > Frame budget and timeline |
| Source debugging | Source (tab), Source (C, BASIC) (Tools) | **Source** (it covers asm too) |
| Keyboard reference | Keys (tab), This game's controls, Controls | **Controls** (this game), **Keyboard shortcuts** (Ferrite's keys) |
| Graphics | Graphics viewer (memory as pixels), Graphics studio | **Memory graphics** (viewer), **Graphics studio** |
| Sound | Sound chip (registers), Music studio | **AY registers**, **Music studio** |
| Containers | "window" ("Open in the assembler window", "Show the import window"), tab, dock | **Tab** and **dock** only; no floating windows exist |
| Build actions | Build, Build & Run, "Run" (comments, hooks), Assembler's Run and To memory | **Build**, **Build & Run**; the assembler keeps **Run** (it runs this file) |

### 5.2 Layout and spacing

- **What's already consistent:**
  - one spacing setting (`item_spacing` 8×5, `button_padding` 8×3, interaction height 22);
  - 8-pt dock margins and a 28-pt tab strip.
- **Where tabs differ:**
  - **Toolbars.** Project uses icon+text buttons (🔨 Build, ▶ Build & Run). Assembler uses text only. The music studio mixes icons, text and icon-only (↩ ↪).
  - **Section headings.** The New project form uses CAPS labels (`project.rs:480`). Controls uses 15-pt strong. Statistics uses monospace labels.
  - **Status lines.** Project has a weak status paragraph. The debugger has a dense monospace line.
- Section 12 sets one tab anatomy.

### 5.3 Icons

- **Today:** monochrome emoji from egui's fonts (93 distinct non-ASCII glyphs; one is missing, F23). Icons are mostly paired with text.
- **One icon, two meanings:** 📄 is both Instructions and Source.
- **Icon-only buttons:** music undo and redo; the dock fold arrows (they have tooltips).
- §12.5 has the icon table and rules.

### 5.4 Button order and dialogs

- **Unsaved changes:** Save… / Don't save / Cancel. Esc cancels.
- **The AI approval card:** Allow / Deny / Always allow edits.
- **New project:** Create project / Cancel.
- The order is consistent: primary first, Cancel last. Keep it and write it down (§12.9). One exception: "Always allow…" should not sit next to Deny without a gap. Move it behind a "…" or below.

### 5.5 Shortcuts

**Current map** (from `app.rs` `hotkey()` and the tabs):

| Key | Ferrite | Fuse (de-facto Spectrum) | Klive / VS Code / DeZog |
|---|---|---|---|
| F1 / Shift+F1 | Play↔Studio / Controls | menu | help |
| F2 / Shift+F2 | Quick save / next slot | save snapshot | rename |
| F3 | Quick load | open | find next |
| F4 | Tape tab | options | stop (Klive) |
| F5 | Tape play/stop | **reset** | **run / continue** |
| F6 / Shift+F6 | Debugger / DivMMC NMI | write tape | – |
| F7 (hold) / Shift+F7 | Fast-forward / toggle | open tape | build (VS) |
| F8 (hold) | Rewind | tape play | – |
| F9 / Shift+F9 | Pause / turbo | machine select | **toggle breakpoint** |
| F10 / Shift+F10 | **Reset** / hard reset | **exit** | **step over** |
| F11, Alt+Enter | Fullscreen | – | **step into** (Shift+F11 out) |
| F12 / Shift+F12 | Screenshot / Statistics | – | go to definition |
| Ctrl+L | Library (Ctrl is also SYMBOL SHIFT) | – | – |
| Ctrl+Alt | Release mouse | – | – |
| Ctrl+Z/Y | Sprites, tracker, assembler text (egui) | – | undo/redo |
| Ctrl+Enter | Designer send | – | – |
| Ctrl+= / − / 0 | egui UI zoom (hidden) | – | zoom |

**Conflicts:**
- **Fuse users:** F10 (exit in Fuse) resets here; F5 (reset in Fuse) plays the tape. A Fuse user's F3 ("open") quick-loads a slot and silently replaces the game.
- **IDE users:** F5, F9, F10 and F11 all collide (F4).
- **Ctrl is SYMBOL SHIFT,** so on Linux and Windows there is no Ctrl+O, Ctrl+S or Ctrl+Q. Only Ctrl+L exists, and it is an exception to that rule.
- **Text fields:** F-keys fire even while you type in a text field. That is intended, but it means F5 in the assembler toggles the tape.
- **Docs:** the README's key table lists F6 twice.

§12.11 has the scheme that resolves these.

### 5.6 Messages and numbers

| Seen | Problem | Rewrite (rules in §12.8) |
|---|---|---|
| `gen/notes.asm: No such file or directory (os error 2) (included from data.asm:5)` | Raw OS text; no fix suggested | "Can't find gen/notes.asm (included from data.asm, line 5). It is a generated file: open the project from File > New project (Game Kit) or run Build assets." |
| `/…/ferrite-game.toml: manifest line 11: unknown key 'models'` | Fatal for a harmless key | "ferrite-game.toml line 11: 'models' is not known to this version; ignored." (warning) |
| `{path}: {e}` (about 25 toast sites) | Path first, cause buried | Lead with what failed ("Couldn't open game.tzx: the file is not a tape (bad header)"). |
| "No game project: open or create one in the Project tab." | Correct, but no action | Add **New project** and **Open project** buttons. |
| "Video recording needs ffmpeg on the PATH (https://ffmpeg.org); it was not found" | Good: says what and how | Keep as the model. |
| "TR-DOS disks need the Beta 128 (Machine > Hardware > Beta 128…)" | Good | Keep; make the menu path a button. |
| "70908 T-states per frame" / "70,908 T" / "69888 T" | Three formats | "70,908 T" (§12.13) |
| "100%" (4×) / "100 %" (26×) | Mixed | "100 %" (French spacing is the house style; keep it) |
| "128 KB", "3.2 KB", "MiB" | Mixed | KB = 1024 everywhere ("KB", "MB"); drop MiB |
| "2x", "4096x", "×94 000", "× speed" | Mixed | "×2", "×4096", "×94,000" |

---

## 6. Discoverability

| Feature | Where it is now | Clicks from a cold start | Make it findable |
|---|---|---|---|
| Performance view | Tools > Frame budget, Tools > Statistics, Shift+F12; the name appears nowhere | 2 | A **Performance** submenu. A status-bar budget chip for Kit games ("budget 41 %") that opens it. |
| Step back | Debugger "◀ Back" and "◀◀ Frame"; Source "Step back". History exists only while the debugger is open ("history 0 frames") | 2 + open the debugger first | Say "step back keeps 20 s once the debugger is open" in the toolbar tooltip. Alt+F10/Alt+F11 keys (§12.11). Mention rewind (F8) on the start screen. |
| Rewind | F8 (hold); Machine > Rewind | 0 if you know | Add "F8 rewind" to the start-screen footer and play-mode hint rotation. |
| AI designer | Start screen, Tools, default right dock | 1 | Remove the dead end (F6). |
| Live reload | Project tab checkbox, on by default; works after Build & Run | 0 | A toast or status chip "Live reload: 3 bytes patched" each time. Today it's a line in the Project tab. |
| Hardware test | Not in the UI | n/a | Help > **Hardware test tape**: Run here, Export WAV for a real Spectrum, README. |
| WAV export | File > Export > Tape as audio (disabled without a tape) | 3 | Also in the Project tab ("Export WAV…") and the Tape tab. |
| Controls "what it reads now" | Shift+F1 | 1 | Already good. Add the tab to the play-mode menu bar's right side next to "🔨 Studio". |
| Graphics viewer as a sprite ripper | Tools > Graphics viewer | 2 | Rename "Memory graphics"; add "Rip sprite to Graphics studio". |
| View > Tabs (every tab, with icons) | View menu | 2 | Good. Make it the command palette's source (§12.11). |
| Run-ahead, turbo, native BASIC | Machine menu | 2 | Fine for experts. Keep the turbo badge. |

---

## 7. Accessibility

### 7.1 Contrast (WCAG 2.x, AA: 4.5:1 for text, 3:1 for large text and UI parts)

Background is the panel fill (32, 34, 39) unless noted. The rendered pixels were sampled from [ux/02] and match the computed values (weak text renders as (97, 98, 100)).

| Text | Colour | Ratio | AA |
|---|---|---|---|
| Body text (egui default) | 140 grey | 4.7:1 | pass (barely) |
| **Weak text (`.weak()`)** | 140 at 60 % → (97, 98, 100) | **2.6:1** | **fail** |
| Weak text on popups | (99, 100, 103) on (38, 41, 47) | 2.5:1 | fail |
| **Inactive tab labels** (strip fill (25, 27, 31)) | (94, 95, 96) | **2.7:1** | **fail** |
| Disabled button label | (103, 105, 108) on (48, 52, 60) | 2.3:1 | fail (exempt if truly disabled; still unreadable) |
| Placeholder text in fields | (92, 92, 94) on (20, 21, 25) | 2.7:1 | fail |
| Button label | 215 on (48, 52, 60) | 8.7:1 | pass |
| Strong / headings | white | 15.9:1 | pass |
| Selected toggle | white on (46, 98, 160) | 6.2:1 | pass |
| Hyperlink | (110, 175, 255) | 7.0:1 | pass |
| Warning text | (255, 176, 70) | 8.8:1 | pass |
| Error text (egui default red) | (255, 0, 0) | 4.0:1 | fail |
| Toast error | (255, 120, 110) on (38, 41, 47) | 5.7:1 | pass |
| Stats GOOD / WARN / BAD | (120, 220, 140) / (255, 200, 90) / (255, 120, 100) | 9.4 / 10.4 / 6.2 | pass |
| Asm comment | (120, 140, 120) on (26, 28, 32) | 4.7:1 | pass |
| AI approval badge | black on (255, 170, 60) | 11.1:1 | pass |

**Fix:**
- Set `visuals.weak_text_color` to about (150, 152, 158): 5.6:1 on the panel.
- Raise inactive tab text to the same colour.
- Raise placeholder text to at least 4.5:1.
- Use an error token with at least 4.5:1 (§12.4).

### 7.2 Colour blindness

Simulated deuteranopia and protanopia on the frame budget, timeline, statistics and source heat map [ux/22, ux/23]:

| Palette | Normal min ΔE | Deuteranopia | Protanopia | Verdict |
|---|---|---|---|---|
| Stats GOOD/WARN/BAD | 51.7 | 16.2 (good vs bad) | 25.0 | Weak; no words |
| Timeline busy / contended / update start / update end | 32.0 | 16.2 | **7.9** (contended vs update end) | Fails |
| Memory map read / write / execute | 112 | **13.2** (write vs exec) | 53.5 | Fails for deuteranopes |
| **Proposed status set (§12.4)**: ok (64, 200, 160), warn (240, 210, 60), error (255, 110, 70) | 65.6 | 24.9 | 30.6 | Pass, always with an icon or word |

The status bar and badges are safe: every state has words ("paused", "stopped", "● REC", "NET host: connected"). The hardware test's on-screen PASS/SKIP is also safe, because it uses words [ux/33].

### 7.3 Text size

- **Styles today:** Body 13.5 pt, Button 13.5, Monospace 12.5, Small 11, Heading 18.
- **Smallest found:**
  - the keycap labels at `key × 0.24` (about 6.5 pt at the default dock width);
  - the tracker grid at 9 pt;
  - the dock close glyph and timeline labels at 10 pt.
- **Rule:** 11 pt minimum, and 11 pt only for secondary text that also passes 4.5:1 (§12.3).
- **No text-size setting.** egui's Ctrl+=/− zoom works but is hidden and not saved (F28).
- **HiDPI is right.** Sizes are in points, so 200 % [ux/05] and 4K at 150 % are crisp with the same layout.

### 7.4 Keyboard-only use

- **Play:** fine. F-keys cover pause, rewind, save and load slots, reset, fullscreen and Controls.
- **The studio: not usable without a mouse.**
  - There is no way into the menu bar.
  - Dock tabs can't take focus.
  - Debugger stepping has no keys.
  - Tab focus navigation exists in egui, but it collides with the Spectrum (F1).
- **Fix:** the focus model, a command palette and the debugger keys (§12.11, U1-1 and U1-2).

### 7.5 Screen readers

- **What egui offers.** egui supports AccessKit: Windows UI Automation, macOS NSAccessibility, and Linux AT-SPI through `accesskit_unix`. It needs egui's and egui-winit's `accesskit` features. Built-in widgets (buttons, labels, checkboxes, sliders, text edits, menus) then expose role and label for free. Painted widgets must call `response.widget_info(|| WidgetInfo::labeled(…))`.
- **What Ferrite has.** Both features are off (F11), so nothing is exposed. ZEsarUX is the only compared emulator with accessibility work: menus read by text-to-speech and print traps sent to TTS.
- **Steps for Ferrite:**
  1. Turn the features on.
  2. Label the dock tabs, the drawn keyboard, the timeline, the tracker cells and the canvases.
  3. Announce toasts with `Event::Announce`-style messages via `ctx.accesskit_node_builder` (the egui API name varies by version).
  4. Later: a "speak the Spectrum screen's text" option using the ROM print hook, as ZEsarUX does.

---

## 8. Responsiveness

- **Method.** Headless runs, Gauges (a Kit game at 100 % busy) running, 500 and 3500 frames each. The per-frame time is the difference divided by 3000, so start-up cancels out.
- **What that covers.** It includes emulation, egui layout and tessellation, and Vulkan rendering, but not window-system input.
- **The machine.** A fast desktop (Ryzen-class, 32 threads, RX 9070 XT). Expect three to five times these on a low-end laptop.

| Layout | Per frame (all) | Emulation | Render | UI ≈ |
|---|---|---|---|---|
| Play mode | 0.19 ms | 0.06 | 0.04 | 0.09 ms |
| Studio, default tabs | 0.20 ms | 0.06 | 0.04 | 0.10 ms |
| Studio: Library + AI designer + Statistics (520-pt bottom dock) | 0.21 ms | 0.06 | 0.04 | 0.11 ms |
| **Studio: Controls + Memory + Frame budget with timeline (520 pt)** | **0.78 ms** | 0.06 | 0.05 | **0.67 ms** |
| Same at 3840×2160, 150 % | 1.08 ms | 0.06 | 0.09 | 0.93 ms |

Recording performance data (Statistics or the timeline visible) costs about 0.15 ms of emulation per frame (0.09 → 0.23 ms in play mode with the overlay).

**Conclusions:**
- The UI is cheap. The frame timeline is the heaviest panel, at about 0.6 ms.
- Nothing threatens the 20 ms frame, except the synchronous Build (F14) and a big Kit or C build on a slow machine.
- **Rule for new editors** (§12.16): build work, compression (ZX0), conversion and AI calls run on workers. A tab's UI pass stays under 1 ms at 1600×1000 on this class of machine.

---

## 9. Comparison with other tools

This section comes from public docs, manuals, READMEs and changelogs, read on the web. There were no hands-on runs. Sites that could not be read: the ZX Paintbrush site (TLS), the Multipaint manual PDF (403), and Vortex Tracker's key documentation.

### What each does better than Ferrite

| Tool | What it does better | Adopt? |
|---|---|---|
| **Fuse** | The de-facto F-key map (F2 save, F3 open, F5 reset, F7 tape, F9 machine, F10 exit). Breakpoints on port read/write and on time (T-states into the frame). Poke finder → double-click sets a write breakpoint. RZX insert/rollback. | Respect F2/F3 semantics. Add time and port breakpoints and a poke finder later. |
| **ZEsarUX** | Accessibility (TTS for menus and game text, joystick-only UI, on-screen keyboards). Infinite-lives finder. BASIC variables and GOSUB stack viewer. Paste as keystrokes. A remote-control protocol (DeZog uses it). About 56 machines. | **Yes** for TTS and the on-screen keyboard (U-later). Paste as keystrokes is cheap. |
| **SpecEmu** | Click the picture to break on that screen or attribute address. Cell readout under the mouse. Slow-motion beam drawing. Drop a TRD on the title bar → offers Pentagon. | Picture-click breakpoints fit the Source and Debugger tabs. |
| **Spectaculator** | Polish: a virtual keyboard, overlays, HiDPI and multi-monitor; curated game sets on mobile. | Ferrite's library and start screen compete. A virtual keyboard overlay is worth adding (touch, accessibility). |
| **Retro Virtual Machine** | Animated cassette deck with a counter. Search inside dropped ZIP collections. Notices naming the keyboard-joystick keys and the gamepad that connected. | Tape-deck feedback and the joystick notice are cheap delight. |
| **Klive IDE** | A chained Get Started tutorial. Templates per machine. A machine picker with a filter and favourites, and a clickable machine name in the status bar. Pop-out panels across monitors. Full reverse debugging with rebindable keys (F5, F10, F11, Alt+ for reverse). Code coverage. Klive Script. | **Yes:** the clickable machine chip, the debugger key set (§12.11), lessons (U3). |
| **SpectNetIDE** | Tape File Explorer, a BASIC listing view, T-cycles between stops including contention. | A BASIC listing view of the program in memory is a small win. |
| **ZX Basic Studio** | Pre- and post-build hooks; launch an external emulator. | Build hooks later (zx-pack). |
| **DeZog** | VS Code's debugger: hover values, watches, coverage colouring. WPMEM, ASSERTION and LOGPOINT comments in the source. Auto memory views for HL and DE. | Source-comment watchpoints and asserts would suit Ferrite's `;@` contracts. |
| **Multipaint** | Clash enforced while drawing (illegal strokes blocked, cells primed). Middle-click pipette, wheel zoom, a spare page. | **Yes** in U5.2 (clash studio) and §12.15. |
| **ZX Paintbrush** | Attribute-aware drawing and map editing (v2.6). | U5.4. |
| **Vortex Tracker II** | A "keep everything" TXT save beside the compact PT3; TurboSound two-module sync. | Ferrite saves both formats already. |
| **Arkos Tracker 2/3** | Graphical instrument bars with typed values. Players with speed/size trade-offs. Assembler "source profiles" (label prefix, ORG). A theme editor. CLI export. | U6: instrument bars; export profiles for the Kit. |

### What Ferrite does that none of them do (as far as found)

- The **Controls tab**: what the running game actually reads, on a drawn Spectrum keyboard.
- **Live reload** that patches changed bytes into the running machine and keeps its state.
- **Run-ahead**, and **rollback netplay**.
- An **AI designer** that builds, runs and inspects the game in the emulator on screen.
- **One-click Play from ZXDB** with automatic model, joystick and hardware set-up. ZEsarUX can browse online games, but it was not found to set anything up.
- The **performance view**: cadence histogram with PASS/FAIL, contention by routine and by memory, beam races, `;@ cost` contracts timed live, scheduler tasks.
- **Built-in C and BASIC compilers** with source-level debugging, breakpoint conditions in the source language and typed locals. Klive has BASIC source debugging and bundles Boriel's compiler, but has no C compiler and no conditions in source syntax.
- A **PT3 tracker and a beeper-effects designer** inside the emulator and IDE.
- A **hardware test tape** for comparing the emulator with real machines.
- **One window** that switches between player and studio (F1).

Not unique (do not claim): Z80 unit tests (Klive, DeZog, SpectNetIDE), reverse debugging and rewind (Klive, ZEsarUX, DeZog), project templates (Klive), CRT shaders (RVM), sprite editors.

### Conventions to respect

- **Fuse's snapshot keys.** F2 (save) and F3 (open/load) agree with Ferrite in spirit. Keep them.
- **The debugger's IDE keys:** F5, F10, F11, Shift+F11, with Alt+ for reverse (Klive). §12.11 makes them active while the machine is stopped in the debugger.
- **Tracker note entry.** Two rows (Z-row lower octave, Q-row upper) are already used.
- **Paint tools:** Ctrl+Z, wheel zoom, middle-click pick; see §12.15.

---

## 10. The Machine menu's Hardware section

Added at the user's request.

**Sources.** All from the source as of 02:48, because:
- the 01:00 binary predates machine choice: none of its strings ("Which machine for this tape?", "Detect machine for this tape") are in it;
- the menu can't be opened headlessly.

**Files read:**
- `ui/mod.rs:1205-1262` (the submenu);
- `config.rs` and `zx/src/lib.rs:228-272` (the options);
- `zx/src/machine.rs:277-308` and `zx/src/bus.rs` (how they apply);
- `zx/src/machine_hint.rs`, `app/automodel.rs` and `ui/machine.rs` (machine choice);
- `library.rs:373-437`, `ui/library.rs:900-935` and `app.rs:755-833` (library play);
- `zx/src/snapshot.rs` (snapshots).

### 10.1 What is there

The submenu is a flat list: 6 checkboxes, a separator, 2 checkboxes, a separator, 4 buttons that open tabs, a Light gun submenu, NMI, a separator, and a custom ROM line. **None of the checkboxes has a tooltip.** CPU speed sits outside it (Machine > CPU speed). So do the settings for machine choice (Tape > "Machine for a tape opened on a 16K/48K").

| Option (label today) | Group | What it is, and when you'd want it (proposed hint) | Applies to | Depends on or conflicts with (code) |
|---|---|---|---|---|
| AY on 16K/48K (Melodik) | Sound | Adds the 128K's AY sound chip to a 16K/48K, like a Melodik interface. For 48K games that play AY music when an AY is present. | 16K, 48K (also the TC2048 in code) | No effect on the 128K family, which has an AY built in, but the checkbox stays live. |
| TurboSound (second AY) | Sound | A second AY (NedoPC TurboSound). For music and demos written for two AYs. | Machines with an AY | **On a 16K/48K without "AY on 16K/48K" it does nothing.** AY ports are decoded only when `model.has_ay() \|\| ay_on_48k` (`bus.rs:1134`). Yet the option's doc comment says it "also gives a 48K two AYs" (`zx/src/lib.rs:258`). |
| Specdrum (port $DF) | Sound | Cheetah SpecDrum drum sampler. For SpecDrum software and the few games that play drums on it. | All | Spelled "SpecDrum" in the library. |
| Covox (port $FB) | Sound | Pentagon-style sample DAC. For demos and music that play samples on port $FB. | All (normal on a Pentagon) | **Silently off while the ZX Printer is attached**: both use $FB (`bus.rs:1166`). |
| ULAplus palette | Video | 64 colours from a programmable palette. For homebrew and patched classics that use it. | All | Works with Timex hi-colour (`video.rs`); nothing says so. An SZX snapshot's ULAplus palette is applied only if the option is already on (`machine.rs:1690`). |
| Kempston mouse | Input | A mouse for art and music programs and the few games with a pointer. | All | **Also in Input.** A light gun takes the mouse first, silently (`app.rs:2496-2531`). |
| Issue 2 keyboard | Board | Early 16K/48K boards read the EAR bit differently. Only some very early software cares. | 16K, 48K | **Also in Input.** Ignored on the +2A/+3 (`bus.rs:717`), but the checkbox stays live. A snapshot can turn issue 2 on inside the machine while the checkbox stays clear (`machine.rs:1684`). |
| Late ULA timings | Timing | Some 48K/128K boards' ULA runs 1 T later. For demos and multicolour effects tuned on such boards. | 48K, 128K, +2 | Allowed on the +2A/+3, which have no such variant. No effect on the Pentagon. |
| DivMMC… / Beta 128 / TR-DOS… / Interface 1 / Microdrives… / Printer… | Storage, output | Buttons that open the tab of each; the label says "(attached)" when on. Each tab explains its ROM. | All | All three disk systems can be attached at once with no word on how they combine. The ellipsis is wrong for opening a tab (F22). |
| Light gun ▸ None / 7 kinds | Input | "The mouse aims; the left button pulls the trigger" (good). | All | Seven kinds and no hint which games use which. The library always attaches the first kind (`app.rs:799`). |
| NMI / magic button (Shift+F6) | Action | Only shown with the DivMMC or Beta 128. | – | A second, bare "NMI" sits higher in the Machine menu with no tooltip. |
| "Open a .rom file to use a custom ROM" / Remove custom ROM | Firmware | Weak text instead of a button. | All | – |
| CPU speed ▸ (outside Hardware) | Timing | Radio list; "Now 3.5 MHz (1x)". | All | "1x" format (F26). |

### 10.2 Findings

| ID | Finding | Sev. | Effort |
|---|---|---|---|
| H1 | **Grouping.** One flat list mixes sound, video, input, storage, output, board timing, firmware and an action (NMI). Related settings live in three other places: CPU speed in Machine, machine choice in Tape, and the mouse and Issue 2 again in Input. | S3 | S |
| H2 | **A newcomer can't tell what any option is for.** There are no tooltips. Labels give port numbers ("Specdrum (port $DF)") or brand names ("Melodik") instead of a purpose. The library already knows each game's needs ("The game needs: Kempston mouse"), but nothing goes the other way: no "games that use this". | S2 | S |
| H3 | **Conflicts and dependencies are silent.** TurboSound does nothing on a 48K without the AY. The AY, Issue 2 and late-timing boxes stay live on machines where they mean nothing. Covox switches off when a printer is attached. A light gun takes the mouse from the Kempston mouse. Disk interfaces stack without comment. | S2 | S |
| H4 | **Library and detection choices leak into the global settings.** `library_play` writes the game's fixes into the saved config: Kempston mouse, AY on 48K, TurboSound, Specdrum, ULAplus. They stay on for every later game. It also sets the default joystick, **clears every per-gamepad choice** (`cfg.input.gamepads.clear()`, `app.rs:776`), and saves the game's model as the start-up machine (`power_on`, `app.rs:1880`). Accepting the AY offer also turns it on for good. By contrast, a machine switch for a tape is deliberately not saved. | S2 | S |
| H5 | **What detection did is hard to see.** A switch is announced by a 5-s toast ("Switched to 128K (72 % sure): … Machine menu to go back"). After that it shows only on the Tape tab's "Machine:" line, coloured light blue when it isn't a 48K (colour only), with the evidence in a hover. The status bar shows the model name as plain text: not clickable, no "auto" mark, no add-ons. A ULAplus palette written in the test run becomes a note, "turn on ULAplus", inside that hover, with no button. | S2 | S |
| H6 | **Detection ignores peripheral metadata.** TZX hardware blocks also list sound devices, joysticks and mice, but `hardware_clue` reads only the computer entries; a test asserts that a sound entry gives nothing (`machine_hint.rs:615-616, 1130`). A .z80 with the "AY on 48K" flag, or an SZX with a ULAplus palette, loads the registers but leaves the option off, so the music or colours are silently lost. | S3 | M |
| H7 | **No per-game memory.** Recent library items keep the id and title only (`LibItem`). Recent files keep paths. The "you switched back" list lasts one session. Project manifests have `model`/`models`/`best` but no hardware keys (`zx-pack/src/manifest.rs`). Opening a tape again repeats the test runs and the question. A library game re-applies its record, but only on top of whatever the last game left on. | S3 | M |
| H8 | **Wording.** The tape-menu help for machine choice names a source file ("crates/zx/MACHINE_CHOICE.md"). The "% sure to switch" and "% sure to ask" sliders are expert settings in a menu. "Detect machine for this tape" is in Machine, but its settings are in Tape. | S4 | XS |

**What is good and should stay:**
- The library's per-game checkboxes before Play ("Enable the Kempston mouse", hover "The game needs: Kempston mouse"), with warnings for hardware Ferrite lacks ("AMX mouse: not emulated").
- The machine question: Switch / Turn on AY for the 48K / Keep this machine, with Esc = keep.
- The evidence list with weights.
- Never switching while debugging, recording or in netplay.
- The "(attached)" labels.
- Toasts that say where to undo ("Machine > Hardware to turn it off").

### 10.3 Proposed layout

**The menu.** Machine > Hardware stays as a submenu for quick toggles, regrouped with sub-headings: **Sound · Video · Input · Disks and printer · Board**. It gains tooltips and model-aware states, and ends with **Hardware settings…**. That opens a **Hardware** tab (home: the left dock; `min_width` 360). Clicking the machine chip in the status bar opens the same tab.

```
┌ Hardware ──────────────────────────────────────────────────────────┐
│ ZX Spectrum 48K [Change ▾]          Settings for: ◉ this game ○ my defaults │
│ Now: 48K · AY · Kempston joystick                  [Reset to my defaults] │
│   ✨ AY: you accepted the offer (the game played the AY in a test run)    │
│   📚 Joystick: the library record (ZXDB)                                 │
├ Sound ─────────────────────────────────────────────────────────────┤
│ ☑ AY sound chip        Adds the 128K's sound chip, like a Melodik.  ⓘ │
│ ☐ TurboSound (two AYs) ⚠ Needs the AY sound chip. [Turn on both]       │
│ ☐ SpecDrum (drums)     ☐ Covox (samples) · off while the ZX Printer is on │
├ Video ─────────────────────────────────────────────────────────────┤
│ ☐ ULAplus (64 colours) ✨ This game wrote the palette. [Turn on]         │
├ Input ─────────────────────────────────────────────────────────────┤
│ Joystick [Kempston ▾] (Input settings…)   ☐ Kempston mouse             │
│ Light gun [None ▾]  ⚠ takes the mouse while attached                  │
├ Disks and printer ─────────────────────────────────────────────────┤
│ DivMMC (SD card)  off [Set up…]     Beta 128 (TR-DOS)  off [Set up…]   │
│ Interface 1       off [Set up…]     ZX Printer         off [Attach]    │
├ Board ─────────────────────────────────────────────────────────────┤
│ ☐ Issue 2 keyboard (16K/48K)   ☐ Late ULA timings                     │
│ CPU speed [3.5 MHz ▾]   ROM: built in [Load custom ROM…]               │
└────────────────────────────────────────────────────────────────────┘
```

**Rules for the tab** (they apply to any settings surface):
1. **Purpose first.**
   - Every option's label says what it is, with a one-line hint.
   - The tooltip says when you'd want it, then the port or other technical detail for experts.
   - Later: a "Games that use it" link to a library search, once ZXInfo can be queried by hardware (check the API).
2. **Options that don't apply are shown disabled, with the reason.** Examples: "Built into this machine" (AY on a 128K); "Not on the +2A/+3" (Issue 2, late timings).
3. **Dependencies are offered, not hidden.** An option that needs another shows ⚠ and a one-click fix ("Turn on both"). A shared port is stated: Covox and the printer, the light gun and the mouse.
   - Code fix: decide whether TurboSound implies an AY on the 48K, then make the code and the doc comment agree.
4. **Every non-default setting shows where it came from**, as a chip with an icon and a word: **you**, **library** (📚), **detected** (✨, with the evidence), **snapshot**, **project**. Each chip has an undo.
5. **Scope.**
   - Changes Ferrite makes by itself (library record, detection, a snapshot's flags, a project) apply to **this game** only. They are dropped when another game or file loads.
   - The user's own changes in the tab default to "this game" when a game is loaded, with **Make default** beside them.
   - The global config holds only the user's defaults.
6. **Per-game memory.**
   - A profile per game, keyed by ZXDB id, the file's content hash, or the project path, in the data directory (never the config file). It holds the model, add-ons, joystick, 128K tape mode, and "keep this machine".
   - It is applied when the game is opened again, and the status chip shows ✨.
   - Projects get a `[hardware]` table in `ferrite-game.toml`: ay, turbosound, ulaplus, mouse, joystick. It is written into the TZX hardware block, so other emulators see it too.
   - Machine choice reads those TZX entries, and the matching snapshot flags.
7. **The status bar's model label becomes a chip:** "48K + AY + mouse", plus ✨ when anything was set automatically. Hovering lists each item and why. Clicking opens the Hardware tab.
8. **Machine-choice settings move** from the Tape menu to the Hardware tab ("When a tape needs another machine: Switch when sure / Ask / Never"). The percentage sliders go under an "Advanced" fold, and the source-file path is dropped from the help.

---

## 11. U1 fix list

Sizes are in UPLAN units. Must = do in U1. Should = do if U1 has room.

| # | Fix | Findings | Size | Priority |
|---|---|---|---|---|
| U1-1 | **Keyboard focus model.** One owner of the keyboard, either **the Spectrum** or **a tool**.<br>• While the Spectrum owns it, strip Tab and the arrows from egui's `RawInput` and send Ferrite only F-keys, Left-Alt combinations and the existing Ctrl+L.<br>• A 2-pt accent ring around the picture shows Spectrum focus.<br>• Clicking a tool gives it the keys. Esc in a tool (after closing any popup) or clicking the picture returns them.<br>• A test with U1-13. | F1, F12 | 0.3 | Must |
| U1-2 | **Shortcut registry and scheme** (§12.11).<br>• `ui/keys.rs` holds every binding; the Keys tab is generated from it.<br>• Debugger keys while stopped (F5 continue, F10 over, F11 into, Shift+F11 out, Alt+F10/Alt+F11 back).<br>• Tool-focus Ctrl shortcuts (Ctrl+S, Ctrl+F, Ctrl+B Build, Ctrl+R Build & Run).<br>• A **command palette** (Ctrl+Shift+P in a tool, Left-Alt+P anywhere) listing every menu item and tab.<br>• Shortcut text in tooltips. | F4, F12, F13 | 0.35 | Must |
| U1-3 | **Theme tokens** (`ui/theme.rs`, §12.4).<br>• Weak text and inactive tabs ≥ 4.5:1.<br>• The colour-blind-safe status set, with icons or words.<br>• Replace the roughly 100 hard-coded colours in the status bar, overlay, budget, timeline, memory map, source, tests and toasts.<br>• A categorical chart palette plus shape marks on the timeline.<br>• An 11-pt minimum (keycaps, tracker). | F5, F10, F27 | 0.3 | Must |
| U1-4 | **Messages.** Toasts get icons (✔ ⚠ ✖ ℹ); errors stay until dismissed and can carry an action button; a **Messages** list (status-bar counter → tab) keeps the session's messages; rewrite the top 20 error texts by §12.8, wrapping raw I/O errors. | F7 | 0.25 | Must |
| U1-5 | **Layout defaults.** Side docks start at 22 % of the window width or less (min 260 pt). The right dock (AI designer, Assembler) starts folded until used. The library opens in a wide layout (bottom dock at ≥ 640 pt, or the central area with the picture as a thumbnail) and returns to play mode as today. Truncate with an ellipsis instead of clipping. | F8, F9, F20 | 0.2 | Must |
| U1-6 | **Onboarding blockers.** Embed the Game Kit, as Glimmerwood is embedded, so the template works in releases. Add Kit templates for **C** and **BASIC**. Generate a Kit project's `gen/` on Build when it is missing; the repo demos and Swarm then open and build. Designer empty states: New project / Open project / Set up a key or log in. | F2, F6 | 0.3 | Must |
| U1-7 | **AI proposals as diffs** (§12.12). The approval card shows a unified diff (text) or before/after (pictures), plus the size and cost delta: Accept, Reject, "Allow edits for this chat". Tool cards pretty-print inputs. Every accepted AI change is one undo step, with "Undo AI change" in the chat. | F6 | 0.3 | Must |
| U1-8 | **A sprite path for now.** Files tree: images open in the Graphics studio (converter or sprite import). For a Kit project, "Edit sprites" opens the Sprites editor with the project's sprites, exports in the Kit's format to the same labels, and leaves the result to live reload. If the round trip is too big, ship the link plus a one-screen explanation and leave the editor to K3/U5.0. | F3 | 0.15 | Must (link and explanation) |
| U1-9 | **Assembler basics:** Ctrl+S, Ctrl+F (find and next), Ctrl+G (go to line), and the file name with a ● when it has unsaved changes. | F13 | 0.1 | Should |
| U1-10 | **Words and menus.**<br>• Unify the terms (§5.1).<br>• Remove the duplicate menu items (F16).<br>• Apply the ellipsis rule (F22).<br>• Help: Documentation, Keyboard shortcuts, Hardware test tape, What's new, About (all models, build date, licences).<br>• Fix the printer icon, plus a glyph-coverage unit test.<br>• Empty states for Trace, Source and Build output.<br>• Number formatters (`ui/fmt.rs`, §12.13). | F16, F17, F19, F22-F24, F26, F30 | 0.2 | Should |
| U1-11 | **Discoverability** (§6). A Performance submenu and a budget chip in the status bar for Kit games. Rewind (F8) on the start screen. Help > Hardware test tape (run, export WAV). "Export WAV…" in the Project and Tape tabs. A live-reload notice. | F18, F21 | 0.15 | Should |
| U1-12 | **Accessibility plumbing.** Turn on the `accesskit` features. Label the dock tabs, the drawn keyboard, timeline rows and the tracker grid. Add a saved **UI text size** setting (90-150 %) and turn off egui's hidden keyboard zoom. | F11, F28 | 0.2 | Should |
| U1-13 | **UI scripting for headless runs** (§1) and status parity (tape, audio, CPU clock). Every U1 fix gets a scripted screenshot or check. | – | 0.3 | Must (it verifies the rest) |
| U1-14 | **Hardware menu, regrouped and explained** (§10.3).<br>• Sub-headings: Sound, Video, Input, Disks and printer, Board.<br>• Every option gets a purpose label and a "when you'd want it" tooltip.<br>• Options that don't apply are disabled with the reason; dependencies are stated (TurboSound needs the AY, Covox off while the printer is attached, the light gun takes the mouse).<br>• Make the TurboSound code and doc agree.<br>• Remove the duplicates in Input.<br>• "Load custom ROM…" becomes a button. | H1-H3, H8 | 0.15 | Must |
| U1-15 | **Provenance and per-game scope.**<br>• Library fixes, the AY offer and machine choice apply to this game only, never to the saved config. Stop clearing the per-gamepad choices.<br>• The status-bar machine chip ("48K + AY + mouse", ✨ when automatic) opens a popover listing each non-default setting with its source and an undo, plus "Reset to my defaults".<br>• The machine-choice toast also goes to Messages.<br>• A detected ULAplus palette gets a Turn on button. | H4, H5 | 0.2 | Must (H4 loses user settings) |
| U1-16 | **Hardware tab and per-game profiles** (§10.3).<br>• The tab as drawn.<br>• Profiles by ZXDB id, content hash or project path.<br>• Machine choice reads the TZX sound, joystick and mouse entries and the snapshot flags.<br>• A `[hardware]` table in the manifest (with zx-pack's owner). | H6, H7 | 0.3 | Should |
| | **Total** | | **≈ 3.75** (Must ≈ 2.8, Should ≈ 0.95) | |

U1 is sized 2-3 units. The Musts alone (≈ 2.8) fill it. Do the Musts in U1 and move the Shoulds (U1-9, U1-10, U1-11, U1-12, U1-16) to U3, or split U1 into U1a (Musts) and U1b (Shoulds). If U1 must shrink further, take the command palette out of U1-2 (about 0.1) and drop U1-8 to the link-only version (about 0.05).

**Left for later stages:**
- the synchronous build (F14, with M6);
- a settings window (F15, U3) — done in U3 (File > Settings);
- lenient manifests (F29, zx-pack);
- the full sprite round trip (K3/U5.0);
- the full undo coverage (each editor's own stage, by §12.10).
- "Games that use it" links from hardware options (they need a ZXInfo query by hardware; check the API).

### U1 progress

Stage U1 started 2026-12-07 (agent U1). Screenshots: `ux/u1/`; the scripts that made them: `ux/u1/scripts/`.

| Item | State | Code | Test |
|---|---|---|---|
| U1-13 UI scripting | done | `src/script.rs` (`--headless --script FILE --script-out DIR`; `script::Harness` for unit tests without a GPU) | `script::tests` |
| U1-1 Keyboard focus | done | `ui/focus.rs` (owner, egui input filter, ring), `App::key`, `ui/mod.rs` `draw` | `ui::focus::tests` (the Tab bug failed before the fix, as [u1/u1-1-tab-before]) |
| U1-2 Shortcut registry | done | `ui/keys.rs` (one table: chord, context, command, label, section; the Keys tab and tooltips are generated from it; Alt tapped alone and the Menu key open the menus); tool Ctrl+F / Ctrl+G in the Assembler (U1-9); `ui/palette.rs`, the **command palette**: Alt+P anywhere (not while Left Alt is the joystick's fire, `When::NotAltFire`), Ctrl+Shift+P in a tool; the menus' items, every tab and every registry command (held keys left out), matched as typed or by letters in order; ⏶⏷ choose, Enter runs, Esc closes; the Spectrum gets no keys while it is up and has them back after | `ui::keys::tests`, `ui::focus::tests::debugger_keys_while_stopped`, `…::play_mode_menus_from_the_keyboard`, `…::alt_combinations_do_not_open_the_menus`, `ui::palette::tests::{fuzzy_order, alt_p_finds_and_runs}`; [u1/u1-2-palette] (script `u1/scripts/u1-2-palette.txt`, `--open-window command-palette`) |
| Play-mode menus (user report) | done | `ui/mod.rs` (the bar stays while a menu is open or hovered, plus 0.5 s; the click that picks or closes is swallowed; right-click on the picture, Ctrl+right-click while the mouse is the game's), `app.rs` (mouse gating) | `ui::focus::tests::play_mode_menus_*`; scripts `menu-*.txt` at 1280×800 and 1920×1080 [u1/u1-menu-menu-down], [u1/u1-menu-menu-submenu], [u1/u1-menu-menu-keys-file], [u1/u1-menu-menu-rclick] |
| U1-3 Theme tokens | done | `ui/theme.rs`; status bar, overlay, budget, timeline (shape marks, hatching), memory map (legend), source, tests, toasts | `ui::theme::tests` (contrast, CVD); [u1/u1-3-studio-before] → [u1/u1-3-studio-after], [u1/u1-3-budget], [u1/u1-3-memory-map], [u1/u1-3-stats] |
| U1-4 Messages | done | `ui/messages.rs` (`Note`, `Messages`: toasts with icons and actions, errors stay, the Messages tab, the status-bar counter); about 20 error texts in `app.rs` rewritten by §12.8 | `ui::messages::tests`; script `u1-4-messages.txt` [u1/u1-4-toasts], [u1/u1-4-messages] |
| U1-5 Layout defaults | done (the library stays in the bottom dock at 280 pt) | `config.rs` `LayoutCfg` defaults and `AUTO_SIZE`, `ui/dock.rs` (22 % of the window, at least 260 pt; right dock folded) | `ui::dock::tests`; [u1/u1-5-default-layout] |
| U1-6 Onboarding | done | `build.rs` (`embed_kit`), `project.rs` (Kit templates in assembly, C and BASIC from the embedded Kit; `ensure_generated` writes a Kit game's missing `gen/` on open); `ui/designer.rs` empty state | `project::tests::kit_templates_in_c_and_basic_build`, `…::kit_games_get_their_gen_folder`; [u1/u1-6-new-project], [u1/u1-6-designer-empty] |
| U1-7 AI proposals | done | `ferrite-ai` `tools::Proposal` (before/after, filled by write_file and patch_file before they run; U5.0 adds pictures), `ui/diff.rs`, `ui/designer.rs` (`Card`: numbered diff, size, **cost**; Accept (Ctrl+Enter), Reject (**Esc** while a tool has the keys; with the Spectrum holding them Esc is the game's), Edit (into the Assembler, unsaved), "Allow edits for this chat"; each accepted change is an undo step, "↶ Undo AI change"; tool cards named in words with readable inputs); `proposal_cost.rs`: for a project's source file both versions are assembled (`Project::assemble_replacing`, nothing written) — "Cost: +5 bytes, +26 T (the changed lines once each)": the program's bytes after minus before, and the changed lines' instructions timed once each on the Z80 core (uncontended, no loops); graphics proposals keep U5.0's per-item notes (bytes, ZX0, T a frame) | `ui::diff::tests`, `ui::designer::tests` (incl. `approval_card_shows_the_cost`, Esc in `approval_card_shows_the_diff`), `proposal_cost::tests`, `ui::assembler::tests::proposals_open_unsaved`; before [14-ai-designer-approval-and-claude-code], after [u1/u1-7-approval], [u1/u1-7-cost] (script `u1/scripts/u1-7-cost.txt`, a Minimal project as the file, `--open-window designer-approval-project`) |
| U1-8 Sprite path | done (link and explanation) | `ui/project_files.rs` (pictures open in the graphics studio; right-click: sprites, tiles, font; Kit games: "Edit sprites…" and "How Kit sprites work"), `Ui::open_in_studio`, `Ui::show_sprite_editor` | `ui::project_files::tests::kit_games_link_to_the_sprite_editor`; script `u1-8-sprites.txt` [u1/u1-8-kit-sprites], [u1/u1-8-picture-in-studio] |
| U1-17 Mouse and gamepads for game control (user request) | done; bindings are global, or per game with "Remember for this game" (U1-15) | `input/bindings.rs` (one binding model for mouse and pad buttons: fire, fire 2 (Kempston bit 5), a Spectrum key, or a registry command, held where it has a hold: Rewind (hold), Step back one frame, Fast-forward (hold), quick save/load, pause, menus…), `input/mouse_joy.rs` (relative and position styles, sensitivity, dead zone, recentring; `MouseControl`, `button_event`), `input/gamepad.rs` (`PadMapper`: every button bindable, both sticks and the d-pad steer), `emu.rs` (`MouseJoystick`, `RewindFrame`, pad commands as `Event::Command`, `auto_joystick`: Kempston/Fuller port or Sinclair rows read), `app.rs` (capture: click the picture; Ctrl+Alt lets go; Ctrl+right-click or Alt opens the menus, which get the mouse), the Input menu (Mouse: Off / Kempston mouse / Joystick), Controls tab "Mouse and gamepads" | `input::mouse_joy::tests` (both styles, dead zone, recentring, buttons, the script and a check that it can fail), `input::gamepad::tests::fake_pad_bindings`, `input::bindings::tests`, `emu::tests::the_games_joystick_is_matched`; script `u1-17-mouse-joystick.txt` (run by `mouse_joystick_script`: Kempston port, fire, the back button rewinds the frame counter, the menu gets the mouse), [u1/u1-17-controls] |
| U1-14 Hardware menu | done | `ui/hardware.rs` (Machine > Hardware: Sound · Video · Input · Disks and printer · Board; purpose labels with "when you'd want it" tooltips, the port after; options that don't apply disabled with the reason (AY built into the 128K, Issue 2 and late timings not on the +2A/+3, late timings not on the Pentagon); stated dependencies (TurboSound brings the AY, the printer silences the Covox, the light gun takes the mouse); each setting's source with Undo; Turn on for what detection found but left off; "Load custom ROM…"), the Input menu (Issue 2 moved out; the mouse is chosen only there), `zx` `machine.rs` (**TurboSound brings the AY on the 16K/48K**, as its doc says: a TurboSound card has both chips) | `ui::hardware::tests` (reasons, purpose words, the menu with sources and Turn on), `zx` `machine::tests::turbosound_brings_the_ay_to_the_48k`; script `u1-14-hardware.txt`, [u1/u1-14-hardware] |
| U1-15 Provenance and per-game scope | done, with per-game memory (H7 in part) | `src/scope.rs` (`GameScope`: each change keeps the user's value and its source: 📚 library, ✨ detected with the evidence or an accepted offer, 📁 project or demo, 📌 you for this game; the saved settings are `defaults()`, the next game starts from them, `user_changed` gives a setting back to the user; `GameMemory`: `games.toml` in the data directory, keyed by ZXDB id, the file name without its side marker, or the project path), `app.rs` (`library_play` no longer clears the per-gamepad choices nor saves the game's machine; files, library games and projects enter the scope; a remembered machine decides like a library record; `power_on` with Remember on is the game's machine), `app/automodel.rs` (options, the AY offer and the tape's machine switch are for this game, with the evidence), `ui/status.rs` (the chip "48K + TurboSound + mouse", ✨ when something is set; hovering lists each with its source; a click opens the Hardware tab, U1-16, which replaced the first version's popover: each setting, its source, Undo; what detection left off with Turn on; Settings for 📌 this game / my defaults; Reset to my defaults), the Controls tab (Remember for this game above the mouse and gamepad bindings). Machine-choice toasts were in Messages already (U1-4); they now point at the chip | `scope::tests` (the game's changes never reach the saved settings; sides of a tape are one game; undo, reset, side effects; Remember round trip through the memory), `ui::hardware::tests::machine_chip_opens_the_hardware_tab`; script `u1-15-machine-chip.txt`, [u1/u1-15-machine-chip] |
| U1-9 Assembler basics | done | `ui/assembler.rs` (`Find`: Ctrl+F incremental find, matches highlighted and the current one in amber, Enter / Shift+Enter, ⏶ ⏷, "2 of 6", Esc closes and gives the keys back; Ctrl+G go to line; the title shows ⚫ once changed (● is not in the fonts); Ctrl+S was there), `ui/keys.rs` (Find, GoToLine as Tool bindings), `ui/focus.rs` | `ui::assembler::tests::find_and_go_to_line`, `find_all_ignores_case`; script `u1-9-find.txt`, [u1/u1-9-find] |
| U1-10 Words and menus | done | Terms by §5.1 (Project, AI designer, Tape, Source, Memory graphics, AY registers, Keyboard shortcuts; "tab" for "window"); duplicates gone (Issue 2 and the mouse only under Hardware/Input, statistics toggles only in Tools > Performance, Controls only in Help, Netplay moved to Tools); the ellipsis rule (no "…" on items that open a tab); `ui/help.rs` (the Help tab: Documentation = the built-in README, What's new, About with every machine, the build date, licences and credits; Help menu: Documentation, Keyboard shortcuts, This game's controls, Hardware test tape, What's new, Start screen, About Ferrite); printer icon 🖶 and the glyph check (●, ↶ also replaced); empty states (Trace, Source: asm too, Build output: New/Open project, Build); `ui/fmt.rs` (T-states, %, $addr, $byte, sizes, MB, durations, ×N, MHz, dates) used for the flagged cases (×N, MB, "70,908 T", "100 %") | `ui::dock::tests::icons_are_in_the_fonts`, `ui::help::tests`, `ui::fmt::tests`; scripts `u1-10-help.txt`, [u1/u1-10-help-menu], [u1/u1-10-whats-new] |
| U1-11 Discoverability | done | Tools > Performance (Statistics, Frame budget and timeline, the overlays, the budget chip); `ui/status.rs` `budget_chip` ("✔ budget 41 %" for Kit games, a click opens the timeline; `config.ui.budget_chip`, the perf watch runs while it shows); the start screen says "hold F8 to rewind"; Help > Hardware test tape (Run it; Write it as audio (WAV)…, the tape built in); "Export WAV…" in the Project and Tape tabs; live reload toasts "Live reload: 3 bytes patched" (or the failure) | `ui::status::tests::budget_chip_for_kit_games`, `ui::project::tests::build_run_and_live_reload`, `ui::help::tests::help_menu`; script `u1-11-performance.txt`, [u1/u1-11-performance] |
| U1-12 Accessibility plumbing | partly: the labels and the text size are done; the platform adapter waits for a crate | Painted widgets report `WidgetInfo` (dock tabs as tabs, the dock's icon buttons and close buttons, the drawn keyboard in words "held Q, SPACE; the game reads Q-T", the frame timeline's rows "#1234 busy 41 %", the tracker's grid and rows); View > Text size 90-150 % (`config.ui.text_size`, saved, egui zoom), egui's hidden Ctrl+= / Ctrl+− / Ctrl+0 zoom off. **Not done:** `egui-winit`'s `accesskit` feature needs `accesskit_winit` 0.34, which is not in the offline cargo cache (0.32 and 0.33 are); one networked `cargo fetch` and `features = [..., "accesskit"]` on egui-winit turn it on. **Waiting** for the user's yes to that fetch (asked by the coordinator) | `ui::dock::tests::screen_reader_labels` (the AccessKit tree, enabled in the test), `keyboard_in_words`; script `u1-12-text-size.txt` with `u1-12-text-size.toml`, [u1/u1-12-text-size] |
| U1-16 Hardware tab and per-game profiles | done, except the manifest's `[hardware]` table and the snapshot flags | `TabId::Hardware` (left dock): the machine and Change ⏷, Settings for 📌 this game / my defaults, Now, what is set for this game with the source and Undo, what detection left off, Reset to my defaults, then Sound · Video · Input · Disks and printer · Board (shared with the menu), the CPU speed, and "When a tape needs another machine" (moved from the Tape menu; the percentages under Advanced; the source path dropped from the help); the status chip and Machine > Hardware > Hardware settings open it; `scope.rs` profiles by content hash (`content_key`, survives a rename) with the file name as an alias (the other side, older profiles), ZXDB id and project path as before. Machine choice already reads the TZX hardware block's sound, joystick and mouse entries (`zx/src/option_hint.rs`, layer 1). **Left:** the `[hardware]` table in `ferrite-game.toml` and its TZX 0x33 block (moved into U2, coordinated with K4's zx-pack edits) and the .z80 flags for the AY on the 48K and the joystick (passed to the emulator-fixes agent) | `ui::hardware::tests::machine_chip_opens_the_hardware_tab`, `scope::tests::profiles_by_content_and_name`; script `u1-16-hardware-tab.txt`, [u1/u1-16-hardware-tab] |

---


### U3 progress

Stage U3 (onboarding) done 2026-12-07 (agent U3). Screenshots: `ux/u3/`; the scripts and `run-u3.sh`: `ux/u3/scripts/`. Details: `UPLAN.md` § U3.

| Item | State | Code | Test |
|---|---|---|---|
| Start page | done: Play, Make (a button per template), Learn (the next lesson, one line three ways), What's new, the machine in one line, **Show at start** (`ui.start_page`; always the first time) | `ui/start.rs`, `app.rs` (when it shows), `ui/mod.rs` | scripts `u3-1-first-launch.txt`, `u3-2-lesson.txt` [u3/u3-01-start-page] |
| New game from template | done: 5 templates (empty game in asm/C/BASIC, arcade shooter C, flick-screen platformer C from K4's Rooms, gauges and HUD C/BASIC, BASIC without the Kit); data only (`templates/<id>/template.toml`, `common/`, a folder per language, `[assets]` for `gen/`) | `src/templates.rs`, `build.rs` (`embed_tree`), `project.rs` (`Template::Gallery`), `ui/project.rs` (START FROM) | `templates::tests::every_template_builds_and_runs` (each on the 48K and the 128K); [u3/u3-02-new-project-from-template], [u3/u3-03-template-built-and-running] |
| Lessons | done: 11 lessons, data only (`lessons/<id>/lesson.md`, `start/`, `answer/`, `check.toml` with zx-unit tests and run checks, each with a hint); the Learn tab: Start lesson, Check (a worker), Show the answer, progress | `src/lessons.rs`, `ui/learn.rs` | `lessons::tests::every_lesson_checks_its_answer`; [u3/u3-04-learn-tab], [u3/u3-05-check-says-what-is-wrong], [u3/u3-07-lesson-done] |
| One line, three ways | done: ROM BASIC (timed on the emulated ROM), zxbc (optional, when installed), zxc (its listing with T per instruction); 4 examples or any line | `src/three_ways.rs`, `ui/three_ways.rs` | `three_ways::tests`; [u3/u3-08-three-ways-loop], [u3/u3-09-three-ways-plot] |
| F15 Settings | done: 45 settings in 7 groups, explained, searched, ↺ to the default, the source when a game, the library or detection set it; links to Hardware and Controls | `ui/settings.rs`, File > Settings, palette | `ui::settings::tests`; [u3/u3-10-settings], [u3/u3-11-settings-search-joystick], [u3/u3-12-settings-link-to-controls] |
| §12.16 | dock tabs with `TabInfo` and `min_width` (Learn 300, Settings 300, One line three ways 640); work on workers with a loading state (Check, Compare); inline errors with the fix (a check's hint); reachable from menus and the palette; symbols in the UI font only. Not yet: screenshots at 200 % and in a narrow dock | | |

## 12. UI style guide

**Scope:** every tab and editor:
- today's tools;
- the K-stage editors (K3 animation, K4 room, K7 world and panel, K8 iso, K10 course);
- U5's graphics editors and U6's music studio.

**Where shared code lives:**

| Status | Code |
|---|---|
| Exists | `ui/mod.rs` (style, menus), `ui/dock.rs` (tabs), `ui/status.rs`, `ui/overlay.rs` |
| Proposed | `ui/theme.rs` (tokens), `ui/fmt.rs` (numbers), `ui/keys.rs` (shortcuts), `ui/widgets/` (shared widgets) |

Until the proposed modules exist, an editor uses the token *values* below and names its constants after them, so moving later is a rename.

### 12.1 Principles

1. **The picture is the product.** Tools frame the Spectrum; they never bury it. A tool that needs room asks for it ("This tool needs more room. Move it to the bottom dock" [ux/20]).
2. **Spectrum truth, in Spectrum units.** Show bytes, T-states, banks, cells and frames, measured by the emulator, not estimated.
3. **Say what happened, and what to do next,** in plain words.
4. **Never colour alone.** Every colour that means something has a word, an icon or a shape beside it.
5. **Everything the mouse does, the keyboard can do, and an AI tool can do** (through the same API).
6. **Nothing is lost.** Undo everywhere; unsaved changes are marked; AI changes are proposals.
7. **Automatic changes are visible, explained and scoped.** Whatever Ferrite sets by itself (from detection, the library, a snapshot or a project) shows what it set, why and how to undo it. It applies only to the game that needed it and never changes the user's saved defaults (§10.3).
8. **Settings say what they are for.** A setting's label states its purpose. Its tooltip says when you'd want it, with the technical detail (ports, chips) last. A setting that doesn't apply is disabled with the reason, not hidden, and a dependency is offered as a one-click fix.

### 12.2 Layout grid and spacing

- **The 4-pt grid.** All sizes are in points; egui scales them for HiDPI.
- **Tokens:**

  | Token | pt | Use |
  |---|---|---|
  | `space.xs` | 2 | Icon to its badge |
  | `space.s` | 4 | Inside compact groups (toggle rows) |
  | `space.m` | 8 | Default gap; dock margin (`dock::MARGIN`); `item_spacing.x` |
  | `space.l` | 12 | Between groups in a toolbar |
  | `space.xl` | 16 | Between sections |
  | `space.xxl` | 24 | Above a section heading in long forms |

- **Fixed heights:** controls 22 (`interact_size.y`), tab strip 28 (`dock::STRIP`), status bar 24 (`status::HEIGHT`), toolbar row 28, cost bar 24. Rails are 30 wide.
- **Tab widths.** Each tab declares its minimum width in `min_width()` (`ui/mod.rs:288`) and must lay out sensibly from that width up to 2,000 pt.
  - **Below the minimum:** the "needs more room" line appears.
  - **Below 640 pt:** a two-pane tab stacks its panes, list above details.
- **Truncation.** Text that may not fit is truncated with "…" and a tooltip (`Label::truncate()`). Never clip.

### 12.3 Typography

| Style | Size (pt) | Use |
|---|---|---|
| Heading | 18 | One per tab at most (a project's title) |
| Sub-heading | 15, strong | Section titles ("This game", "Call stack") |
| Body | 13.5 | Everything by default |
| Monospace | 12.5 | Code, addresses, registers, numbers in tables |
| Small | 11 | Secondary lines only. **Never below 11 pt**, including painted labels (keycaps, timeline ticks, tracker cells). |

- **Strong vs colour:** use `strong()` for emphasis, never colour.
- **Weak text** (the `text.weak` colour token, ≥ 4.5:1) is for secondary information only: never for instructions the user needs in order to proceed. Empty-state instructions use body text.
- **Section labels:** one style, sentence case, sub-heading. The New project form's CAPS labels become sub-headings.
- **Sentence case everywhere:** "Build & Run", "New project", "Frame budget". Spectrum keywords stay uppercase (SYMBOL SHIFT, LOAD "").

### 12.4 Colour tokens and theme

The dark theme as today, one accent, plus tokens. The values are the proposal for `ui/theme.rs`; ratios are against the panel fill.

| Token | RGB | Ratio | Use |
|---|---|---|---|
| `bg.panel` | 32, 34, 39 | – | Dock contents |
| `bg.window` | 38, 41, 47 | – | Popups, toasts, cards |
| `bg.strip` | 25, 27, 31 | – | Tab strips, rails |
| `bg.field` | 20, 21, 25 | – | Text fields, code, canvases |
| `bg.control` / `.hover` | 48, 52, 60 / 60, 66, 76 | – | Buttons |
| `text.body` | 140 grey → **170, 172, 178** | 7.4:1 | Body. Raised from 4.7:1 so weak text has room below it. |
| `text.weak` | **150, 152, 158** | 5.6:1 | Secondary only |
| `text.strong` | 255 | 15.9:1 | Headings, values that matter |
| `text.disabled` | 110, 112, 118 | 3.3:1 | Disabled controls (exempt, but legible) |
| `accent` | 46, 98, 160 (fill), 110, 175, 255 (text and links) | 7.0:1 | Selection, primary button, focus ring, links |
| `status.ok` | 64, 200, 160 | 7.6:1 | With ✔ or a word |
| `status.warn` | 240, 210, 60 | 10.6:1 | With ⚠ or a word |
| `status.error` | 255, 110, 70 | 5.7:1 | With ✖ or a word |
| `status.info` | `text.strong` + ℹ | – | No hue; the icon carries it |
| `status.running` / `.stopped` / `.paused` | ok / error / warn | – | The status bar words stay ("running", "stopped", "paused") |

**Status colours.** `ok`, `warn` and `error` keep a minimum ΔE of 24.9 under deuteranopia and 30.6 under protanopia (§7.2). They are still never used alone.

**Charts and categories.** Use this order, Okabe-Ito based and lightened for the dark background:

| Order | Colour | RGB |
|---|---|---|
| 1 | sky | 86, 180, 233 |
| 2 | orange | 230, 159, 0 |
| 3 | bluish green | 0, 158, 115 |
| 4 | yellow | 240, 228, 66 |
| 5 | vermilion | 213, 94, 0 |
| 6 | purple | 204, 121, 167 |
| 7 | blue | 0, 114, 178 |
| 8 | grey | 150, 150, 150 |

- **More than four categories:** add a shape or pattern (▲ start, ▼ end, │ flip, hatching for "contended").
- **Rows and bars:** label them directly where possible, with the legend second.
- **One meaning per colour per tab.** A thing ("busy") has one colour wherever it appears in the same tab.

**Spectrum colours.** The emulator's palette is content, not UI. Never use it for UI state.

*Implemented in (U1-3):* `ui/theme.rs` (the colour tokens; `Status` levels with an icon and a colour each; contrast and colour-blindness tests in `ui::theme::tests`).

### 12.5 Icons

- **The set.** egui's built-in fonts (Ubuntu, Hack, Noto Emoji, the emoji-icon font). Monochrome only.
- **Coverage.** Every glyph used must be in them. U1-10 adds a unit test that checks each icon string against the fonts' character maps.
- **Labels.** Icons go with text in toolbars and menus. Icon-only buttons are allowed only for universal actions (undo ↩, redo ↪, close 🗙, fold ⏴⏵⏷, play ▶, stop ■), and always have a tooltip with the name and shortcut.
- **One meaning per icon:**

| Meaning | Icon | Meaning | Icon |
|---|---|---|---|
| New | ✚ | Build | 🔨 |
| Open | 📂 | Build & Run / play / continue | ▶ |
| Save | 💾 | Stop | ■ (⏹) |
| Undo / Redo | ↩ / ↪ | Pause | ⏸ |
| Settings | ⚙ | Step back | ◀ |
| Search | 🔍 | Export | 📤 |
| Close | 🗙 | Import | 📥 |
| OK / pass | ✔ | AI | ✨ |
| Warning | ⚠ | Project | 📁 |
| Error / fail | ✖ | Controls | 🎮 |
| Info | ℹ | Debugger | 🐞 |
| Tape | 📼 | Graphics | 🎨 |
| Music | 🎵 | Printer | 🖶 or text only (🖨 is missing) |

- **Tab icons** come from `TabInfo` (`ui/dock.rs:70`): one per tab, distinct. Source gets 🧾 or ⟨⟩, not 📄 (Instructions keeps 📄), once coverage is checked.

### 12.6 Panel, tab and toolbar structure

Every tool is a dock tab (no floating windows). Its anatomy, top to bottom:

1. **Toolbar row** (28 pt, wraps in narrow docks):
   - **left:** primary action first (strong; e.g. "▶ Build & Run"), then secondary actions;
   - `space.l`, then the view toggles (selectable buttons);
   - **right-aligned:** ⚙ settings popover and ? help link.
2. **Context line** (Small, weak, optional). What this tab is looking at ("frame 2600 · ROM 1 · RAM 5"), or the last result ("Built in 18 ms").
3. **Content.** Either scrolls as a whole (`TabInfo.scroll = true`, forms) or sizes to the dock with inner scroll areas.
4. **Footer** (optional): attribution, totals, the cost bar for editors.

**Sub-views** are a row of selectable buttons under the toolbar ("Tracker | Samples | Ornaments"), not nested tabs.

**Settings** for a tool live in its ⚙ popover, not in the menu bar. Global settings move to a Settings tab later.

**Shared widgets** (names to use; those marked *proposed* go into `ui/widgets/`):

| Widget | Status | Use |
|---|---|---|
| `menu item(ui, text, shortcut)` | exists, `ui/mod.rs:1851` | Every menu entry with a key |
| `TabInfo` + `min_width()` | exists, `ui/dock.rs:24`, `ui/mod.rs:288` | Title, icon, home dock, scroll, restore, minimum width |
| "needs more room" | exists, `ui/mod.rs:326` | Automatic from `min_width` |
| `Ui::toast(level, text)` | exists → becomes `messages::post(Message)` *proposed* | Notifications (§12.7) |
| `confirm_modal` / `Confirm` | exists, `ui/mod.rs:843` | Unsaved-changes questions |
| `status::approval_badge` | exists, `ui/status.rs:27` | "Waiting for you" badges |
| `overlay::badges` | exists | Machine state words |
| `controls` keyboard drawing | exists, `ui/controls.rs:346` | Any "which keys" view |
| `tab_toolbar(ui, |tb| …)` | *proposed* | The toolbar row with left, toggle and right groups |
| `empty_state(ui, icon, title, text, &[actions])` | *proposed* | Every empty tab (§12.7) |
| `error_box(ui, Problem { what, why, fix, actions })` | *proposed* | Inline errors |
| `busy(ui, text, progress: Option<f32>, cancel)` | *proposed* | Long work |
| `fmt::{tstates, bytes, addr, bank, pct, mhz, frames, duration}` | *proposed* `ui/fmt.rs` (`mhz()` exists) | All numbers (§12.13) |
| `keys::Binding` + `keys::hint(action)` | *proposed* `ui/keys.rs` | Every shortcut and its tooltip text |
| `UndoStack<T>` | *proposed* (sprites, font and tracker each have their own) | §12.10 |
| `DiffView` / `ImageDiff` / `Proposal` | *proposed* | AI changes (§12.12) |
| Graphics: `Canvas`, `ToolStrip`, `Properties`, `Timeline`, `CostBar`, `TargetSwitcher`, `ComparePreviews`, `ClashOverlay`, `OnionSkin` | *proposed* `ui/gfx/` (U5.0) | §12.15 |

### 12.7 Empty, loading and error states

**Empty**
- Every tab has one. It contains an icon, one sentence saying what the tab is for, and **one or two buttons** that get the user out of the empty state:
  - Build output: "No project is open." [New project] [Open project]
  - Source: "Build a project to debug it by source line." [Build]
  - Trace: "Keeps the last N instructions while it is open."
- Body text, not weak.

**Loading**
- Under 300 ms: no indicator.
- Over 300 ms: a spinner and a verb ("Searching…", "Building…", "Compressing…").
- Over 2 s: progress if it is known, plus **Cancel**.
- The UI thread never waits: workers, latest-request-wins (as the converter and library already do).

**Errors**
- **Inline**, where the problem is (form fields, the Build output with file:line links, the Project tab):
  - **what** failed, in plain words;
  - **why**: the cause, with the raw error in a tooltip or a "Details" fold;
  - **fix**: a button when there is one.
- **Toasts** are for results of actions taken elsewhere:
  - **info and success:** 5 s;
  - **warnings:** 10 s;
  - **errors:** stay until dismissed.
- Every toast goes into the **Messages** list and shows its icon.

**Activity**
- The status bar shows background work (building, testing, AI at work, recording) as words, with a click target that opens the tab.

*Implemented in (U1-4):* `ui/messages.rs` (`Note` with level, icon, action and details; `Messages`: toasts, errors that stay, the Messages tab, the status-bar counter).

### 12.8 Message wording rules

1. **Lead with the outcome,** then the object: "Couldn't load game.tzx: not a tape file", not "game.tzx: invalid header".
2. **Plain verbs and the user's nouns** (tape, game, project, sprite). Not code names (Machine, Status, fdbg), except in developer tabs.
3. **Give the fix when there is one,** as a button if it is a Ferrite action. "TR-DOS disks need the Beta 128." [Attach Beta 128]
4. **Wrap raw I/O and parser errors.** The raw text goes in Details: never "os error 2" in the first line.
5. **Tone:**
   - no blame ("you entered an invalid…");
   - no exclamation marks;
   - no "please";
   - no "successfully".
6. **Counts:** "1 test failed", "3 tests failed" (proper plurals).
7. **Sentence case,** with no full stop on single-phrase labels and buttons; sentences in help text end with a full stop.
8. **Name the key** the user can press: "Shift+F1 Controls", in the `keys::hint` format (§12.11).
9. **Keep it short:** a toast fits in one line at 1366 wide (about 90 characters). Longer goes inline or in Messages.
10. **Ellipsis "…"** only on commands that need more input before they act (a file dialog, a form). Commands that open a tab or act at once have none.

*Implemented in (U1-4):* `messages::Note::failed` and `messages::plain` (an OS error becomes a plain reason; the raw text is a detail); about 20 texts in `app.rs` rewritten by these rules.

### 12.9 Dialogs and confirmations

- **Prefer undo to confirmation.** Ask only when the action cannot be undone and loses work: unsaved disks, cards and tapes (existing), overwriting a file, deleting a project file, discarding an unsaved editor buffer, sending a costly AI request beyond the budget.
- **Form:** a centred `egui::Modal` (as `confirm_modal`):
  - the title says the question ("Unsaved changes");
  - the body lists what would be lost;
  - the buttons are verbs.
- **Order:** primary first (strong, accent fill), then the alternative, then **Cancel** last.
  - Esc = Cancel. Enter = the primary action, except for destructive ones, where Enter does nothing.
  - "Always…" choices sit apart from the main row (after a separator or in a "More" fold).
- **No modal for information.** Use inline text or a toast.
- **File pickers** are native (rfd) and remember the last folder per purpose (projects, tapes, images, exports).

### 12.10 Undo and redo

- **Every editor has undo and redo,** tested.
  - Keys: Ctrl+Z, then Ctrl+Y or Ctrl+Shift+Z (⌘ on macOS), active while the editor has keyboard focus.
  - Buttons ↩ ↪ in the toolbar, with tooltips naming the step ("Undo: fill").
- **What counts as one step:** a stroke, a drag, a transform or an AI proposal accepted.
- **History:** at least 100 steps, and kept while the tab is closed during the session.
- **History lives with the asset, not the widget.** Switching sprites or frames keeps each one's history (as `studio/sprites.rs` does today).
- **AI changes** are undoable like any other: one step each, labelled "AI: …".
- **Live state edits** (memory editor pokes, cheats) are not undoable. Say so in the tooltip, and use rewind (F8) as their undo.
- U5.0 adds an undo history panel with visual diffs, as one shared `UndoStack<T>` with labels.

### 12.11 The shortcut scheme

**Keyboard focus**
- There are two owners: the **Spectrum** (the picture) and a **tool** (a tab).
- An accent ring around the picture shows Spectrum focus.
- Clicking a tool gives it the keys. Clicking the picture, or Esc in a tool with no open popup, returns them to the Spectrum.
- While the Spectrum owns the keys, Tab and the arrows never reach egui.
- **Swapped** (U1.3, Ctrl+`: the Editor in the centre, the screen at the top of the left dock), the Editor is home: it has the keys after the swap, a click on the mini-view gives them to the game, and Esc or a click in the Editor gives them back (Esc never reaches the game then). The accent outline is around whichever of the two has them.

**Layers**
- **F-keys** are global, in both focus states.
- **Left Alt** combinations are global. Alt is not a Spectrum key. Right Alt is the default fire key and AltGr, so it is never used.
- **Ctrl** combinations (⌘ on macOS) act only while a tool has focus. While the Spectrum has focus, Ctrl is SYMBOL SHIFT. Ctrl+L and Ctrl+` (U1.3; \` is no Spectrum key) are the global exceptions.
- **Single letters** act only in a focused canvas or grid (graphics tools, tracker notes), never in text fields.

**Reserved keys** (a new binding must not take these):

| Key | Spectrum focus | Tool focus | Stopped in the debugger |
|---|---|---|---|
| F1 / Shift+F1 | Play↔Studio / Controls | same | same |
| F2 / Shift+F2 | Quick save / next slot | same | same |
| F3 | Quick load | same | same |
| F4 | Tape tab | same | same |
| F5 | Tape play/stop | same | **Continue** |
| Shift+F5 | – | – | **Break** (while running in the debugger) |
| F6 / Shift+F6 | Debugger / NMI | same | same |
| F7 hold / Shift+F7 | Fast-forward / toggle | same | – |
| F8 hold | Rewind | same | – |
| F9 / Shift+F9 | Pause / turbo | same | **Toggle breakpoint** at the cursor line (Source, Assembler) |
| F10 / Shift+F10 | Reset / hard reset | same | **Step over** / – (Reset only via Ctrl+F10 or the menu while stopped) |
| F11 / Shift+F11 | Fullscreen / – | same | **Step into / step out** |
| Alt+F10 / Alt+F11 | – | – | **Step back over / step back** (Klive's reverse keys) |
| Alt+F5 | – | – | **Reverse continue**: back to the previous breakpoint or watchpoint hit (the session history, S4.md) |
| F12 / Shift+F12 | Screenshot / Statistics | same | same |
| Alt+Enter | Fullscreen | same | same |
| Ctrl+Alt | Release mouse | – | – |
| Left Alt+P | Command palette | Command palette | same |
| Left Alt+0 / 1 / 2 / 3 | Focus picture / left / right / bottom dock | same | same |
| Ctrl+L (⌘L) | Library | Library | same |
| Ctrl+` (⌘`) | Swap screen and Editor (U1.3; the key left of 1, on any layout) | same | same |
| Ctrl+Shift+P (⌘⇧P) | (SYMBOL+CAPS+P) | Command palette | same |
| Ctrl+S / Ctrl+Shift+S | SYMBOL SHIFT+S | Save / Save as (editor) | same |
| Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z | SYMBOL SHIFT+… | Undo / redo | same |
| Ctrl+F / Ctrl+G | SYMBOL SHIFT+… | Find / go to line | same |
| Ctrl+B / Ctrl+R | SYMBOL SHIFT+… | Build / Build & Run | same |
| Ctrl+Enter | SYMBOL SHIFT+ENTER | Send (AI) / accept proposal | same |
| Esc | BREAK | Close popup → cancel → focus picture | – |

**Rules**
- **Every binding** lives in `ui/keys.rs`, has a name, appears in the Keys tab (renamed "Keyboard shortcuts") and in the tooltip of its button or menu item.
- **Display format:**
  - Linux and Windows: "Ctrl+Shift+P", "Shift+F1";
  - macOS: "⌘⇧P".
- **Editors may add single-letter keys** only for canvas tools (§12.15) and tracker entry (U6), and only listed in their own section of the Keys tab.
- **Rebinding** (as in Klive) comes later. The registry makes it possible.

*Implemented in (U1-1, U1-2, U1-17):* `ui/keys.rs` (the one table: chord, context, command, label, section; the Keys tab and the tooltips are generated from it), `ui/focus.rs` (who has the keyboard: the Spectrum or a tool, and the ring); U1.3's swap: `ui/swap.rs`. Mouse and gamepad buttons bind to the same commands: `input/bindings.rs`.

### 12.12 Presentation of AI suggestions

- **Every AI change is a proposal until accepted.** That covers files, sprites, maps, songs and settings.
  - **Text:** a unified diff in monospace, with − and + lines and line numbers, in `status.error` and `status.ok` tints plus the −/+ prefix, so it does not rely on colour. Long diffs fold, with the first change shown.
  - **Pictures** (sprites, maps, screens): before and after side by side at the same zoom, with a blink toggle. Changed pixels are outlined and changed cells marked with a hatch, never by colour alone.
  - **Music:** the changed rows highlighted in the tracker, with an A/B play button.
  - **Cost delta,** always: "+64 bytes, ZX0 +21, +180 T per frame, bank 2".
- **Buttons:** **Accept** (primary, Ctrl+Enter), **Reject** (Esc), **Edit** (accept into the editor for changes before saving).
  - "Allow edits for this chat" is a separate, later choice.
  - Even with it, every change still appears as a diff card in the chat, with **Undo**.
- **The tool card** shows the tool's name in words ("Change a file: main.asm"), the summary, and inputs as a readable list. Raw JSON goes under Details.
- **AI suggestions in editors** (U5, U6) use the same `Proposal` widget. Several proposals stack in a list. One is active at a time.
- **Sending and cost.** What is sent, and to whom, is stated once per project (the existing notice). The running cost stays visible in the tab.

*Implemented in (U1-7):* `ui/diff.rs` (the unified diff), `ui/designer.rs` (`Card`: the size line, the numbered diff, picture pairs from U5.0; Accept with Ctrl+Enter, Reject, Edit, "Allow edits for this chat", Undo of an accepted change), `ferrite-ai` `tools::Proposal` (before and after, filled before the tool runs). Reject with Esc and the cost delta came later (U1 leftovers): `proposal_cost.rs`, "Cost: +5 bytes, +26 T (the changed lines once each)" for source files; no ZX0 figure for source changes yet (compressing the whole program per proposal is slow).

### 12.13 Numbers and units

| Quantity | Format | Examples |
|---|---|---|
| T-states | thousands separator ",", unit "T" | 70,908 T · 1,240 T/frame · 374,200 T (5.35 frames) |
| Share of a frame | integer % with a space | 41 % · 1.8 % (one decimal under 10 %) |
| Addresses | `$` + 4 upper-case hex digits | $8000, $5C78 |
| Bytes and ports | `$` + 2 hex digits | $FE, port $7FFD |
| Sizes | B under 1 KB, then KB or MB with one decimal (1 KB = 1024 B) | 175 B · 3.2 KB · 48 KB |
| Banks | "bank N" (0-7); "main" for 48K RAM; ROM n | bank 5 · RAM 2 · ROM 1 |
| Frames and rates | integer frames; Hz with 2 decimals for machine rates; fps for updates | 6 frames · 50.08 Hz · 25 fps |
| Durations | ms under 1 s, then s, then m:ss | 18 ms · 4.6 s · 0:44.9 |
| Clock | `fmt::mhz` (exists) | 3.5 MHz · 1386 MHz · 14.3 GHz |
| Multipliers | "×" before | ×2 · ×4096 · ×94,000 |
| Compression | "ZX0 2,832 (69 %)" | – |
| Pixels and cells | W×H with "×" | 16×16 px · 2×2 cells |

- **Columns:** numbers in tables are right-aligned and monospace.
- **Precision:** never more than is meaningful (no "0.00 ms" when the value is unknown; show "–").

### 12.14 Accessibility rules

1. **Contrast:** text ≥ 4.5:1 against its background (tokens §12.4); UI parts (borders of inputs, focus ring) ≥ 3:1.
2. **Never colour alone** (icons, words, shapes, patterns). Check new palettes with the colour-blind preview (U5.0 adds one in the studio; until then, the `ux/` method of §1).
3. **Text** ≥ 11 pt, painted text included. The UI text size setting (U1-12) scales everything; layouts must survive 150 %.
4. **The keyboard reaches everything:** every action is in a menu or the command palette, and custom widgets are focusable. Use `Sense::click()` plus `widget_info`.
5. **Labels for assistive tech:** custom-painted widgets call `response.widget_info(|| WidgetInfo::labeled(WidgetType::…, enabled, "…"))`.
6. **Motion:** pulses and fades (the approval badge) stay subtle, and nothing flashes more than 3 times a second. The GigaScreen preview warns about flicker (U5.2).
7. **Time:** nothing that needs reading disappears on a timer without a way back (Messages).

### 12.15 Graphics editors: the common frame (U5.0, U5.1-U5.6, K3, K4, K7, K8, K10)

These are rules and named widgets, not a design spec. Everything here lives once in the U5.0 core (`ui/gfx/`, proposed) and is reused by every editor plug-in.

**Layout** (inside one dock tab; the editor's `min_width` is 780 pt, as the Graphics studio's today):

```
┌ toolbar: asset ▾ · TargetSwitcher · zoom · grids · onion · undo/redo · ⚙ ┐
│ ToolStrip │              Canvas                         │ Properties  │
│ (36 pt)   │  (rulers in cells; clash overlay; selection)│ (220-320 pt,│
│           │                                             │  folds to a │
│           │                                             │  popover)   │
├───────────┴─────────────────────────────────────────────┴─────────────┤
│ Timeline (only for assets with frames or keys; resizable, foldable)   │
├───────────────────────────────────────────────────────────────────────┤
│ CostBar: 512 B · ZX0 211 B · bank 2 · draw 1,240 T (1.8 %) · ✔ budget │
└───────────────────────────────────────────────────────────────────────┘
```

- **Construction.** Build it with egui panels inside the tab: `Panel::left` ToolStrip, `Panel::right` Properties, `Panel::bottom` CostBar then Timeline, `CentralPanel` Canvas. Below 780 pt, Properties fold into a ⚙ popover and the ToolStrip stays.
- **Canvas status line.** It sits under the canvas, Small: "x 37 y 12 · cell 4,1 · $4025 · ink 2 paper 7 bright".

**Machine target**
- `TargetSwitcher` is a segmented control: **48K · 128K · +2A/+3 · Timex · ULAplus · Pentagon** (Next later). It shows the derived version for that model and sets the colour grid (below).
- **Compare** (toolbar toggle) shows `ComparePreviews`: up to four models side by side at the same zoom, each labelled with its model and its own cost line. They are rendered by the emulator's ULA (`zx`), with differences per cell hatched.
- The source asset is edited once. Derived versions are read-only previews unless the user forks one.

**Drawing keys and mouse** follow **Aseprite's defaults**. It is the pixel-art standard most Spectrum artists already use; its single-letter tool keys match Pyxel Edit and Photoshop for the common tools, and its frame and timeline keys suit animation. Check the table against Aseprite's current key reference when implementing.

| Action | Key / mouse |
|---|---|
| Pencil / eraser / fill / line | B / E / G / L |
| Rectangle (Shift: ellipse) | U |
| Eyedropper | I; hold Alt for a temporary pick; middle-click picks (Multipaint) |
| Marquee / magic wand / move | M / W / V |
| Hand (pan) | H, or hold Space and drag, or middle-drag |
| Swap ink and paper | X |
| Flip horizontal / vertical | Shift+H / Shift+V |
| Undo / redo | Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z |
| Select all / deselect / delete selection | Ctrl+A / Ctrl+D / Del |
| Copy / cut / paste | Ctrl+C / Ctrl+X / Ctrl+V |
| Previous / next frame | , / . (and ← → in the timeline) |
| Play / stop the animation | Enter |
| New frame | Alt+N |
| Onion skin | F3 inside the canvas (the canvas has focus, so it doesn't reach the global quick load; check against §12.11 first, or use Shift+O) |
| Show grid | Ctrl+' (cycles the grid set below) |
| Left / right button | ink / paper (or draw / erase on masks) |

- **Spectrum additions** (proposed, configurable, listed in the Keys tab under "Graphics editors"): **K** toggles the clash overlay, **T** cycles the machine target, **Shift+T** toggles Compare, **C** toggles cell snapping for selections. Check them against Aseprite's map before fixing them.
- **Focus.** Single-letter keys work only while the canvas has focus (§12.11).

**Zoom and grids**
- **Zoom** in integer steps only: 1, 2, 3, 4, 6, 8, 12, 16, 24, 32. The wheel zooms around the pointer; "Fit" and "1:1" are in the toolbar. Never smooth the pixels.
- **Grids** are one toggle cycle, *off → colour cells → pixels + colour cells → tiles*. The pixel grid appears only from 6× up.
- **The colour-cell grid follows the target:** 8×8 (standard attributes), **8×2** (multicolour engines, K9/K18), **8×1** (Timex hi-colour). Cells line up with the screen's character grid, offset by the asset's position. The tile grid (8/16/24/32) is per map.
- **Line styles:** cell lines use the accent at 50 % alpha; pixel lines are white at 15 %. Both stay ≥ 3:1 against the canvas at the zoom where they appear.

**Selection and transforms**
- **Selections:** rectangle and magic wand (by colour, or by cell).
- **Snapping:** a selection snaps to colour cells when C is on, and shows its size in px and cells.
- **Transforms:** move (V, arrow keys = 1 px, Shift+arrows = 8 px), flips, rotate 90°, and scale by integers. Transforms preview live and commit as one undo step.
- **Masks** move with their pixels.

**Onion skin**
- Previous and next frames are tinted **sky** (before) and **orange** (after), from the chart palette. They are 1-3 frames deep, with an opacity slider. Never exported.
- With masks, the onion shows the mask outline.

**Timeline and keyframes**
- **One `Timeline` widget** for animation, tile animation, attribute effects and cutscenes.
- **Layout:** rows are tracks (frame, position, path, colour, …); columns are ticks at the game's update rate (50, 25 or 16.7 fps, shown in the header).
- **Marks:**
  - keys are diamonds ◆ (filled when selected);
  - interpolated spans are lines;
  - holds are bars;
  - the loop range has brackets.
- **Editing:**
  - click selects and drag moves;
  - Alt-drag duplicates and Del deletes;
  - double-click adds a key;
  - right-click sets the easing (curve icons with names).
- **Navigation:** Ctrl+wheel zooms the timeline. The playhead follows playback.
- **Durations** show in frames and ms ("6 f · 120 ms").
- **Named sequences** are a list beside the timeline (walk, run, jump).

**Clash overlay**
- `ClashOverlay` marks every colour cell whose pixels need more colours than the target allows. It uses a **hatched outline** plus a count badge ("3"), not red fill alone.
- Hovering a cell names the colours and the sprites or layers involved.
- Locked cells (U5.2) show a 🔒 badge.
- The same overlay is used on the running game's picture (clash heat map, U5.2).

**AI proposals**
- AI proposals use `Proposal` / `ImageDiff` (§12.12): before and after at the same zoom, changed pixels outlined, the cost delta, and Accept / Reject / Edit.
- An accepted proposal is one undo step, "AI: …".
- The asset API is the same one the editor uses, so anything the AI did is something the user could do by hand.

**Cost readouts**
- `CostBar` is always visible at the bottom of a graphics editor. It shows:
  - **bytes** (raw);
  - **ZX0** (packed, computed on a worker, "…" while working);
  - **bank**;
  - **draw cost** in T-states per update, from the Kit's `;@ cost` contracts, plus its share of the frame;
  - the project budget state.
- **Budgets:** when over a project budget, the item turns `status.warn` or `status.error` **with** ⚠ or ✖ and the words "over budget by 320 B".
- **Tooltips** give each number's source ("ZX0 of the frames as exported; contract `spr_draw_16x16`").
- **Formats** follow §12.13.

### 12.16 Checklist before calling an editor done (K and U stages)

- [ ] It is a dock tab with `TabInfo` (title, icon with font coverage, home dock, `scroll`, `restore`) and a `min_width`. It works from that width to 2,000 pt and at 100 %, 125 %, 150 % and 200 %.
- [ ] Its toolbar follows §12.6; its sub-views are a selectable row; its settings sit in a ⚙ popover.
- [ ] It has an empty state with buttons, a loading state for work over 300 ms (work on workers), and inline errors that say what, why and the fix.
- [ ] Text uses the tokens. Contrast is ≥ 4.5:1 and text ≥ 11 pt. No meaning is carried by colour alone (checked with the colour-blind simulation).
- [ ] Every action is reachable from the keyboard (menu or command palette). Its keys are in `ui/keys.rs` and the Keys tab, and are free of the reserved keys (§12.11). Single letters work only in its canvas or grid.
- [ ] Undo and redo cover every change (Ctrl+Z/Y and buttons with named steps), and are tested.
- [ ] Unsaved state is marked (●), and closing or quitting with unsaved changes asks (§12.9).
- [ ] Numbers use `ui/fmt.rs` (T, $hex, bytes, banks, %).
- [ ] AI changes arrive as proposals with a diff or before/after, a cost delta, and Accept / Reject.
- [ ] Graphics editors use the common frame (§12.15): canvas, grids, target switcher, cost bar, timeline and onion skin where relevant.
- [ ] Custom-painted widgets set `widget_info`.
- [ ] Words follow §5.1 and §12.8. Buttons follow the ellipsis rule.
- [ ] Its settings follow principles 7 and 8 (§12.1). Each has a purpose label and a "when you'd want it" tooltip; settings that don't apply are disabled with the reason; anything set automatically shows its source and is scoped to the game or project.
- [ ] Headless screenshots (with U1-13, scripted interaction) are added to the stage's doc: empty, loaded, busy, error, plus a narrow dock and 200 %.
- [ ] The UI pass costs under 1 ms at 1600×1000 with the editor open (measured as in §8).

*Tools for this checklist (U1):* UI scripts and headless screenshots: `src/script.rs` (`--headless --script FILE --script-out DIR`; `script::Harness` runs a script in a unit test without a GPU). Settings with a source and a game scope: `src/scope.rs`; purpose labels and reasons: `ui/hardware.rs`.

---

## Appendix: screenshots

| File | What |
|---|---|
| ux/01-start-screen.png | First run, play mode, default window |
| ux/02-studio-first-run-default-window.png | Studio at 1113×888: picture 400 px |
| ux/03-studio-1366x768.png | Small laptop |
| ux/04-studio-1280x800-at-125.png | 1280×800 at 125 % |
| ux/05-hidpi-200-crop.png | 2880×1800 at 200 % (crop) |
| ux/06-start-screen-in-studio-1920.png | Start card over the studio |
| ux/07-help-menu.png | The Help menu |
| ux/08-play-mode-controls-hint.png | Glimmerwood title and the controls hint |
| ux/09-play-mode-statistics-overlay.png | The statistics overlay |
| ux/10-controls-tab.png | The Controls tab |
| ux/11-library-opened-from-play-mode.png | Library in the left dock |
| ux/12-library-offline-and-wide.png | Offline, and in a wide dock |
| ux/13-ai-designer-no-project.png | The designer's dead end |
| ux/14-ai-designer-approval-and-claude-code.png | Approval without a diff; Claude Code settings |
| ux/15-new-project-form.png | New project, a name that is too long |
| ux/16-build-errors.png | Missing `gen/`, unknown manifest key, "no build" |
| ux/17-basic-project-built-and-running.png | Dodge (BASIC) built and running |
| ux/18-source-tab-breakpoint.png | Stopped at main.bas:123 with the profile |
| ux/19-debugger-in-bottom-dock.png | Debugger clipped in the bottom dock |
| ux/20-tool-needs-more-room.png | "This tool needs more room" |
| ux/21-frame-budget-and-timeline.png | Frame budget and timeline (Gauges) |
| ux/22-cvd-frame-budget-timeline.png | The same, simulated deuteranopia and protanopia |
| ux/23-cvd-statistics.png | Statistics verdicts, simulated |
| ux/24-statistics-tab-kit-game.png | Statistics for a Kit game |
| ux/25-memory-trace-profiler.png | Memory, Trace (no empty text), Profiler |
| ux/26-sound-chip-and-source-empty.png | Sound chip, Source empty state |
| ux/27-music-studio.png | Music studio |
| ux/28-graphics-studio-and-export.png | Graphics studio (empty), sprite export |
| ux/29-assembler.png | Assembler |
| ux/30-left-dock-player-tabs.png | Tape, Cheats, Netplay, DivMMC |
| ux/31-left-dock-hardware-keys-about.png | Beta 128, Interface 1, Keys (clipped), About |
| ux/32-graphics-viewer-and-printer-tofu.png | Graphics viewer; the Printer tab's missing icon |
| ux/33-hardware-test-tape.png | hwtest.tap on the 48K |
| ux/34-studio-glimmerwood.png | Studio with Glimmerwood and the Controls tab |
| ux/35-project-tab.png | Project tab: a Kit C demo; Gauges with Tests |
