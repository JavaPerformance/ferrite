# The Kiln Ledger

48K · bare BASIC. Deliver four shelves of three commissioned pots. Compare each vessel's colour with the little order tile beside it. All three glazes on a shelf and the selected heat must match before you fire. The number on the right is that shelf's firing band.

## Play

Open `anthology/the-kiln-ledger/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P move through twelve pots. Q cycles the glaze. A cycles the kiln heat. Space fires the selected shelf. Hold A and press Space to spend one spare commission and accept that pot's present colour. Three failed firings lose the batch. The final commission has twelve mismatched pieces.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

Change `firingBand` to shift the heat schedule. The displayed order and the firing judge both use this one function. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
