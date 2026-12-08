+++
title   = "Profiling a frame"
summary = "Find what makes the game slow with the performance view, and fix it."
order   = 9
open    = "main.bas"
+++
# Profiling a frame

The Spectrum draws a new picture 50 times a second: a *frame* is 69,888
T-states (the Z80's clock ticks) on a 48K. A game that wants to run
smoothly must do everything of one step (read keys, move, draw) within
a frame. When it takes longer, it slows down and stutters.

This program moves a ship, but slowly and jerkily. Find out why:

1. **Build & Run**, then open **Tools > Performance > Frame budget and
   timeline** (the performance view): how much of each frame the program
   uses, frame by frame.
2. Open **Tools > Profiler**: which routines and BASIC lines take the
   time. In `SUB update`, one line takes almost all of it.

The stars do not change, yet `drawStars` draws all of them again on
every step.

**Your turn.** Draw the stars once, before the `DO` loop, and take
`drawStars()` out of `update`. Run again and look at the performance
view and the profiler: `update` now takes a small part of a frame. Check measures it.

*Try next:* the `ASM halt` waits for the next frame; with the work done
early, the rest of the frame is free for more things on screen.
