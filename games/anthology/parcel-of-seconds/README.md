# Parcel of Seconds

48K · bare BASIC. Deliver your white courier's parcel from the southwest corner to the gold depot in the northeast. Three other couriers plan their steps at the same time as yours. A curb blocks a move. Crossing or swapping positions with a rival costs two more seconds and leaves you where you started.

## Play

Open `anthology/parcel-of-seconds/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P walk west/east and Q/A north/south. Space buys a single hold for two seconds. The other three couriers then stand still for your next step. Each successive delivery gives you two fewer seconds. Look ahead before crossing the middle alley.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

In `setupRound`, change the rival starting columns and see which crossings become unsafe on the shortest route. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
