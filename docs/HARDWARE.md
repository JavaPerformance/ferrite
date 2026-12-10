# Hardware options: what every part of Ferrite does with them

Written 2026-12-07 after the user asked whether the Machine menu's hardware
options (TurboSound, the ULAplus palette and the rest) were being taken
into account. The answer was: partly. Some were considered and
deliberately skipped, some planned, and some never considered. This table
is the one place to check, and every gap now has an owner.

Columns:
* **Detect:** automatic detection and the offer to turn the option on, in
  `crates/zx/src/machine_hint.rs` (machines), `crates/zx/src/option_hint.rs`
  (options) and the studio. Signals and measured rates:
  `crates/zx/MACHINE_CHOICE.md`, "Hardware options". Options are only ever
  turned on, never off; firm evidence turns one on by itself (Auto, 90 %),
  the rest is offered (from 60 %); interfaces and the light gun are only
  offered.
* **Kit:** Game Kit support for games that want the hardware.
* **Studios:** the graphics studio (U5), the music studio (U6), the
  compilers and the release tools.
* **HW test:** the hardware test tape, `games/hwtest`.

| Option | Detect | Kit | Studios | HW test |
|---|---|---|---|---|
| **Models**: 16K, 48K, 128K, +2, +2A, +3, Pentagon 128, Timex TC2048 | done for 48K/128K; the other models' signals are in progress | `fr_detect` and all four timings (48, 128, +3, Pentagon); TC2048 in K18 | U5 "author once, derive per machine" | done (MODEL, FRAME, CONT) |
| **AY on 16K/48K (Melodik)** | done: "Turn on AY for the 48K" offer (S9); TZX AY entries on 48K-only tapes and `[AY]` tags turn it on | done: `snd_ay48` (73 bytes) and the `b2_` beeper version when absent; `have_ay` for Kit sound and the 1.75 MHz note table (`tsound.asm`, K9) | U6 plays the 48K-with-AY target | done (S2.1): the `HW` line's A (AY chips answering at $FFFD/$BFFD) |
| **TurboSound (second AY)** | done: the second AY given a volume after OUT $FFFD of $FE (the select alone is a note: players are TurboSound-safe); no tags or TZX entries exist | done (K9): `tsound.asm` `ts_`, six voices on two AYs, three on one (the fallback), detection by chip select | U6 composes for 6 voices and folds them to 3 | done (S2.1): A2 (chip select $FF/$FE, R0 read back) |
| **Specdrum (port $DF)** | done: TZX sound 3; OUT $DF, 256+ writes of 32+ values (firm) or 16+ of 4+ (offer); 0 false positives in 2,100 sampled tapes | done (K9): `drums.asm` `dr_`, Specdrum or Covox, then AY volume samples, then a beeper click (no detection: the player chooses) | **gap**: U6 drum samples target it | none (no read-back exists) |
| **Covox (port $FB)** | done: TZX sound 7; OUT $FB, the same rule (a printer driver's few values do not count); 0 false positives | the same drums add-on (done, K9) | the same | none (no read-back exists) |
| **ULAplus palette** | done: tags and "ULA+" titles; 8+ palette entries and the mode on in a trial (firm); the code (85 %, without trials). Fires on 1.3 % of untagged tapes: all are games with ULAplus palettes | done (K9): `ulaplus.asm` `up_` (detect, load, read back, off, the U5.2 editor hook); the Tricks gallery's page 5. Planned: K18 *Glimmerwood 2* | planned: U5.2 palettes. **Made explicit:** a ULAplus palette editor in U5.2 (64 colours from 256, four colour sets, live preview, fallback to the standard 15 colours) | done (S2.1): U (the mode register read back) |
| **Kempston mouse** | done: TZX mouse 1; X and Y read ($FBDF, $FFDF) every frame (firm) or a few times (offer); the AMX mouse is not emulated | done (K9): `mouse.asm` `ms_` (detect, clamped pointer, buttons, XOR pointer) | U5 editors could later take the mouse in game previews | done (S2.1): M (X, Y and buttons steady over 8 frames, against the floating bus) |
| **Light gun** | done: TZX controllers 1 and 3, `[lightgun]`/`[gunstick]` tags (42 tapes in the collection); offered, never attached by itself (no port signal: guns read EAR, keyboard or joystick ports) | none (niche) | none | none |
| **Joysticks**: Kempston, Sinclair 1/2, cursor, Fuller | done: TZX joystick entries ("uses" sets what gamepads act as, unless the user chose a joystick; "runs with" is a note), `[kempston]` and `[Sinclair Joystick]` tags; Fuller: port $7F read every frame | Kempston, Sinclair 1/2 and cursor done. **Gap:** Fuller in `in_` (tiny, K5) | the studio's controls panel | none |
| **Issue 2 keyboard** | done: TZX, the 48K Issue 1 runs it and the 48K does not (no tape in the collection says so) | done (K9): every key read in games/kit keeps bits 0-4 (tests/peripherals.rs scans them and runs them on an Issue 2 48K) | none | done (EAR) |
| **Late ULA timings** | n/a | done (K9): `mc_` works on both, with 68 T of margin (tests/peripherals.rs); K18 still to test | none | done (CONT, FBUS) |
| **CPU speed (turbo)** | n/a | done (K9): `guard.asm` `tg_check` (spins a frame), `mc_on` falls back at 7 and 14 MHz. The studio's warning: done (S2.1), see below | none | done (S2.1): C (spins between two interrupts, per model) and the MHz |
| **DivMMC (esxDOS)** | explicit (files); TZX storage 0x16 (DivIDE) offers it | planned: `sav_` hi-score saving via esxDOS (K5) | U2 makes a DivMMC folder | done (S2.1): D (CONMEM maps the EEPROM: the ROM area's CRC changes) |
| **+3 disk** | explicit (`.dsk`) | planned: `sav_` +3DOS (optional, K5) | done: U2's Release makes a `.dsk` (booted by Loader, checked on the +3) | done (model) |
| **Beta 128 / TR-DOS** | explicit (`.trd`, `.scl`); TZX storage 5 offers it | **gap**: `sav_` TR-DOS saving for Pentagon owners (optional, K5) | done: U2's Release makes a `.trd` (file `boot`; booted on the Pentagon when a TR-DOS ROM is chosen) | none |
| **Interface 1 / microdrives** | explicit (`.mdr`); TZX microdrive, serial or network entries offer it | none (niche) | none | none |
| **Printer** (ZX Printer, Alphacom) | TZX printer 0 offers it (no tape in the collection has one) | none | BASIC `LPRINT`/`LLIST`/`COPY` through the ROM under the `rom` profile (M6 check) | none |
| **NMI button, custom ROM** | n/a | n/a | n/a | n/a |

## Decisions (2026-12-07)

The user takes the recommendations.

* **TurboSound moves from "Skip" to an optional Kit add-on,** because the
  music studio (U6) writes 6-voice music. A game always runs on one AY;
  a second AY only adds voices.
* **Specdrum and Covox get a digital-drums add-on in K9** with a chain of
  fallbacks: Specdrum or Covox, then AY volume samples, then the beeper.
* **ULAplus gets its own palette editor** inside U5.2.
* **The Kit adds:** Fuller in the input module, TR-DOS saving next to
  esxDOS and +3DOS (K5), an Issue 2 check, and a turbo-CPU guard for
  beam-racing code.
* **The hardware test tape** (a small S2.1 follow-up) also reports the AY,
  a second AY, ULAplus, DivMMC, the Kempston mouse and the CPU speed. A
  real machine then tells us what is attached.
  Done 2026-12-08 (S2.1): a second code line, `HW A1U0D0M0C1-2`, under
  the unchanged summary code; the methods, their safety and false
  positives are in `games/hwtest/README.md`, "Attached hardware"; the
  studio decodes both lines (Help > Hardware test tape > Decode a
  result).
* **The turbo-CPU warning** (done 2026-12-08, S2.1): when the CPU speed
  is above 3.5 MHz (Machine > CPU speed, Shift+F9) and the program races
  the beam (the Kit's `mc_` or `tg_check` in its symbols, or
  `beam_racing = true` under `[hardware]` in ferrite-game.toml), the
  status bar shows "beam racing needs 3.5 MHz" (hover: why) and
  switching turbo on says so (`crates/ferrite/src/turbo_warning.rs`).
* **Detection** of all of the above (TZX hardware block, port use in the
  trials) was added to the running machine-detection job. The user's own
  choices are never switched off.
* **U0** audits the Hardware menu itself: grouping, explanations, showing
  what detection turned on and why, and per-game memory.
