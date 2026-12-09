# Ferrite roadmap

This is the one-page view across the tracks. The detail lives in each
track's own plan. Sizes are in units of about an hour of agent work.

* **M stages** are the compilers (`docs/compilers/DESIGN.md`, `PROGRESS.md`).
* **K stages** are the Game Kit (`docs/kit2/PLAN.md`).
* **S stages** are studio engines and tools (below).
* **U stages** are the user interface and editors (`docs/studio/UPLAN.md`).

**One release (user, 2026-12-07, about 04:15: "fold 1.x into 1.0").**
Everything below ships in 1.0. The two tables are now an order of work:
Part A first, then Part B. The Spectrum Next comes after release
(`docs/IDEAS.md`).

**Handing over to another agent? Read `docs/HANDOVER.md` first.**

The [9 December release qualification](RELEASE-QUALIFICATION.md) records what has been measured and which native checks are still open.

The [playable twenty-game collection](../games/anthology/README.md) includes seven C, seven compiled BASIC and six assembly projects. The [programme](GAMES-PROGRAMME.md) records the original design targets and the checks that qualify them.

## Status at 2026-12-08 (updated 10:45; detail in `docs/HANDOVER.md` section 3)

The tables further down are the plan as it stood on the morning of
2026-12-07. Where things stand now (detail: `docs/OVERNIGHT-2026-12-07.md`):

* **M, the compilers: done.** M6 to M11, including M7.1, M8.1, M9 rounds 1 and 2 and M10a/b. Opt-in only:
  * `loop-freq` (mixed results);
  * contention costs (they change no choices);
  * outlining (`[compile] compact`).

  Left, small:
  * B planned across a whole loop body;
  * contention reaching instruction choice;
  * `__builtin_expect`;
  * `banks = "auto"` by machine;
  * range analysis for `1 << i`;
  * page info for banked code in the debug data.

  C on game code is still about twice the size of hand-written asm, from register allocation.

  **M12, code size, 2026-12-08** (`docs/compilers/PROGRESS.md` "M12", `docs/compilers/STUDY-LLVM-SDCC.md`): a study against LLVM 23 and SDCC 4.5 found:
  * the 1.8x size gap with SDCC is mostly zxc's whole-module runtime linking;
  * on games SDCC is not smaller;
  * LLVM adds about 3 % on game code.

  Plan:
  * **M12a** (approved: per-routine runtime linking, dropping unreferenced C functions) is running.
  * **M12b** (`push`/`pop` across calls, register arguments for 32-bit helpers, no stack-argument copy, `memset` idioms) is proposed.
  * **Register allocation** waits until after 1.0.
* **K, the Kit: K3-K10 done in their core form. Game work is paused (user, 2026-12-07 20:40).** Left:
  * K18 *Glimmerwood 2*: 39.6 fps on the 128K; the 48K needs data moves; BASIC and Timex versions;
  * K10 *Tideway*: BASIC and the tool extras;
  * K7 *Skerry Post*: speed near islands, which is the user's call;
  * K2.6;
  * K11-K17 (part B).
* **S, studio engines:** S1 phase 1, S2-S6 and S9 done. Left:
  * S2.1;
  * the rest of the S3 fixes;
  * S1 phases 2-3 and S7-S8 (part B).
* **U, interface:** U0-U4, U5.0, U5.4-U5.6 and U7.0-U7.3c done, the Editor with its language service included. Left:
  * U2's extras and U3's template languages;
  * U4.1, U5.1-U5.3, U5.7 and U6 (part B);
  * Editor extras: signature help, quick fixes, LSP/DAP export, incremental C colouring, screen readers in the windowed app.



## Decided: the studio stays a desktop binary; games publish to the web (the user, 2026-12-08)

The user decided: "we keep Ferrite as a platform binary and allow for web
publishing."
* **The studio** stays native (Vulkan through `ash`, egui), with no wasm build planned.
* **Games** reach the web through the release's playable page (Release > Web page > Playable, `--release-outputs play`). That page is the wasm emulator with the game.
* **Considered and not taken:** a wasm studio would need the renderer moved to `wgpu`, the background jobs moved to web workers, projects kept in browser storage, and the USB, MCP and LSP features dropped. `wgpu` may still be worth having for macOS and Windows; that is a separate decision.

## Future: the ESP32 board as a first-class Ferrite target (the user, 2026-12-08)

The user: "in future we should integrate the ESP target capability into
mainline Ferrite; it is a very popular dev board and people might like the
ability." This comes after 1.0's part B unless the user moves it.

**Already there:** `ports/esp32`, Ferrite's `crates/zx` core on the LilyGO
T-Display-S3 AMOLED (ESP32-S3, ESP-IDF v6.1, Rust std). It runs in
Espressif's QEMU (48K, 128K, tape, snapshots and both views), but it has
**never been run on the board**. Its README has the state and the
performance estimate.

**Stages, as proposed:**
1. **Self-contained:**
   * move the shared C components (`/root/thingy/components`: amoled,
     hostlink, appswitch, uitext) and `partitions.csv` into
     `ports/esp32/`, so a clone of the repo builds the port on its own;
   * document the toolchain set-up (ESP-IDF, `cargo +esp`). Installing
     anything needs the user's yes.
2. **On the real board:**
   * flash it and measure;
   * `/root/thingy/backup/` holds the board's factory flash image, for
     restoring it;
   * **every flash of the user's board needs the user's confirmation, as
     with the USB stick.**
3. **A release target:** Release > "ESP32 board" makes a firmware image
   with the game built in (docs/IDEAS.md). An optional "Flash it" step
   asks for confirmation first. A QEMU run checks that the image boots to
   the game (the QEMU build exists: `ports/esp32/build-qemu`).
4. **In the studio:**
   * the board as a preview target: its 240x536 portrait views, its two
     buttons and the key bridge;
   * a memory and speed budget for the board (PSRAM, the frame rate the
     ESP32-S3 reaches).
5. **More boards:** a board profile (display, input, pins), so other popular
   ESP32-S3 boards can follow the T-Display-S3 AMOLED.
6. **Tests:** QEMU golden frames for each board profile, alongside the
   desktop goldens.

## Release 1.0, part A (first)

| Track | Stages | Size left (2026-12-07 morning) |
|---|---|---|
| Compilers | M6 (running), M6.5 ergonomics pass, M7 optimiser II, M8 128K banking | about 13 |
| Kit | K3 (running), K4-K10, K18 *Glimmerwood 2* (K5 and K9 grew by about 1.5 for the hardware options) | about 40 |
| Studio | S3 compatibility sweep | 2 |
| UI | U0 (running), U1 polish, U2 release button, U3 onboarding, U4 TV/CRT display (CRT.md D0-D8) | 8-13 |
| Graphics studio | U5.0 core, U5.4 maps, U5.5 isometric, U5.6 vector (each with its K stage) | 7-8 after the overlap with the K stages' own editors |
| Done early tonight | the 48K beeper converter, the `b2_` engine and `snd_ay48` (K9 work; `docs/kit2/BEEPER.md`) | - |

**Total: about 70 units.** With two heavy build slots plus light jobs,
that is about 2.5-3 days at the current pace, counting checks and the
user's listening and testing.

**Order of work.**
* **The compiler slot:** M6, then M6.5, M7 and M8. After that the slot
  joins the Kit.
* **The Kit slot:** K3, then U5.0, then K4 with U5.4, K5, K6, K7 with
  U5.6, K8 with U5.5, K9, K10 and K18. Once the compilers are done,
  independent K stages run in parallel.
* **Light jobs**, alongside the two slots: U0, U1, U2, U3 and U4, S3, and
  the emulator fixes. The fixes are `.slt` files, the "stop the tape"
  hang, the 128K compatibility cases and the `kit_detect` 16K bug.
* **Before tagging 1.0, claims check (user, 2026-12-07):** a documented
  comparison with the main Spectrum emulators and tools for every claim we
  make. Rewind and time travel first (Fuse RZX rollback, ZEsarUX,
  RetroArch's core, Spectral, the ESP32 project, SpecEmu, Spectaculator,
  Retro Virtual Machine, Zero, Klive IDE, DeZog), then accuracy (the S3
  test-suite table), speed, and the studio features. Every public claim
  must be backed by it, with sources.
* **Before tagging 1.0:** release build flags, Windows and macOS builds,
  the hardware test on a real machine, and the guide. The guide is the
  ~200-page programmer's guide the user asked for after the M and K
  stages.

## Release 1.0, part B (after part A; was "1.x")

| What | Size |
|---|---|
| K11-K17 genre packs | 27 |
| U5.1 pixel editor, U5.2 clash studio, U5.3 animation studio, U5.7 create from a prompt | 10-12 |
| U6 music studio | 11-14 |
| U4.1 display: rolling scan and BFI, VRR, HDR, bezels, web port | 3-4 |
| U7 code editor and language server | 6-8 |
| S4 whole-session time travel, S5 robot playtester, S6 memory budget view, S7 learning from the masters, S8 an AI that plays and explains | about 10 |

## S stages

| Stage | What | Size | When |
|---|---|---|---|
| S1 | Performance view (phases 2-3 queued) | - | done (phase 1) |
| S2 | Hardware test tape and WAV export | - | done |
| S9 | **Machine and hardware choice:** `zx::assess` with a calibrated probability (`crates/zx/MACHINE_CHOICE.md`), the studio's auto/ask/never switch with its reasons, "Detect machine", `ferrite --detect`, the ferrite-ai `machine_hint` tool, and `models`/`best` in project files. Peripherals (TurboSound, Specdrum, Covox, ULAplus, mouse, Fuller, the TZX hardware list) follow | - | done 2026-12-07 (machines); peripherals running |
| S2.1 | Hardware test tape reports attached hardware too: AY, a second AY, ULAplus, DivMMC, Kempston mouse, CPU speed (`docs/HARDWARE.md`). A second code line `HW A1U0D0M0C1-2` (check digit) under the unchanged summary code; the studio decodes both (Help > Hardware test tape > Decode a result) and warns at a turbo CPU speed when a program races the beam (`games/hwtest/README.md`, "Attached hardware") | 0.5 | done 2026-12-08 (emulator; real machines still to report) |
| S3 | **Compatibility sweep** (done 2026-12-07, `docs/compat/SWEEP.md`; fixes rounds 1-3 done 2026-12-08: the last 128K titles are the tape or the program; the auto-play stop-rule fix waits for the user's decision, because it moves the Pentagon hwtest golden; a T-exact LD-BYTES is still open): the user's local collection, read-only, every night. Each game loads headless and a random-input bot plays it for a minute. Out come a contact sheet, flagged crashes, hangs and drops to BASIC, every public Z80/ULA test suite in one table, and the hardware test codes from real machines. Downloading the ZXDB catalogue for the sweep needs the user's approval first | 2 | 1.0 A |
| S4 | Whole-session time travel: input plus a snapshot every second; "who last wrote this byte?" from any point; bug reports as small replay files | 2 | 1.0, brought forward (running from 2026-12-07 05:50) |
| S5 | Robot playtester: plays a game a thousand times overnight and reports overruns, stack depth, writes into code, beam races, a clash heat map, unreached rooms, and a replay for every crash | 2 | 1.0 B |
| S6 | Memory budget view: a live map of all 64K and each 128K bank (kinds, symbols, source lines; SP, the stack's depth, the paged bank and the bytes written while it runs), bytes per line in the Editor's gutter with function and file totals, "what would moving this to bank 3 save?" with the planner's rules (M8/M10b), and the read-only ferrite-ai `memory_map` tool (`docs/studio/MEMORY.md`) | 1-2 | done 2026-12-08 |
| S7 | Learning from the masters: from a played game, a labelled disassembly that reassembles byte-identical, with hot loops costed, plus a cheat finder. Local analysis only, never redistributed | 3 | 1.0 B |
| S8 | An AI that plays and explains: "why did it crash?" by walking back through history; design notes after playing | 2 | 1.0 B |

## Waiting for the user

* **A catalogue hash lookup** (ZXDB/TOSEC) to identify every known tape's
  machine at 100%. It needs network access or bundled third-party data,
  so it waits for an explicit yes.
* **Listening:** the beeper A/B for *Glimmerwood* on the 48K, before the
  release tape changes.

## Where tonight's decisions went (2026-12-07)

* **Hardware options** (`docs/HARDWARE.md`):
  * K5: Fuller joystick, TR-DOS saving.
  * K9: TurboSound, digital drums, the turbo-CPU guard, the Issue 2 check.
  * S9: detection.
  * S2.1: the hardware test reports attached hardware.
  * U0: the Hardware menu audit.
  * U2: `.dsk`/`.trd` images.
  * U5.2: the ULAplus palette editor.
  * U6: TurboSound and drums.
  * M6.5: checking BASIC printer commands.
* **Display:** U4 (CRT.md D0-D8) for 1.0, U4.1 (D9-D14) for 1.x.
* **BASIC graphics:** M6, fast Kit pixels by default and ROM-exact with
  `--sinclair`.
* **Ergonomics top 10:** M6 and M6.5.
* **Graphics studio:** U5, with U5.0 between K3 and K4.
* **Music studio:** U6.
