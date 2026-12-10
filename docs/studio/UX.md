# Studio interface research and style guide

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

1. **The picture is the product.** Tools frame the Spectrum; they never bury it. A tool that needs room asks for it ("This tool needs more room. Move it to the bottom dock").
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
- The Studio status bar names the keyboard owner. A successful tape load, tape play or restart, snapshot load, or project Build & Run gives the Spectrum the keys. Building alone keeps the current focus.
- Clicking a tool gives it the keys. Clicking the picture, or Esc in a tool with no open popup, returns them to the Spectrum.
- While the Spectrum owns the keys, Tab and the arrows never reach egui.
- **Swapped** (U1.3, Ctrl+`: the Editor in the centre, the screen at the top of the left dock), the Editor is home: it has the keys after the swap, a click on the mini-view gives them to the game, and Esc or a click in the Editor gives them back (Esc never reaches the game then).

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
2. **Never colour alone** (icons, words, shapes, patterns). Check new palettes with the colour-blind preview in the graphics editor.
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
