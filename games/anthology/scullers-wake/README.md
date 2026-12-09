# Sculler's Wake

Row three heats on a narrow river. Each heat has eight gates, two competing shells and a seventy-second clock.

**128K Spectrum · Assembly with Kit input and interrupt timing.** Load `build/sculler.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

Alternate O and P for left and right strokes. Q and A move between three lanes. Thread the closest pair of buoy markers. Three smaller pairs preview the line ahead. Opponents move in opposite directions. Crossing a shell costs a life. Follow just behind the approaching shell for one extra cell of travel per stroke.

The first gate opens in the middle lane. Repeating one oar, or striking both together, stalls the boat. Use this to let a rival pass before committing to a gate.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/scullers-wake` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. Change the later gates in `gate_order` inside `game.asm` or vary the extra distance awarded by the wake.
