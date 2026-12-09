# Canvas of Knots

Carry two canvas loads across a cliff line. Secure four new hooks to reach the landing and repeat the crossing three times.

**48K Spectrum · Assembly with Kit input and interrupt timing.** Load `build/knots.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

Hold P to swing right or O to swing left. Release to drift back beneath the current hook. SPACE throws to the next hook when the climber is within two columns. The counterweights pull opposite the climber and rise on the taut rope. Later ravines add diving kites: watch the traveller, low sack and, in the final crossing, the hook where you cast.

Start by holding P for a short swing. Aim just left of the next yellow hook, then cast. Waiting beneath the current hook lets a bird pass.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/canvas-of-knots` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. Adjust the five positions in `hook_x` in `game.asm` and matching scenery pegs in `art.asm` to change the reach needed.
