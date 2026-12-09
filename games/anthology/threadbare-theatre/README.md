# Threadbare Theatre

48K · BASIC with the Game Kit. Stage a three-act shadow play. The upper pair of puppets is the prompter's silhouette. Make the lower pair match. Every string controls a left joint and the mirrored joint of its partner, which turns the opposite way.

## Play

Open `anthology/threadbare-theatre/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P select one of the four paired strings. Q pulls and A slackens it by a quarter-turn. The numbers beneath the left puppet let you read a pose precisely. Press Space to present it. Three wrong presentations close the curtain.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

Change `wanted(j)=(j+stage) MOD 4` so one act calls for two raised pairs. The other puppet will mirror the altered pattern. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
