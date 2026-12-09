# An Acre of Glass

48K · bare BASIC. Bring all eighty flower beds into bloom under ten panes. The roof filters the light on a whole column. The small square below each pane shows the required base colour. The flower shapes show which beds already match. Rotating the frame changes the sun angle for every column at once.

## Play

Open `anthology/an-acre-of-glass/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P select a pane, Q cycles its filter and A turns the whole frame. Space submits the planting. A mixed planting costs one of three attempts. Later rounds start with extra panes out of sequence.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

Change one damaged column in `setupRound` and keep the same sun setting. Watch which eight flower beds need correcting. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
