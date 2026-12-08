+++
title   = "A moving sprite"
summary = "Draw your own graphic and make it fly across the screen."
order   = 2
open    = "main.bas"
+++
# A moving sprite

A *user-defined graphic* (UDG) is a character you draw yourself: 8 rows
of 8 pixels, one byte per row. `CHR$(144)` is the first one; the program
points the Spectrum at its bytes with `POKE UInteger 23675, @ship(0)`.

The ship is printed at column `x` of row 10, but it never moves.
Movement on the Spectrum is three steps, once every frame:

1. **rub out** the old picture (print a space where it was),
2. **move** (change `x`),
3. **draw** it again in the new place.

**Your turn.** In `SUB moveShip`:

1. Print a space at row 10, column `x` (rub out).
2. Add 1 to `x`; when it gets past 31, start again at 0
   (`IF x > 31 THEN x = 0`).
3. Print `CHR$(144)` at row 10, column `x`.

Build & Run: the ship flies across and comes back on the left. Check
here when it moves.

*Try next:* change the bytes of `ship` to draw another shape (each
number is one row: 128 is the leftmost pixel, 1 the rightmost).
