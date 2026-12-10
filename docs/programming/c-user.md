# Ferrite C user guide

Build Beacon Watch, a small program you steer with O and P. You will light a square, test movement at both edges, then connect the keyboard and inspect a move in the debugger. Start with an empty folder and the zxc compiler supplied with Ferrite.

## Make a beacon light up

Imagine a boat following a row of harbour lights. Each light occupies one Spectrum character cell. We will turn on a light, teach it to move, then drive it from the keyboard. The first two programs finish by themselves, so you can check your compiler and game rules before you touch a key.

On your computer, make a writable folder called `beacon`. In a desktop package, `zxc` sits alongside the Ferrite executable. In a terminal, put its directory on your command path or invoke it by its full path. The commands below assume the terminal is in `beacon`. The program you compile runs on the emulated Z80.

Save the following program as `main.c`.

```c
#include <stdio.h>
#include <zx.h>

int main(void)
{
    zx_border(1);
    puts("BEACON WATCH");
    ZX_ATTR(5, 10) = 6 << 3;
    return 5;
}
```

Run `zxc run main.c` and look for `result 5` in the terminal. To see the picture, run `zxc main.c` and open `main.tap` in Ferrite. Look for the words `BEACON WATCH`, a blue border and a yellow square. The C program prints to the Spectrum screen.

`ZX_ATTR(5, 10)` selects the sixth column of the eleventh row. Both coordinates start at zero. Six is yellow. Shifting it three bits to the left puts it in the paper field, so the whole blank cell lights up. Try swapping the two coordinates. If you see a square in the expected place after the swap, you understand the screen address well enough to move it.

## Put the program in the Studio

Create `ferrite-game.toml` beside `main.c` with these contents. Open this manifest in the Project tab and choose **Build & Run**.

```toml
name = "beacon"
title = "Beacon Watch"
model = "48k"
source = "main.c"
formats = ["tap"]

[compile]
opt = "debug"
```

The equivalent terminal command is `zxc build .`. Look in `build/` for `beacon.tap` and `beacon.fdbg`. The first file loads the game. The second maps addresses to source lines and variable names in this build. If a breakpoint slides to an unexpected line after an edit, rebuild and use the new pair together. A loose-file build writes beside the source unless you supply `-o`. A project build uses the output name from the manifest.

## Test the movement before reading the keyboard

Replace `main.c` with this version. The boat starts at the left edge. The four moves deliberately hit both edges of the screen.

```c
#include <stdint.h>
#include <stdio.h>
#include <zx.h>

static uint8_t move_light(uint8_t col, int8_t delta)
{
    int next = (int)col + delta;
    if (next < 0) return 0;
    if (next > 31) return 31;
    return (uint8_t)next;
}

int main(void)
{
    static const int8_t moves[] = {-1, 1, 31, 1};
    uint8_t col = 0;
    for (unsigned i = 0; i < sizeof moves; ++i) {
        ZX_ATTR(col, 10) = 0;
        col = move_light(col, moves[i]);
        ZX_ATTR(col, 10) = 6 << 3;
        printf("%u ", (unsigned)col);
    }
    return col;
}
```

`zxc run main.c` should report a result of 31. Build and run the tape in the Studio to see `0 1 31 31` on the Spectrum. Walk the first iteration by hand. The candidate column is −1. Keeping it in a signed `int` lets the first test catch it. If you store it in a `uint8_t` too early, it becomes 255 and the right-edge test sends the boat to the wrong end. The cast belongs **after** the two boundary tests. This error often first appears as an object jumping across a playfield.

Change the third move from 31 to 2. Predict the sequence, run it, and then restore 31. This is a useful way to test a game rule that will eventually be driven by a joystick.

## Give the player the controls

Keep the includes and `move_light` above. Replace **only** `main` with the following. Run it using **Build & Run**. Click the Spectrum picture to give it the keyboard. Hold O to move left, P to move right, or Space to finish.

```c
int main(void)
{
    uint8_t col = 15;
    ZX_ATTR(col, 10) = 6 << 3;
    for (;;) {
        zx_halt();
        unsigned keys = zx_keys(0xdffe);
        int8_t delta = 0;
        if (!(keys & 2)) --delta;   /* O */
        if (!(keys & 1)) ++delta;   /* P */
        if (!(zx_keys(0x7ffe) & 1)) break;
        ZX_ATTR(col, 10) = 0;
        col = move_light(col, delta);
        ZX_ATTR(col, 10) = 6 << 3;
    }
    return col;
}
```

An idle key reads as one. A pressed key reads as zero. Testing both keys makes simultaneous O and P cancel. The normal ROM environment has interrupts enabled, so `zx_halt()` waits for the next interrupt and a held key advances the boat one cell per wake-up. Keep this example in its ordinary ROM-startup project. A program that disables interrupts needs to re-enable them before waiting this way.

The old cell is cleared to black. That works on this plain sea. If you paint islands behind the boat, store their original attributes somewhere and restore those attributes when the boat leaves. The Kit guide builds on exactly this problem.

## Find a wrong move in the debugger

Use the finite four-move version and a debug build. Put a breakpoint on `if (next < 0)` in the Editor before running. At the first stop inspect `col`, `delta` and `next`. They should read 0, −1 and −1. Step through the return and inspect `col` in the caller. The second call should enter with the same column and a positive delta. If the debugger never reaches the line, check which project is active and whether you launched with its debug information.

Once the moves are right, compare `zxc run main.c` and `zxc run --release main.c`. Check the sequence and result first. The final T-state total is the cost of the whole test, including printing. To study movement alone, remove the `printf` from **both** versions and keep the return value observable. `zxc main.c --release --emit lst -o beacon-speed` writes a listing to inspect beside the source. A wider temporary can fix a boundary error even when a byte is the right choice for long-lived state.

## Give a second file a clear job

As the game grows, move `move_light` into `movement.c`, remove `static` and give it a matching prototype in `movement.h`. Include `<stdint.h>` there so a caller can use the header by itself. Include the header from both C files and add `sources = ["movement.c"]` at the **top level** of the manifest, before `[compile]`. A header declares the function. The extra source file supplies the body that goes on the tape. Rebuild and repeat the four-move check.

The same split works with a BASIC or assembly helper when its parameter and result types agree. For an assembly helper, expose its register contract through the project's generated `asm.h`. For a game that uses tiles, input remapping and masked sprites, start from `games/kit/demo-c` and keep its neighbouring Kit directory when making a copy. The Game Kit user guide walks through that project.

## When the result surprises you

| Symptom | First thing to inspect |
| --- | --- |
| The command says it cannot find a header | Check its spelling and the project you built. `zx.h` is supplied by the compiler. `kit.h` is generated when building a Kit project. |
| The test returns 5, but the terminal shows no square | Open the tape in the emulator. The yellow square is paper colour in attribute memory. |
| The light moves by itself or ignores both keys | Check keyboard focus, the selected half-row and the active-low test. Test the four fixed moves again to separate input from movement. |
| The game runs but the debugger cannot show a local | Rebuild with `opt = "debug"` and load its matching FDBG. An optimized build can keep or discard a value between source lines. |
| A screen write breaks another object | Check the units. Character columns run from 0 to 31. A bitmap x coordinate can run to 255. Both fit a byte. |
