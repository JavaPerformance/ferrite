# The Ferrite games collection

Twenty original Spectrum games with the source you can edit. Start with **The Bell Below** for C and compiled BASIC, **The Carbon Exchange** for assembly, or **Wick and Wicker** for a first BASIC game that draws directly to the 48K screen.

## Play or change a game

1. Open a game's folder below and read its controls. Each project has a `ferrite-game.toml`. In Studio, choose **File → Open project…**, select the manifest and choose **Build & Run**. Click the Spectrum display to send it keys.
2. To play a packaged tape on its own, use **File → Open…** and select the game's TAP in its `build` directory. Use the machine in the table. Candle Census, Night Liaison, Rookery Weather and The Lost Postmark open directly on the playing board. For the other titles, follow the opening prompt. When you use **Build & Run**, Studio’s **Controls** panel lists the keys for that project.
3. To experiment, copy the package's entire `games` folder to a writable location. This keeps the shared artwork, input routines and Kit beside the projects. Open a manifest in your copy, change a rule, and use **Build & Run** again. From a terminal with Ferrite's compiler on the path, `zxc build games/anthology/the-bell-below` builds the same project.
4. In **Project → Tests** choose **Run all** for a game with fixtures. **Debug this test** opens its initial state in the source debugger. For a first exercise, compare the two dispatchers inside The Bell Below. The fixture gives two workers the same lift and asks which ticket boards first.

## Choose a game

For a smaller first project, try the [C lantern game or the BASIC drum machine](../examples/README.md). Both fit a 48K and include an edit you can try in a few minutes.

| | Game | Language | Machine | What you do |
|---:|---|---|---|---|
| 1 | [The Bell Below](the-bell-below/README.md) | C · Kit | 48K | Work two lift cages in a flooding mine. Get all six workers back to the surface. Includes a selectable compiled BASIC dispatcher. |
| 2 | [The Carbon Exchange](the-carbon-exchange/README.md) | Assembly · bare | 48K | Cut and route moving strips through a pair of printing drums. |
| 3 | [Wick and Wicker](wick-and-wicker/README.md) | BASIC · bare | 48K | Place lanterns to bring a flock of moths home. |
| 4 | [Canvas of Knots](canvas-of-knots/README.md) | Assembly · Kit | 48K | Attach and recover a harpoon to shift cliff cargo. |
| 5 | [Chordsmith's Bench](chordsmiths-bench/README.md) | BASIC · Kit | 128K | Find and replace the damaged teeth in a clockwork melody. |
| 6 | [Candle Census](candle-census/README.md) | C · bare | 48K | Identify visitors by the gaps they leave in candlelight. |
| 7 | [Cuttings at Noon](cuttings-at-noon/README.md) | BASIC · Kit | 48K | Graft channels that bring three colours of sap to the flowers. |
| 8 | [Pinwheel Foundry](pinwheel-foundry/README.md) | Assembly · bare | 48K | Use air jets to balance a spinning casting before release. |
| 9 | [The Lost Postmark](lost-postmark/README.md) | C · Kit | 48K | Read stamps and clues to rebuild a missing correspondence route. |
| 10 | [Night Liaison](night-liaison/README.md) | C · bare | 48K | Patch calls through a night railway switchboard. |
| 11 | [Sculler's Wake](scullers-wake/README.md) | Assembly · Kit | 128K | Time asymmetric oar strokes to carry a scull through a slalom. |
| 12 | [Threadbare Theatre](threadbare-theatre/README.md) | BASIC · Kit | 48K | Pull coupled strings to match the silhouette of a shadow puppet. |
| 13 | [Shingle Treaty](shingle-treaty/README.md) | C · Kit | 128K | Shelter four delegations' approaches to an island quay. |
| 14 | [Half-Light Observatory](half-light-observatory/README.md) | Assembly · bare | 48K | Align mirrors and release a photographic shutter. |
| 15 | [Parcel of Seconds](parcel-of-seconds/README.md) | BASIC · bare | 48K | Spend time from your clock to change a courier's move. |
| 16 | [Hatch Number Nine](hatch-number-nine/README.md) | C · Kit | 128K | Redirect air jets to bring each of six crew to the right airlock. |
| 17 | [The Kiln Ledger](the-kiln-ledger/README.md) | BASIC · bare | 48K | Set a shared kiln to satisfy conflicting pottery commissions. |
| 18 | [Relay at Red Tarn](relay-at-red-tarn/README.md) | Assembly · Kit | 128K | Plant signals on the first leg and follow them on the return. |
| 19 | [An Acre of Glass](an-acre-of-glass/README.md) | BASIC · bare | 48K | Rotate coloured panes to grow a greenhouse without scorching the beds. |
| 20 | [Rookery Weather](rookery-weather/README.md) | C · bare | 48K | Set windbreaks and guide returning birds into clear lanes. |

Ten projects use the Game Kit. Ten own their input and screen updates. All seven BASIC projects compile to Z80 machine code. The Bell Below's alternate build is an extra edition of the same C game.
