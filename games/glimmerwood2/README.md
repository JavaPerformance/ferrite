# Glimmerwood (C edition)

Play as Pip and touch every lantern in the garden before your glow runs out. The C edition uses the 128K Spectrum. The [assembly edition](../showcase/README.md) also runs on the 48K and describes the gardens, creatures and scoring.

Open [the project](ferrite-game.toml) in Ferrite Studio and choose **Build & Run**. Select **Start Game** on the title menu. Use O/P and Q/A to fly and Space to spend glow on a flare. The default build uses standard Spectrum colours.

From the repository root, run `zxc build games/glimmerwood2` and open `games/glimmerwood2/build/glimmer2.tap` on a 128K. [main.c](main.c) implements the game rules. The assembly files provide the front end, sprites and data. The checked-in `gen` directory contains the default artwork, level tables, music and build settings.
