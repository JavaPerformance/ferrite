+++
title   = "Debugging: a breakpoint and step back"
summary = "Stop the program on a line, look at the variables, go back in time to see what went wrong."
order   = 10
open    = "main.bas"
+++
# Debugging: a breakpoint and step back

A bug report: *"After 250 points the score goes back to 4."* Reading
the code does not show it at once, so let the debugger show it.

1. **Build & Run.** The score climbs by 10 every second.
2. Open the **Source** view (View > Source, or the 📄 tab) with
   `main.bas`. Click in the gutter left of the line
   `score = score + points` in `SUB addPoints`: a red dot, a
   *breakpoint*. The program stops every time it gets there.
3. Each time it stops, hover over `score` to see its value, and press
   **Continue**. At 250, press **Step over**: `score` is 4, not 260.
4. **Step back** goes back to the line before, as if the step never
   happened: step forward and back and watch `score` change from 250 to
   4.

The reason: `score` is a `UByte`, a byte, which holds 0 to 255. 250 + 10
is 260, which does not fit: it wraps round to 260 - 256 = 4.

**Your turn.** Give `score` a type that holds bigger numbers:
`UInteger` (0 to 65535). Remove the breakpoint (click the dot), Build &
Run, and Check.

*Try next:* a breakpoint can have a condition (right-click the dot):
stop only when `score > 240`.
