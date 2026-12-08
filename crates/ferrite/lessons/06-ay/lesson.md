+++
title   = "Sound on the AY chip (128K)"
summary = "Three-channel sound that plays while the program runs."
order   = 6
open    = "main.bas"
+++
# Sound on the AY chip (128K)

The 128K has a sound chip, the AY-3-8912: three channels (A, B, C) that
play on their own while the program carries on, unlike the beeper. It is
driven through 16 *registers*: pick one with `OUT 65533, register`, then
write it with `OUT 49149, value`. The program has `SUB ay(reg, value)`
doing both.

| Register | What |
|---|---|
| 0, 1 | channel A's pitch: a period, low byte and high byte (bigger is lower) |
| 7 | the mixer: a 0 bit turns a sound on (bit 0: tone A) |
| 8 | channel A's volume, 0 (silent) to 15 |

**Your turn.** In `SUB startNote`, play a note on channel A:

1. `ay(0, 254)` and `ay(1, 0)`: period 254 (about 440 Hz, an A).
2. `ay(7, 62)`: 62 is binary 111110, so only tone A is on.
3. `ay(8, 15)`: full volume.

The project is set to the 128K (`model = "128k"` in
`ferrite-game.toml`). Build & Run, listen, then Check.

*Try next:* `stopNote` with `ay(8, 0)` after a second; a chord with
channels B (registers 2, 3, volume 9) and C (4, 5, volume 10).
