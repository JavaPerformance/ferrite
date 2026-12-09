# The Carbon Exchange

Run a night shift on a carbon-copy press. Register three proofs in each of three editions before three spoiled cuts end the shift.

**48K Spectrum · Bare assembly.** Load `build/carbon.tap` on the named machine. SPACE starts play or retries an ending. R returns to the title. The display tracks stage, lives and score.

## Playing

O and P select one of the four conveyor strips. One dot belongs to the upper plate, two dots to the lower. SPACE cuts when the selected sheet is within two columns of its plate. A cut consumes the ticket and feeds a fresh one from the far end. Q puts the current strip through a drying delay. A stops both plates once per edition while the strips keep travelling. The red crossed ticket spoils a proof from edition two. Alternate strips feed backwards in edition three.

Try the second strip first. Its sheet and plate approach each other. If two marks always stay the same distance apart, delay that strip or brake the plates. The scissors mark the selected track. A droplet marks a drying sheet and finished proofs sit on the upper frame.

## Rebuild and explore

Open `ferrite-game.toml` in Ferrite and choose **Build & Run**. With the command-line tools, run `zxc build games/anthology/the-carbon-exchange` from the directory containing `games`. Both tape formats appear under `build/`. Keep the collection together so relative includes continue to work.

`main.asm` selects the clock, memory layout and included modules. `game.asm` holds this title’s rules and `art.asm` holds the original eight-pixel patterns, scenery, attributes and on-screen instructions. The shared [assembly runtime](../asm-common/runtime.asm) applies controller input, shows titles and endings, and writes changed cells. In `game.asm`, change the 24 feed steps loaded into `dry_ticks`; build again and compare the ticket and plate when the droplet disappears.

In **Project → Tests**, run both cases in `tests/double-cut.toml`. One sets the sheet exactly on its plate, the other gives that sheet the counterfeit mark. Debug either case to see which write changes the proof count or remaining lives.
