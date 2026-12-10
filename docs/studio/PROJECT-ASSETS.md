# Use artwork and music in a Ferrite game

Open the game’s `ferrite-game.toml`. A sprite or song becomes part of the game when you give it a **game label**. That label is the name your program uses to find the data in Spectrum memory.

## From the editor to a running game

1. Open **Tools → Music → Tracker** or **Tools → Graphics → Asset editor**. Compose your tune or open the sprite document you want to use.
2. Choose **Use in game…**. Check the project filename and choose a label such as `title_music` or `ship`. Confirm the dialog. For an existing file you can also choose **Project → Game assets → Add asset…**. Selecting a file outside the project offers to copy it into the project.
3. Use the label in your code. Choose **Build & Run**. The **Game assets** list shows the number of uncompressed bytes each asset occupied in the last successful build. Click a label to change its settings. **Remove from build** keeps its source file.
4. For the next edit, click **Save to project** in Tracker or **Save** in Asset editor. Build again. After Build & Run, projects with **Live reload** enabled also watch these sources. Reopen a saved song or sprite from the project’s Files tree.

A PT3 file holds the AY tune. If your game needs a player, choose **Tools → Music → Export → Save player only…** and save it as `music/pt3-player.asm`. This file can serve every registered tune. In an assembly game, include it once, after the game code. These are the calls for a 128K Spectrum:

```asm
        ld hl,title_music
        call pt3_init       ; once, at the start of the tune
; In the game's frame routine:
        call pt3_play       ; once per video frame
```

For an assembly source in the project root the include is `include "music/pt3-player.asm"`. The player uses AF, BC, DE, HL and IX. Stock 48K sound uses the beeper. Likewise, your game chooses when and where to draw a registered sprite.

## Which files should I keep?

| What you have | What the project does with it |
| --- | --- |
| `.zxa` or `.anim` frames, animations, fonts, tiles or screens | Builds the editable document. Frame and animation labels combine the game label and the item name, for example `ship_idle`. |
| Pro Tracker 3 `.pt3` | Embeds the module bytes. MIDI imported into Tracker can be saved as a project PT3. |
| Ferrite cue bank `.fcues` | Compiles an ordered table of 16-bit addresses followed by one PT3 module per cue. A bank named `score` with cue `cue_title` exposes `score_cue_title`. Shared instruments are editable in the bank and included in each compiled module. |
| Standard Spectrum `.scr` | Embeds all 6,912 bytes. For a **tape loading screen**, use the manifest’s separate `screen` setting. |
| Exported `.bin` | Embeds the file byte for byte. The graphics Export tab can register a tile set and its tile map separately. Keep the original artwork and repeat the export after changing it. |

Banked graphics, rooms, paths, rigs, vector, flight and road documents use their dedicated editor exports. For TurboSound compositions, use the two-chip export in Machines. Existing projects using handwritten includes and binary blocks can continue to build that way.

## What goes into the build?

Studio records the paths and labels in the project manifest. A clean checkout needs the manifest, game code and registered source files. Build & Run and the command-line `zxc build DIR` use the same compiler.

```toml
[assets]
ship = "gfx/ship.zxa"
title_music = "music/title.pt3"
```

* **Assembly** can load the tune’s address with `ld hl,title_music`. For an image named `idle` in the document above, use `ld hl,ship_idle`.
* **C** uses `#include "assets.h"`. The declarations are byte arrays. `title_music[0]` reads the module’s first byte and `title_music` gives its address.
* **BASIC** uses `#include "assets.bas"`. For example, `PRINT title_music(0)` reads the same byte.

The build creates inspectable assembly under `build/assets/` and declarations under `build/include/`. Edit the original asset. For a registered sprite document whose declared assembler export is already included by the game, the builder supplies it at that include, preserves its existing labels and embeds it once. If a song or raw binary is already in a handwritten `incbin`, remove that inclusion when switching it to the asset list so the game has one copy.

On a 48K project, compare the per-asset sizes with the overall build report. A pre-shifted sprite can require much more RAM than its visible pixels suggest. The asset list reports its assembled size, including the shift copies.
