# zx-sound

Sound for Ferrite: band-limited step synthesis (`Blip`) and the
AY-3-8912 / YM2149 (`Ay`). No dependencies, no `unsafe`.

```
per frame:
  beeper edge at T-state t   -> left.add_delta(t, d); right.add_delta(t, d)
  OUT (0xFFFD), r            -> ay.select(r)
  OUT (0xBFFD), v at t       -> ay.write(t, v, &mut left, &mut right)
  end of frame (len T-states)-> ay.end_frame(len, ..); left.end_frame(len); right.end_frame(len)
  read                       -> left.read_samples(&mut buf, n, 2); right.read_samples(&mut buf[1..], n, 2)
```

Nothing is generated per sample at the CPU or AY rate. Sources report
amplitude *changes* at exact T-states, and the blips turn them into
band-limited samples at the host rate.

## Blip: band-limited step synthesis

A delta is spread into the output buffer as the first difference of a
band-limited step, sampled at the delta's exact sub-sample position.
Reading integrates the buffer, which gives exact samples of the
band-limited version of the stepped waveform.

| | |
|---|---|
| Impulse | ideal low-pass `2 fc sinc(2 fc x)`, fc = 0.48 fs, Kaiser window beta = 9.5, support 31 samples |
| Step | numerical integral of the impulse (Simpson, 1024 points per sample), normalised to 1 |
| Taps | 32 per delta. They are differences of the step, so the integrated output holds exact step samples, with no sinc(f) treble droop and no half-sample skew from point-sampling the impulse |
| Phases | 256 per sample, linear interpolation between neighbouring phases (error < -105 dB of the step). Kernel: 257 x 32 f32 = 33 KB, built once and shared (`OnceLock`) |
| Time | input clocks are mapped to a 32.32 fixed-point output position, so resolution is far finer than one T-state |
| DC | every phase's taps sum to exactly 1 (corrected after rounding to f32), so a step settles at exactly its delta |
| Latency | 14.5 output samples (0.3 ms at 48 kHz) |
| Precision | f32 kernel and delta buffer, f64 integrator. Output f32, full scale ±32767 = ±1.0, not clamped |

Kernel response, computed from the continuous kernel at design time:

| frequency (x fs) | 0.40 | 0.42 | 0.45 | 0.50 | 0.55 | >= 0.58 |
|---|---|---|---|---|---|---|
| response (dB) | -0.02 | -0.21 | -1.7 | -11.5 | -42 | <= -95 |

Anything that is not attenuated by at least 95 dB folds to 0.42..0.5 fs,
which is above 20 kHz at 48 kHz. Aliasing measured by the tests (square waves
whose harmonics lie above Nyquist, total non-harmonic residual relative
to the fundamental):

| square wave | output rate | total aliasing | 3rd-harmonic alias |
|---|---|---|---|
| 14957 Hz | 48 kHz | -110.4 dB | -123.2 dB (at 3.1 kHz) |
| 11589 Hz | 48 kHz | -110.0 dB | -113.7 dB (at 13.2 kHz) |
| 13334 Hz | 44.1 kHz | -113.0 dB | -120.5 dB (at 4.1 kHz) |
| 4434 Hz | 48 kHz | -104.8 dB | (in band) |

**DC blocker.** `read_samples` runs `y[n] = R y[n-1] + d[n]`, where `d` is
the buffer (the derivative of the signal) and `R = exp(-2 pi fc / fs)`,
fc = 15 Hz. This is the classic first-order DC blocker
`y = x - x[n-1] + R y[n-1]` fused with the integration, at one multiply-add
per sample. First order keeps it gentle: -0.4 dB at 50 Hz, no ringing. A
step decays with a 10.6 ms time constant. `set_highpass(0.0)` turns it off,
which tests and measurements use.

**Rate changes.** `set_rates` only changes the fixed-point factor used for
later frames (and `R`). Deltas already placed and the filter state are
kept, so a ±1 % nudge has no click. The pitch changes only by the nudge.
Samples are counted from the cumulative fixed-point position, so none are
lost or duplicated. The ratio's rounding error is below 1e-8 relative.

**Memory.** The buffer grows (power of two, initially 4096 samples) only
when a delta lands beyond it, so steady state does not allocate. Only the
live part of the buffer is moved on read. Frames can be any length,
including 0 or many seconds. Deltas within a frame can come in any order,
and deltas after the frame end are kept for the next frame.

## Ay: AY-3-8912 / YM2149

All generators advance on a common tick of 8 AY clocks (16 T-states with
divider 2):

- **Tone**: 12-bit counter. It toggles the channel's flip-flop when it
  reaches the period, so f = AY clock / (16 * period). Period 0 behaves as 1.
  A period lowered below the current count toggles on the next tick (`>=`
  compare).
- **Noise**: 17-bit LFSR. Input is bit 0 XOR bit 3, shifted in at bit 16,
  and the output is bit 0 (x^17 + x^3 + 1, period 131071). It shifts every
  2 * NP ticks, so the noise counter runs at half the tone rate. NP is 5
  bits, and 0 behaves as 1.
- **Envelope**: 16-bit period (0 behaves as 1) and a 5-bit position, 32
  steps per ramp. The AY's 4-bit DAC ignores the low bit, which gives 16
  audible steps of 2 * EP ticks (one ramp = 256 * EP AY clocks, as in the
  datasheet). The YM uses all 32. Shapes follow
  CONTINUE/ATTACK/ALTERNATE/HOLD. A triangle repeats its end points
  (…1, 0, 0, 1…), as on the chip. Any write to R13 restarts the counter
  and position.
- **Mixer**: `(tone | R7 tone-off) & (noise | R7 noise-off)` gates the level
  (R8-R10 bits 0-3, or the envelope with bit 4). R7 bits 6-7 are ignored for
  sound.
- **Registers**: on the AY the unused bits (R1/R3/R5 top 4, R6/R8-R10 top 3,
  R13 top 4) are not stored and read 0. The YM2149 keeps all 8 bits.
  `select(>= 16)` deselects the chip: writes are ignored and reads give
  0xFF.

This is ayumi's model. The LFSR taps and the read-back behaviour also match
MAME's notes on tested chips (`ay8910.cpp`). A tick-by-tick transcription
of ayumi's update loop runs in the tests as a reference.

**Event-driven stepping.** From the current state, the chip works out how
many ticks pass before the next generator *that can change the output*
fires. It advances everything by that many ticks at once and, if the
output changed, adds the left/right difference to the blips at that exact
T-state. Generators that cannot be heard (silent channel, or masked in
R7) are still advanced arithmetically (the LFSR 14 bits per step), so
their phase is right when they become audible. They never cost an event.
Volume and mixer writes change the output at their T-state. Period writes
take effect at the next tick.

Ultrasonic tones (period 1-4 at 48 kHz) are synthesised exactly, at no
more than one event per tick. I tried replacing them with their average,
but that loses the real transients a level change produces on such a
channel (up to -41 dBFS, depending on the tone phase).

**Snapshots.** `set_registers` restarts the counters. Snapshot formats do
not save the envelope position, so a repeating shape (8, 10, 12, 14)
restarts its cycle, and a one-shot shape is put straight into its final
held level. Restarting a one-shot shape would add a spurious note.
`reset` and `set_registers` go with clearing the blips (`Blip::clear`).
The next output is measured from silence, and the chip's frame time
restarts at 0, so a snapshot that resumes mid-frame can write at any
T-state.

### Volume tables

From ayumi (<https://github.com/true-grue/ayumi>, `ayumi.c`,
`AY_dac_table` / `YM_dac_table`, MIT License, Copyright (c) Peter
Sovietov). Both are normalised to 1.0 and indexed by a 5-bit level. Fixed
volume v uses index 2v+1, and the envelope uses its position. The AY table
lists each of its 16 levels twice. Its source does not say how the values
were obtained.

| | distinct levels |
|---|---|
| AY, fixed volume | 16 |
| AY, envelope | 16 |
| YM, fixed volume | 16 (odd entries) |
| YM, envelope | 31 (32 steps; the two lowest are both silent) |

### Levels and panning

At `set_volume(1.0)` and mono, three channels at maximum sum to exactly half
of full scale on each side, leaving room for the beeper.

Panning is constant power: gain_left = cos(p pi/2), gain_right =
sin(p pi/2), with p from 0 (hard left) to 1 (hard right). The centre channel
is at p = 0.5 (0.707 / 0.707). The side channels are at
p = 0.5 ∓ separation/2 (`set_separation`, default 0.6, giving 0.951 / 0.309).
The crosstalk is -9.8 dB: the image stays clearly stereo without the
fatigue of hard-panned channels on headphones. Every channel has the same
power wherever it is placed. With the defaults in ABC/ACB, the loudest side
reaches 0.464 of full scale.

| mode | A | B | C |
|---|---|---|---|
| Mono | centre | centre | centre |
| ABC | left | centre | right |
| ACB | left | right | centre |

## Cost

`cargo run -p zx-sound --release --example bench` (Ryzen 9 9950X, one 128K
frame = 70908 T-states, 48 kHz stereo, AY time includes its `add_delta`s):

| scenario | AY | both blips (end_frame + read) | total |
|---|---|---|---|
| silent (power-on state) | 0.14 µs | 1.2 µs | 1.3 µs (15000x real time) |
| fixed volumes, mixer off | 0.14 µs | 1.2 µs | 1.3 µs |
| busy tune: 3 tones, noise, envelope, 14 writes | 5.5 µs | 2.4 µs | 7.9 µs (2500x) |
| worst: three period-1 tones (110 kHz) | 70 µs | 2.4 µs | 72 µs (277x) |

A beeper `add_delta` costs about 5 ns.

## Tests

`cargo test -p zx-sound` (45 tests):

- **Blip**
  - kernel rows sum to 1, are symmetric and are continuous across phases;
  - a step settles at exactly its amplitude, and its centre lands at the
    exact sub-sample time (±0.001 sample);
  - pulse area is preserved, and the DC blocker decays as exp(-2 pi 15 t)
    and centres an offset square wave;
  - over 5000 frames of mixed lengths, with random ±1 % rate changes and
    reads in random chunks, the sample count matches the exact count
    (floor, ±0.05 drift);
  - aliasing (table above), a flat passband (±0.05 dB), and a 440 Hz sine
    under random ±1 % rate jumps with no glitch in its second difference;
  - delta order and frame splitting do not change the output, huge
    frames work, and the stride, short-buffer, clear and accessor cases
    behave;
  - no allocation in steady state.
- **Ay**
  - differential tests against the tick-by-tick reference model: random
    register streams (dense and sparse), plus targeted schedules where the
    envelope, tones or noise run unheard and then become audible. They
    compare every output change at its T-state, on both chips and all
    stereo modes. Injected bugs in the skip-ahead logic are caught;
  - tone periods (including 0), exact toggle spacing and the clock divider;
    lowering a period below the count;
  - LFSR sequence (checked against an independent recurrence and MAME's
    formulation), maximal period, jump-ahead, and noise clocking for
    NP 0/1/5/31;
  - all 16 envelope shapes on both chips at EP 1/3/300 (levels and timing),
    and R13 restart;
  - AY vs YM level counts, register masks and reads, `set_registers` /
    `registers` round trip, held one-shot envelopes after `set_registers`;
  - stereo placement, constant power and volume normalisation;
  - writes land at their T-state, and a silent chip emits nothing while its
    counters keep running. After a state load, frame time restarts;
  - through real blips: tone and envelope-buzzer frequency (±1e-5), an
    ultrasonic tone averaging to half level, stereo placement, beeper + AY
    worst case peaking below 0.95, and rate nudges.

## Demo

```
cargo run -p zx-sound --release --example demo -- out.wav
```

The demo writes 16.6 s of 48 kHz 16-bit stereo and prints statistics:

- a beeper scale and a 200 Hz to 8 kHz sweep (a non-band-limited emulator
  whistles with aliases here);
- an AY tune with a synced envelope "buzzer" bass, melody, arpeggios and
  noise drums;
- the same tune on a YM2149 in ACB;
- beeper and three AY channels at full level together.

Measured: peak -2.0 dBFS in the all-at-once section, -7 to -9 dBFS
elsewhere, DC below 3e-8, no clipped samples.

## Known gaps

- No model of the analogue path: the 128K's output filter, TV/speaker
  response, or the interaction between AY channel outputs tied through
  resistors (MAME models that). Channels sum linearly.
- The AY tick phase relative to the CPU after power-on is arbitrary (ticks
  at T-state 0, 16, ...). The YM2149's clock-halving SEL pin is not
  modelled (it is not used on Spectrums).
- Output is not clamped. At volumes above 1.0, or with a very loud
  beeper, the frontend should clamp.
- `set_registers` cannot restore the envelope or tone phase, because the
  snapshot formats do not carry them. `Ay` and `Blip` are `Clone` for
  in-memory rewind and run-ahead.
