# Relay at Red Tarn

Run both legs of an orienteering relay. Scout six flagged sites and then find each signal in reverse order and from its original bearing.

**128K Spectrum · Assembly with Kit input and interrupt timing.** Load `build/redtarn.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

O and P walk west and east. Q and A walk north and south. Walk onto the flashing marker and press SPACE to plant your signal. Your last step fixes the approach direction. After the sixth marker the next runner starts back at the tent. Follow the previous runner's recorded ghost, reach the markers in reverse order, and approach each from the same direction before pressing SPACE.

Try planting the first flag after a final eastward step. On the return journey approach that flag from the west again. Three different six-stake courses await; an incorrect bearing or an expired timer costs a life.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/relay-at-red-tarn` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. The three sequences in `courses` inside `game.asm` give each course its character. The first leg records up to 2,048 two-byte positions in bank 0 at `$C000`.
