# Wick and Wicker

48K · bare BASIC. Place six lanterns before opening the cottage doors. A square sign means a low shutter. The slashed sign wants the high setting. Turn the lanterns to match, then send eight moths down the street. Each wrong window takes part of the flock. At least six moths must reach the far wick.

## Play

Open `anthology/wick-and-wicker/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P choose a lantern, Space turns it, Q rings the bell to release the moths. Once they fly you may turn only one lantern between bells. The safe shutters alternate and reverse in round two.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

Change the threshold in `IF landed<6` to seven and watch how the same single bad window changes the outcome. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
