+++
title   = "Keyboard and joystick"
summary = "Steer the ship with O and P, or with a joystick."
order   = 3
open    = "main.bas"
+++
# Keyboard and joystick

`INKEY$` is the key held down right now, as text: `"o"` while O is
held, `""` when none is. A Kempston joystick is read with `IN 31`: each
direction is one bit of the number, so `bAND` picks it out:

| Bit | Value | Joystick |
|---|---|---|
| 0 | 1 | right |
| 1 | 2 | left |
| 2 | 4 | down |
| 3 | 8 | up |
| 4 | 16 | fire |

**Your turn.** In `SUB moveShip`, before the ship is drawn:

1. If the key is `"p"` or the joystick says right
   (`(IN 31 bAND 1) <> 0`), and `x < 31`, add 1 to `x`.
2. If the key is `"o"` or the joystick says left (`bAND 2`), and
   `x > 0`, take 1 from `x`.

Build & Run and steer with O and P. The studio's joystick (Machine >
Controls) works too. Then Check.

*Try next:* Q and A to move up and down (a variable `y` for the row).
