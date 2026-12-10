# Candle Census

Six visitors walk the cloister after dark. Each leaves a different silhouette in the candle wall. The ledger at the top shows the outline you need next. Find it in one of the six aisles and follow it as it passes the eight lights.

Play begins as soon as the board appears. Move the cyan aisle arrow with **Q/A** and the cyan lamp arrow with **O/P**. Press **Space** when the outline is at your lamp or one lamp away. The digits under the lamps count the visitors at each column. Collect six seals to finish the census. Three wrong identifications close the ledger. **R** restarts, **M** toggles sound.

A bare 48K C project. Open `ferrite-game.toml` and choose **Build & Run**. Keep the adjacent `bare48` folder for the hardware routines. The eight-byte rows of `visitor` in `main.c` draw the ledger and the moving shadows. Change an entry in `rates` to change that walker's pace. **Project → Tests → Run all** checks the identification rule.
