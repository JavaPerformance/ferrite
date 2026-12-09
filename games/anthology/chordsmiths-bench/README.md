# Chordsmith's Bench

128K · BASIC with the Game Kit. Repair the eight teeth of a clockwork comb. The upper rail shows the score and the lower rail shows the pitches the mechanism actually plays. Find the first mismatch, adjust its tooth and run the clock. All eight must match before the spring unwinds.

## Play

Open `anthology/chordsmiths-bench/ferrite-game.toml` from the games directory in the Studio Project panel. Choose **Build & Run**. Click the Spectrum display and press Space on the title for the keyboard, or K for Kempston. A joystick uses its stick for directions and fire for the Space action.

O/P select a tooth and sound its intended pitch. Q raises and A lowers the selected pitch. Space plays the comb through three AY voices. Each tuning move and every unsuccessful playback costs spring tension. Later commissions have more bent teeth.

Complete all three rounds to win. On either result screen press Space, or joystick fire, to return to the title and start a new game.

## Make it your own

In `scorePitch`, change the two-step interval to three. Rebuild and compare the score rail and the pitches you hear. The main BASIC source contains `setupRound`, `tickGame` and `drawBoard`. The original title engraving, tiles and captions are in `data.asm`. Keep the sibling `basic-support` folder when copying a project. Kit projects also use the collection's `games/kit` directory.

In **Project → Tests**, use **Run all** for the rule examples in `tests/rules.toml`. The emulator playthroughs in `crates/ferrite-games/tests/anthology_basic.rs` replay the keyboard from a cold tape, lose, win all three rounds and restart with a joystick.
