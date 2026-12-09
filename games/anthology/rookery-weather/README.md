# Rookery Weather

Twelve rooks are returning to a three-tier pine. Reserve the tier that the next bird will reach, and use the four windbreaks to steer the birds behind it. The arrow by the pine shows your reserved lane. The number on each tier starts at one resting bird and grows after a successful landing.

**Q/A** moves the landing reservation. **O/P** selects a windbreak. **Space** turns it through three settings. The left flag guides a bird up one lane and the right flag guides it down one. An upright flag lets the wind and the occupancy of the bird's current perch choose. At the field edges birds stay in the outer lane. Land nine of twelve to win. Four missed landings end the watch. **R** restarts, **M** toggles sound.

A bare 48K C project. Open `ferrite-game.toml` and choose **Build & Run**. The adjacent `bare48` folder supplies Spectrum hardware I/O. In `main.c`, edit the `start` distances to change the spacing of the first arrivals. `flock` evaluates each of the twelve journeys against the four windbreaks.
