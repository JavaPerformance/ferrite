# Lantern Signals

Three harbour lights call a boat home. Press **Space** when you're ready to watch. Remember the order in which the lights turn yellow. During **YOUR TURN**, tap **O/P** to sail left or right and **Space** to answer with that station. The boat starts at WEST. The first call is WEST, EAST, MID. A miss shows the call again, and **R** repeats it on demand. Echo the five-light call to get home.

## Change the lantern

Open [the project](ferrite-game.toml) and choose **Build & Run**. From the project Files tree open [harbour.zxa](gfx/harbour.zxa) in Graphics Studio. Select the first tile in the `pier` set, widen the cap of the lantern by one pixel, save and build again. All three lanterns use that tile. The boat and water are the next two tiles in the set.

The manifest registers the artwork as `harbour`. [main.c](main.c) includes the generated `assets.h` and passes `harbour_pier` to the drawing routine. Each of these monochrome tiles occupies eight bytes. Try changing `call_order` in the same file to give the lights a different sequence of flashes.

From the directory containing `games`, run `zxc build games/examples/lantern-signals`. The finished tape is `build/lanterns.tap` inside the project. The project shares the anthology's [48K drawing and input routines](../../anthology/bare48/io.asm).
