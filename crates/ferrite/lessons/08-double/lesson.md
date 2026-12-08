+++
title   = "Double buffering on the 128K"
summary = "Draw where nobody can see, then show the finished picture."
order   = 8
open    = "main.bas"
kit     = true

[assets]
glyphs  = true
notes   = true
sprites = "gfx/sprites.art"
tiles   = { 128 = "00 00 00 10 00 00 00 00" }
+++
# Double buffering on the 128K

This lesson uses the **Game Kit** (`kit_` routines, `kit/` in the
project): a sprite that moves over a background.

A sprite is moved by rubbing it out and drawing it again. If the TV
shows that part of the screen in between, you see it half drawn: it
flickers or tears. On a 48K the only cure is speed and timing (drawing
behind the beam). The 128K has a second screen in memory bank 7: the
program can draw in the screen nobody sees and *flip* the two at the
start of the next frame. That is double buffering.

With the Kit it is two calls before the main loop:

- `kit_copy_screen()`: both screens start with the same picture,
- `kit_db_enable(1)`: from now on `kit_frame_begin` draws in the hidden
  screen and `kit_frame_end` shows it at the next frame (on a 48K it does
  nothing, so the same program runs on both).

**Your turn.** Add those two lines where the comment says. Build & Run
on the 128K (the project is set to it) and compare the ship before and
after: try slowing the emulator (Machine > Speed) to see the difference.
Then Check.

*Try next:* `kit_start()` does both, as the templates do.
