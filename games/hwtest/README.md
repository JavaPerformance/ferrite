# The Ferrite hardware test tape

One tape that runs on any Spectrum and reports on screen, with numbers,
how the machine behaves where the Game Kit and Ferrite depend on exact
timing (docs/studio/HWTEST.md, work packet S2). Each test prints PASS,
FAIL or SKIP and what it measured; a summary code at the bottom compares
the whole run with Ferrite's result for the same model. Then it reports
the hardware attached (S2.1): the AY, a second AY (TurboSound), ULAplus,
DivMMC, the Kempston mouse and the CPU's speed, with a short code of
their own ("Attached hardware" below).

* `hwtest.tap`, `hwtest.tzx`: the tape (about 6.2 KB, 1 minute at normal
  speed). Built from `main.asm` with the Kit (`games/kit`: core, frame,
  pixel); the copies here are checked against the sources by
  `cargo test -p ferrite-games --test hwtest` (`FERRITE_BLESS=1` rewrites
  them, and `build/`).
* `build/hwtest.wav`: the tape as audio for a real Spectrum's EAR socket
  (44.1 kHz, 16-bit, mono, 60 s). The studio's Build writes it
  (`formats = ["wav"]`); so does
  `ferrite games/hwtest --to-wav hwtest.wav` (`--wav-rate 48000`,
  `--wav-bits 8` for other players), or File > Export > Tape as audio
  (WAV) for any loaded tape.
* `tests/golden-<model>.png`: the result screen Ferrite shows for each
  model; `tests/codes.txt`: the summary codes.
* **Decoding a result:** in the studio, Help > Hardware test tape >
  Decode a result: type the CODE and HW lines off the photograph; it
  says what they mean and whether Ferrite gives the same code
  (`ferrite_games::hwtest::decode`).

## Loading it

* **48K / 128K / +2 from a phone or PC (the WAV):** a cable from the
  headphone output to the Spectrum's **EAR** socket (not MIC). Volume at
  or near maximum; turn off every audio "enhancement" (equaliser, bass
  boost, loudness, spatial or Dolby effects, Windows' "Audio
  enhancements", a phone's "Adapt sound"), notifications off (flight
  mode). Type `LOAD ""` (on a 128K: Tape Loader), then play the WAV. The
  border stripes red/cyan for the leader, blue/yellow for data. If it
  stops with `R Tape loading error`, try the volume a step lower, the
  other WAV settings, or another player. A +2A/+3 loads from its tape
  socket the same way.
* **A DivMMC-style SD interface** (esxDOS): copy `hwtest.tap` and load it
  from the browser.
* **A 16K Spectrum** prints `This program needs 48K` and stops: the tests
  run their code and stack in uncontended RAM at $8000-$BFFF.
* **Retro Games' "The Spectrum"** (USB stick, TAP loads instantly, TZX at
  tape speed): it runs, but it tests *that emulator*, not Sinclair
  hardware. Its result says how closely The Spectrum emulates the model
  it is set to; compare it with the line for that model below.

The tests take 20-35 seconds after loading, the attached hardware about
half a second more; the screen then stays as it is (the border bars keep
being drawn). Photograph the whole screen, border
included.

## The result screen

```
FERRITE HARDWARE TEST
KIT 2 #5783  BUILD #9B66          the Kit's code CRC, the program's

MODEL PASS 48K                     fr_detect's answer
 no paging, port FF: FF            its evidence
FRAME PASS 69888 T  INT 32 T       frame and interrupt length
 INT to ISR: T 29                  where the measuring ISR started
FBUS  PASS 14327 early             the floating bus's first screen byte
 81 45 18 46 FF FF FF FF           and the 8 reads from there
CONT  PASS 14335 early             the first contended T-state
 0 6 5 4 3 2 1 0 0 6               a read's wait at cs-1 .. cs+8
EAR   PASS issue 3 0011            EAR read-back after OUT 0, 8, 16, 24
CLEAR PASS 23 in PUSH, lost 0      gx_clear_view under interrupts
PAGE  SKIP no paging               fr_page against the interrupt
SOUND  --  beeper                  by ear
BEAM   --  bars above: README      the border bars
AY 0  ULA+ no  DIV no  MOUSE no    attached hardware (S2.1)
CPU   3.5 MHz  2908 spins          the CPU's speed
CODE 48K-PPPPPPS-93C4              the summary code
HW A0U0D0M0C1-6                    the attached-hardware code
```

T-states count from the interrupt as the CPU sees it (the first
instruction boundary at which it would be taken). Every timing test runs
from uncontended RAM, and the measuring routine locks itself to the ULA's
8 T contention cycle before each sample, so the numbers are exact and the
same on every run.

* **MODEL**: `fr_detect`'s answer (48K, 128K / +2, +2A / +3, Pentagon 128,
  TC2048) and its evidence: without paging, what port $FF reads in the
  top border (a 48K's floating bus $FF, the TC2048's SCLD register 00);
  with paging, its idle-loop spins in a frame with bank 0 and bank 4 at
  $C000 (a 128K 1959/1959, a +2A/+3 1959/1895: bank 4 is contended there;
  a Pentagon 1980, its frame is longer; 36 T a spin, the same wherever
  the Kit's variables are).
* **FRAME**: the frame length (48K and TC2048 69,888 T; 128K, +2, +2A, +3
  70,908; Pentagon 71,680) and the interrupt's length (32 T; 36 on the
  128K / +2), from one-instruction interrupt windows swept a T-state at a
  time across two frame starts. "INT to ISR" is where the measuring
  routine began (29-32 T: the IM 2 acknowledge, the jump, and where the
  HALT was in its 4 T cycle); it is not part of the code.
* **FBUS**: an `IN` from the floating bus started a T-state later each
  frame: the start T-state of the first one that reads the screen's first
  bitmap byte, then the eight values from there. The tape puts known
  bytes in the top left corner (the marks above "FE" of the title:
  bitmap $81, $18, attributes $45, $46). 48K: port $FF, `14327`,
  `81 45 18 46 FF FF FF FF`; 128K / +2: `14353`, the same bytes; +2A / +3
  (port $0FFD, the gate array: the last byte held, bit 0 set): `14356`,
  `81 45 19 47 47 47 47 47`. SKIP on the Pentagon (no floating bus) and
  the TC2048 (port $FF is its SCLD).
* **CONT**: a read of $4000 whose memory cycle starts at cs-1 .. cs+8
  (cs: 14335 on the 48K, 14361 on the 128K and +2A), and how long it
  waited, from how much later the interrupt window afterwards closed than
  after an uncontended read. ULA: `0 6 5 4 3 2 1 0 0 6`; gate array
  (+2A / +3): `0 1 0 7 6 5 4 3 2 1`; Pentagon: all 0 (`none`).
* **Early and late ULAs**: some 48K / 128K boards' ULA runs one T-state
  later. Both pass and are named: `late` moves FBUS and CONT one T-state
  on (`14328 late`, `14336 late`, `0 0 6 5 4 3 2 1 0 0`) and changes the
  summary code (below). Anything else is a FAIL with the values shown.
* **EAR**: bit 6 of port $FE after writing 0, 8, 16 and 24 to it (the MIC
  and EAR outputs feed back into the input). Issue 3: `0011`; Issue 2:
  `0111` (MIC alone is enough); +2A / +3: `0000` (no echo). On a real
  Issue 2 the result can depend on the board and on what is plugged into
  EAR: unplug the cable after loading if it says FAIL.
* **CLEAR**: the Kit's `gx_clear_view` clearing rows 64-191 of an 8 KB
  buffer 24 times, with the frame interrupt arriving 2,000 to 25,000 T
  after the call. PASS: the view cleared, nothing else in the buffer
  changed, exactly one interrupt each time, and the interrupt came inside
  the PUSH loop at least once (the count shown).
* **PAGE** (128K, +2A / +3, Pentagon): `fr_page` entered 296 down to 41 T
  before the interrupt, one T-state apart (256 times), while the Kit's
  ISR hook pages bank 3 in and out. PASS: one interrupt every time, and
  `bank_port` and the RAM at $C000 (a signature in each bank) are the
  bank asked for. The range covers the window where Kit 1's `page_c000`
  lost the interrupt in Ferrite (called 97-121 T before it;
  docs/kit2/PLAN.md). SKIP on the 48K and TC2048.
* **SOUND**: a falling beeper sweep, then an AY tone sweep where there is
  one. Listen: no result on screen.
* **BEAM**: eight bars in the top border, yellow and cyan, each switched
  on one T-state later than the bar above. The border colour changes in
  steps of 8 pixels (4 T), so the bars' left ends make a staircase, and
  which bars share a step depends on the timing to the T-state. Count the
  bars in each step from the top:

  | Ferrite model | steps |
  |---|---|
  | 48K, 128K, +2, TC2048 | 4 + 4 |
  | 48K, 128K with a late ULA | 1 + 4 + 3 |
  | +2A, +3 | 2 + 4 + 2 |
  | Pentagon 128 | 3 + 4 + 1 |

  (`tests/golden-<model>.png` shows each.) A different staircase on a
  real machine means its border timing, or the interrupt-to-raster
  timing, differs from Ferrite's for that model.

## Summary codes

`CODE <model>-<7 letters>-<CRC>`: the model (48K, 128, 2A3, PEN, TC2),
the result of MODEL, FRAME, FBUS, CONT, EAR, CLEAR and PAGE (P, F, S),
and a CRC-16 of the measured values (the model, frame and interrupt
length, the floating bus's T-state and bytes, the contention waits, the
EAR bits, the seven letters). Ferrite gives (`tests/codes.txt`):

| Ferrite model | code |
|---|---|
| 48K | `48K-PPPPPPS-93C4` |
| 48K, late ULA | `48K-PPPPPPS-CE6F` |
| 48K, Issue 2 | `48K-PPPPPPS-9CA9` |
| 128K, +2 | `128-PPPPPPP-E8D7` |
| 128K, late ULA | `128-PPPPPPP-13AD` |
| +2A, +3 | `2A3-PPPPPPP-2C8D` |
| Pentagon 128 | `PEN-PPSPPPP-5726` |
| TC2048 | `TC2-PPSPPPS-C647` |
| 16K | `This program needs 48K` |

The summary codes are exactly what they were before the
attached-hardware line was added (December 2026; `tests/hwtest.rs`
`existing_codes_unchanged`): the probes run after the code is computed
and none of them is in it. (The `BUILD #` CRC on the second line did
change, as the program did; the Kit's `#` did not.)

The same code on a real machine means it measured exactly what Ferrite
emulates. A different one: compare the lines with the golden screen for
that model. A difference is either an emulator inaccuracy (to fix in
Ferrite) or a Kit assumption that does not hold on the hardware (to fix in
the Kit); report it with the photograph.

## Attached hardware

After the summary code the tape probes for add-ons and the CPU's speed,
shows them on rows 16-17 and puts a code of their own under the summary
code:

`HW A<n>U<n>D<n>M<n>C<n>-<check>`

| letter | what | digit |
|---|---|---|
| A | AY chips that answered at $FFFD/$BFFD | 0, 1 (a 128K's own, or an interface on a 48K), 2 (TurboSound) |
| U | ULAplus | 0 / 1 |
| D | DivMMC (or DivIDE: the same control register) | 0 / 1 |
| M | Kempston mouse | 0 / 1 |
| C | the CPU's speed in multiples of 3.5 MHz, rounded | 1 = 3.5 MHz, 2 = 7 MHz, 4 = 14 MHz, 8 = 28 MHz, 9 = 9 times or more, 0 = under half |

The check digit is one hex digit: the CRC-16/CCITT ($1021, from $FFFF,
the same routine as the summary code's) of the ten characters
`A0U0D0M0C1`, its four nibbles XORed. A misread letter or digit almost
always shows as a wrong check digit. With nothing attached Ferrite gives:

| Ferrite model | code |
|---|---|
| 48K, TC2048 (no AY) | `HW A0U0D0M0C1-6` |
| 128K, +2, +2A, +3, Pentagon (their AY) | `HW A1U0D0M0C1-2` |
| 48K with an AY | `HW A1U0D0M0C1-2` |
| any, with TurboSound | `HW A2U0D0M0C1-D` |

How each is probed (every probe is safe on a bare 48K, 128K, +2A/+3,
Pentagon or TC2048; the 16K never runs it):

* **AY**: as the Kit's `snd_ay48`: registers 0 and 2 (all 8 bits read
  back) written $5A and $A5, then swapped, each read back 10 times 37 T
  apart, and both left 0. Without an AY, `IN $FFFD` reads the floating
  bus, which shows $FF in every line's horizontal blanking, so 10 reads
  over more than a line never all match; ports nothing answers read $FF.
  On the 128K models it confirms their own AY.
* **TurboSound** (only with an AY): as the Kit's `ts_init`: chip 0
  ($FF to $FFFD) R0 = $A5, chip 1 ($FE) R0 = $5A, chip 0 again: R0 is
  still $A5 only if the $5A went to another chip. A lone AY takes $FF
  and $FE as a register address it does not have (no data follows) and
  the $5A in its R0. Both R0 are left 0 and chip 0 selected.
* **ULAplus**: the mode register (group $40 written to $BF3B, data at
  $FF3B) written 0, 1, 0, bit 0 read back 10 times 44 T apart after
  each, in the top border. Without ULAplus the port reads the floating
  bus or $FF, never ten 0s. The palette is on for about 500 T of one
  frame's top border and is left off.
* **DivMMC**: port $E3 (write only) bit 7, CONMEM, maps the interface's
  EEPROM at $0000-$1FFF. The tape takes a CRC of $0000-$00FF with the
  bit clear and with it set (interrupts off, only data reads: no fetch
  below $4000, so no automap), then clears it: a different CRC is a
  DivMMC. It writes $04 then $84 then $04: bit 6 (MAPRAM, which only a
  power-off clears) is never set, and the interface is left unmapped
  with RAM bank 4 selected for $2000 (esxDOS sets its own on entry; a
  reset clears it). It does not use RST 8 (on a machine without esxDOS
  that is the ROM's error restart). *Other devices that decode $E3:*
  the ZX Printer and Alphacom 32 (any port with A2 low) read $04 / $84
  as motor off, stylus off / on for a few hundred T-states: nothing
  moves; Interface 1 takes it as a microdrive data byte with no write
  gate open: ignored; the MGT +D's WD1770 command register: $04 is
  RESTORE (head to track 0) and $84 READ SECTOR, both only read (no
  write command, $A0-$FF, is ever sent). *False positives:* a DivIDE
  answers (it has the same register: an esxDOS interface anyway); a
  device that pages memory at $0000 on an OUT to $E3 would too, and none
  is known; the ZX Spectrum Next and other clones with a built-in DivMMC
  answer correctly. *False negatives:* an EEPROM whose first 256 bytes
  are the Spectrum ROM's.
* **Kempston mouse**: in 8 frames, each 7,000 T further into the frame
  (the border, then the picture), X ($FBDF), Y ($FFDF) and the buttons
  ($FADF) are each read 10 times 37 T apart. A frame is good when all
  three hold still, X and Y are not both $FF, and a button bit (0-2,
  active low) is set; 6 good frames of 8 is a mouse. The floating bus
  never holds still over 370 T (an $FF in each line's blanking), a port
  nothing answers reads $FF, and a Kempston *joystick* interface that
  decodes only A5 answers $xxDF too but reads 0 at rest. A mouse parked
  at X = Y = 255 is taken as absent (move it and run the test again).
* **CPU speed**: spins of a 24 T loop (uncontended RAM, nothing
  contended read) from one interrupt to the next, against what a
  3.5 MHz Spectrum of the model `fr_detect` named makes (Ferrite: 2908
  or 2909 on the 48K, 2951 on the 128K and +2A/+3, 2983 on the
  Pentagon); the line shows the MHz and the spins. A turbo CPU makes
  more in the same 50 Hz frame. The timing tests above it then measure
  nothing of a Spectrum's (they FAIL), and `fr_detect` may name another
  model, which moves the MHz by up to 2.5 % (the multiple is the same).

`tests/hwtest.rs` runs the tape on the 48K, 128K, +2A, +3 and Pentagon
with each add-on Ferrite emulates and with all of them (the AY on the
48K, TurboSound, ULAplus, the mouse, a DivMMC with a test firmware) and
checks the line, the check digit and that everything above it, the
summary code included, is the same as without (`attached_hardware`),
and at 2x and 4x the CPU speed (`turbo_cpu`).

Ferrite's machine detection: the tape in this project (and Help >
Hardware test tape > Run it) gets notes only. A copy opened elsewhere
has no project, and the detection's trial runs now see the probes:
it offers the AY on the 48K and the Kempston mouse (offers at 70 %,
never turned on by themselves).

## Before powering on an old Spectrum

From docs/studio/HWTEST.md, section 3:

* Check the power supply's output first, or use a known-good modern one.
* The 48K's lower RAM needs +12 V and -5 V, generated on the board: if
  unsure, have the rails checked (recap kits are cheap).
* Keyboard membranes fail often.
* The RF output (UHF channel 36) may need a composite video mod for a
  modern TV.
* Load through EAR from a phone or PC playing the WAV (above), or from a
  DivMMC-type SD interface (esxDOS).

## Notes

* Interrupts: every test that waits for the interrupt first checks that
  it comes at all (a broken machine shows `FRAME FAIL no interrupts` and
  stops there rather than hanging); the PUSH clear test waits for its
  interrupt with a time-out. The tests restore the Kit's IM 2 routine and
  bank 0 after each test.
* The Pentagon has no contention, so the measuring routine cannot lock to
  the raster: on a real Pentagon each sweep keeps one phase but different
  runs may start 1-3 T-states apart (the "INT to ISR" line), which can
  move the BEAM staircase by a bar.
* The Kit's variables are at $5B00, as in the Kit 2 demos: `fr_detect`
  takes a 128K for a Pentagon when they are in uncontended RAM (found by
  this tape; reported in docs/studio/HWTEST.md).
* `cargo test -p ferrite-games --test hwtest` runs the tape on every
  model (and the late and Issue 2 variants) twice, compares the screens
  with the golden PNGs and the codes with `tests/codes.txt`, checks the
  cycle accounting with breakpoints, and loads the .tzx and the .wav (in
  real time) for the same result. `FERRITE_UPDATE_SNAPSHOTS=1` rewrites
  the goldens and codes.
* The .tzx's hardware block (0x33) lists the machines the tape reports
  on, from `models` in ferrite-game.toml: the 16K does not run it; the
  48K, 128K, +2, +2A/+3, TC2048 and Pentagon do, and none is marked
  "uses its special features", so an emulator that reads the block keeps
  the machine it is set to (Ferrite does). Before December 2026 the block
  named only the 48K and the 128K; the .tap has no such block and did not
  change.
