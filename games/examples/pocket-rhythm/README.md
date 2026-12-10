# Pocket Rhythm

Press **Space** to start the eight-step loop. The green pointer follows the beat. **Q** selects the kick row, **A** selects the tick row, and **1–8** switch individual hits on or off. You can edit a pattern while it plays. Try selecting the tick row and tapping **1** to put both voices on the downbeat. **O** slows the loop, **P** speeds it up, and **Space** stops it. Starting again plays from step one.

Open [the project](ferrite-game.toml) and choose **Build & Run**. In [main.bas](main.bas), `beats` holds one number per column. Use 0 for a rest, 1 for a kick, 2 for a tick and 3 for both. For a backbeat, try `{1, 0, 2, 0, 1, 0, 2, 0}` and build again. The two `BEEP` statements set the length and pitch of each sound. A stock 48K has one speaker, so a combined hit plays the kick followed by the tick.

From the directory containing `games`, run `zxc build games/examples/pocket-rhythm`. The finished tape is `build/pocketbeat.tap` inside the project.
