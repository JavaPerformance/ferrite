# Cuttings at Noon

48K · BASIC with the Game Kit. Carry three different colours of sap from the left roots to the matching flowers on the right of a twelve-column garden. Follow each colour across the trellis. A gap kills the flow and a bend sends it into the next lane, wrapping at the bottom.

## Play

Open `anthology/cuttings-at-noon/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P choose a column. Q/A choose a sap lane. Space cycles a joint from gap to straight to bend and back to gap. The garden resolves after every graft. Later gardens add wrong bends as well as gaps. The graft counter is your supply for the round.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

Change the second damaged-joint offset in `setupRound` from four to two. Rebuild, follow a bend, and see where its colour now reappears. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
