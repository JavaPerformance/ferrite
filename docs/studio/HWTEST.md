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

The results screen identifies the Kit code and the complete build by their checksums.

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
