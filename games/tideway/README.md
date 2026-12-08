# Tideway

Kit 10's demo (docs/kit2/ROAD.md §5): a 2.5D road race in C on the Game
Kit's road (`road.asm`, `road_`) and scaled sprites (`scale.asm`, `rsp_`).
You drive the island post van round the islands of Skerry Post's world
(NESS, HOLM, SULE and VARDE), across the causeways between them, before
the tide closes them.

## Play

* **O / P** steer, **Q** or **SPACE** drives, **A** brakes (or the
  front end's other controls: Kempston, Sinclair, cursor, redefined).
* The tide rises all the time. Where the road is low (the causeways sit
  8-10 m below the islands), the water narrows it from its edges. When
  the water is deeper than the road is wide, the van is swamped: you lose
  a van, and the tide falls back a little.
* Each island's post box is a delivery: 100 points, and the tide is
  held back. Each delivery also makes the tide rise a little faster.
* Points also come for distance (1 every 16 slots) and for overtaking a
  rival courier (20). The slow peat carts only get in the way.
* Off the road the van drags: on sand a little, in water a lot.
* Three vans. The hi-scores, the attract mode (the pilot drives) and
  replays come from Kit 5's front end.

## How it is built

* `main.c`: the game. Each update makes the moves first (the controls,
  the van, the tide, the other cars), then draws the picture on the hidden
  screen:
  1. `road_project`, `road_draw`, `road_sky` and `road_attrs`;
  2. the objects, far to near: `road_collect`'s roadside poles and post
     boxes, merged with the cars placed by `road_place`;
  3. the van, with `rsp_draw`;
  4. the panel.
  
  * **128K:** double buffered (`db_enable`, `fr_begin`, `db_end`).
  * **48K:** the same tape draws into a shadow at $C000
    (`road_shadow`). Each update begins with `road_copy`, which copies
    the last picture to the screen behind the beam. `frame()` calls it
    just after an interrupt, and `road_wait` in ferrite-game.toml
    counts from the call.
* `data.asm`: the course, 43 segments of `road_seg` in one lap. Every
  climb is undone, so the lap closes.
* `mirror.asm`: the course, patterns, skyline, objects and glyphs, in the
  mirror region, which both banks see while the hidden screen is paged.
* `cold.asm`: Kit 5's front end in contended RAM. The save code is in
  bank 0, below $C800 (on the 48K the shadow begins there). The
  recording is at $C800 on the 128K; on the 48K it is a short 256 bytes
  at $D800.
* `gen/`: made by `ferrite_games::tideway` (`write_gen`):
  * the patterns: a pale road, the sand in two stripes, solid kerbs and
    centre line, the water, the tunnel's bricks and the far sea;
  * the 256-pixel skyline;
  * the scaled objects from `zx_gfx::road::make_scaled`:

    | Object | Sizes |
    |---|---|
    | van | 5 |
    | peat cart | 4 |
    | marker pole | 4 |
    | post box | 3 |

  * the font.

Sound (main.c, cold.asm's `tw_ays` and `tw_beep`):

* **128K:** the AY, written once an update. The engine is on channel A,
  its note rising with the speed (55-230 Hz). The effects use the
  envelope (one decay each), by priority: the skid, a bump, the post
  box's chime and the swamping.
* **48K:** a short beeper blip at each event, inside the update. There
  is no engine drone: it would cost the rate.

The fork after SULE: the high road over the ridge (dry, 118 slots) or
the low sands (105 slots, the first to flood). The two roads open as
twins. The van takes the one it is nearer to (`road_refork`) until they
are 16 m apart, then they part and join again before VARDE. Holm's
tunnel has a roof.

The studio's course editor (`road tideway course` in gfx/tideway.zxa,
made from data.asm) shows the plan, the profile and the Kit's own view
at any slot. Its Export writes the same records as asm.

## Rates (measured, crates/ferrite-games/tests/tideway.rs)

These are counted from the Kit's `fr_updates` against the frames.

* **128K:** 10.0 updates a second (rate 5): 600 updates in 3,000
  frames, none lost, the same at the forks and in the tunnel.
  * An update costs 293 kT at the median and 342 kT at the 90th
    percentile, against a budget of 354.5 kT.
  * The road is drawn to 16 boundaries (72 m), or 14 with a fork in
    view.
  * After a late update (more than 5 frames since the last one began)
    the detail ladder draws 2 fewer, down to 10. It wins them back
    over the next updates.
* **Rate 4 (12.5 a second)** was tried: 11.1 updates a second, with half
  of them late. Rate 5 keeps a steady 5 frames.
* **Steering:** it shows 5-9 frames after the key (five phases).
* ROAD.md's targets were 25 updates a second and 3 frames. They are
  revised: see docs/kit2/PROGRESS.md "K10".
* **48K:** 8.3 updates a second (rate 6): 497 in 2,999 frames, with no
  frame showing two pictures. Steering shows after 8-13 frames.
* **Memory** (one image for both machines): the main block has 167
  bytes left below ROAD_TAB.

## Not done (K10 leftovers)

* the BASIC port and its replay parity;
* the course editor's `make_scaled` strip view;
* the tunnel's sky rows (they stay cyan above the roof);
* a longer 48K recording for the attract mode.
