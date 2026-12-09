# Pinwheel Foundry

Float a hot casting into the centre of the mould, then release two counter-rotating dies at the right moment.

**48K Spectrum · Bare assembly.** Load `build/pinwheel.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

O and P select the next air jet around the ring. Q blows the casting one cell away from that nozzle. The green cross marks the centre. SPACE closes the dies. Both illuminated teeth must occupy the same or adjacent positions on their rings, and the casting must cover the cross. Deliver three good castings before three bad releases.

Choose the left-hand jet to slide right and the lower jet to slide up. Park on the cross, then watch the two marker teeth come together.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/pinwheel-foundry` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. In `game.asm`, change the initial inner tooth from six to a different value from zero to fifteen. Compare the first release window.
