# Cinder Convoy

A top-down battlecar game for the ZX Spectrum 48K and 128K, inspired by the player-controlled scrolling and colour-dependent pickups in Hewson's 1988 *Marauder*. This playable prototype has one original sector, the Ash Canal. Get your freight rover through three checkpoint guns to reach the lift.

## Play in Ferrite

Open this folder's `ferrite-game.toml` in Studio and choose **Build & Run**. Click the Spectrum picture to give it the keyboard, then press **M** to deploy. The built `build/cinder.tap` also runs as an ordinary Spectrum tape.

| Control | Action |
|---|---|
| **Q** | Drive forward. The rover moves 16 pixels up from its starting position before the road begins to scroll. |
| **A** | Fall back within the screen. The route holds its position. |
| **O / P** | Steer left / right. You can stop advancing to line up a shot. |
| **M** | Fire the forward laser. Hold for repeated shots. |
| **Space** | Discharge one EMP. It clears the sentry and hostile bolt and damages the active checkpoint gun. Release before using another charge. |
| **Kempston joystick** | Move with the stick and fire with the button. Space still operates the EMP. |
| **M or joystick fire** | Deploy again after delivery or loss of the rover. |

Each checkpoint lowers a gate across the road. Aim at the **magenta gun** and fire until the arm retracts. The HUD shows your four hull points, remaining EMP charges, road progress and open gates. You start with two charges. A moving sentry and the gun's tracking bolt threaten the rover even while you hold position.

The **shield-shaped relay** cycles through three colours. Its effect depends on the colour when the laser lands.

| Colour | Effect |
|---|---|
| Amber | Adds an EMP, up to three. |
| Cyan | Repairs one hull point, up to four, and briefly shields the rover. |
| Red | Jams the laser temporarily. Steering and the EMP still work. |

Each gun is worth 100 points, a sentry destroyed by laser fire is worth 20, and an amber or cyan relay is worth 30. A delivery adds 40 points per surviving hull point. The results screen keeps the best score until the tape is reloaded.

## Measured run

Ferrite replayed the same winning drive on its stock-clock 48K and 128K models. On both, all 390 intervals between the first and last of 391 gameplay updates were exactly two emulated video frames, about 25 updates per second. The run included moving, scrolling, firing, using an EMP, opening all three gates and making delivery with one hull point and a score of 380. The measurement excludes loading, deployment and the results screen.

## Build and test

With the Ferrite executables on your path, run these commands from the directory containing `games`.

```sh
zxc build games/cinder-convoy
ferrite --no-audio --test-project games/cinder-convoy
python3 games/cinder-convoy/playthrough.py
```

The Python replay uses the matching `build/cinder.fdbg` to observe game state. It drives a fresh emulator through delivery and restart on both models, then checks steering without scrolling, each relay colour and defeat. It prints the tape's SHA-256 and frame counts. Use `--model 48k` to check one machine or `--mcp /path/to/ferrite-mcp` to specify the executable.

`main.c` implements the controls, encounters, damage, pickups, win and restart. The Z80 sources implement the scrolling road, reversible sprites, checkpoint arms, display and input routines. The manifest also references the shared 48K character and beeper routines in `games/anthology/bare48`. Keep that relative path when copying the source. The TAP is self-contained.
