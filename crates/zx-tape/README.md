# zx-tape

ZX Spectrum tape images played back as the EAR input signal, for the Ferrite
emulator. No platform dependencies; `miniz_oxide` is used for CSW Z-RLE and
TZX block 0x18. `#![forbid(unsafe_code)]`.

```rust
let tape = Tape::from_bytes(&bytes, "game.tzx")?;      // format from content
let mut player = TapePlayer::new(tape, 3_546_900.0);   // the machine's CPU clock
player.set_48k_mode(false);
player.play();
let ear = player.advance(t_states);                    // as the CPU runs
let dt = player.next_edge();                           // T-states to the next level change
```

## Formats

| Format | Support |
|---|---|
| TAP | Length-prefixed blocks, ROM timings, 1000 ms pause after each block. A truncated last block is accepted when the name ends in `.tap`. An empty file is an empty TAP. |
| TZX 1.20 | Every block (below). Major version 1. |
| CSW | v1 (RLE) and v2 (RLE and Z-RLE, header extension skipped). Initial polarity from the flags. |
| PZX 1.x | `PZXT` (title and tags into the archive info), `PULS` (repeat counts, 15/31-bit durations), `DATA` (initial level bit, any `s0`/`s1` sequences, tail, bit counts that are not whole bytes), `PAUS` (level bit), `BRWS`, `STOP` (flag 1 = only in 48K mode). Unknown blocks are skipped by their size. |
| WAV | RIFF PCM 8-bit (unsigned), 16/24/32-bit, IEEE float 32/64, `WAVE_FORMAT_EXTENSIBLE`; any channel count (averaged). |

Detection uses the `ZXTape!\x1a`, `Compressed Square Wave\x1a`, `PZXT` and
`RIFF....WAVE` signatures; anything else must parse exactly as TAP. The name
hint only breaks ties (a `.tap` whose first bytes look like a signature).

### TZX blocks

| ID | Block | Played as |
|---|---|---|
| 10 | Standard speed data | Pilot 2168 T x 8063 (flag < 128) or x 3223, sync 667 + 735, bits 855/1710 x 2, pause |
| 11 | Turbo speed data | As in the block, with "used bits in the last byte" |
| 12 | Pure tone | |
| 13 | Pulse sequence | |
| 14 | Pure data | Bits only, used bits, pause |
| 15 | Direct recording | One bit per sample, 1 = high; runs of equal samples are one segment |
| 18 | CSW recording | RLE / Z-RLE at the block's sample rate |
| 19 | Generalized data | Pilot/sync PRLE stream and data stream, any alphabet size (NB = ceil(log2 ASD) bits per symbol, MSB first), symbol polarity flags, zero-terminated pulse lists |
| 20 | Pause / stop the tape | 0 ms stops the tape |
| 21/22 | Group start / end | Info |
| 23 | Jump | Relative; 0 is treated as "next block" |
| 24/25 | Loop start / end | Nesting up to 16 |
| 26/27 | Call sequence / return | Nesting up to 16; loops inside calls work |
| 28 | Select | Info only, played sequentially |
| 2A | Stop the tape if in 48K mode | `set_48k_mode` |
| 2B | Set signal level | |
| 30/31 | Text / message | Info |
| 32 | Archive info | `Tape::archive_info()` |
| 33 | Hardware type | `Tape::hardware()` |
| 35 | Custom info | Info |
| 5A | Glue (concatenated files) | Info |
| 16, 17, 34, 40 | Deprecated | Skipped by their length rules (DWORD length; DWORD length; 8 bytes; type + 3-byte length) |
| other | Unknown | Skipped by the DWORD length after the ID |

Every TZX block, including the info blocks, is one entry of `Tape::blocks()`,
so jump/loop/call offsets count blocks as the file does. Errors in the body
of a select or archive-info block only spoil its description; a truncated
block is an error.

## Signal model and level rules

Every format is reduced to *segments*: a level held for a duration. The EAR
level changes exactly where two consecutive segments differ (equal levels
merge, zero-length segments vanish). The generator is a small `Clone` value
with no heap data, so the player finds the next edge by running a copy ahead.

TZX rules (the specification's "current level" is the level the next pulse is
played at):

- The tape starts **low**. The first pulse is played low, so the first edge is
  at the end of the first pulse.
- Every pulse of blocks 10-14 and 19 **toggles** the level after it. A
  zero-length pulse (0x12, 0x13, 0x11 syncs) plays nothing but still toggles
  (as in libspectrum).
- **Pause** (block 0x20 or a block's pause field, when non-zero): if the level
  is high it stays high for 1 ms (the edge that ended the last pulse is
  "finished") and then goes low for the rest; if it is low it stays low. After
  a pause the level is low, so the next pulse continues the low level and does
  not make an edge at its start. 1000 ms = 3 500 000 T at 3.5 MHz.
- **Direct recording** (0x15): samples set the level; afterwards the level is
  the last sample's (the next pulse continues it). **CSW** (0x18): the first
  pulse is played at the current level, then alternate; afterwards the level
  is the last pulse's.
- **0x2B** sets the level immediately; the next pulse is played at it.
- **0x19 polarity flags** are relative to the level actually output by the
  last pulse: 0 = opposite (an edge), 1 = same (prolongs the previous pulse),
  2 = low, 3 = high. Later pulses of a symbol alternate. After the block the
  level toggles as for the other data blocks. (So a 0x19 copy of a ROM block
  has the same edge times as a 0x10 block, with the opposite polarity.)
- When the tape **stops or ends**, the output takes the current level: the
  last pulse of a block is always terminated by an edge.
- "Pause 0" (0x20), 0x2A in 48K mode and PZX `STOP` stop the player
  (`take_stop_event()` reports it once); `play()` continues after the stop
  point, also when the tape has been positioned exactly on one.

PZX levels are explicit: `PULS` starts low (a leading zero-length pulse makes
it start high; zero-length pulses toggle), `DATA` starts at its initial-level
bit and toggles per pulse, its tail pulse (if non-zero) follows the last bit,
`PAUS` holds its level. Standalone CSW starts at the header polarity.

### WAV threshold

A Schmitt trigger with adaptive hysteresis: a peak and a trough envelope
(instant attack, 20 ms release towards the signal) give the centre (their
midpoint) and the hysteresis (1/8 of their span, at least 2 % of full
scale). The level goes high above `centre + h` and low below `centre - h`.
This handles bipolar, unipolar and DC-shifted signals, quiet passages and long
constant levels of generated square waves, and sine-like recordings. The
crossing time is interpolated linearly between the two samples around it, to
1/256 sample. The initial level is high if the first sample is above 2 %.

## Writing WAV (`Tape::to_wav`)

`tape.to_wav(&WavOptions { rate, bits, level, lead_ms, stop_ms, tail_ms })`
renders the tape's signal as a mono RIFF PCM file to play into a real
Spectrum's EAR socket: every block as written (ROM timings, turbo, pure tone,
pulse sequences, direct recording, CSW, PZX), with its pauses and the level
rules above. Defaults: 44 100 Hz, 16-bit, level 0.9 of full scale, 500 ms of
low before the first edge, 2 s of low for each "stop the tape" (0x20 with 0,
0x2A, PZX `STOP`), 500 ms of low after the end. Rates 8 000-192 000 Hz, 8
(unsigned) or 16-bit (signed); the signal starts and ends low (a symmetric
square wave: -level / +level).

Edges are placed exactly: each sample is the box-filtered (area-weighted)
level over its period at 1/4096 sample, so an edge between two samples gives
one intermediate sample, and the source time is converted with the same exact
integer scaling as the player (no drift). Rendering runs twice: the first
pass only counts samples, so a tape that plays for more than 2 hours (an
endless loop) is an error before anything is allocated.

## Timing and scaling

TZX/PZX durations are 3.5 MHz T-states; CSW/WAV durations are samples (WAV in
1/256 samples). Each segment is converted to CPU T-states as
`dur * cpu_hz / base` with exact integer arithmetic (`cpu_hz` in millihertz,
u128 products) and the remainder carried into the next segment, so the n-th
edge is at `floor(source time * cpu_hz)` exactly: no drift on long tapes. At
3.5 MHz the conversion is the identity. When the time base changes (a CSW
block inside a TZX) the carried remainder is rescaled, keeping every edge
within one T-state of the ideal time. `set_cpu_hz` rescales the rest of the
current segment.

## Player

- `advance(dt)` costs O(segments crossed) and never allocates (checked by a
  counting allocator in the tests). Zero-time blocks are processed at the
  instant they are reached, including at the exact end of a step.
- `next_edge()` is O(1): the absolute time of the next level change is kept up
  to date (one look-ahead per edge crossed). It is exact: after
  `advance(next_edge().unwrap())` the level has just changed and not before;
  never `Some(0)`. `None` when stopped, at the end, when the tape stops itself
  before the next change, or when the change is more than `u32::MAX` T-states
  away. Advancing in 1 T-state steps, by `next_edge` jumps or by random steps
  gives identical edges (tested).
- `standard_block()` returns flag + data + checksum when no pulse of a
  trap-loadable block has been played yet; the player may still be in the
  silence before it (a block's pause, pause blocks, info blocks, stop points).
  Trap-loadable: TAP blocks, 0x10, 0x11 with ROM-like timings (pilot, zero and
  one within 10 %, syncs within 20 %, at least 256 pilot pulses, 8 bits used
  in the last byte), and PZX `PULS` (ROM pilot + syncs) + `DATA` (855/1710
  bit pairs, whole bytes). `skip_block()` skips that block (or else the rest
  of the current block) with its pause; for PZX the following `PAUS` too.
- `seek`/`rewind` reset loops, calls and the level (low) and stop.
- `set_48k_mode` defaults to off (128K: 0x2A does not stop).

Additions to the agreed interface: `ArchiveInfo` (+ `Tape::archive_info`),
`HardwareInfo` (+ `Tape::hardware`), `Tape::block_data`,
`Tape::is_rom_loadable`; `TapePlayer` is `Clone` and `Debug`. `Tape`'s
`Debug` output is a summary (format, block list) instead of the full data.

## Tests

`cargo test -p zx-tape` (49 tests):

- `tzx_blocks`: every TZX block type built in the test, played and checked
  edge by edge: the standard header (8063 x 2168, 667 + 735, 855/1710 per
  half-bit, the 1 ms high part of the pause, the 3 500 000 T pause and the
  stop at the end), TAP == TZX 0x10, turbo with partial last byte, pure
  tone, pulse sequences with zero-length pulses, pure data, direct recording
  levels and pause rule, 0x18 RLE and Z-RLE exact times, 0x19 (ROM block
  copy, polarity flags, 2-bit symbols, alphabet of 3), pause level rules,
  stop the tape, set level, loops, calls/returns/jumps (including a call
  inside a loop and endless backward jumps), endless zero-time loops, glue,
  0x2A in 48K and 128K mode, all info/deprecated/unknown blocks and their
  descriptions, archive info, error cases.
- `timing`: exact 128K scaling over 1.3 million pulses (13 minutes),
  mixed time bases within one T-state of ideal at four clocks, 1-T steps vs
  `next_edge` jumps vs random steps on a tape with every segment type, huge
  advances, `set_cpu_hz` mid-pulse, stopped player.
- `trap`: `standard_block`/`skip_block` on TAP, in the pilot (None), in the
  pause (next block), while playing, through text/pause/group blocks, turbo
  tolerance, PZX units, `TapWriter` round trip.
- `formats`: TAP descriptions (`Program: "NAME" LINE 10`, `Bytes: "name"
  32768,6912`, arrays, `Data N bytes`, bad checksum), format detection and
  name hints, CSW v1/v2/Z-RLE rendered from a ROM pulse train at 22/44/96 kHz
  (decoded at 48K and 128K clocks, exact edge times), PZX file (archive tags,
  exact pulses incl. tail, trap units), PZX level rules and encodings, WAV
  8/16/24-bit/float, stereo, DC offset, noise, quiet, unipolar and a
  sine-wave recording.
- `real_files`: the four tapes under `/root/thingy/spectrum` (read-only;
  skipped if absent) decoded from the edge stream with exact pulse widths at
  3.5 MHz and within rounding at 3.5469 MHz, compared with the stored bytes
  and checksums, and loaded again through the trap path.
- `no_alloc`: a counting global allocator proves `advance`/`next_edge`
  do not allocate.
- `wav_out`: a TAP written at 44.1/48 kHz, 8/16-bit, read back by the WAV
  reader: header, levels, starts and ends low, every edge within 2 samples of
  the tape's own (at the 48K and 128K clocks), and the reference decoder
  gets the same blocks; a TZX with turbo, pure tone, pulse sequence, stop
  point and a ROM block (the stop's silence, both blocks decode); a PZX
  (pulses, data, pauses) the same way; bad options and an endless loop are
  errors.

The reference decoder in `tests/common` works only from edge times (it
classifies pulse widths), independently of the player's block model.
