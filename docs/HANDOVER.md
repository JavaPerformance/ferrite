# Handover: how to carry on Ferrite's 1.0 work

For the December 9 release candidate, start with the [release notes](../RELEASE-NOTES.md), [package instructions](../tools/package/README.md) and [qualification record](RELEASE-QUALIFICATION.md). The dated notes below preserve the earlier development handover.


Written 2026-12-08 about 10:45 by Claude, for whoever continues the work
(Codex or another agent). Read this first. Then read `docs/ROADMAP.md`
and the plan for the track you take up. Everything a new agent needs
should be here or linked from here. If something isn't, the history is in
`docs/OVERNIGHT-2026-12-07.md`.

**Current pickup, 9 December 2026.** Read the [Ferrite AI operator guide](studio/AI-REFERENCE.md) for the distinction between host, guest and project and for two reproducible operating exercises. The [release checks](RELEASE-QUALIFICATION.md) cover the Studio, individual workloads, packaging and outstanding native acceptance. Start at the [twenty-game collection](../games/anthology/README.md) or open the separate bonus [Cinder Convoy](../games/cinder-convoy/README.md). The 200-page manual is `Ferrite-Studio-Manual.pdf` in desktop distributions. Studio builds launched from the checkout find it at `dist/docs/Ferrite-Studio-Manual.pdf`. Run `python3 tools/package/manual.py dist/docs/Ferrite-Studio-Manual.pdf` to regenerate it. The user deferred the original steered 48K six-object sprite demo. Section 0 below is the historical handover.

## 0. READ THIS FIRST: state at 18:20 on 2026-12-08 (Claude's usage nearly exhausted)

Claude's weekly usage was at 96 % when this was written, so these jobs may
stop part way with no report. Everything below is what you need to finish
them or tidy up after them. The stage-by-stage history is in section 3
and in `docs/OVERNIGHT-2026-12-07.md`.

**Summary at 18:20:**
* **No jobs are running.** Every job below has finished and been checked.
* **The last full check passed at 16:52.** Register allocation round 1 came after it and ran the same gates itself.
* **Git:** everything is committed and pushed to the private repo `JavaPerformance/ferrite`, branch `main`. Commit only when the user asks.
* **Your studio:** rebuild it after any change; see 0.2.
* **The disk:** cleaned to 141 GB free at 18:10.

**Next, in this order:**
1. **S8 false crash alerts** were fixed on December 9. See job J below.
2. **Register allocation rounds 2-4** (PROGRESS.md "Register allocation, round 1", "next rounds"):
   * loop counters in registers with DJNZ;
   * invariant and stride hoisting;
   * memory-operand compares;
   * Low Orbit's +12 B (30 min).
3. **The 48K sprite time savings** (`docs/kit2/BEAMRACE-48K.md`, "Fourth attempt", "What's left"). This needs the user to lift the game-work pause again.
4. **The C plan:** data sections, which need the user's go-ahead.
5. **The rest of part B:** U6.2-U6.6, U4.1 D10, D11 and D13, and each stage's leftovers (section 0.3).
6. **The ESP32 board as a target** (ROADMAP, "Future").

**E. Glimmerwood polish: DONE 22:15.**
* **The late frame is fixed:** 0 late frames on the 48K, 128K and +3 (`gw_budget`; 1.0 had 0, 5 and 6). The HUD now draws at most 3 glyphs a frame, and lantern icons only on a lit/out change.
* **The release tapes are re-blessed:** .tap 28,872 B, `d7eb892f...`; .tzx 29,258 B, `91864b49...`. The old ones are in tmp/glimmerwood-polish/release-before/.
* **Tests:** games 287, studio 451, `kit1_identity` and GW2's replay pass.
* **Not applied:** the creature art. A draft is in tmp/glimmerwood-polish/art-proposal/, for the user to judge.
* **Still open:** see games/showcase/README.md "Known gaps". The busiest 128K frame has only about 500 T to spare, and the 48K three-garden beam race went from 0 to 0.55 % (limit 2 %) because the autopilot's route changed.

**J. False crash alerts. Completed December 9.** Both the regular Studio and the fast PGO build passed headless checks for Saltglass, Tideway and Glimmerwood, including Glimmerwood 2 on the 128K. Both still explained a deliberate stack imbalance. The implementation, regressions and limits are in [the S8 report](studio/S8.md). The full verification results and screenshots are in [the local verification record](../tmp/job-j-verify-RlDC5a/README.md).

**I. Tideway sound: DONE 01:15.**
* **On the 128K:** an engine using the AY envelope sawtooth, with 5 gears, gliding every frame through `tw_isr` on the Kit's ISR hook (no Kit change). The nearest car has a doppler voice on channel B, and channel C carries continuous screech or gravel. The effects are decayed in software.
* **On the 48K:** screech chirps.
* **Cost and rates:** about 12 kT an update. The rates are unchanged: 128K rate 5 with 0 late updates, 48K rate 6 with 3 late.
* **Memory:** 221 bytes left below ROAD_TAB.
* **Tests:** games 288; the screenshots are identical. The tape is games/tideway/build/tideway.tap (15,500 B).
* **Listening:** the WAVs and plots are in tmp/tideway-sound/, for the user's ears.

**H. Tideway speed: DONE 00:30 (2026-12-09).**
* **Cheaper updates:** each update costs about 10-13 % less (128K median 292.6 to 262.5 kT, 90th percentile 341.9 to 295.4) through road.asm, scale.asm and main.c changes. The output is byte-exact, and all 15 Tideway screenshots are identical.
* **Same rates:** still 10/s on the 128K and 8.3/s on the 48K. Rate 4 still runs 2.4 % late. The 128K now has 0 late updates, and the 48K has 3 instead of 15.
* **The compiler's rounds gave Tideway nothing measurable,** because its time is in the Kit's asm.
* **Next for rate 4:** rewrite road_draw so runs are written as their ends are found (about 25 kT). See games/tideway/README.md "Speed".
* **Gates:** games 287, kit1_identity, kit10, kit_contracts. The tape is games/tideway/build/tideway.tap.

**G. Glimmerwood's playable web page: built locally, NOT published.** It is at tmp/glimmerwood-web/2026-12-08/web.
* **How it was made:** `ferrite --release games/showcase --release-outputs web,play`. The release then moved out of games/showcase into tmp/.
* **Checks:** 8 release checks pass, and release-browser.mjs passes 3 of 3 offline. Since the user found it, a model switch from the menu reloads the game on the new machine (ports/web/web/js/app.js `setModel` and `playRelease(model)`; the browser test checks it). The page plays on the 128K, after a fix in crates/ferrite/src/release.rs: the page now uses the manifest's `best`.
* **Publishing waits for the user's explicit yes.** The proposed home is a new public repo `JavaPerformance/glimmerwood`, holding only the page, with GitHub Pages. A Pages site is public, and it includes the compiled wasm emulator.

**F. Register allocation, round 2: DONE 23:20.** `mem-ctr`, `cold-calls`, `chain-walk` and `jump-thread` are `--next` defaults (`ZXC_NEXT_EXTRA=no-ra2` brings back round 1's code).
* **Gains:**
  * GW2 `step` −3.2 to −3.6 %, whole update −0.9 to −1.5 %, C −37 B;
  * blit_step's compiler share is 1.01x;
  * bench geomean 2.460x;
  * Low Orbit's +12 B undone.
* **Not reached:** hoisting (item 2). The next rounds are in PROGRESS.md "Register allocation, round 2".
* **Small loss:** the Kit's demo-c is +7 B. The fix was reverted because it moved a golden's timing.

### 0.1 The jobs of 2026-12-08 afternoon (all finished)

Each was asked at 15:13 to keep an **"IN PROGRESS" note** in its records
file: what's done, the files it changed, and the next steps. **Read that
note first.** If there's no note, the job stopped before writing one; use
the file lists below.

**A. The 48K sprite tear fix, fourth attempt: REPORTED 15:28, pass mark not met.**
The record is in `docs/kit2/BEAMRACE-48K.md`, "Fourth attempt (2026-12-08): cell compose, border writes"; the work in progress is in `tmp/kit-48k-fix/wip-cells/`.
* **The new test,** `sprite_scan` in `crates/ferrite-games/tests/beam48.rs`: each moving group must be seen entirely old or entirely new. Today's Kit splits about 2,500-3,100 groups per 1,500 frames.
* **The opt-in `SPR_CELLS`** (`games/kit/sprites.asm` and `bg.asm`; with the switch off every program is byte-identical) composes each changed cell in scratch, then copies it top line first right after the interrupt. Result, in `cells_on_the_48k`: **0 split groups and 0 torn bytes** in asm, C and BASIC, idle and steered.
* **Still late:** 2-8 frames of 1,500 idle, and **246-410 steered**. The worst frame needs to lose about 2.5 kT idle and 9.5 kT steered.
* **Candidates, not tried:** a PUSH/POP pixel copy (3.5-4 kT); composing each cell once per group; the background from a cached copy; fewer colour rectangles.
* **Otherwise, the user's call:** accept occasional late frames (never split ones), or fewer sprites on the 48K.
* **The demos don't turn the switch on yet;** that needs the user. `kit_contracts.rs` gained a `SPR_CELLS` build. docs/studio/EDITORS.md cites `spr_set` at sprites.asm:169, which is now line 174.

**B. M12b step 1, cheaper calls in zxc: DONE 16:27.** All gates held, so `call-save` and `stack-args` are `--next` defaults (switches: `ZXC_NEXT_EXTRA=no-call-save,no-stack-args`). See PROGRESS.md "M12b step 1" and DESIGN.md "M12b step 1 decisions".
* **Gains:**
  * Glimmerwood 2's C is 8,634 to 8,504 B; Saltglass is −30 B;
  * on the scoreboard, C plus runtime goes from 1.256x to 1.230x SDCC's size, and T from 0.827 to 0.820x;
  * speed on the games is about unchanged.
* **The key finding is from the blit twin** (`crates/zxc/bench/c/blit_step.c`): C is 2.62x the asm's time. The algorithm accounts for 1.14x of that (13 %), **the compiler for 2.30x (87 %)**. So register allocation is where C speed is lost.
* **`call-save` is off in IX frames** (recursion, interrupts, callbacks), so the debugger can see parameters. A variant for those frames is kept in `tmp/m12b/call-save-ix-frames.diff`; it failed a Skerry timing test.
* **Left:** the callee-slot half of item 5, saves around more helpers, items 4, 6 and 6b.
* **The C plan's next step** is data sections; it needs the user's go-ahead.

**C. U6.1: the music studio's core: DONE 15:25** (checked: zx-music tests pass).
See UPLAN "U6.1", with shots in `docs/studio/ux/u61/`. It added the piano roll, tuning per clock, the rebindable keyboard piano, playback through the real Z80 player on 5 targets with A/B, mute/solo and meters, the scopes, spectrum and spectrogram, a byte-exact PT3 round trip, WAV export, and MIDI import. Left: Specdrum/Covox drums, a 48K AY at clocks other than 1.75 MHz, saving the key map, MIDI export, TurboSound writing, scopes following the playhead, and AI tools.

**D. Register allocation, round 1: DONE 18:02.** Every gate held, so `ptr-chain`, `fold-load` and `lazy-phi` are `--next` defaults (`ZXC_NEXT_EXTRA=no-ra1` removes them). See PROGRESS.md "Register allocation, round 1" (the diagnosis tables, the measurements, and the plan for rounds 2-7) and DESIGN.md.
* **The C blit:** 2.07x faster (1,175,498 T to 568,241 T). The compiler's share of the gap to asm fell from 2.30x to 1.06x.
* **GW2:** `step` −0.47 %, −45 B. Game loops lose mainly to loop counters and invariants kept in memory. Those are rounds 2-4: counters in registers with DJNZ (about 200 T a step), invariant and stride hoisting (about 100 T), and memory-operand compares (about 76 T).
* **Low Orbit is +12 B** (next-round item 7, 30 min).

### 0.2 After the jobs (whoever is still working)

1. **The full check passed at 16:52** on everything up to M12b step 1: compilers 494 + 494, fuzz_10000, emulator 193, games 287, studio libraries 324, studio 451, and the Glimmerwood tapes identical. The user's studio was rebuilt at 16:23 with the final compiler code. Run `tools/verify-all.sh` again after register allocation round 1. Everything since has been
   checked stage by stage only: U5.2, U5.3, S1 2-3, S8, U4.1, S7.
2. **Rebuild the user's studio:**
   `cd crates/ferrite && CARGO_TARGET_DIR=../../target/agent-dock nice -n 10 cargo build --release -j 6`.
   It was last built at 11:53, so it lacks U5.2 onwards. Tell the user to
   restart Ferrite.
3. **Delete each target dir's `*/incremental`.** The disk is about 88 % full.
4. **Log each job** in `docs/OVERNIGHT-2026-12-07.md` (the Finished table),
   and update section 3 here.

### 0.3 What's left after that, in order

* **C plan step 2** (data sections), once the user says go. Then step 3.
* **U6.2-U6.6** (the rest of the music studio): `docs/PART-B-STAGES.md` "U6".
* **U4.1 D10, D11 and D13:** `docs/studio/CRT.md` §12. D13's Chrome driver is
  ready (`ports/web/tests/chrome.mjs`). Headless Chrome is
  `/usr/bin/google-chrome-beta --headless=new --no-sandbox`, with its own
  profile, offline.
* **Each stage's leftovers**, listed in its done note in
  `docs/PART-B-STAGES.md` and in S7.md, S8.md and MEMORY.md.
* **The user to check on a real monitor:** U4.1's D9 (motion at 100-200 Hz)
  and D12 (bezels in full screen).
* **Before 1.0:** section 7.3.
* **Future, after part B:** the ESP32 board as a first-class Ferrite target (ROADMAP, "Future: the ESP32 board as a first-class Ferrite target"). `ports/esp32` builds with `../../../components` (`/root/thingy/components`), which is not in the repo yet.

## 1. The project in one paragraph

Ferrite is a Rust ZX Spectrum emulator and game studio (Vulkan and egui;
Linux first, with Windows and macOS builds planned) at
`/root/thingy/ferrite`. It has these parts:
* the emulator (`crates/zx`, `crates/z80`, and peripherals);
* the Z80 Game Kit (`games/kit`, asm with `;@` register contracts);
* the zxc C and BASIC compilers (`crates/zxc*`);
* an AI game designer (`crates/ferrite-ai`);
* the studio itself (`crates/ferrite`: editor, debugger, graphics and
  music studios, release tools).

The user is aiming at **one 1.0 release**: part A first, then part B (see
the roadmap). After it comes a programmer's guide of about 200 pages. The
user usually takes the agent's recommendation, but decisions are theirs:
**ask, then act**.

**Git:** since 2026-12-08 this is a private GitHub repository,
`JavaPerformance/ferrite`. Commit or push only when the user asks, and it
stays private unless the user says otherwise.

## 2. Where everything is written down

| Area | The plan and stage specs | Progress and decisions |
|---|---|---|
| All tracks, one page | `docs/ROADMAP.md` (its "Status" section is current to 2026-12-08) | `docs/OVERNIGHT-2026-12-07.md` (every job of the last two days, with its result and its check) |
| M: compilers | `docs/compilers/DESIGN.md` | `docs/compilers/PROGRESS.md` (sections M1-M12; "Next"; "Known gaps"). M12 study: `docs/compilers/STUDY-LLVM-SDCC.md`, scripts in `docs/compilers/study/` |
| K: Game Kit and games | `docs/kit2/PLAN.md` (K table, genre packs K11-K17 with their specs) | `docs/kit2/PROGRESS.md`, plus `docs/kit2/*.md` per stage |
| S: studio engines | `docs/ROADMAP.md` "S stages"; `docs/studio/PERF.md` (S1 phases 2-3), `S4.md`, `S5.md`, `MEMORY.md` (S6), `HWTEST.md` (S2/S2.1); `docs/compat/SWEEP.md` (S3); `docs/HARDWARE.md` (S9, hardware options) | the same files |
| U: interface | `docs/studio/UPLAN.md` (stage table, then a section per stage); `UX.md` (the style guide); `CRT.md` (U4/U4.1 display); `U5.md` | `UPLAN.md` sections U2, U3, U7.0-U7.6, U1.3, U5.x |
| Other editors | `docs/studio/EDITORS.md` (LSP: `zx-lang-server`), `docs/studio/DAP.md` (`ferrite --dap`) | |
| Part B stage specs (detailed) | `docs/PART-B-STAGES.md` | |
| Ideas not yet scheduled | `docs/IDEAS.md` | |

Specs that were thin are written out in section 7 below (S7, S8, and the
small leftovers).

## 3. State at handover (2026-12-08 10:45)

* **M (compilers):** done through M12a. `--next` is on by default,
  including DJNZ loop reversal. The runtime is linked a routine at a time,
  and unreferenced C functions are dropped. Against SDCC on 70 programs,
  zxc's code runs in 0.83x the time and is 1.26x the size (it was 1.79x).
  * **M12b step 1 (items 3 and 5) approved 2026-12-08 14:33; the rest of M12b is not yet approved.** Its spec is in PROGRESS.md "M12"
    (candidates 3-6b).
  * **Register allocation is for after 1.0.**
* **K (Kit and games): game work is paused by the user** (2026-12-07
  20:40: "pause the game work (the actual games)"). Don't change games or
  the Kit unless the user resumes it. What's left there is in ROADMAP
  "Status" and kit2/PLAN.md.
* **S (studio engines):** S1 phase 1, S2, S2.1 (the hardware test tape
  reports attached hardware), S3 (three rounds; the auto-play fix
  applied), S4, S5 and S9 are done. S6 is running (see below).
* **U (interface):** U0-U4, U5.0 and U5.4-U5.6 are done, and so are
  U7.0-U7.6 (the full Editor, the language service, the LSP server and
  the DAP adapter) and U1.3 (the screen/Editor swap, `Ctrl+``). U5.1 is
  running (see below).
* **The last full check** (05:35, `tools/verify-all.sh`'s steps) passed:
  * compilers 480 + 480;
  * `fuzz_10000`;
  * emulator 192;
  * games 282;
  * studio 402;
  * Glimmerwood's release tapes byte-identical.
* **The user's studio build** is `target/agent-dock/release/ferrite`,
  built 05:33. They launch it with no arguments.

### Running now

| Job | Spec | Target dir and scratch |
|---|---|---|
| **U6.1: the music studio's core** (heavy, 15:01, due 17:30) | `docs/PART-B-STAGES.md` "U6", UPLAN "U6"; it extends `crates/zx-music` and `ui/music/` | `target/agent-m3`; `/tmp/claude-0/s/644348934172/scratchpad/u61/` |
| **M12b step 1: cheaper calls** (heavy, 14:34, due 17:05; the user: "yes start step 1") | `docs/compilers/PROGRESS.md` "M12" items 3 and 5, plus a C blit twin in the benchmark | `target/agent-m8` |
| **48K tear fix, fourth attempt** (light, 14:27, due 16:55; the user lifted the game pause for this one Kit job) | `docs/kit2/BEAMRACE-48K.md`; Codex's research in `tmp/reports/Sprites on the 48K Spectrum.md` | `target/agent-u5-app`; work in progress in `tmp/kit-48k-fix/wip-cells/` |

**If they stop part way:** check whether each one's done note is in
PART-B-STAGES.md, then build and test as in section 3 ("If you take over
mid-way").

**The rest of the list, wave by wave** (two heavy jobs at a time; the
user wants all of it built):
1. U6.2-U6.6 (the rest of the music studio, in its own order).

### Finished: S7, learning from the masters (15:00)

See `docs/studio/S7.md`, with shots in `docs/studio/ux/s7/`. It added the crate `zx-study`, the Study panel (Tools > Study…) and `ferrite --study`. On Glimmerwood it covers 69 % of RAM, the listing reassembles byte-identical, 190 of 191 routines that ran are labelled at their entry, and the lives POKE is proved by replay. AI tools: `study_summary`, `explain_routine` and `find_counters`. Our own games only; studies stay in the user's data folder. `tools/verify-all.sh` now also tests the studio's libraries (zx-assets, zx-gfx, zx-music, ferrite-ai, zx-crash, zx-playreport, zx-study).

### The C compiler plan (the user, 14:33, after Codex's review)

1. **Cheaper calls:** M12b items 3 and 5, plus a C blit with the asm's row-stepping in the benchmark (running).
2. **Data sections with lifetimes:** a C `__section` attribute and linker regions for the 48K, with storage shared between the title and play checked by the linker. This is the path to *Glimmerwood 2* on the 48K.
3. **Bank placement that suits the target machine,** on top of S6's move analysis. Data must move with code (S6 found `level_setup` reads bank-1 data). Bank 4 is fast on the 128K and slow on the +2A/+3, and banks 1 and 3 are the opposite.
4. Register allocation stays after 1.0.

### Finished: U4.1 D15, D9, D12, D14 (14:30)

See `docs/studio/CRT.md` §12/§14, `docs/studio/DISPLAY-GUIDE.md` and `ports/web/README.md`, with shots in `docs/studio/ux/u41/`. It added the playable release page (Release > Web page > Playable, or `--release-outputs play`; it reaches the game's entry offline in Node and in headless Chrome), motion v1 (BFI and rolling scan; off by default, behind a flicker warning), procedural bezels (play mode and full screen only), and the display guide. **Not started:** D10 (fractional sync and VRR), D11 (HDR) and D13 (web parity). **Needs a real monitor:** D9 at 100/150/200 Hz, and D12 full screen.

### Finished: S8, an AI that plays and explains (14:05)

See `docs/studio/S8.md`, with shots in `docs/studio/ux/s8/`. It added the crates `zx-crash` (the crash walk-back: three constructed crashes traced to the right line with no model) and `zx-playreport` (the play report: on Swarm, deterministic per seed), the AI tools `explain_crash`, `source_of`, `who_wrote_at` and `play_report`, and the "Why did it crash?" banner and window. Left: S8.md section 7 ("ask anything about the run", a shadow stack, and others).

December 9 follow-up. Job J fixed the crash banner during healthy tape starts. Section 0 lists the verification record and both rebuilt binaries passed the same UI checks.

### Finished: U5.3, the animation studio (13:29)

See UPLAN "U5.3" and `docs/studio/U5.md`, with shots in `docs/studio/ux/u53/`. It has keyframes with seven easings, motion paths exported to K3 tables (they replay in the engine within 0.84 px on a Swarm copy), formations, onion skin, the cut-out rig with baking, a preview at the game's rate with costs, and five AI tools.

**Decided 14:25:** a fourth 48K tear-fix attempt (now running). It would finish the "compose" design (each screen byte written once with its final value; version 3 plus the three savings in `docs/kit2/BEAMRACE-48K.md`). It needs the game-work pause lifted for that one job.

### Finished: S1 phases 2-3, the performance view (12:58)

See `docs/studio/PERF.md` §10, with shots in `docs/studio/ux/s1/`. It added slow-update capture and replay, A/B compare, loop detection (with or without the Kit), the model matrix, headroom, the AI `performance` tool and report export. Left: tears reported only for split updates, a contention strip, and (routine, memory) pairs.

**The user's 12:43 test edit** of `games/kit/demo-bas/main.bas` ("BEAB RACE") was changed back to "BEAM RACE" at the user's request (13:10); `ergonomics_demos` passes again.

### Finished: U5.2, the clash studio (12:32)

See UPLAN "U5.2" and `docs/studio/U5.md`, with shots in `docs/studio/ux/u52/`. On a copy of Swarm, the optimiser's best plan cut measured clash from 1,906 to 40 cell-frames.

### Finished: S6 and U5.1 (11:32 and 11:36); full check passed 11:53

The full check after them passed: compilers 487 + 487, `fuzz_10000`, emulator 193, games 285, studio 414, and the Glimmerwood tapes are identical. The user's studio was rebuilt at 11:53.

* **S6, the memory budget view:** `docs/studio/MEMORY.md`, shots in
  `docs/studio/ux/s6/`.
* **U5.1, the pixel editor:** UPLAN "U5.1", shots in
  `docs/studio/ux/u51/`.

Their leftovers are in `docs/PART-B-STAGES.md`. **The detailed specs for
the rest of part B** (U5.2, U5.3, U6, U4.1 with the playable release page,
S1 phases 2-3, S7 and S8) are in `docs/PART-B-STAGES.md`, with units,
tests and a suggested order.

### Waiting for the user's decision

* **M12b** (compiler size work, about 12 hours).
* **Clearing the agents' build caches.** About 160 GB under `target/`;
  the disk was 87 % full. Keep `target/agent-dock` (the user's).
* ***Skerry Post*'s speed near islands:** accept for 1.0 (recommended) or
  redesign. Game work is paused anyway.
* **The Glimmerwood beeper A/B listening, and its 1.1 title-only change.**
  The release tapes change only with the user's OK.
* **Downloads,** each of which needs an explicit yes:
  * the test suites;
  * `accesskit_winit` (screen readers in the windowed app);
  * crates.io and a WASM target for a Zed extension;
  * a ZXDB/TOSEC hash lookup. That data is never embedded or
    redistributed.

## 4. Rules (all of these come from the user; follow them exactly)

**Publishing and the network**
* **Never publish, upload or share anything** from the user's
  repositories, machines or data to an external service without an
  explicit request in that same message. That covers GitHub
  issues, PRs and comments, artifact or page hosts, chat and email.
  Deliver reports as local files (the repo's `tmp/` or a path the user
  names). If "send it" or "file it" is ambiguous, ask where.
* **No network downloads** (crates, npm, pip, data) without the user's
  explicit yes. Build with `--offline` if in doubt. **No live AI API
  calls** (the AI designer, ferrite-ai) without approval: they cost money.

**Files and processes that are off limits**
* **Never modify:**
  * `/root/Downloads` (the game collection is read-only);
  * `/root/ferrite-games` (the user's own games);
  * `~/.config/ferrite` and `~/.local/share/ferrite` (the user's settings
    and sessions);
  * the user's editor configs (`~/.vscode`, `~/.config/nvim`, …).
* **Never write to a USB stick** without the user confirming that exact
  write. The Release panel's USB copy has a confirmation dialog, and tests
  use a stand-in folder.
* **Never kill the user's processes:** their `ferrite`, `claude`, `codex`
  or `emerge`. Never touch `target/agent-dock` except to rebuild the user's
  studio when asked or at the end of a wave.

**Clean room and content**
* **Never read zxbc (Boriel ZX Basic) source.** When studying SDCC or
  LLVM, compare their output only.
* **No bundled third-party ROMs or firmware.** The Amstrad Spectrum ROMs
  in `roms/` are allowed (Amstrad's permission). TR-DOS and esxDOS stay
  user-supplied (`/root/thingy/third_party/`, tests only).
* **Original game designs and art only.**
* **Never play audio on the speakers** (`--no-audio` in headless runs).

**Byte-identity and goldens**
* `games/showcase/glimmerwood.{tap,tzx}` must stay byte-identical to
  `games/showcase/build/` (check with `cmp`). Tests rewrite `build/`.
  So must the `kit1_identity` test (`crates/ferrite-games/tests/kit1_identity.rs`; not in /root/ferrite-games).
* **Reference screenshots (goldens):**
  * a shift that is **timing only** (game state equal at every update;
    see the `*_changes_timing_only` tests in
    `crates/ferrite-games/tests/m9_sizes.rs`) may be re-blessed. Back up
    the originals first and list them in the report; the user accepts
    these;
  * any other change needs the user's OK.

**CPU, disk and time (the user works on this desktop: 32 cores)**
* **At most two "heavy" jobs at once** (`cargo -j 8`, `--test-threads 8`)
  plus a couple of "light" ones (`-j 4`). Run everything under
  `nice -n 10`.
* **Each job uses its own `CARGO_TARGET_DIR`** under `target/`. Afterwards
  delete its `*/incremental` folders (several GB each). Disk space is
  short.
* **Leave no background processes.** Beware wait loops that `pgrep -f`
  their own command line.
* **Time-box every job** (1.5-2.5 hours) and report. Don't chain
  open-ended follow-up rounds. The user once stopped a 5-hour sweep for
  burning credits.

## 5. How to build, test and look

* **Workspaces:** the root workspace holds every crate except the studio.
  `crates/ferrite` is its own workspace, and a binary only. Test it with
  `cd crates/ferrite && cargo test --bins [filter]`, not `-p ferrite`.
* **The full check:** `tools/verify-all.sh` (about 20-30 minutes, one
  heavy slot).
* **Compiler switches:** `ZXC_NEXT=0` turns the default optimiser set
  off. `ZXC_NEXT_EXTRA=...` adds opt-in passes; `ZXC_OFF=rt-strip,dead-fns`
  turns M12a off.
* **The user's studio:**
  `cd crates/ferrite && CARGO_TARGET_DIR=../../target/agent-dock nice -n 10 cargo build --release -j 6`.
  Tell the user to restart Ferrite afterwards.
* **Screenshots (headless):**
  `ferrite --headless --no-audio --size 1920x1080 --config CFG --script FILE --script-out DIR`,
  with `HOME` and the `XDG_*` dirs pointed at a scratch folder so the
  user's settings are never read or written.
  * Scripts are in `docs/studio/ux/*/scripts/`.
  * `--open-window start` forces the start page.
  * **Look at every screenshot you make**; several bugs were found that way.
* **A headless browser (for the web port and the release page):**
  `/usr/bin/google-chrome-beta --headless=new --no-sandbox --mute-audio --user-data-dir=<scratch>/chrome-profile`.
  It must be run with `--no-sandbox` (the user, 2026-12-08). Keep it
  offline (`unshare -n`, or `--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE localhost"`),
  never use the user's own profile, and stop only the processes you
  started. `/usr/bin/chromedriver` is also installed.
* **Measuring a game's frame rate:** use `fr_updates` against frames. The
  Kit's `overruns` counter undercounts.

## 6. How work has been run (a pattern that works)

Each stage went to one agent with a brief of this shape:
1. **Time box.**
2. **Read first:** the spec and the code paths.
3. **Build:** numbered items.
4. **Gates:**
   * tests for each item;
   * byte-identity and the timing-only rule;
   * screenshots, looked at;
   * records in the docs.
5. **Ownership:** which files are yours, and that shared files get only
   small edits, so parallel jobs don't collide.
6. **The rules above.**
7. **Report:** what was built, the measured numbers, tests, what's left,
   and confirmation that no processes are left.

**After each job:**
1. Rerun its key tests yourself and look at its screenshots.
2. Log a row in `docs/OVERNIGHT-2026-12-07.md` (Finished table) with what
   you checked.
3. At the end of a wave, run `tools/verify-all.sh`, then rebuild the
   user's studio.

Agent reports have been over-optimistic a few times. Two examples: a
claimed test pass that was really a build error hidden by a `grep`, and
a failure blamed on another job. Verify, don't trust.

## 7. What is left, in order, with where the spec is

### 7.1 Part A leftovers (small)

* **U3:** the flick-screen platformer template in asm
  (`crates/ferrite/templates/platformer/`). Also leave `frame_sync`'s
  wait out of the template frame-time measure.
* **U2:**
  * a bank-7 block on the +3 disk;
  * the USB device list on macOS and Windows;
  * a playable web page once the web port exists (U4.1);
  * `docs/HARDWARE.md`'s DivMMC row wording.
* **U7:**
  * Home/End and Page Up/Down by wrapped rows;
  * column selection over wrapped lines;
  * signature help for C function pointers;
  * a window for `ferrite --dap`;
  * bank-exact breakpoints (banked code has flat addresses in the debug
    info);
  * a Zed extension (needs network).
* **U1.3:**
  * mouse input for games on the mini-view;
  * "saved layouts" (Code, Play, Debug, Art) and popping the screen out to
    a second monitor (ideas the user liked, not yet approved).
* **S2.1:** confirm the probes on real machines (`games/hwtest/README.md`
  lists what needs a real Spectrum).
* **S3:** an LD-BYTES trap exact to the T-state for the last 11 files;
  items 16-17 (`docs/compat/SWEEP.md` "What is left", Round 3).
* **M:**
  * M12b (approval needed);
  * the M10a/M10b/M12a "what's left" items in PROGRESS.md.

### 7.2 Part B (bigger; the user's order was "U and S" next)

| Stage | Spec | Size (hours of agent work) |
|---|---|---|
| U5.2 clash studio, U5.3 animation studio, U5.7 create from a prompt | `docs/studio/UPLAN.md` U5 table and section; `docs/studio/U5.md`; `docs/kit2/K3.md` (animation data) | about 10 |
| U6 music studio (U6.1-U6.6) | `UPLAN.md` "U6"; `docs/IDEAS.md` (music studio) | 11-14 |
| U4.1 display extras and the web port | `docs/studio/CRT.md` units D9-D14 | 3-4 |
| S1 phases 2-3 | `docs/studio/PERF.md` (phase 2: contention attribution, the tear detector, …; phase 3 list) | 2-3 |
| S7 learning from the masters | below | 3 |
| S8 an AI that plays and explains | below | 2 |
| K11-K17 genre packs | `docs/kit2/PLAN.md` (paused with game work) | 27 |

**S7: learning from the masters** (roadmap: "from a played game, a
labelled disassembly that reassembles byte-identical, with hot loops
costed, plus a cheat finder. Local analysis only, never redistributed").
* **Input:** a tape or snapshot the user owns, plus a recorded session
  (S4's history).
* **Code and data separation:**
  * executed addresses are code;
  * bytes only read are data;
  * written-then-executed bytes are flagged as self-modifying;
  * unknown bytes are left as `db`.
* **Labels and comments:**
  * labels at call and jump targets, and at data tables by their access
    pattern;
  * ROM entry points named;
  * comments for common idioms (screen address arithmetic, LDIR copies,
    IM 2 set-ups).
* **Reassembly:** proved byte-identical with `crates/z80-asm`.
* **Hot loops:** from the profiler, with T-states including contention.
* **A cheat finder:** search memory across the session for counters that
  fall on deaths or over time. Suggest POKEs, verify them by replaying the
  session, and export `.pok`.
* **UI:** a "Study" panel. Everything stays local: never uploaded, never
  redistributed, nothing bundled.
* **Tests:** on our own games. Glimmerwood's tape is disassembled, and
  must reassemble byte-identical with its known symbols at the right
  addresses. The cheat finder must find the lives counter in Swarm and
  Glimmerwood.

**S8: an AI that plays and explains** (roadmap: "'why did it crash?' by
walking back through history; design notes after playing").
* **Tools,** in ferrite-ai's tool registry and MCP: input, frame advance,
  screenshots, memory reads, and S4's rewind with "who last wrote this
  byte".
* **"Why did it crash?":** from a reset, a DI+HALT or a jump to 0, walk
  back to the write that corrupted the return address or code, and name
  its source line from the debug info.
* **Design notes after a session,** using S5's robot playtester data:
  deaths per area, difficulty over time, unreached rooms, overruns.
* **No live model calls without the user's approval.** Tests use a mock or
  recorded model. Specs: `docs/studio/S4.md`, `docs/studio/S5.md`,
  `crates/ferrite-ai`.

### 7.3 Before tagging 1.0

* **The claims check:** a documented comparison with the main Spectrum
  emulators and tools for every public claim (ROADMAP, "Before tagging
  1.0").
* **Release build flags.**
* **Windows and macOS builds.** Windows cross-compiles with mingw;
  there's no macOS SDK here (`tools/package/`).
* **The hardware test tape on a real machine.**
* **The ~200-page programmer's guide.**

## 8. Known flaky tests and loose ends

* `ui::gfx::rooms_tests::scripted_map_editing` flaked once under load.
  `ferrite-ai`'s `assets::list_read_render_critique` flaked once. Both
  passed on rerun.
* `crates/zxc/bench/baseline.txt` was not re-blessed after M10a and M12a.
  It still passes. Three BASIC rows are a few T slower from layout shifts
  only.
* Saltglass's `sg_ground` changes DE' and HL' without saying so in its
  contract; zx-lang found it. Fix it when game work resumes.
* A copy of `hwtest.tap` opened outside its project draws "AY on 48K" and
  "Kempston mouse" detection offers, because its probes read those ports.
  This is documented in its README.
