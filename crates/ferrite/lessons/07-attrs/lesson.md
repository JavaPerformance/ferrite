+++
title   = "Colour cells and clash"
summary = "Why colours come in 8 by 8 blocks, and how to live with it."
order   = 7
open    = "main.bas"
+++
# Colour cells and clash

The Spectrum keeps the picture (256 by 192 pixels) apart from the
colours. Colours are stored once for each 8 by 8 cell: one *ink* (the
colour of the pixels that are set) and one *paper* (the rest), plus
BRIGHT and FLASH. That is the *attribute grid*: 32 by 24 cells, one byte
each, at 22528 onwards.

So within a cell everything shares two colours. When a sprite in one
colour moves over a background of another, the cell takes the sprite's
colours and a block of the background changes colour with it: that is
*colour clash*.

The bird flies across the blue sky printed with `PAPER 0`: a black
square travels with it. The usual cure is to draw the moving thing with
the paper of what is behind it, so only the ink changes.

**Your turn.** In `SUB moveBird`, print the bird with the sky's paper:
`PAPER 1` instead of `PAPER 0`. Build & Run, look at the clash before
and after, then Check.

*Try next:* fly the bird down to the grass (row 12 and below) and see
what happens there; games pick their colours so that sprites rarely
cross colour boundaries.
