# Ferrite Game Kit user guide

Make Harbour Light, a game in which you steer a ship and signal when it reaches the dock. Start with the supplied C demo. Once you have played your version, follow one frame through the engine and find the corresponding calls in BASIC and Z80 assembly.

## Steer a ship to the harbour light

The exercise starts with a working picture and ends with a small game. A ship moves across a dark sea towards a yellow beacon. Press Fire alongside it and the beacon turns green. The example uses one sprite, one background cell and one short sound. You can see which part of the Kit owns each change.

Copy the supplied `games/kit` directory to a writable location. Keep the assembly modules and the three demo folders together. Make a second copy of `demo-c` **inside that same Kit directory** and name it `harbour`. Open `harbour/ferrite-game.toml` in the Studio. Choose **Build & Run** before editing. The demo has bouncing balls and a ship controlled by O, P, Q and A. Both machines show five bouncing balls and the ship. Space plays an effect.

The demo's manifest sets `[kit] path = ".."`. That is why the parent directory matters. Keep `data.asm`, `mirror.asm` and `gen/` in the copy. They already contain a usable ship, font and sound tables. The assembler exposes `gfx_ship` through `asm.h`. The exercise can concentrate on gameplay without asking you to draw or encode a sprite first.

## Replace the demo's game rules

In the copied manifest change the top-level `name` to `"harbour"` and the `title` to `"Harbour Light"`. Keep the existing source list and Kit settings. Replace the whole of `harbour/main.c` with the following program.

```c
#include "kit.h"
#include "asm.h"

static const kit_sfx_step bell[] = {
    {6, 54, -2, 12 * KIT_SFX_VOL},
    {KIT_SFX_END}
};

int main(void)
{
    uint8_t lit = 0;
    kit_setup();
    for (uint8_t row = 0; row < 24; ++row) {
        for (uint8_t col = 0; col < 32; ++col) {
            kit_bg_map[row][col] = 32;
            kit_bg_attr[row][col] = KIT_INK_WHITE;
        }
    }
    kit_bg_attr[12][28] = KIT_PAPER_YELLOW;
    kit_bg_draw_rows(0, 24);
    kit_print_str("HARBOUR LIGHT   O/P   SPACE", 0, 0,
                  KIT_BRIGHT | KIT_INK_WHITE);
    kit_start();
    kit_sprite *ship = kit_spr_set(0, 32, 96, gfx_ship,
                                   KIT_SPR_OWN_INK, KIT_INK_CYAN);

    for (;;) {
        kit_frame_begin();
        uint8_t keys = kit_frame_end();
        if ((keys & KIT_IN_LEFT) && ship->x >= 2)
            ship->x -= 2;
        if ((keys & KIT_IN_RIGHT) && ship->x < 238)
            ship->x += 2;
        if (!lit && ship->x >= 216 && (kit_in_new & KIT_IN_FIRE)) {
            lit = 1;
            kit_bg_set_attr(KIT_PAPER_GREEN, 28, 12);
            kit_sfx_play(bell, 1);
        }
    }
}
```

Choose **Build & Run** again, or run `zxc build harbour` from the copied Kit directory and open `harbour/build/harbour.tap`. Click the Spectrum picture. Hold P until the ship reaches the yellow light. Press and release Space, then hold O to sail away and uncover the cell. It should be green. Pressing Space near the start leaves it yellow. The colour provides a way to check success with the speakers off.

The listing uses two coordinate systems. The ship's `x` and `y` are **pixels**. The beacon is at **cell** column 28, row 12, which starts at pixel (224,96). The threshold of 216 is a **game rule**, allowing the front of the ship to reach the light before its left edge passes it. Change the threshold to 224 and play the approach again to feel the difference.

## Follow a frame from input to screen

`kit_setup()` initializes the modules in this particular build. The nested loops fill the persistent background maps. `kit_bg_draw_rows` draws them once, then the title is printed outside the ship's lane. `kit_start()` prepares the screens for gameplay. The 128K can now alternate two complete pictures that began alike.

1. `kit_frame_begin()` waits for the frame boundary, selects the display and draw screens as appropriate, applies queued changes and renders the sprite state recorded so far.
2. `kit_frame_end()` finishes drawing and returns the current input bits. A bit in `keys` stays set while the control is held. `kit_in_new` is set on a new press.
3. The game updates the slot's x coordinate, queues a new background colour if the beacon was reached, and requests a sound. The following render sees those changes.

Holding Space **before** reaching the beacon does not produce a new press at the beacon. Release and press it again. That distinction is usually what you want for firing a shot or starting a menu. Holding P, on the other hand, should move the ship on every update.

Change the beacon through `kit_bg_set_attr` during play. Direct table writes were appropriate while constructing the first picture, before it was drawn. During play the setter also queues the cell for redraw. With two screens a queued change reaches both, including the region that a moving sprite uncovers later.

## Find the same operations in BASIC and assembly

Open the sibling `demo-bas` project. Its `#include "kit.bas"` and `#include "asm.bas"` describe the same engine and graphics as the C demo. Find `moveShip`. It takes a `kit_sprite` record by reference, increments `s.x` when a direction is held and checks `kit_in_new` for Fire. Change the ship's initial x coordinate in its call to `kit_spr_set` from 120 to 72. Rebuild. The title and scenery should stay put while the ship starts six character cells further left.

For the assembly edition open `demo/main.asm`. Find `call spr_set` and follow the loads immediately above the call. The slot number enters in A, position in B and C, the frame-table address in HL, and the colour masks in D and E. The Kit reference uses those machine registers. In a generated C or BASIC declaration the compiler takes care of loading them. Seeing the same operation in all three languages is a good way to decide where a small hand-written routine would help.

## Replace the ship without losing its background

Start by editing a copy of a sprite. In Graphics use **Use in game…** to give an editable asset a game label, then build. Inspect the generated declarations, assembly and the byte count in **Project → Game assets**. A label can point to raw pixels, animation data or a table of pre-shifted frames. The fixed 16×16 renderer’s `spr_set` expects the frame-table layout described in the reference. The demo's `gfx_ship` and the source in `gen/sprites.asm` show a known working example. Check the exported layout before substituting a different label.

The sprite mask decides which old **pixels** survive. The colour masks decide what happens to the **whole cell's attribute**. A colourful rectangle around a ship usually calls for checking the attribute masks. A black trail left by its silhouette calls for checking the pixel mask and the background map that supplies the restore data. Copy the original frame pointer back temporarily. If the trail disappears, you have narrowed the fault to the replacement asset.

For a sprite that animates or crosses the screen edge, add `sprite_frames` to the modules in `[kit]`. This includes `sprites`. Edit the frames and their hotspots in Graphics, then use `spr_image` for one frame or `anim_play` for a sequence. The Swarm project shows this workflow.

## Choose a model and measure a workload

On an original 48K the ULA reads the same display RAM the game is drawing into. It can fetch one scan line before an erase and the next before its replacement. A frame can finish within its time budget and still show a split sprite. On a 128K the Kit can draw to the hidden screen and flip at a frame boundary. Anything needed while bank 7 is paged at the top of RAM must still be visible to the CPU then.

Measure the game while it is idle, while the player steers continuously, and while the largest group of sprites overlaps. Record the machine, sprite count and background changes beside the result. Observe visible splits and the change in `kit_overruns` separately. Compare the same input sequence after changing a renderer or adding sounds. A good result for this one-ship harbour says very little about six moving sprites grouped on the same rows.

## Grow the game one feature at a time

Give the harbour a second beacon. Keep one bit of game state per beacon. Compute its cell and pixel positions on paper, then change only the cells whose state has changed. Add a second sound with a higher priority and try triggering it while the first plays. A ship that moves correctly but never triggers the new beacon usually points to a coordinate or input-edge error.

For larger examples, `games/rooms` uses rooms and platform physics, `games/loworbit` uses scrolling and a camera, and `games/tideway` builds a road scene. Read each manifest first. It tells you which modules, additional assembly and data give that game its capabilities. The working demo remains a useful place to try a new call in isolation.
