# Low Orbit

Kit 6's demo: a planet-defence side scroller in C on the Ferrite Game
Kit, for the 48K and the 128K. All of its design and art are its own.

**The world** is 2,048 pixels wide and wraps round. Along the bottom is
the planet's band, three scroll layers at three speeds:

* the hills, at a quarter of the camera's speed;
* a city, at half;
* the ground, at full speed: a map 256 columns wide.

Above the band the sky's stars drift at a sixteenth of the speed.

**The seed pods.** Six of them sit on the ground. Harvesters fly down to
the nearest live pod and drain it; after three drains it withers (its
tiles change in the ground's map: `scl_retile`). When every pod has
withered, the game is over.

**The scanner** at the top shows the whole world at an eighth of its
size: the ship, the live pods, and the ends of the view. It shows a
raider only within 256 pixels of a live pod, so the pods are also your
radar. The more pods die, the less you see.

**The raiders:**

* harvesters (green) drain the pods;
* lancers (red) cross the sky firing aimed shots;
* spinners (magenta) fire rings and spirals.

The waves are scripts (`scr_script`), run again each round.

**The ship** thrusts left and right with inertia, climbs and dives, and
fires bolts the way it faces. The camera follows with a dead zone and
looks ahead, and it shakes when you are hit. You have three ships.

**Controls:** O / P thrust, Q / A climb and dive, SPACE fires. A
joystick, the mouse or redefined keys can be chosen from the menu (Kit
5's front end: title, hi-scores, saving the scores, the attract mode).

**Speed:** 25 fps on both machines, drawn on the shown screen. The
measurements, and why it isn't 50 fps, are in
[docs/kit2/K6.md](../../docs/kit2/K6.md).

**Files:**

* `main.c`: the game.
* `cold.asm`: the front end's record, and the memory map above $C000.
* `scan.asm`: the scanner's dots.
* `gfx/orbit.zxa`: the band's tiles and its scroll map (the map studio).
* `gfx/sprites.anim`: the sprites (the animation editor).
* `ferrite_games::loworbit` builds the generated sources from the art.
