+++
title   = "Collisions"
summary = "Find out when two things touch."
order   = 4
open    = "main.bas"
+++
# Collisions

Two 8 by 8 pixel things touch when they overlap **across and down**:

- across: the distance between their `x` is less than 8,
- down: the distance between their `y` is less than 8.

Distances are never negative, so look at which is bigger first:
`IF ax > bx THEN dx = ax - bx ELSE dx = bx - ax`.

The program drops a rock on the player. `FUNCTION hit` should answer 1
when the two boxes touch and 0 when they do not, but for now it always
says 0, so the rock falls straight through.

**Your turn.** Write `hit`: work out `dx` and `dy`, and
`RETURN 1` when both are less than 8; otherwise `RETURN 0`.

**Check** calls `hit` with boxes that touch and boxes that do not, and
tells you which answers were wrong. Build & Run: the border goes red when
the rock lands on the player.

*Try next:* give the player a 6 by 6 box (a little forgiving): change 8
to 6 for the player.
