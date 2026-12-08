# Performance view: what a Spectrum developer wants to see

Work packet **S1** (user, 2026-12-06). Seeded by an idea from a Codex
session (the statistics view should separate "is the emulator keeping up
with the machine" from "is the game keeping up with its own budget"),
extended here. **Phase 1 and phase 2's contention attribution, tear
detector and live per-routine costs are built (2026-12-06); see §10 for
the status and where to resume.**

Today the Statistics tab/overlay shows emulation %, host display fps,
audio, CPU speed, present mode and the frame count; Debug > Frame budget
shows busy/halted/contended T-states per frame and per scanline. Nothing
shows the game's own rhythm.

## 1. The three-line summary (always visible)

| Line | Shows |
|---|---|
| Machine | emulated refreshes per wall-clock second vs the model's nominal rate (48K 50.08 Hz, 128K 50.02 Hz...), % of real speed |
| Game | logic updates/s and new pictures shown/s, separately, plus the update cadence ("every 3 frames, slipped to 4 in 6 % of updates") |
| Budget | work vs available T-states per update (rate x frame T-states), average, worst, worst 1 %; deliberate waits shown apart from work |

Host presents/s moves to a secondary line. The pair of first two lines
diagnoses a slowdown: machine at 100 % and the game slipping is the game's
problem; machine below 100 % is the emulator's or the host's.

## 2. Where the numbers come from

* **Ferrite projects (exact):** the Kit's frame module already counts
  updates, frames, overruns and the rate. Give them a declared telemetry
  contract (e.g. `;@ telemetry updates=... frames=... overruns=...
  rate=...` or a `;@ struct fr_stats`) that the studio reads through the
  debug symbols, for asm, C and BASIC Kit projects alike. Scheduler tasks
  report per-task runs, cost and overruns the same way.
* **Any 128K game (exact):** count writes to port $7FFD that change the
  displayed screen: those are picture flips, no instrumentation needed.
* **Unknown 48K games:** "not instrumented" rather than guessing from
  pixels, plus a **Find game loop** helper: record RAM per frame, list
  bytes that change by exactly +1/-1 at 2-25 Hz in lockstep (the method
  that measured Spectrum Elite at 5.9 fps in the rear view), the user
  picks one, and it is remembered per title in the library.

## 3. Frame timeline ("Tracy for the Spectrum")

A strip per frame across its T-states (top border, picture, bottom
border), scrolling back through recent frames:

* CPU busy / halted / contended / in the interrupt, with the beam position;
* event markers: interrupt, screen flip, border and beeper writes, AY
  writes, update start/end, scheduler tasks colour-coded by name;
* click a span: the routine (symbols, `.fdbg`) and its source line; with
  the code editor idea, open it there.

## 4. Spectrum-specific detectors

* **Tear detector (beam race):** the emulator knows the T-state of every
  screen write and the raster line; flag writes to lines being displayed
  right then (tearing and flicker risk), as a red overlay on the picture
  and a count per frame. Useful for single-buffered 48K games.
* **Contention attribution:** T-states lost to contention per frame, split
  by the code and data responsible ("8,400 T lost; 61 % reading MX_QSQ at
  $DC00, bank 7"), with a hint where moving it would help (today's K2
  finding, automated).
* **Interrupt health:** ISR duration (average/worst), start jitter, lost
  interrupts (arrived while DI; the E4 class of bug the Kit fixed).
* **Stack high-water marks:** main stack and the deepest ISR stack seen,
  against GX_GUARD and the Kit's declared stacks; warn before a PUSH clear
  or a music player can corrupt memory.
* **Sound cost:** AY player and beeper T-states per frame.

## 5. Budget tools

* **Targets:** the developer sets a target rate (from the manifest or the
  frame module); the summary shows pass/fail and the share of updates
  missing it.
* **Cadence histogram:** frames per update (2/3/4...), longest slip streak,
  jitter, worst 1 %.
* **Per-routine live costs:** measured T-states vs each routine's `;@ cost`
  (the `--measure` feature, live), highlighting routines over their
  contract.
* **Headroom:** spare T-states per update and an estimate in the game's own
  units where telemetry gives per-object costs ("room for about 1 more
  ship", "about 6 more sprites").

## 6. Capture, replay, compare

* **Slow-update capture:** when an update overruns, keep a rewind point and
  its timeline; "jump to it" opens the debugger there.
* **Deterministic replay profiling:** profile an input recording (RZX or
  Ferrite's own) so every run sees the same frames; exact before/after.
* **A/B compare:** pin a baseline run and overlay a new one (cadence,
  budget, per-routine deltas), e.g. before and after an optimiser change.
* **Model matrix:** run a replay headless on 48K, 128K, +2A/+3, Pentagon
  and list the rates side by side.
* **Report export:** a local Markdown/PNG report (never published).

## 7. AI designer access

A read-only `performance` tool for the AI designer and the MCP server: the
summary, cadence, worst updates, top routines and contention sources, so
an AI can answer "why did it slow down?" and propose targeted changes
(with the existing approvals).

Coordination with the compilers' M5 (source-level debugger and profiler,
2026-12-07): the name `performance` stays reserved for this tool. M5 did
not add a profiling tool; it extended `frame_budget` with `by_source`
(exact T-states per frame by function and by source line, from this
recording with `PerfConfig::profile` on), and added `variables` plus
source-line options to `debug_run`, `step` and `disassemble`. A future
`performance` tool can include the same by-source breakdown through
`zxdb::profile`.

## 8. Phasing

1. Summary lines, Kit telemetry contract, 128K flip counting, cadence
   histogram, frame timeline with events and tasks, interrupt health,
   stack high-water marks.
2. Contention attribution, tear detector, live per-routine costs vs
   contracts, slow-update capture, replay profiling and A/B compare.
3. Find game loop for unknown games, model matrix, headroom estimates, the
   AI `performance` tool, report export.

## 9. Ownership notes for the builder

Touches `crates/zx` (event recording: port writes, screen writes vs beam,
stack depth, ISR timing; off when not viewed, zero cost in normal play),
`crates/ferrite` (Statistics tab/overlay, Debug panels), the Kit's
`frame.asm`/`sched.asm` (telemetry contract only; coordinate with the Kit
track), ferrite-ai (the tool). Accuracy rule: recording must not change
emulation (same per-frame hashes; `tools/compare_refs.py` unchanged).

## 10. Status (resume here)

**Phase 1: done (2026-12-06).** **Phase 2: done but for some leftovers
(2026-12-08):** contention attribution, the tear detector, live
per-routine costs, slow-update capture and replay, deterministic replay
profiling (of the session, a saved `.fzr` or an `.rzx`) and A/B compare.
**Phase 3: done (2026-12-08):** the game loop of an unknown game, the
model matrix, headroom, the AI `performance` tool, report export. What
is left is under Remaining.

### What is built

* **Recording** (`crates/zx/src/perf.rs`, `Machine::set_perf`,
  `take_perf_frames`, `flip_count`): off by default. While on, frames at
  1x CPU speed run through the instruction-by-instruction path (as the
  frame budget meter's do) and each frame becomes a `PerfFrame`: busy,
  halted, interrupt and contended T-states in 32 T bins with a PC sample
  each, interrupts accepted, the deepest interrupt stack, the main
  program's lowest SP (inside a stack window), and its events with their
  T-states: `Int` (return address), `IntEnd` (the routine returned there
  with the SP it interrupted), `Flip` / `Paging` ($7FFD), `Border`,
  `Beeper`, `Ay` (register, value) and `Probe` (execution reached a probe
  address; `b` = the word after it, e.g. a CALL's target). Ring buffers:
  64 frames kept until taken, 8,192 events a frame (more are counted).
  Turbo frames, RZX playback and debugger single steps are not recorded
  (a frame stepped through is marked incomplete). The bus counts screen
  flips ($7FFD writes that change bit 3) always, recording or not.
* **Kit telemetry** (games/kit/frame.asm, sched.asm; existing `;@`
  syntax only): `fr_stats` is a `;@ struct fr_telemetry` record at a
  well-known label: version byte 1, then pointers to `fr_updates` (new:
  updates fr_update gave, a word; 38 T per update), `frames`, `overruns`,
  `fr_rate` and `fr_spare`. It sits after fr_update's `ret`, so it comes
  with fr_update and costs nothing in programs that do not use it
  (Glimmerwood and the Kit 1 demos are byte-identical). The task table is
  declared `;@ var FR_TASK_TAB:fr_task[FR_TASKS]` (no bytes). The studio
  reads the layouts from the `.fdbg` (`variables` -> struct fields), with
  the Kit's own as the fallback, for asm, C and BASIC projects
  (`perf::tests::telemetry_in_asm_c_and_basic_kit_builds`).
* **Tracker** (`crates/ferrite/src/perf.rs`): `Telemetry::resolve`
  (symbols + `.fdbg`): `fr_stats`, probes at `fr_update` (the update's work
  ends), `fr_update.go` (the wait is over, an update starts),
  `fr_tasks.call` and `+3` (a task's CALL and return; cost = T between
  them - 17, as tests/gauges.rs measures), `FR_TASK_TAB` (overruns and
  budget per task), `STACK_TOP`/`STACK_SIZE` (default 512, the Kit's
  config) and `GX_GUARD`. `PerfTracker` keeps the last 150 frames for the
  timeline and 500 frames (10 s) of statistics and computes:
  * cycles: Kit updates (between update starts; wait = from `fr_update` to
    `fr_update.go`), else pictures (between flips; wait = HALT), else
    frames (wait = HALT);
  * cadence: histogram of frames per cycle (1-8, 9+), the typical cadence,
    the target (manual in the tab, else the frame module's `fr_rate`, else
    the typical cadence), share late, longest slip streak, jitter (sigma
    of the cycle length, ms), worst 1 %, PASS when at least 95 % are on
    time;
  * budget: work = cycle length - wait, against target x frame T-states:
    average, worst 1 %, worst, and the waits' share of the time;
  * interrupts: routine length average/worst (Int to IntEnd), acceptance
    T-state min/max/sigma, lost (a complete frame with no interrupt), double;
  * stacks: the main program's lowest SP inside the declared stack (all of
    memory when none is declared) and the deepest interrupt stack, against
    GX_GUARD;
  * tasks: runs/s, average and worst cost, overruns and budget from the
    table.
* **Emulation thread** (`emu.rs`): `Command::WatchPerf` (the app sends it
  while the Statistics tab, its play-mode overlay or Debug > Frame budget
  is on screen), `Command::Perf(PerfCmd::{Telemetry, Target, Reset})`; it
  feeds the tracker after each real frame (run-ahead and rewind frames are
  dropped), and `Status::perf` carries the numbers (an `Arc`). Not during
  netplay (rollbacks run frames again).
* **UI:** the Statistics tab leads with the Machine / Game / Budget lines,
  the host's numbers below; then the cadence histogram with the target
  (Auto or 1-6 frames) and PASS/FAIL, budget bars, interrupt health, stack
  high-water marks, the task table and "Start the statistics again". The
  play-mode overlay (Shift+F12) shows the three lines compactly over a
  dimmer host line. Debug > Frame budget adds the **frame timeline**
  (`ui/debug/timeline.rs`): 10 strips of recent frames across their
  T-states under a top border / picture / bottom border ruler, coloured by
  busy, contended, interrupt, halted and the Kit's wait; marks for the
  interrupt, flips (on top), update end (upper half) and start (lower
  half), border (top edge), beeper, AY and paging (bottom edge); a band of
  the scheduler's tasks coloured by name; Live / Older / Newer and the
  mouse wheel scroll back (freezing it); hovering or clicking names the
  point (beam line and region, state, PC as a symbol, `file:line` from the
  project's `.fdbg`, the events there).
* **Contention attribution** (phase 2's first item): while recording, the
  bus's hooked memory path (on while recording, so the per-access cost is
  zero otherwise) blames each memory access for the wait states added
  since the last one (`Bus::perf_mark`; I/O and internal no-MREQ cycles
  move the mark past theirs). `PerfFrame` gets `contention_code` (by
  instruction address; a HALT's for the halted time), `contention_mem`
  (by fetch/read/write, RAM bank, 8-byte block) and `contention_wait`:
  contention while halted, or in the program's wait (`PerfConfig::wait`,
  the Kit's `fr_update` .. `fr_update.go`, out of interrupt routines),
  which costs nothing and is in neither list. So `sum(code) + wait =
  contention` exactly; I/O and internal cycles are the memory list's
  remainder. The tracker sums them over the statistics window (buckets of
  50 frames), and the Statistics tab's **Contention** section shows T a
  frame and the share of the frame, the top five routines (instructions
  grouped by the nearest symbol), the top five memory places (named by
  symbol, or "the screen", with the address and the 128K bank), the
  waiting share and the I/O/internal share, and a hint when one place
  that is not the screen takes over 20 % ("Moving this data (X) to
  uncontended memory would save about N T a frame"). Vector 128K: 2,400 T
  a frame, 55 % of it gx_clear_view clearing the two screens (banks 5 and
  7), 26 % waiting; Gauges 48K: 1,900 T a frame, 92 % of it in
  fr_update's wait; no hint for either (correctly: there is nothing to
  move).
* **Tear detector** (phase 2's second item): while recording, a CPU write
  to the displayed screen (bank 5, or 7 when the 128K shows it) that lands
  on the paper line the beam is drawing (a pixel byte of that line while
  the beam is in its 128 T of paper; an attribute while the beam is inside
  its character row) is a *beam race*: part of the line shows the old
  bytes and part the new. `PerfFrame::races` and `race_lines` (per paper
  line). The tracker counts them over the statistics window (frames with
  races, total, the worst frame) and per line over the last 50 frames. The
  Statistics tab's **Beam races** section gives those numbers, the lines
  and character row hit most, and what to do; "Show them over the
  picture" (on by default) paints those paper lines red over the picture,
  stronger the more often; the timeline's frame line adds the frame's
  count. Gauges 48K (single screen): 130-140 races in 16-20 % of frames on
  lines 46-61 (the SPEED and ALT dials' needles); Gauges 128K and Vector
  128K (two screens): none; Vector 48K: about 500 in 16 % of frames.
* **Live per-routine costs** (phase 2's third item): `Telemetry::resolve`
  takes every `.fdbg` function whose contract has a `cost` clause
  (`cost A..B`, `cost A`, or with a per-item part `+ 74..110 per pixel`;
  `parse_cost`) and `PerfConfig::routines` times them: when execution
  reaches an entry, the machine notes the return address on the stack and
  SP after the return; the call ends when an instruction leaves PC there
  with that SP (routines that fall through into another end together; an
  interrupt taken at the entry is the same call). Interrupt routines and
  halted time are left out (a routine called by an interrupt routine
  counts its own time), and the contention inside is kept apart, since
  `;@ cost` counts T-states without it. `PerfFrame::routines`:
  `RoutineCost` per entry (calls, total, min, max, contention, min and max
  without contention). The Statistics tab's **Routines against their ;@
  cost** table: calls/s, min/average/worst without contention, the
  declared cost, contention a call and the share of the time; those over
  their declared maximum (fixed costs only) or under their minimum come
  first, marked. Gauges and Vector: about 20 routines timed, all inside
  their contracts (`perf::tests::recording_kit_programs_does_not_change_emulation`
  asserts it); with contention counted, page_out, page_c000, db_end,
  gx_pset and others were over by 6-26 T on the 128K, which is why it is
  apart.
* **Visual-test hooks:** `--open-window project-run` (headless: build the
  project given and run its tape, as Run does), `--open-window
  timeline-pick` (pick a point in the timeline once the game runs). The
  headless loop feeds a tracker as the emulation thread does.

**Phases 2 and 3 (2026-12-08):** the Statistics tab has two pages, **Live
statistics** (as before) and **Investigate** (`ui/perf_lab.rs`; the tab
names the slow updates caught, "Investigate (3 slow)"). The lab's engine
is `crates/ferrite/src/perf_lab.rs` (`LabEngine`, `LabCmd` sent as
`PerfCmd::Lab`), run on the emulation thread (`emu/perf_jobs.rs`) and,
for the scripts, at once in the headless loop.

* **Slow-update capture** (`perf.rs`): every update (or picture, or frame)
  past its target is kept as a `SlowCycle` (its start frame and T-state,
  frames, period, work, target): the 32 newest (`PerfStatus::slow`) and
  the 5 with the most work (`PerfStatus::worst`). With the session history
  on (S4), each is a rewind point: **Replay** seeks the history to the
  update's start frame, runs it again (with its recorded inputs) with the
  profiler at full detail on the history's own machine (the other
  recorders quiet, as for the history's seeks), then seeks back to where
  the session was. The page shows "the same as measured live" (or the
  difference), the routines in it (own T-states, the share of its frames,
  calls, contention) and its worst contention by memory, named.
* **Deterministic replay profiling** (`profile_replay`): the session
  (`History::save_replay`, the S4 format) replayed on a machine of its own
  with recording and the profile on, through the same tracker; the same
  recording gives the same numbers (`Run::numbers`, compared as text).
  `profile_recording` takes a saved `.fzr` or an `.rzx` (the machine plays
  the RZX's inputs, and now records while it does: `run_frame_rzx` steps
  through the profiler's path when recording is on, keeping the
  instruction count as the RZX path keeps it; the run ends with the
  inputs). `ferrite --perf-replay FILE [--perf-report DIR]` does it
  headless: it looks for the game loop halfway through the recording,
  profiles the recording with the updates timed there and prints the
  loop, the summary, the work per update, the worst updates and the
  routines; with `--perf-report` it writes the report. Replay runs at
  about 3,300-4,000 frames a second with the profile on (dev profile:
  900 frames in 0.26 s, Glimmerwood's 1,306 in 0.39 s, an RZX's 400 in
  0.10 s).
* **A/B compare** (`compare`): **Profile the session** (A), **Pin as
  baseline**, change and build, then **Compare with the current build**:
  B is the session's recording run on the new tape (`Replay::media`
  replaced) for as many frames as A, its inputs at the same frames (a
  changed build leaves the recording's path; that is expected). Shown: the
  "did my change help?" line ("Yes, it helped: …", "No, it made it slower:
  …", "No measurable change: …", within 0.5 %, naming the biggest routine
  change other than the wait), rate, work (average, worst 1 %, worst),
  late, longest slip streak and contention per update for A and B with the
  change coloured (green better, red worse, grey the same); routines' T a
  frame A and B sorted by the size of the change; the two cadence
  histograms, A over B.
* **Routine rows** (`RoutineAcc`): each address's own T-states grouped by
  the nearest symbol (`routine_of`: within 4 KB, the same side of $4000,
  a local label folded into its routine; else ROM or the $XX00 page);
  calls from the call tree; contention apart; halted time left out (a
  HALT keeps its own 4 T a time). **A routine's name opens its source in
  the Editor** (the build's debug info, `line_at`; `ui/perf_lab.rs`
  `source_line`): a slow update's rows at the routine's busiest
  instruction, the live "Routines against their ;@ cost" table at the
  routine's entry; and the frame timeline's point has **Open in the
  Editor** (its instruction's line).
* **Find the game loop** (`perf_loop.rs`, `find_loop`): a copy of the
  machine runs 2 x 150 frames. Pass 1 (the profile): the candidates are
  HALTs that take time and short backward jumps (JR/JP, cc or not, at most
  64 bytes back, run at least once a frame) with their exits (the
  fall-through of a conditional one, the conditional forward jumps out of
  its body). Pass 2 (probes on them): a frame wait's exits come just after
  the interrupt (within 400 T of its end) at least 75 % of the time and at
  least twice a second; of those, the one with the fewest exits (the
  outermost wait) wins, then the most waiting. The result: the wait (HALT
  or a wait loop) and where updates start, the rate, the cadence, the
  share waiting and a confidence (the share after the interrupt, lowered
  when another candidate comes close). It becomes the tracker's telemetry
  (`Telemetry::detected`): the updates, budget, slow updates and replays
  are then timed there, for games with no Kit; a Kit build with
  `fr_update` but no `fr_stats` (Glimmerwood) gets the loop's probes
  with the rest of its telemetry (`with_loop`).
* **Model matrix** (`model_matrix`): the session's inputs on the 48K,
  128K, +2A/+3 and Pentagon, each loading the tape afresh and getting the
  inputs at the same time after its load ends; per model the rate (over
  the updates, loading left out), cadence, late, overruns, worst 1 % (and
  its share of the budget), worst, lowest SP (and the declared stack used)
  and the deepest interrupt stack.
* **Headroom** (`headroom`): spare T-states an update on average and at
  the worst 1 %, and in the game's terms: the routine called most often
  (at least twice an update, at least 50 T a call) is the per-object one,
  "room for about 31 more spr_unblit calls (328 T each, 14.4 a cycle
  now)".
* **Report export** (`perf_report.rs`): `report.md` with `cadence.png`
  (frames per update, red past the target) and `work.png` (work per
  update over the replay against the budget), written to the project's
  `perf-report/` folder (else the data folder's `perf-reports/`): the
  summary, cadence, budget, the worst updates, routines, headroom, A/B,
  the game loop and the model matrix. A local file only; nothing is
  uploaded.
* **The AI `performance` tool** (`crates/ferrite-ai/src/tools/perf.rs`):
  runs N frames (default 250, with an optional input script; CPU speed 1)
  with recording and the profile on and returns: how updates were timed
  (the Kit's `fr_update`/`fr_update.go`, else the HALT the program waits
  in, found in a 50-frame first pass, else per frame), the rate, cadence
  histogram, target (asked, the Kit's `fr_rate`, else the usual cadence),
  late and the longest slip streak, work against the budget (average,
  worst 1 %, worst, spare), the 5 worst updates (frame, T-state, frames,
  work), routines by own T-states (T a frame, share, calls, contention),
  halted time, contention, interrupt length and lost interrupts, lowest SP
  and the deepest interrupt.
* **Data named by the `.fdbg`** (`perf_lab::data_name`): contended memory
  (the Contention section's rows, a slow update's worst) is named by the
  build's static variables there ("table+4"; C and BASIC builds), else
  by the nearest symbol as before.
* **Beam races at their T-states** (`PerfKind::Race`, `crates/zx`): each
  race is also an event (the screen offset, the paper line, its T-state),
  the first 32 of a frame (`PERF_MAX_RACE_EVENTS`; the count has them
  all); the frame timeline draws each as an × in its strip (legend "beam
  race") and the point picked lists them ("beam race: $4E80 written as
  line 75 is drawn").
* **Visual-test hook:** `--open-window perf-b=PROJECT` (headless): Compare
  runs this project's build (built at start, named by its own symbols) as
  B. The scripts are `docs/studio/ux/s1/scripts/` (`run-s1.sh`).

### Checked

* Recording never changes emulation: per-frame `save_state` and picture
  hashes identical with it off and on (and switched on mid-run, off and on
  again) for bench.tap and hello.tap on 48K, 128K, +3, Pentagon and 16K
  (900 frames, `crates/zx/tests/perf.rs`; probes, timed ROM routines and a
  wait span configured, contention attribution and beam races on), and
  for Gauges 48K/128K,
  Vector 128K (CLEAR) and 48K (SHADOW), scheduler programs in C and BASIC
  (1,500 frames, keys pressed) and Glimmerwood (2,500 frames) with the
  Kit's probes, its timed `;@ cost` routines and the tracker running
  (`perf::tests::recording_kit_programs_does_not_change_emulation`).
  `tools/compare_refs.py`: 41 PASS + 1 INFO. Rechecked after contention
  attribution (which turns the hooked memory path on while recording):
  the same tests pass.
* Contention attribution (`crates/zx/tests/perf.rs`,
  `contention_attributed`): a 48K loop reading $4000-$40FF puts all of
  the frame's contention on its `LD A,(HL)` and on reads of bank 5's
  $4000-$40FF; code run from $7000 on the 128K is blamed on its fetches
  (bank 5) with the JR's internal cycles left as the remainder; a HALT in
  contended memory, and a configured wait, go to `contention_wait`.
* Beam races (`beam_races`): a 48K loop storing to $4000 races only on
  line 0, 3-8 times a frame; $4100 on line 1; the attribute $5820 on lines
  8-15; $5B00 never; on the 128K, bank 7 at $C000 races only once the
  shadow screen is shown. `perf::tests::races_counted` checks the
  tracker's sums. Recording off costs the same as before (the check is in
  the hooked write path only): Glimmerwood 0.075, Vector 128K 0.060-0.061,
  bench.tap 0.058-0.060 against the baseline's 0.075, 0.060-0.062 and
  0.059-0.060; on 0.235 (Glimmerwood) and 0.195 (Vector 128K).
* Routine costs (`routine_costs`): a routine of `ld b,10; djnz $; ret`
  costs 142 T every call though interrupts break into some, the NOP that
  falls into it 146, the ROM's interrupt routine (timed at $0038) once a
  frame; with the stack in contended memory the cost varies and its
  contention-free part stays 142. `perf::tests::cost_clauses` parses the
  clause forms. With routine timing, recording off is still at the
  baseline (Glimmerwood 0.082-0.084 against 0.083-0.084, Vector 128K
  0.065-0.067 against 0.063-0.067, bench.tap 0.063-0.067 against
  0.064-0.068, all under a load of 6-8 from other builds); on 0.27
  (Glimmerwood) and 0.24 (Vector 128K) under that load.
* Cost (headless `emu_ms_avg`, dev profile, Glimmerwood 8,000 frames):
  recording off 0.074-0.075 ms a frame against 0.074-0.076 before the
  change (bench.tap 0.058-0.059 against 0.059-0.060); recording on 0.168
  (Glimmerwood) and 0.134 (Vector 128K, against 0.063 off). After
  contention attribution: off 0.076 against 0.076 (Glimmerwood), 0.061
  against 0.061-0.063 (Vector 128K tape, 3,000 frames), 0.060-0.061
  against 0.059-0.061 (bench.tap), i.e. within noise; on 0.25
  (Glimmerwood) and 0.21 (Vector 128K): the hooked memory path and the
  per-access map cost about 0.04-0.08 ms a frame more while a view is
  open.
* Against tests/gauges.rs (its own breakpoint measurements): Gauges 48K
  shows 50.1 updates/s every frame, work 41 % average / 66 % worst of
  69,888 T (the test, main to main.go: 28,276 and 44,767 T), horizon
  ~17,070 T a run (17,064), no overruns; 128K 50.0 updates/s and 50.0
  pictures/s, work 53 % / 83 % (37,365 and 60,642 T). Vector 128K: about
  15-16 updates/s, every 3 frames and late in 17-20 % (tests/vector.rs:
  15.4 fps, 93 overruns in 1,500 frames), work about 90 % of 212,724 T.

* **Phases 2-3 (2026-12-08)**, `perf_lab::tests` (8 tests) and the
  tracker's:
  * Replay determinism (`replay_profiling_is_deterministic`): a 128K
    session of a HALT-loop program, keys pressed, replayed twice with the
    profiler: every number identical (cadence, budget, cycles, routines).
  * A forced overrun (`a_forced_overrun_is_caught_and_replays_to_the_same_cost`):
    every 8th update calls a 3,000-iteration loop and takes 2 frames; the
    tracker catches it as a slow update; replayed from the history it
    takes the same frames and the same work to the T-state, the heavy
    routine first; the machine is back at the same frame with the same
    state hash afterwards.
  * A/B on a known change (`ab_compare_shows_a_known_change`): B calls one
    more routine each update (`ld b,200; djnz $; ret`): "No, it made it
    slower", work per update up by 2,200-3,000 T (2,664 in the shot: the
    routine's 2,612 T, its CALL and the shifted code), the routine B adds
    the biggest change, its own time exactly 2,612 T a call (contention
    apart); A against A again: "No measurable change".
  * Loop detection: the non-Kit test program's HALT and the update after
    it (`the_loop_of_a_non_kit_program_is_found`, 100 % confidence, about
    44 updates/s with every 8th update 2 frames); Swarm's Kit loop
    (`the_loop_of_swarm_is_found`: the exit between `fr_update` and
    `fr_update.go`, the rate within 10 % of the Kit's own count);
    Glimmerwood: HALT at `idle_halt`, 99-100 % confidence, 50 updates/s.
  * The model matrix on Glimmerwood (`model_matrix_on_glimmerwood`: 4 rows,
    no errors, every row the recording's length). From the studio (the
    shots: a 128K session of about 1,300 frames from the load, on the
    title and attract screens, ENTER pressed once):

    | Model | Rate | Cadence | Late | Overruns | Worst 1 % | Lowest SP | Interrupt stack |
    |---|---|---|---|---|---|---|---|
    | ZX Spectrum 48K | 41.7 updates/s | every frame | 0.6 % | 5 | 45,302 T (65 %) | $BDE4 | 34 bytes |
    | ZX Spectrum 128K | 49.1 updates/s | every frame | 0.8 % | 8 | 65,582 T (92 %) | $BDE4 | 34 bytes |
    | ZX Spectrum +2A | 49.1 updates/s | every frame | 0.7 % | 7 | 65,075 T (92 %) | $BDE4 | 34 bytes |
    | Pentagon 128 | 48.2 updates/s | every frame | 0.3 % | 3 | 58,149 T (81 %) | $BDE4 | 34 bytes |

    (The worst updates, 0.8-3.7 M T, are the level start and pauses; the
    48K's rate is lower because those take longer there.)
  * `ferrite_ai::tools::perf::tests::performance_of_a_halt_loop`: the tool
    finds the HALT (`$8001 (main)`), the 1- and 2-frame updates, the worst
    ones and the heavy routine first, with no model calls.
  * An RZX (`an_rzx_recording_profiles_deterministically`): 400 frames
    recorded with the machine's own RZX recorder, keys pressed: played
    with recording off and on, the same end state and no desyncs;
    profiled twice, the same numbers; the 1- and 2-frame updates and the
    heavy routine; the loop found halfway; `run_cli` writes the report.
  * `data_named_by_the_debug_info`: a C build's `score` and `table[4]`
    named at their addresses ("table+4" inside), nothing at $4000.
  * Beam race events (`crates/zx/tests/perf.rs`, `beam_races`): one per
    race up to the cap, each with the offset written and the line the beam
    is on at its T-state ((t - 14,336) / 224 on the 48K), inside the
    lines expected. `recording_does_not_change_emulation` still passes.
  * Screenshots `docs/studio/ux/s1/s1-01` to `s1-08` (A/B on the test
    program; Glimmerwood: the loop and a slow update, the slow update
    replayed, the session profiled and the matrix, the report written, a
    routine opened in the Editor from the slow update's rows; the race
    marks in the timeline of a program that fills the screen by LDIR, and
    its picked point's LDIR opened in the Editor).

### Decisions

* Probes (PC reaching an address) rather than new `;@` keywords: the
  update and task timing needs no change to the Kit's code beyond the
  update counter. The telemetry record is a pointer table, so the counters
  stay where the frame module keeps them.
* Recording uses the existing exact per-instruction path; it costs about
  2x emulation time while a view is open and nothing when none is.
* "Pictures shown" counts screen flips only; a single-screen game shows
  "no screen flips" rather than a guess. Unknown games' budget is per
  frame with HALT as the wait.
* The statistics cover the last 10 s; lost interrupts and stack depths are
  also kept since recording started.
* Contention while halted or in the Kit's wait is spare time, so it is
  shown apart and never drives the hint (otherwise fr_update's polling of
  `frames` in contended memory looks like the biggest cost).
* A beam race is a write to the line being drawn, the narrowest reading
  of "tearing": writes behind or ahead of the beam are not flagged, since
  whether they tear depends on what the game draws together.

* The lab is a page of its own (Investigate) rather than more of the
  live page, so it fits the bottom dock and the live numbers stay short.
* A slow update replays on the history's own machine (the state is there,
  and the replay is exact), then the history seeks back: the session
  carries on as if nothing happened. The session profile, A/B, the loop
  search and the matrix run on machines of their own on a thread, so the
  game keeps running while they work.
* B replays as many frames as A did, since the session goes on recording
  between the two.
* The matrix loads the tape afresh on every model (the recording's own
  model included) so the rows compare like with like; its row can differ
  a little from the session's replay.
* The `performance` tool advances the machine for the frames it measures,
  as `frame_budget` does; it changes nothing else.

### Remaining

Phase 2's leftovers, not built yet:
* tear reports only when one update's changes land both before and after
  the beam (today a write on the beam's line counts);
* a per-frame contention strip in the timeline (the per-frame lists are
  in `PerfFrame`);
* (routine, memory) pair breakdowns (the two contention lists are
  independent).

Smaller, from before: the per-item part of a routine's cost judged (it
needs the argument), `;@ cost` of C and BASIC functions (the compilers
write none yet), the overlay's column (byte) rather than the whole line,
the Timex hi-colour/hi-res screens, the sound cost line (AY/beeper
T-states), a manifest `target`. The lab could add: a slow update's
timeline opened in Debug > Frame budget, slow updates kept across a
reset, and the matrix on a recording made on another model's ROM.
