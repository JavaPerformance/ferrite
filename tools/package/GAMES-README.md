# Ferrite Spectrum Games

[Choose one of the twenty anthology games](games/anthology/README.md) to find its machine, language and controls. Each includes editable source and a playable Spectrum tape. The Bell Below has two editions. Its second edition uses a lift dispatcher written in compiled BASIC.

The compiled BASIC games use Ferrite BASIC, Ferrite’s independent implementation of the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). [Boriel attribution and licences](licenses/boriel/README.md)

The bonus project [Cinder Convoy](games/cinder-convoy/README.md) is a one-sector battlecar game for the 48K and 128K. Its C game loop calls Z80 assembly to scroll the road and draw the vehicles.

The [two 48K demos](games/examples/README.md) are shorter starting points. Play Lantern Signals and redraw its lamps in Graphics Studio, or program an eight-step drum loop in Pocket Rhythm.

## Play a tape

Extract the whole archive. In Ferrite Studio choose **File → Open…**, find the game under `games`, and open the `.tap` in its `build` folder. Choose the machine in the game's README and click the Spectrum picture to use the keyboard.

## Change a game

Extract a second copy in a writable directory. Choose **File → Open project…**, select a game's `ferrite-game.toml`, then choose **Build & Run**. You can step from the running game back into its source with the matching `.fdbg` file beside the tape. Keep the directory tree together so the projects can find their shared Kit, artwork and input routines.

From a terminal with the Ferrite compiler on your path, try `zxc build games/anthology/candle-census`. Open **Project → Tests** to run the project's rule checks. Choose **File → Close project** when you finish.

`TAP-SHA256.txt` lists every supplied tape. The desktop release supplies Ferrite Studio, its compiler and the illustrated manual.

## Licence

Copyright © 2026 Paul Anderson. You can adapt these original games and the included Ferrite Game Kit for your own releases under the [MIT licence](LICENSE). Keep the copyright and permission notice with copies or substantial portions.
