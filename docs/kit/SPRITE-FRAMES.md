# Animated sprites and the Swarm demo

## Swarm

Design: games/swarm/README.md (written before the game, then "What
changed after measuring"). Budget (tests/swarm.rs, autopilot):

| | 48K | 128K |
|---|---:|---:|
| main loop work, median / 90 % / 99 % | 39,732 / 46,107 / 52,589 T | 41,998 / 48,759 / 55,566 T |
| most | 57,992 T | 60,498 T |
| frames over, of 6,000 | 0 | 0 |
| spare in the wait, least | (beeper idle hook) | 1,925 T |

Limits the budget set: three flying drones (`act_max = 3`), one shot, two
bombs, eight particles (`pt_life = 12`), the status line one part a
frame, a new game's hive cleared four cells a frame. The C code is about
3,800 T a frame; no C loop moved into asm.

## Tests

| Target | Tests | What |
|---|---:|---|
| sprite_frames.rs | 3 | 2,880 clipped placements against a model (normal, mirrored), blits entered at every T-state on 48K/128K |
| sprite_actors.rs | 6 | collision (140k checks), actors 900 frames against a model, turn closure, animations, XOR objects, particles |
| swarm.rs | 1 | 50 fps on 48K/128K, edges, budget, goldens (games/swarm/tests/golden-48k.png, -128k.png) |
| unit.rs `sprite_actors_routines` | 39 zx-unit tests | games/kit/tests/sprite_actors.toml: every public routine of sprite_frames, collide, actor, with `max_cost` (run on Swarm) |
| kit_c.rs, kit_basic.rs | +1 program each | Kit's modules as a third program: every routine called from C and from BASIC |
| kit_contracts.rs | 2 (`sprite_actors_*`) | every routine has a contract; the static checker on two builds |
| kit_image_identity.rs | 1 | the base Kit programs byte-identical |
| zx-gfx `anim` | 4 | the .anim format: reads back, stable saves, mirrors, refusals |
| ferrite `ui::anim_*` | 5 | editor round trip, preview time, hitbox fit, canvas pointer maths, headless draw |

Contract costs of Kit were corrected to the zx-unit measurements (the
K3 drafts were 8-60 T low on `spr_ink`, `spr_flip`, the XOR object
setters, `col_range`, `act_wave`, `act_path`, `act_kill`, and high on
`spr_move`, `spr_image`, `spr_view`; internal ones recounted:
`act2_move` 376, not 170).

For asset editing and export, see [project assets](../studio/PROJECT-ASSETS.md). The frame format and drawing API are in the [Game Kit reference](../../games/kit/README.md).
