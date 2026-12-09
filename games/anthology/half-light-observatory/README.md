# Half-Light Observatory

Guide two light paths onto the targets and expose three plates of a passing star.

**48K Spectrum · Bare assembly.** Load `build/halflight.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

O and P turn both mirrors together. Q and A trim only the second mirror. Stack each white star below its target cross. Three shutters at the foot of the board show whether the light path is open. SPACE takes an exposure. Three spoiled plates end the session.

Align the upper mirror first. Trim the lower mirror afterwards, then watch for all three shutters to open together.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/half-light-observatory` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. In `game.asm`, change `shutter_bits` together with the exposure acceptance window to design a longer or shorter observing opportunity.
