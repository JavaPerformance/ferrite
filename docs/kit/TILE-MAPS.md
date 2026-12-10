# Room maps and platform tests

## Rooms

| | 48K | 128K |
|---|---:|---:|
| rooms | 12 | 24 (12 in bank 1) |
| sparks | 24 | 48 |
| soak | 9,600 frames, 9,479 updates, 0 over | 13,200 frames, 12,698 updates, 0 over |
| room changes in the soak | 40, at most 4 frames; the map shown in 1-3 steps (a wipe) | 88, at most 6 frames; each shown in one step |

Build: code at $7600, 12,295 bytes (the game and the Kit's 12 modules);
the mirror region at $DB00, 5,711 bytes (sprites, the world's main-memory
part); the font at $F800, 2,048 bytes; bank 1, 671 bytes (12 rooms,
packed). The world: 4,740 bytes of rooms, 1,374 packed; 2,201 bytes of
map data in main memory. Tape: 1:59.

Screenshots: games/rooms/tests/golden-48k.png and golden-128k.png (the
attract mode at 6,000 frames); every run writes `rooms-*.png` (the
clock room, the garden, the pond, the domes; the round trip) and
`rooms-report.txt` to `harness::shots_dir()`.

## Tests

| Target | Tests | What |
|---|---:|---|
| unit.rs `tile_maps_routines` | 21 zx-unit tests | games/kit/tests/tile_maps.toml: every public routine of bankres, map and plat, with `max_cost` (run on Rooms) |
| tile_maps.rs | 10 | rooms against the export (cells, exits per machine, spawns), items that stay taken, `room_show` within 4 frames, `map_at` against the model, tile animation, `pf_step` against the model for 45,312 frames, variable jump and coyote time, reachability on a test map, the `spr2_blit` and K4 cost lines |
| rooms.rs | 3 | the world reachable on both machines, the soak with goldens, the editor round trip |
| zx-assets `map` | 8 | the map text format, checks, exits by grid and by machine, export (main RAM and banks, later kinds refused), auto-tiling, duplicates with flips, `make_map`'s generator |
| zx-pack banks.rs | 8 | bank blocks on every machine, .tap and turbo .tzx, a bad block, empty blocks, errors, the resource table, tapes unchanged without bank blocks |
| kit_contracts.rs | 2 (`tile_maps_*`) | every routine has a contract; the static checker |
| kit_c.rs, kit_basic.rs | +1 program each | bankres, map and plat called from C and from BASIC |
| ferrite `ui::gfx::rooms_tests` | 7 | the map studio: named undo steps, arcs and reachability, budgets, save (asm and bank images), Play from here (games/rooms built as edited), views, a Harness script |
| ferrite-ai maps.rs | 4 | `make_map` with fakes |

Unchanged: the base Kit identity, Glimmerwood's release tapes (showcase.rs),
Swarm's goldens, Gauges' goldens, the `.anim` round trip, compare_refs
41 PASS + 1 INFO.
