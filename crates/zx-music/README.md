# zx-music

Ferrite's sound studio library: AY music compatible with Pro Tracker 3 /
Vortex Tracker II, a Z80 player for games, and beeper sound effects for
48K games, with previews that use the emulator's own sound chip. A tracker
or effect editor UI is meant to sit on top of it.

Depends on `zx-sound` (the AY-3-8912 emulation and band-limited synthesis)
and `z80-asm` (to assemble the players into binaries and tapes; both are
Ferrite crates without dependencies). `#![forbid(unsafe_code)]`.

```rust
use zx_music::*;

let song = demo_song();                        // or text::from_text(...), from_pt3(...)
let module = to_pt3(&song)?;                   // PT3 bytes
let (back, warnings) = from_pt3(&module)?;     // tolerant import

let mut player = Pt3Player::new(&module);      // reference player
let frame: AyFrame = player.next_frame();      // R0-R13 of one interrupt
let audio = render::render_module(&module, 8.0, &render::RenderOptions::default());
std::fs::write("song.wav", render::wav(&audio, 2, 48_000))?;

let asm = export::music_asm(&[("music_title", &song)], Some(0x8000))?;  // player + module
let tap = export::demo_tap(&song)?;            // plays on a real 128K

let sfx = beeper::SoundEffect::presets();      // jump, coin, laser, explosion...
let src = export::beeper_asm(&sfx, Some(0x9000))?;
```

## Song model (`model.rs`)

The model maps one to one onto PT3 modules, so a tracker built on it edits
exactly what the players play.

* `Song`: title, author (32 characters each), Pro Tracker `version` digit
  (3.x; drives the players' quirks, see below), `vortex_header`,
  `tone_table` 0-3, initial `speed` (frames per row), `order` (pattern
  numbers, up to 255) and `loop_position`, `patterns` (0-84), `samples`
  (1-31) and `ornaments` (0-15). Patterns not in the order list are kept.
* `Pattern`: rows (1-256; Pro Tracker itself allows 64).
* `Row`: `envelope_period` (R11/R12 for the channels that set an envelope
  shape on this row), `noise` (base 0-31, from this row to the end of the
  pattern; every pattern starts at 0) and three `Cell`s.
* `Cell`: every field optional, what is not given keeps its value:
  `note` (`Empty`, `On(0..96)` = C-1..B-8, `Off`), `sample`, `ornament`,
  `envelope` (`Shape(1-15)`, `Off`, or `ShapeOnly(1-15)`: shape and
  period written but this channel's envelope left off, which some tools
  write), `volume` 1-15, one `effect`:

  | `Effect` | Vortex | Meaning |
  |---|---|---|
  | `Glissando { delay, step: i16 }` | 1 / 2 | tone period += step every `delay` frames (+ = lower pitch) |
  | `Portamento { delay, step: u8 }` | 3 | slide from the previous note to this row's note, then hold it |
  | `SampleOffset(n)`, `OrnamentOffset(n)` | 4, 5 | continue the sample / ornament from position n |
  | `OnOff { on, off }` | 6 | gate the channel: `on` frames sounding, `off` silent ("vibrato" in PT3 terms) |
  | `EnvelopeSlide { delay, step: i16 }` | 9 / A | envelope period += step every `delay` frames |
  | `Speed(n)` | B | frames per row from now on |

* `Sample`: up to 64 `SampleTick`s with a loop start. A tick: tone offset
  (i16) and accumulate flag, amplitude 0-15 and volume slide (up/down, ±15
  max), mixer tone / noise / envelope on, a 5-bit noise-or-envelope offset
  (-16..15: noise offset when noise is on, envelope period offset when it
  is off) and its accumulate flag.
* `Ornament`: up to 255 note offsets (i8) with a loop start.
* `Song::validate()` lists everything that would make the module invalid;
  `Song::duration_frames()` is the length of one pass.
* `note_number("C#", 4)`, `note_name(n)`, `tables::note_period(table,
  version, note)`, `tables::ToneTableVariant`, `tables::VOLUME_35/_33`.

## PT3 files (`pt3.rs`)

`to_pt3(&Song) -> Result<Vec<u8>, CompileError>` writes the module as
Vortex Tracker II does it (header `ProTracker 3.x compilation of `, title,
` by `, author, positions × 3 ending in 255, pattern table, channel
streams, samples, ornaments; layout table and every command byte in the
module documentation of `pt3.rs`). The output is canonical:

* the same song always gives the same bytes, and `to_pt3(from_pt3(m)) ==
  m` for every module written here (byte-exact round trip);
* commands that cannot change anything are left out (a sample or volume
  already set; an ornament or "envelope off" already set on a row with a
  note, which restarts the ornament anyway), so a song read back may lack
  those fields but plays identically (tested frame by frame);
* identical channel streams are stored once; every stream starts with a
  row count (B1), so patterns can be played in any order;
* noise goes in channel B's stream (as Vortex Tracker does); the
  portamento's stored tone difference (ignored by current players, used by
  some old ones) is computed from the previous note in the pattern;
* samples that are used but not defined become one silent tick, ornament 0
  is always present.

`from_pt3(&[u8]) -> Result<(Song, Vec<String>), ImportError>` reads PT3
3.x and Vortex Tracker II modules tolerantly and reports what it repaired:
a header position count that disagrees with the 255-terminated list (the
ZX players use the list), note table numbers above 3 (players use them
modulo 4), speed 0, two effects in one channel row (a speed effect moves to
a free effect column of the row, others are dropped with a warning),
commands 6, 7 and 10-15 (no-ops), sample loops at or past the end (players
then repeat the tick at the loop position: it is kept as the last tick),
zero lengths, samples over 64 ticks, streams without a row count (they
inherit the previous one: warned), patterns of 0 rows. Imported real
modules (13 files made by spectrumizer) re-export to modules that play
register-identically.

## Text format (`text.rs`)

`text::to_text` / `text::from_text`: one line per pattern row, sample tick
and setting, so songs diff and merge well. Lossless for valid songs.

```text
[song]
title = Ferrite demo
version = 6
tone_table = 2
speed = 3
order = 0 1 0 2
loop = 0

[ornament 1]
loop = 0
offsets = 0 3 7

[sample 1]
loop = 4
Tne +0000_ +00_ F_      ; tone/noise/envelope on (upper case), tone offset ^=accumulate, offset, amplitude +/-/_ slide

[pattern 0]
....|..|E-5 1.0E ....|A-2 2.0D ....|C-3 4..F ....
```

Row: envelope period (hex or `....`), noise (`..` = none), then per
channel: note (`C-4`, `C#4`, `---`, `R--` = off), sample / envelope /
ornament / volume (`.` = not set; envelope `1`-`E` shape, `F` off, `G`
shape 15, `h`-`v` shape-only 1-15), effect `CDPP` in Vortex Tracker's
numbering (`1dpp` glissando +p, `2dpp` -p, `3dpp` portamento, `40pp`,
`50pp` offsets, `60xy` on/off, `9dpp`/`Adpp` envelope slide, `B0pp`
speed), with a long form for values that do not fit (`{gliss 20 -300}`,
`{onoff 20 3}`, ...). The format is Ferrite's own (in Vortex Tracker's
style, not its `.txt` export). The demo song (`demo_song()`,
`src/demo_song.txt`) is written in it.

## Reference player (`player.rs`)

```rust
let mut p = Pt3Player::new(&module);   // what the Z80 init does
p.init_frame();                        // the init call's writes (all 0)
p.set_looping(false);                  // stop (silent) at the end instead of looping
let f: AyFrame = p.next_frame();       // one interrupt
f.regs;                                // [u8; 14]: R0-R12 written every frame,
f.envelope_shape();                    // R13 only when Some (regs[13] = 0xFF otherwise)
f.writes();                            // (register, value) in the Z80 player's order
p.frames(n); p.mute(); p.loops(); p.stopped(); p.position();
Pt3Player::length_frames(&module, limit);
```

It plays module bytes, exactly like a Z80 player: the Rust player and the
Z80 player can be compared write for write, and real modules play as they
would on the Spectrum. Its behaviour is that of the scene-standard players
(Sergey Bulba's Vortex Tracker II / universal PT3 player, which agrees with
Ay_Emul), including:

* versions: 3.3 and older use the old note table values (tables 0, 2, 3),
  3.4 and older the old volume table, 3.6+ start a portamento from the
  current slide, 3.7+ make a glissando with delay 0 step once; the Vortex
  Tracker header means 3.6, a non-digit version means 3.6;
* 8-bit wrap-around of every counter and accumulator, the envelope offset
  added up as a byte then sign-extended, the sample noise offset that stays
  until another channel with noise on sets one, noise base reset at each
  pattern, silent channels left with tone and noise on in the mixer, the
  position list ending at its 255, portamento direction from the stored
  step's high byte.

Verified: on 26 modules (the demo, 12 random songs covering every command,
version and table, 13 third-party files) × 700 frames, the register writes
equal those of Bulba's VT2 player running on the emulated 128K after the
AY's own masking (a one-off local check; that player is not part of this
crate). Choices where players differ: tone registers are written masked to
12 bits and noise to 5 (Bulba's leaves garbage in the unused bits, which
the AY ignores), the first stream of a song without a row count uses 1 row
per event, sample bytes ignore bit 0, a note before any sample uses a
silent built-in sample. Offset effects pointing past a sample's or
ornament's end read whatever follows in memory in every player (the Rust
player sees zeros after the module).

## Rendering (`render.rs`)

`render_module(&module, seconds, &RenderOptions)` / `render_frames(&[AyFrame],
..)` give interleaved stereo f32 through `zx_sound::Ay` and `Blip`
(registers written early in each frame, as from an interrupt);
`Renderer::new(&opts).frame(&f, &mut out)` streams one frame at a time for
live previews. `RenderOptions`: sample rate, CPU clock and frame length
(128K defaults; Pentagon values documented), AY or YM, ABC/ACB/mono,
volume. `wav(samples, channels, rate)` writes 16-bit PCM, `levels()` gives
peak and RMS.

## Z80 PT3 player (`z80player.rs`)

`player_source(&PlayerConfig) -> String`: assembler source in the common
Pasmo / sjasmplus subset that z80-asm takes (all labels global, `pt3_`
prefix). `PlayerConfig::for_modules(&[&m])` includes only the note tables
those modules need; `PlayerConfig::default()` all seven; `vars:
Some(addr)` puts the 398 bytes of variables elsewhere.

```text
        ld hl,module
        call pt3_init       ; HL = module (any address, read in place); silences the AY
loop:   halt
        call pt3_play       ; once per interrupt: R0-R12 (+ R13) via #FFFD / #BFFD
        ...
        call pt3_mute       ; volumes to 0
pt3_setup                   ; byte: bit 0 = stop at the end (stay silent), bit 7 = end reached
```

Uses AF, BC, DE, HL, IX; keeps IY and the alternate registers. No stack
tricks: interrupts may stay enabled during the call. Must run in RAM.

| | |
|---|---|
| Size with one note table | 1879 bytes (code 1687 + table 192) + 398 bytes of variables |
| Size with all 7 note tables | 3031 bytes + 398 |
| `pt3_init` | 22 100 T-states (builds the 256-byte volume table) |
| `pt3_play`, demo song (1556 frames) | min 3549, average 4833, max 9329 T-states |
| `pt3_play`, 15 dense random songs | max 10 018 T |
| `pt3_play`, stress song (every channel every frame: note, sample, ornament, envelope, volume, portamento, noise; speed 1) | max 13 984 T |
| For comparison, Bulba's VT2 player on the same 26 modules | average 2 % lower, worst row frames 10-15 % lower (it clears and reads channel data with SP tricks) |

All T-states are measured on the emulated 128K (uncontended memory), for
`call pt3_play` including the CALL and RET: 7 % of a 128K frame on
average, 13 % on the heaviest real rows, 20 % in the stress case.

## Beeper sound effects (`beeper.rs`)

An effect (`SoundEffect`) is a list of `Segment`s, each running `steps` ×
`iterations` loop iterations, applying its slides after every step:

* `Tone { steps, iterations, freq, freq_slide, duty, duty_slide }`: a
  16-bit phase accumulator advances by `freq` every iteration (64
  T-states); the speaker is high while the phase's top byte is below `duty`
  (128 = square). Hz = `freq × cpu_hz / (65536 × 64)` (×0.8345 at 3.5 MHz),
  with one extra iteration's time per step.
* `Noise { steps, iterations, period, period_slide }`: a 16-bit
  maximal-length LFSR (x¹⁶+x⁵+x³+x²+1) clocked every `72 + 13 × period`
  T-states drives the speaker.
* `Pause { steps, iterations }`: silence with the tone loop's timing.

Builders: `Segment::tone(hz, ms)`, `Segment::sweep(from_hz, to_hz, ms,
duty)`, `Segment::noise(from_period, to_period, ms)`, `Segment::pause(ms)`;
`SoundEffect::presets()`: jump, coin, laser, explosion, hit, powerup, step.

Engine bytes (`to_bytes` / `from_bytes`; 0 = 256 for counts):

```text
01 steps iterations freq.w freq_slide.w duty duty_slide   tone
02 steps iterations period period_slide                    noise
03 steps iterations                                        pause
00                                                         end
```

Z80 engine (`engine_source(org)`, 226 bytes): `ld hl,effect : call
beep_play` plays it in a busy loop toggling port #FE bit 4, with
interrupts off (restored after; the speaker is left low), keeping the
border colour in `beep_border`. Uses AF, BC, DE, HL; keeps IX, IY and the
alternate registers.

Renderer: `render_outs(&bytes, &BeeperTiming, start, border)` predicts
every OUT the engine makes to the T-state, given the absolute T-state at
which its segment loop is first entered; it models the code path by path
and the ULA's I/O contention on the OUT (N:1 C:3 during the 192 screen
lines). `BeeperTiming::SPECTRUM_48K / SPECTRUM_128K / SPECTRUM_PLUS3 /
PENTAGON`. `edges()` gives the speaker level changes, `render_audio()` /
`audio_from_edges()` band-limited mono audio. Exact as long as the engine
and the effect data are in uncontended memory (#8000 and up on a 48K).

## Export (`export.rs`)

* `music_asm(&[(label, &song)], org)`: the player (with the songs' note
  tables) and the songs as `DB` modules, one source to INCLUDE or paste.
* `song_asm(&song, label)`, `bytes_asm(label, &bytes)`: a module alone.
* `beeper_asm(&effects, org)`, `effects_asm(&effects, prefix)`: the engine
  and effect data (labels `sfx_<name>`).
* `player_binary(&config, org)`, `beeper_binary(org)`: assembled routines
  with their symbols; `to_pt3` is the binary module.
* `demo_tap(&song)` / `demo_source(&song)`: a `.tap` (BASIC loader + one
  CODE block at #8000) that pages in the 48 BASIC ROM, prints the title,
  plays the song from an IM 2 interrupt (the border follows channel A's
  volume) until a key is pressed, mutes and returns to BASIC. 3823 bytes
  for the demo song.

## Tests

`cargo test -p zx-music` (31 tests, a few seconds):

* `tests/pt3.rs`: exact bytes of a hand-built song (header, every command
  combination, samples, ornaments) and its first frames; 60 random songs
  (every command, samples with loops up to 64 ticks, ornaments up to 255,
  a 256-row pattern, all four note tables, versions 3.3-3.7, Vortex header)
  round-trip byte-exact, the model read back is a fixed point; redundant
  commands removed without changing a single register frame; text format
  round trip (random songs, demo, long-form effects, errors with lines);
  validation; tolerant import of hand-made odd modules (warnings checked,
  playback equal); version quirks (3.7 glissando, 3.3 tables and volume);
  portamento reaching its note in 3.5 and 3.6; looping and stopping; the
  13 third-party modules re-export to register-identical playback (skipped
  when the optional PT3 reference collection is unavailable).
* `tests/z80_player.rs`: the Z80 player, assembled with z80-asm, runs on
  the emulated 128K from an IM 2 HALT loop; every OUT to #FFFD / #BFFD is
  captured with port watchpoints and must equal the Rust player's writes,
  frame by frame, and `Machine::ay_registers()` its masked registers: 15
  random songs × 600 frames, the demo song over two passes, no-loop mode,
  all seven note tables in the generic player, the table fallback, a
  module at an odd address with relocated variables, three stress songs ×
  700 frames; T-states per call measured with breakpoints.
* `tests/beeper.rs`: the engine on the emulated 48K, 128K and +3 (every
  preset and an edge-case effect with all wrap-arounds, several start
  phases, interrupts on and off): every OUT to the ULA comes at exactly
  the T-state and with the value the renderer predicts. Effect bytes round
  trip, the builders' frequency is within 1 %, audio levels are sane.
* `tests/render.rs`: 8 s of the demo song to WAV (peak 0.375, RMS 0.049:
  no clipping), a loud random song in mono/ABC/ACB below full scale, the
  streaming renderer equals the batch one.
* `tests/export.rs`: the generated sources assemble (module bytes in place,
  entry points); the demo `.tap` loads on the emulated 128K, prints, plays
  the song (AY registers follow the Rust player for 600 frames) and returns
  to BASIC muted after a key press.

The tests write previews under `zx-music/` in Cargo’s integration-test temporary directory (`target/tmp/` by default).
`zx-music-demo.wav`, `zx-music-random.wav`, `beeper_presets.wav`,
`zx-music-demo.tap`, `music.asm`, `sfx.asm`.

## Not supported (yet)

Turbo Sound (two-AY) modules (the import reads the first module), other
tracker formats (PT2, STC, ASC, SQT...), Vortex Tracker's own `.txt` /
`.vt2` text export, Vortex Tracker 2.5's fifth note table, and a beeper
engine mode that keeps interrupts running. The Z80 player is about as fast
as Bulba's on average but slower on heavy rows; a variant with stack
tricks (for players called with interrupts off) would close that gap.
