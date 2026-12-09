# Hatch Number Nine

**128K · C and the Game Kit · three rescue watches.** Six crew drift under air pressure in nine cabins. The three amber crew need the left airlock. The three cyan crew need the right. One person arriving at the wrong port ends the watch.

Press **Space** to board. **O/P** moves the focus left/right and **Q/A** moves it up/down. **Space** diverts the selected valve. Its hatch changes shape, and its room and the cabins drawing from it recalculate their jets. Follow the arrows to see each crew member's next destination. The number beside a crew icon is the number of people of that colour in that cabin. An arrow pointing out of the station from a middle edge room is an exit.

Each person has their own countdown. Direct the central crew first, then watch for the cyan crew approaching from below. You can redirect a room between arrivals. A successful watch opens another with faster crossings and a different initial valve. Space retries a lost watch or starts the next successful watch.

In [main.c](main.c), `normal`, `diverted` and `intake` define the ducts. Every arrow on the diagram uses the very same `destination` function that moves people. Changing one entry is a small way to design another station. A 1,500-refresh steering run on the 128K emulator recorded 727 consecutive in-play update intervals of two refreshes, excluding transitions after a loss.
