# The Bell Below

**48K · C and the Game Kit · single player.** A caisson is leaking. Six workers wait at four landings. Two independent cages each seat one person. A trip costs twelve simulation ticks per floor, even if another bell rings first. Return everyone to S before water fills an occupied landing.

## Work a shift

Press **Space** on the title. **O** selects the left cage and **P** the right. Tap **A** to descend one landing and **Q** to ascend one. A gold cage is selected. A number beside it is the ticket of the person inside. Boarding and unloading happen automatically when the cage docks. You can dispatch the other cage while the first one moves.

The four blue water gauges sit between the shafts. At a landing, press **Space** to toggle its sluice. An open sluice moves one unit of water to the landing above on each flood beat. The top sluice sends it out of the mine. Rescue ticket 1 to start the bottom pump. In the first shift, try A, wait for the cage, then Q. Look for the green **PUMP** lamp when you surface.

A full gauge on a waiting worker's landing ends the shift. Press Space to retry. Bringing all six back opens a faster shift. Shift three adds two waiting workers to the same landing. A lower-numbered ticket gets priority. There are three shifts, then play returns to the first.

## Try the compiler and debugger

Open this directory's manifest for the all-C dispatcher. Open [the alternate manifest](basic/ferrite-game.toml) to play the same shift with a [compiled BASIC dispatcher](basic/dispatch.bas). Both versions use [the same simulation](main.c) and the same assembly display and input routines. Build both from the collection root with `zxc build games/anthology/the-bell-below` and `zxc build games/anthology/the-bell-below/basic`.

1. Run **Project → Tests → Run all**. The double-bell fixture presents tickets 5 and 3 to an empty cage. It expects ticket 3.
2. In an editable copy of [dispatch.c](dispatch.c), change the less-than comparison to greater-than and run the tests again. Choose **Debug this test** on the failing case. Inspect the two ticket arguments, step over the conditional and examine the returned ticket.
3. Restore the comparison and rerun. Try the same exercise in BASIC. The other fixtures cover an empty landing and a cage that is already carrying a worker.

The local emulator replay boarded the same workers in the same order, with identical water and sluice states at all 129 checkpoints, across all three shifts in both builds. On a 1,500-refresh steering trace the stock 48K emulator advanced the simulation 750 times in each build. These figures describe the tested scene and the simulation tick. The game updates changed screen cells between samples.
