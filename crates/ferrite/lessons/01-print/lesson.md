+++
title   = "First PRINT and PLOT"
summary = "Put words and a point on the screen."
order   = 1
open    = "main.bas"
+++
# First PRINT and PLOT

The Spectrum's screen is 32 columns by 24 rows of characters, and 256 by
192 pixels underneath. BASIC puts things on it with two words:

- `PRINT AT row, column; "text"` writes text in a character cell. Rows
  count from 0 at the top, columns from 0 at the left.
- `PLOT x, y` sets one pixel. `x` counts from 0 at the left; `y` counts
  **up** from 0 at the bottom to 191 at the top.

**Your turn.** In `main.bas`, before the `DO` loop:

1. Print `HELLO` on row 10, starting in column 12.
2. Plot a point in the middle of the screen: `PLOT 128, 96`.

Then press **Build & Run** to see it, and **Check** here to see if it is
done.

*Try next:* `DRAW 40, 20` after the `PLOT` draws a line from that point;
`INK 2` before `PRINT` makes the text red.
