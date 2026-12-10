# Programming a Spectrum game with Ferrite

## Build a game you can steer

In the Project tab, choose New and a Game Kit template. Pick C if you want to work through the example below. BASIC and assembler have versions of the same game. Create the project in a folder you own. Choose Build & Run. On the 48K, look for five bouncing balls and a ship. Click the Spectrum picture, then use O and P for left and right, Q and A for up and down, and Space for a sound.

Choose Edit source. In the C template, find the call that places the ship at `120, 100`. Change the first coordinate to 72, save, and choose Build & Run again. The ship should start 48 pixels further left. This edit checks the path from source to compiler, tape loader and screen. If the original position persists, check the active project name and the build output for an error before adjusting the code.

The command-line equivalent is `zxc build path/to/project`. Its output goes under the project's `build` folder. Open the TAP in Ferrite to test the standard loader. The TZX can contain a turbo loader. Keep the FDBG beside the build when you want source locations in the debugger.

## Follow one frame

In the demo, `kit_setup()` initialises the engine. The game fills the background map and attributes, draws them, writes its title and calls `kit_start()`. Only then does it enter the gameplay loop. This keeps the one-time scene drawing out of the frame budget.

```c
for (;;) {
    kit_frame_begin();
    uint8_t keys = kit_frame_end();
    move_balls();
    move_ship(keys);
    ticks++;
}
```

Here `move_balls`, `move_ship` and `ticks` belong to the game. The two frame calls belong to the Kit. The sprite coordinates you change after reading input feed the next draw. Hold a direction to move on successive frames. Use the newly pressed bits in `kit_in_new` for a one-shot action such as starting a sound.

To add friction or a collision, first change one ball. Stop on its position update, inspect the candidate coordinate, step across the boundary check and inspect the new direction. A negative velocity added to an unsigned coordinate can wrap to a large value. The demo checks the candidate before it stores the position.

## Read the machine's memory map

The 48K Spectrum displays a 256 by 192 bitmap. Its 6,144 pixel bytes begin at $4000. The following 768 bytes at $5800 describe colour in 32 columns and 24 rows of 8 by 8 pixels. A sprite crossing a cell boundary can change the colour of neighbouring background pixels. Set ink and paper deliberately when drawing over text or another sprite.

The bitmap's scan lines are interleaved in memory. Use the Kit's drawing routines unless you need direct addressing. A single-screen game can finish its frame on time and still show half an old sprite if the display reads the rows during a redraw. A 128K game can draw to the hidden screen and flip at the frame boundary.

Open Memory budget after building. Locate code, generated graphics, game variables and stack on the same map. The address of one project's sprite table can be occupied by something else in another project. Include the generated `kit.h` or `kit.bas` to use the locations selected for your build.

## Trace a wrong pixel back to its writer

Turn on Rewind in the Machine menu before reproducing the fault. Pause the Spectrum while the bad pixel is visible, then right-click it. Choose **Who drew this pixel?** to look up the bitmap byte, or **Who coloured this cell?** to look up the attribute shared by its 8 × 8 cell. A sprite routine might own the first and a background routine the second.

The Time travel view shows the recorded writer, old and new byte values and, when debug information covers the instruction, its source line. Click the source link to open the project file. **Go** stops the machine just after the write. A result at the beginning of the recording means the value was already present there. On the 128K the search uses the display bank selected at the paused position. The same CPU address may refer to another bank by the time you pause. This tool answers questions about standard screen RAM. Changes made during a raster line can require a display-fetch trace to explain the final picture.

## Debug a failed routine test

Open **Project → Tests**, run the tests and expand the failed result. Click **Debug this test**. The Spectrum stops before the routine's first instruction with the build, model, file setup, registers, memory and stack arguments captured by that test run. The Source tab keeps the original expected and actual values beside the code. Step over an instruction or use **Step out** for a returning routine, then inspect the registers and memory. A parse or setup error needs correcting before a routine can be debugged.

For example, given an assembly test that sets B to 7, reads a byte containing 9 and expects the routine to return 99 in A, step through the load and add. The resulting A is 16. This tells you precisely which assumption to check in the test or routine. After editing the code, run the tests again to capture the new build.

## Add art and music

Open Graphics Studio from Tools. In an animation asset, select the named frame you want, change a pixel with the drawing tool and save. For an asset with a configured assembler export, saving also rewrites the project's generated graphics. Verify the edited frame in the exported data or in a running build. Edit the source asset for your next change so the next export includes it. A masked sprite needs a transparent background, while an opaque screen tile may legitimately use every pixel.

Open Music Studio and select Tracker. Click a channel's note cell, then click a pitch in the picker. Pick a second cell on a later row to make a phrase. Use Pattern to hear that pattern or Song to include the position list. Save with the PT3 button. Open the file again and check both pitches and their channels. Samples and ornaments shape an AY voice. The beeper has a different sound source and must be auditioned separately on a 48K target. Back to Studio returns to the project.

To score a whole game, open **Cues → Create bank from this song**. Give the first cue a title, then type a new cue name and click **Add cue**. Each cue has its own patterns and order list. Samples and ornaments use the same numbered slots across the bank. Use the **Cue** selector above Tracker or Piano roll to switch, or click **Audition** beside a name. **Save bank…** saves every cue, including unused patterns and instruments, to one `.fcues` file. **Open…** reopens it. **Cue .pt3…** exports just the selection.

**Export cue bank .asm…** writes one Z80 player and the PT3 modules. Include it at the address your program chooses. Load HL with the displayed game label (for example `cue_game_over`) and call `pt3_init` to select that tune. Call `pt3_play` once per interrupt and `pt3_mute` to silence it. Renaming the cue keeps its game label. Each exported PT3 carries its instruments, so measure the assembled bank before choosing a memory layout.

## Combine C, BASIC and assembler

A project manifest names a main source and can add assembler sources. In a Kit project its module list selects the interfaces generated for the compiler. Look in `build/include/kit.h` or `build/include/kit.bas` after a build for the exact names and argument types. Use the generated declarations when calling assembler. The contracts specify registers, results, clobbers and sometimes a stack or timing bound.

A small example is `kit_spr_set(slot, x, y, frame, and_mask, or_mask)`. The slot gives this sprite a persistent identity. Coordinates are pixel positions. The frame is a pointer to the Kit's graphic data. The two masks control which attribute bits survive and which are set. In the C demo, the ball keeps the background paper and supplies its own ink. Change the ink mask in one call and move that ball across two differently coloured tiles to see the result.

Build for debugging when following local variables. Rebuild with the release profile before timing. Optimisation can keep a value in a register for only part of its lifetime. Use the assembler listing and the measured T-states if a line of C or BASIC costs more than expected.

## Measure a repeatable scene

Choose a machine and a starting state, then repeat the same input. Record sprite count, background work, how long the run lasted and what was measured. For the Kit demonstration, the release test runs 1,500 idle frames and 1,500 steered frames separately in each language. It checks what the display fetched and whether every frame ran. The six-sprite scene is retained as a positive control for the detector.

On the 48K the nominal frame budget is 69,888 T-states. A routine returning before that limit covers only part of the evidence. Check interrupts, memory contention, display reads and the next call to frame synchronisation. The Performance and Memory budget views answer different questions. An improvement in one can cost space in the other.

## Prepare the tape

Build from a saved project, reset the target machine and load the TAP or TZX you intend to distribute. Confirm the title, input and sound on each advertised model. Test a 48K game's beeper and a 128K game's AY path separately. The Project tab can export a tape as WAV for a real Spectrum's EAR input. The hardware test in Help provides CODE and HW lines to record with the machine model and test conditions.

For a playable web release, select the playable output when releasing the game. The generated folder contains its own emulator and tape. Test the folder from a local HTTP server before distribution. You can keep every build, test and release file on your own machine.

## Reference chapters

The full guide includes the assembler syntax, compiler and runtime, tape packaging, Game Kit, graphics, music, debugger, memory budget and unit-test formats. The last section collects the public assembler calling contracts by Kit module. The symbols, costs and register sets there come from the sources used to build the demos.


## Language and Kit guides

| Subject | User guide | Reference |
| --- | --- | --- |
| C | [Beacon Watch](programming/c-user.md) | [Ferrite C](programming/c-reference.md) |
| BASIC | [Harbour tide gauge](programming/basic-user.md) | [Ferrite BASIC](programming/basic-reference.md) |
| Game Kit | [Harbour Light](programming/kit-user.md) | [Ferrite Game Kit](programming/kit-reference.md) |

In a desktop installation the `Programming-Guides` folder holds a printable book for each subject. The Game Kit book includes the assembly register contracts by module.
