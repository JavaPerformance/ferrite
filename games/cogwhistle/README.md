# Cogwhistle

Kit 8's demo: an isometric game in C on the Ferrite Game Kit's isometric
rooms (`games/kit/iso.asm`, `iso_`), for the 48K and the 128K.

The tower clock has stopped: four cogs of its going train were lost in
the storerooms under the belfry. Cogwhistle, the clock's little brass
porter, goes down to find them.

* **Four rooms**, two by two: the Landing (where you start), the Lamp
  Store, the Crate Yard and the Clock Cellar. Walk off a room's front
  edge at the next room's doorway to go there; walk into a doorway in a
  back wall to go back.
* **Crates** can be pushed (walk into them) and climbed (jump onto
  them). Two cogs lie on stacks two blocks high, out of a jump's reach
  from the floor: push a crate next to the stack, jump onto the crate,
  then onto the stack.
* **Dust mites** patrol, turning at whatever stops them (a crate pushed
  into a mite's path changes its beat). Touch one and the porter's joints
  rust: the room starts again, and one of the three winds of the key is
  gone.
* **The score** (two BCD digits): the cogs found, then the winds left
  when the clock strikes again.

Controls: Q A O P walk along the room's two axes (O and P along x, Q and
A along y), SPACE jumps; Kit input's keyboard, Kempston, Sinclair and
cursor joysticks and redefinable keys, through Kit 5's front end (title
and menu, controls, hi-scores, saving them, the attract mode replaying
the last game).

## How it is made

* `gfx/cogwhistle.zxa`: the figures (images: the porter's two walking
  frames, the mites', the cog's) and the `iso` item `tower`: block types
  (stone, crate) and the four rooms, edited in the graphics studio's
  isometric editor (U5.5). Stone blocks, crates, the floor and the walls
  are drawn from their boxes (`zx_assets::iso::art`).
* `gen/iso.asm`: the item's export (`zx_assets::iso::room::export`, by
  `ferrite_games::cogwhistle`; the studio's Export writes the same):
  frames at four shifts, the block types, the rooms (iso_room's records),
  each room's objects and the kinds' iso_new records.
* `main.c`: the game (input, walking and jumping with `iso_move` and
  `iso_fall`, touching with `iso_touch`, the doors, the status lines);
  `data.asm`: where things go (the rooms in the main block, the front
  end at $65C0, iso.asm at $DE10 above its buffers at $C000, the
  recording, the glyphs).

An update every 4 frames (12.5 fps). The rooms draw by dirty rectangles
(nothing flickers, no double buffer). Measured (tests/cogwhistle.rs):
the busiest room, the cellar with six objects moving (the porter
pushing a crate, three mites, the cog turning), takes at most 154 kT of
the 280 kT budget on the 48K; a pilot's soak of 15,000 frames has no
overrun. Entering a room draws it whole (about 1.1 M T, 16 frames); the
frame clock restarts after it.
