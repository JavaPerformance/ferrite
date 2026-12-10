# Ferrite games and demos

To play or edit a project, open its `ferrite-game.toml` in Studio and choose **Build & Run**. Click the Spectrum screen to use the keyboard. Studio's **Controls** panel lists the keys. On the command line, `zxc build games/dodge` builds the same project from the repository root.

## Where to start

| Interest | Open this project |
|---|---|
| A first afternoon with C or BASIC | [Lantern Signals and Pocket Rhythm](examples/README.md), two short 48K projects with an edit to try |
| A complete game to learn from | [The twenty-game anthology](anthology/README.md), indexed by language, machine and rules |
| A scrolling 48K action game | [Cinder Convoy](cinder-convoy/README.md) |
| The same game in assembly and C | [Glimmerwood in assembly](showcase/README.md) for 48K and 128K, or [Glimmerwood in C](glimmerwood2/README.md) for 128K |
| The same sprite demo in three languages | [Assembly](kit/demo/main.asm), [C](kit/demo-c/main.c), [compiled BASIC](kit/demo-bas/main.bas), with shared [Game Kit documentation](kit/README.md) |
| Platform physics, scrolling or isometric rooms | [Rooms](rooms/README.md), [Low Orbit](loworbit/README.md) and [Cogwhistle](cogwhistle/README.md) |
| Enemies and collision | [Swarm](swarm/README.md) and [Dodge in BASIC](dodge/main.bas) |
| A racer or a 3D cockpit | [Tideway](tideway/README.md), [Saltglass](saltglass/README.md), [Skerry Post in C](skerry/main.c) or [BASIC](skerry-bas/main.bas) |
| Instruments, wireframes and hardware effects | [Gauges](gauges/main.asm), [Vector](vector/main.asm), the [Tricks Gallery](tricks/main.asm) and the [hardware test](hwtest/README.md) |

The standalone games ZIP contains the anthology, Cinder Convoy and the two short demos. The other projects above are available in the source checkout. Keep sibling folders together when copying projects.

## Rebuilding project assets

Rooms, Low Orbit, the C edition of Glimmerwood and Tricks Gallery include generated Spectrum data so a fresh checkout can build directly in Studio. To refresh those files after editing their generators or source artwork, run `cargo run -p ferrite-games --example export_game_assets -- rooms` from the repository root. Substitute `loworbit`, `glimmerwood2` or `tricks` for the other projects.
