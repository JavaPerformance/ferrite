# S2: hardware test tape and tape-to-WAV export

Queued work packet **S2** (user, 2026-12-06): after S1 (the performance
view), before K3 on the Kit/studio track. The user has a 1982 Spectrum
(probably Issue 2, 16K or 48K; not powered on for years) and Retro Games'
"The Spectrum" (2024, an emulation-based re-creation that loads TAP/TZX/
snapshots from USB). Nothing has yet run on real hardware; this closes
that gap.

## 1. The Ferrite hardware test tape (`games/hwtest`)

One tape (TAP and TZX) that runs on any Spectrum and reports on screen,
with numbers, how the machine behaves where the Kit and the emulator
depend on exact timing. Each test prints PASS/FAIL plus the measured
value, and a short code summarising the whole run that can be compared
with Ferrite's own result.

Tests (each skipped cleanly where the model lacks the feature):

* **Machine identification:** `fr_detect`'s answer (16K, 48K, 128K/+2,
  +2A/+3, Pentagon, TC2048), with the evidence it used.
* **Interrupt timing:** T-states from the interrupt to a fixed point in the
  frame; frame length (69,888 on the 48K); interrupt length.
* **Contention:** the classic delay pattern measured by timing loops in
  contended and uncontended memory at known raster positions.
* **Floating bus:** what port $FF (48K/128K) and the +2A/+3 floating bus
  return during the picture.
* **PUSH clear under interrupts:** `gx_clear_view` with the frame interrupt
  arriving inside the PUSH loop: area fully cleared, nothing outside
  changed, no interrupt lost.
* **Interrupt-safe paging (128K):** `fr_page` entered at many points before
  the interrupt: no lost interrupts, port and variables agree.
* **Beam race:** a raster-timed colour bar or border pattern whose
  position shows on screen whether the timing matches (a visual check
  for the user, also captured by Ferrite).
* **Sound:** a short beeper and AY tone sweep (by ear; optional).

Results screen also shows the Kit version and the build's hash.

**Ferrite side:** a ferrite-games test runs the tape headless on every
model and stores the expected result screens/codes (golden PNGs), so the
real machine's screen can be compared with the emulator's for that model.
Any difference is either an emulator inaccuracy (to fix) or a Kit
assumption that does not hold on hardware (to fix in the Kit).

Note in the README: running it on "The Spectrum" tests that emulator,
not the hardware.

## 2. Tape-to-WAV export

Ferrite reads WAV tapes but cannot write them. Add:

* `zx-tape`: render TAP/TZX/PZX to WAV (standard ROM timings, turbo blocks
  as written, pauses, 44.1/48 kHz, 8/16-bit), plus a "fast load" variant
  only if it stays within what the ROM loader accepts (default: standard).
* Studio: Export > Tape as audio (WAV) for a project's tape and for any
  loaded tape; zx-pack: `formats = ["wav"]`.
* CLI: `zxc`/`ferrite` way to write one (whichever fits the existing CLI).
* Test: round trip, WAV out then Ferrite loading that WAV with real-time
  tape loading on 48K and 128K gives the same program bytes and runs.

## 3. Real-machine checklist (for the README / the user)

Before powering on an old Spectrum: check the power supply's output (or
use a known-good modern one); the 48K's lower RAM needs +12 V and -5 V
generated on the board, so have the rails checked if unsure (recap kits
are cheap); keyboard membranes fail often; RF output (UHF ch. 36) may
need a composite mod; load via EAR from a phone/PC playing the WAV, or a
DivMMC-type SD interface (esxDOS).

## Coordination

Touches `games/hwtest` (new), Kit routines only as callers, `zx-tape`,
`zx-pack`, the studio's export menu (`crates/ferrite`; M5 also works in the
studio, so sequence or coordinate), ferrite-games tests. Emulator
accuracy rule as always: compare_refs.py unchanged.

## Status (resume here)

**Built and tested in Ferrite (2026-12-07); not yet run on real
hardware.** Next step: the user loads `games/hwtest/build/hwtest.wav` (or
the TAP) on the real 48K and on The Spectrum and photographs the screen.

### What is built

* **`games/hwtest`** (`main.asm`, Kit 2 core/frame/pixel as callers only;
  `hwtest.tap` 5,586 B, `hwtest.tzx` 5,710 B, `build/hwtest.wav` 60 s;
  README with the loading advice, the §3 checklist, how to read each line,
  the expected codes). The BASIC loader stops a 16K with `This program
  needs 48K` (zx-pack's new `needs_48k = true`). Code at $8000, tables at
  $C000-$FFFF (bank 0), Kit variables at $5B00 (see the Kit bug below).
  * **Measuring engine:** each sample is one frame: an IM 2 routine
    (`misr`) starts at a known T-state, runs an action at a planned
    T-state, then a one-instruction interrupt window (EI; NOP; DI) at a
    planned T-state, and records whether the next interrupt hit it; four
    reads of $4000 in the picture then lock the CPU to the ULA's 8 T
    contention cycle and HALT, so the next sample starts at the same
    T-state again. Delays are exact (24n + v T, v 24-47 via a 256-aligned
    slide). Sweeping the window a T-state at a time gives frame length,
    interrupt length and the interrupt-to-routine time; sweeping an `IN`
    gives the floating bus; a read of $4000 before the window gives its
    contention wait (window shift against an uncontended read).
  * **Results:** MODEL (`fr_detect` + evidence: port $FF, or spins with
    bank 0/4), FRAME, FBUS, CONT (named early/late), EAR (Issue 2/3,
    +2A/+3), CLEAR (`gx_clear_view` 24x with the interrupt at 2,000-
    25,000 T: 23 land in the PUSH loop), PAGE (`fr_page` entered at
    every T-state 296..41 T before the interrupt, 256x, with the Kit's ISR
    hook paging), SOUND (beeper, AY; by ear), BEAM (8 border bars, each 1 T
    later: a staircase in Ferrite's 4 T border steps). Header: `KIT 2
    #<CRC of the Kit's code>  BUILD #<CRC of the program>`. Summary
    `CODE <model>-<7 letters>-<CRC-16 of the results>`. Every interrupt
    wait has a time-out or a prior check (`FRAME FAIL no interrupts`); IM 2
    and bank 0 are restored after each test.
  * **Attached hardware (S2.1, 2026-12-08):** after the summary code (which
    it leaves byte-for-byte as it was), the AY, a second AY, ULAplus,
    DivMMC, the Kempston mouse and the CPU's speed, on rows 16-17, and
    `HW A<n>U<n>D<n>M<n>C<n>-<check digit>` on row 19. Methods, safety and
    false positives: `games/hwtest/README.md`, "Attached hardware".
* **`crates/ferrite-games/tests/hwtest.rs`:** `every_model` (all 8
  models + 48K late, 48K Issue 2, 128K late; each run twice and identical;
  golden PNGs `games/hwtest/tests/golden-<config>.png` and
  `tests/codes.txt`, `FERRITE_UPDATE_SNAPSHOTS=1`; breakpoints check the
  cycle accounting: `misr` at the measured T-state in every sample, the
  `IN`s and reads at their planned T-states, `fr_page` entered at
  FL-296..FL-41 one T apart), `tzx_and_wav_give_the_same` (the .wav in real
  time on 48K and 128K: same screen), `release_tapes_match_the_sources`
  (`FERRITE_BLESS=1`).
* **zx-tape:** `Tape::to_wav(&WavOptions { rate, bits, level, lead_ms,
  stop_ms, tail_ms })` for any loaded tape (TAP, TZX, PZX, CSW): 44.1/48
  kHz, 8/16-bit mono, the tape's edges exactly (box-filtered at 1/4096
  sample), stop points as `stop_ms` of silence, a 2-hour cap for looping
  TZX. Tests `wav_out` (TAP, TZX turbo/tone/pulses/stop, PZX, options).
* **zx-pack:** `formats = ["wav"]` (rendered from the TZX, so turbo
  blocks as written), `wav_rate`, `wav_bits`, `needs_48k`. Test `wav.rs`:
  standard 44.1 kHz 16-bit, 48 kHz 8-bit and `turbo = "2x"` WAVs loaded in
  real time on 48K and 128K give the TAP's/TZX's memory and the program
  runs.
* **Studio:** File > Export > Tape as audio (WAV)... (the inserted tape)
  and Project's tape as audio (WAV)... (built), with kHz/bit choices
  (`crates/ferrite/src/tape_export.rs`, `ui/mod.rs`, `app.rs`, `emu.rs`;
  `Machine::tape_image()` in zx). CLI: `ferrite FILE --to-wav OUT.wav
  [--wav-rate 44100|48000] [--wav-bits 8|16]` (FILE a tape or a project).

### Ferrite's results (`games/hwtest/tests/codes.txt`)

| model | code | notes |
|---|---|---|
| 48K | `48K-PPPPPPS-93C4` | FL 69888, INT 32, FBUS 14327, CONT 14335 `0 6 5 4 3 2 1 0 0 6` |
| 48K late | `48K-PPPPPPS-CE6F` | FBUS 14328, CONT 14336 |
| 48K Issue 2 | `48K-PPPPPPS-9CA9` | EAR `0111` |
| 128K, +2 | `128-PPPPPPP-E8D7` | FL 70908, INT 36, FBUS 14353, CONT 14361 |
| 128K late | `128-PPPPPPP-13AD` | |
| +2A, +3 | `2A3-PPPPPPP-2C8D` | FBUS 14356 `81 45 19 47 ...`, CONT `0 1 0 7 6 5 4 3 2 1`, EAR `0000` |
| Pentagon | `PEN-PPSPPPP-5726` | FL 71680, no contention, no floating bus |
| TC2048 | `TC2-PPSPPPS-C647` | port $FF is the SCLD |
| 16K | `16K-needs-48K` | the loader's message |

No emulator discrepancy found: every value is what Ferrite documents.

### Decisions

* Measurement by interrupt windows and contention re-locking (exact to
  the T-state, identical between runs) rather than timing loops.
* The summary code's CRC covers the measured values, so a real machine
  with the same code measured exactly what Ferrite emulates.
* No separate "fast load" WAV of standard blocks (optional in §2): the
  default is standard; speed comes from zx-pack's turbo loader, whose
  blocks the WAV renders as written (tested at 2x).
* The Pentagon has no contention to re-lock to: each sweep keeps one
  phase but runs may differ by 1-3 T (the test allows it; the README
  says the BEAM staircase can move a bar there).

### Kit bug found (fixed in K3, 2026-12-07)

**Fixed:** `fr_detect`'s loop now reads only $C000 and its own code (36 T a
spin; the next interrupt ends it through a borrowed ISR hook that writes
into the loop), so the counts no longer depend on where KIT_VARS is: 128K
1959/1959, +2A 1959/1895, Pentagon 1980 with KIT_VARS at $5B00 and in
fast RAM alike (`FR_PENT` 1970, `FR_PLUS3` 32; `tests/frame.rs` runs all
8 models with both placements). hwtest keeps KIT_VARS at $5B00 (it could
now follow the reservation); its goldens and tapes were re-blessed
because the screen shows the new spin counts and the Kit's and the
build's CRCs (`codes.txt` unchanged). The original report:

`fr_detect` (games/kit/frame.asm) counts spins of a loop that reads
`frames` (KIT_VARS+0), and its thresholds assume KIT_VARS in *contended*
RAM ($5B00, as the demos have it), while core.asm says `;@ reserve
KIT_VARS 256 page fast` (Glimmerwood has it at $B000). With KIT_VARS in
fast RAM the spins are 128K 1470/1470 (bank 0/4), +2A 1470/1454, Pentagon
1486: a 128K or +2A reaches `FR_PENT` = 1470 and is reported as a
Pentagon, and the +2A's bank-4 difference (16) is below `FR_PLUS3` = 25.
With KIT_VARS at $5B00: 128K 1454/1454, +2A 1454/1403 (correct). Only
hwtest calls `fr_detect` today, so no released game is affected. Possible
fixes: thresholds valid for both placements (FR_PENT about 1478, FR_PLUS3
about 8, with narrower margins), or a counting loop whose timing does not
depend on where KIT_VARS is (e.g. it polls a flag at a fixed address).

### What remains

* Run on the real 48K and The Spectrum; compare photographs with the
  goldens and the codes; any difference is an emulator inaccuracy or a Kit
  assumption to fix (with the evidence).
* The Kit's `fr_detect` fix (above), then hwtest's KIT_VARS can follow
  the Kit's reservation.
* `fr_detect`'s 16K answer is not reached (the loader stops first).
* The Export menu items were checked through their code paths
  (`tape_export` tests, the build) but not clicked in a running studio.
