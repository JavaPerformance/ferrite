+++
title   = "Sound on the beeper"
summary = "A beep when something happens."
order   = 5
open    = "main.bas"
+++
# Sound on the beeper

Every Spectrum has a beeper: a tiny loudspeaker the program clicks in
and out. `BEEP seconds, pitch` plays a note: the pitch counts semitones
from middle C (0), so 12 is an octave higher and -12 an octave lower.

The program counts up and calls `SUB scored` every second, silently.

**Your turn.** In `scored`, play a short high note:
`BEEP 0.05, 24`. Keep it short: while the beeper plays, the program
waits.

Build & Run (with the sound on) and hear it; then Check.

*Try next:* two notes, `BEEP 0.03, 24` then `BEEP 0.03, 31`, make a
"ding". A falling pitch (24, 19, 12) sounds like a miss.
