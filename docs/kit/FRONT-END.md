# Front-end modules, save blocks and timing

## The modules

Sizes (assembled on Kit's program): input2 248 bytes, replay 289,
hiscore 213, scene 497, ui 1,070, save 1,147, front 990. That is 4,454
bytes in all. Blocks: `SCN_FADE` (256, page aligned), `SCN_VARS` 16,
`UI_VARS` 32, `FE_VARS` 24, `REC_VARS` 12, `HS_VARS` 2, `HS_TAB`
(`HS_N` x `HS_SIZE`), `IN2_VARS` 4, `SAV_VARS` 64, `SAV_SYS` 294,
`SAV_BUF` 256, `SAV_SEC` 256, and the game's recording buffer.

The demos keep the front end out of the game's way. They put it in
contended RAM after the Kit's blocks (`COLD` = $65C0 up to the game's
code at $7600; the fade table at $7500). `save.asm` and its buffers go
at $C000-$C8FF and the recording at $C900 up to `MIRROR_START`
(4,608 bytes). That is bank 0 on the 128K, which is paged whenever the
front end runs. In Rooms the front end is a 3,327-byte block at $65C0
and save.asm 1,147 bytes at $C400. Rooms' tape now plays 2:39 (1:59
before).

### Scenes and the frame clock

* `scn_run` restarts `fr_`'s clock when a scene starts, so a slow init
  is not a run of overruns.
* Every wait in the framework is a frame wait that is never counted as
  an overrun: `scn_sync` (public) and `ui2_sync`. That covers menus
  waiting for a key, the fade and wipe steps, the pause, and the tape's
  "press a key". Waits through `frame_sync` counted one each time an
  interrupt had passed before the wait; Rooms showed 18 "overruns" that
  were only menu idling.
* `scn_sync` and the front end's status line restart the clock as well.
* A scene's frame and init routines are called through small patched
  leaf routines (`scn2_frame`, `scn2_fn`; `fe2_start`, `fe2_frame`,
  `fe2_pilot`, `fe2_over`). These are `;@ patch` sites, so the static
  checker follows them, and the strip (below) can drop what a game does
  not use.

### Front end (`fe_run`)

* The title page has the game's top (its `title` routine draws rows
  0-8), the menu from row 10 (START GAME, CONTROLS, REDEFINE KEYS,
  HI-SCORES, SAVE SCORES, LOAD SCORES), the control method in use on
  row 20, a status line on row 22 and the ticker on row 23.
* After `FE_IDLE` updates (500) the hi-score page shows for `FE_SHOW`
  (300), then the attract mode starts.
* Every page, and every new game, starts with the screen wiped to black
  (`fe2_page`: `scn_single`, then `scn_wipe`, 8 frames). The game's
  start therefore draws on an empty screen and nothing of the page
  shows through. Without the wipe, Swarm's `colour_hive` recoloured the
  title page for a frame before its `kit_cls`.
* **The attract mode.** It replays the last game played. Until there is
  one, it plays the game's pilot (`FE_PILOT`) and records that game. A
  key ends it.
* **A player's game.**
  * It is recorded from `start(FE_PLAYER)`.
  * Once `over` is set, it goes on for `wait` updates.
  * A score that `hs_check` places goes to `ui_name` (FE_NAME), then
    `hs_insert` and the hi-score page with the entry marked.
* **Saving the scores.**
  * On a disk system (esxDOS, or TR-DOS when the game was booted from
    disk), `fe_run` loads the saved scores at start, and a new hi-score
    is saved at once.
  * On tape, scores are saved and loaded from the menu ("TAPE READY?
    PRESS A KEY").
* The demos' records: Swarm's in cold.asm (`swarm_game`), Rooms' as a C
  initialiser in main.c (`rooms_game`, `kit_fe_game`). Both use the
  typed callbacks (`fn<fe_start_fn>`, `fn<scn_frame_fn>`,
  `fn<fe_pilot_fn>`, `fn<scn_fn>`).
* `sav_init` is `;@ setup 15`: after `kit_init` (10), before
  `kit_mirror` (20).

## Saving: the block and the guard

**The block.**

| Bytes | What |
|---|---|
| 0-1 | "FK" |
| 2 | the game's data version (`SAV_VERSION`) |
| 3-4 | the data's length |
| 5-6 | the sum of the data bytes (16 bits) |
| 7 | 0 |
| 8.. | the data (at most `SAV_MAX`, 248) |

`sav_load` copies nothing unless all four checks match (`SAV_EBAD`).

**The files.**

* Tape: a CODE file with the game's name. Swarm's table makes 63 bytes
  of .tap: a header block and a 38-byte block.
* esxDOS: `NAME.SAV` in the current directory.
* TR-DOS: a one-sector CODE file, made the way TR-DOS's SAVE makes one,
  then written in place.

**The guard.** The ROM's tape routines and TR-DOS need BASIC's system
variables ($5C00-$5D25), IY = $5C3A and IM 1, and they leave by RST 8
through ERR_SP. A Kit game uses that memory (the 128K's `MIRROR_BUF`).

* `sav_init` keeps a copy of the variables.
* Each call:
  * swaps the copy in;
  * points ERR_SP at a recovery address;
  * runs with IM 1;
  * then swaps back and restores IY, I and IM 2, the paging ($7FFD
    through `page_out`), the border, and interrupts on.
* BREAK during a load gives up with carry and A = $0C (report D); the
  machine is as the game had it (tested on tape).
* A TR-DOS "Retry, Abort, Ignore?" is caught before it shows
  (`SAV_EDISK`).
* esxDOS calls keep IM 2.
* The game's interrupt routine does not run during tape and TR-DOS
  calls (0.1-3 s).

Errors: `SAV_EBREAK`, `SAV_EBAD`, `SAV_EBIG`, `SAV_ENONE` (no such
medium), `SAV_ETAPE`, `SAV_ENOTFOUND`, `SAV_EFULL`, `SAV_EDISK`,
`SAV_ESHORT`.

## Determinism

A replay reproduces a game only if the game depends on nothing but the
controls, the elapsed frames and `rand`, and its `start` resets all of
its state. `rec_` restores the seed and `in_now`. While a replay plays,
`in_mode` is `CTRL_KEYS`, because an absent joystick's port can float.
The full loop found these:

1. **Swarm.**
   * `start` now resets `ticks`, `ripple`, `flap` and the autopilot's
     `want_x`.
   * `start(FE_PILOT)` re-seeds `rand` (0x5A3D), so the pilot's game is
     the game the old autoplay played.
   * the animated renderer's `spr2_clear` (`spr_clear`'s end, which Swarm's start
     calls) now resets `pt_seed`, the direction of the next particle
     burst. Before, a game that followed one with bursts sent its own
     bursts in other directions than when it was played. This is two
     instructions in Kit's sprite_frames.asm. The first game after boot is
     unchanged (the byte was 0 then).
2. **Rooms.**
   * A new game clears all of Pip's body. `put_pip` left the sub-pixel
     bytes (x and y fractions), so a replay started 112/256 pixel off in
     x and 204/256 in y.
   * A new game calls `map_init` again, so the tile animations start
     from their first frame.
   * The first game after boot is the same as before. Both changes only
     affect later games.
3. **The comparison** covers all RAM, $4000-$FFFF and the 128K's bank 7.
   It leaves out:
   * the front end's own blocks and the recording;
   * the stack;
   * the clock (`frames`, `overruns`, the `fr_` counters);
   * `in_force` and `in_mode` (the replay's way in);
   * the animated renderer's interrupt stack;
   * `MIRROR_BUF`. The 128K ROM's interrupt routine keeps its variables
     at $5B00-$5BFF while the ROM saves, and they stay there afterwards;
   * Rooms' counters for its tests (`room_changes`, `last_change`) and
     the map module's room-change timing (`room_time`, `room_t0`, taken
     from `frames`).
   * At update 20 only the screens are compared. Swarm's `start` does
     not reset what the game before left in its idle variables (the last
     shot's x, a finished sound effect's pointer, C locals). The game
     writes over them before it reads them, so the screens agree from
     the start and all of RAM from update 80 on.

## Costs

Every routine has a contract, including `;@ internal` helpers.
Routines that run straight through have a `;@ cost` line. The ones
that wait for frames or keys have none: `scn_run`, `scn_sync`,
`scn_pause`, `scn_fade_out`, `scn_wipe`, `ui_redefine`, `ui_name`, the
`sav_` calls and `fe_run`. The base Kit’s `frame_sync` and `wait_frames` have
none either (see "Generator needs").

Measured on the flat Z80 (tests/front_end.rs `Costs`, each checked against
its line):

| Routine | Line | Measured |
|---|---|---:|
| `scn_init` | 20036 | 20,036 |
| `scn_fade` | 21840 + ~22200 per back screen | 21,840 (one screen) |
| `scn2_wipe` (4 columns) | 17553 | 17,553 |
| `hs_init` | 45 + 21 per byte | 675 (30 bytes) |
| `hs_check` | 180..1140 | 180-1,137 |
| `hs_insert` | 120..520 + 21 per byte | 421-949 |
| `rec_start` / `rec_play` | 204 / 207 | 204 / 207 |
| `rec_step` | 255..1075 | 654-972 |
| `ui_menu` | 120..700 + 1785..1795 per item + 516 per char | 15,867 (3 items) |
| `ui_menu_step` | 650..3100 | 658-3,036 |
| `ui_centre` | 7888 + 516 per char | 8,404-23,884 |
| `ui_u16` | 2500..4200 | 2,872-3,808 |
| `ui_box` | 380..440 + 60 per col + 1205..1225 per row + 216 per cell | 10,806 |

**The fade costs more than PLAN §4.12 said.** The plan said about 12 kT
a step; it is 21,840 T a screen (28.4 T an attribute). A table lookup
per attribute is at least 25 T: `ld e,(hl)`, `ld a,(de)`, `ld (hl),a`,
`inc hl`. So 12 kT is not reachable this way; 768 x 15.6 T would need
no lookup at all. On a real machine the attributes are in contended
RAM, which adds more. A fade is a transition between still screens, so
it does not cost a game frame. The double-buffered 128K fades both
screens: about 44 kT a step.

## Frame budgets, before and after

Swarm (tests/swarm.rs, `fr_update`'s wait to the next one, 6,000
frames; the same compiler before and after):

| | before median / 90% / 99% / most | after | over a frame |
|---|---|---|---|
| 48K | 39,528 / 45,808 / 52,431 / 57,668 T | 40,652 / 47,466 / 54,335 / 60,165 T | 0 of 6,000 |
| 128K | 41,748 / 48,419 / 55,114 / 59,995 T | 42,970 / 50,005 / 57,013 / 62,518 T | 0 of 6,000 |

The front end adds about 1.07 kT an update in the attract mode:
* `rec_step` 333;
* `scn_run` 276-288;
* `fe2_attract_frame` 240 (`any_key` 77 of it);
* `scn2_frame` 45, `fe2_over` 33, `fe2_frame` 29, `fe2_pilot` 27.

`read_input` (550) was already the game's. The worst update grows by
about 2.5 kT and keeps 9.7 kT (48K) and 8.4 kT (128K) to spare.

Rooms (tests/rooms.rs soak, which now starts from the title page and
runs the attract mode):

| | before | after |
|---|---|---|
| 48K, 9,600 frames | 9,486 updates, 0 over; 38 room changes, the longest 3 frames | 9,456 updates, 0 over; 24 changes, the longest 3 frames; all 12 rooms entered |
| 128K, 13,200 frames | 12,698 updates, 0 over; 88 changes, the longest 6 frames, one flip each | 12,890 updates, 0 over; 52 changes, the longest 6 frames, one flip each; all 24 rooms entered |

The counts are not like for like.
* The first 6,000 frames now go through the title and hi-score pages
  between attract games. The old soak was one continuous autoplay game.
* The tour of the rooms (a game started in each room) starts its games
  from the front end. Each counts as one change: 12 of the 24 on the
  48K, 24 of the 52 on the 128K.
* What K4 asked for still holds: at most 4 frames for a change on the
  48K, and one flip on the 128K.

## Goldens

* **Swarm's are unchanged.** The soak waits for the attract mode and
  takes the picture at the update where the old autoplay took it (739
  on the 48K, 728 on the 128K). The pilot's game is the old autoplay's,
  so the picture is the same.
* **Rooms' were re-made**
  (`games/rooms/tests/golden-48k.png`, `golden-128k.png`). The old
  picture was 6,000 frames into one continuous autoplay game. The
  attract mode now goes title, hi-scores, game, so that moment no
  longer comes. The new golden is the attract game at update 400: the
  entrance hall, Pip at the left ladder, LIVES 2, 1 spark. It is
  checked on both machines.
* The full loop's screenshots are written to `harness::shots_dir()` as
  `swarm-k5-*.png` and `rooms-k5-*.png`, one per step on each machine:
  title, redefine, controls, play, name, hiscores, saved, attract.
