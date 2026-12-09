# The seven compiled BASIC games

Each game's `main.bas` owns its board state, rules and scoring. The common title and three-round loop live in `session.bas`. Four games call the hardware primitives in `machine.asm` directly. Chordsmith, Cuttings and Threadbare use the Kit for initialization, frame synchronization, input and screen clear. Each game has its own illustrated title, tile alphabet and on-screen words in `data.asm`. The source checkout includes the original artwork generator at `tools/anthology/basic_art.py`.

## Replaying the games

From the repository root, run:

```sh
cargo test --release -p ferrite-games --test anthology_basic -- --nocapture
```

The seven playthroughs build actual compressed TAP files and cold-load them through the Spectrum ROM. Each trace reads the keys at the emulated keyboard port. It starts at the title, loses a round, returns to the title, wins all three rounds, returns again and starts using Kempston. To save title, playing, loss and final-win pictures, set `FERRITE_BASIC_SHOTS` to an output directory. The tests use read-only symbol probes to check game state.

A separate test plays representative and additional-input traces of the three animated games. Set `FERRITE_BASIC_PERF=1` to also record the minimum stack pointer, interrupt stack depth and same-line screen writes using the emulator's instruction and ULA tracing. The two workloads cover at least 1,500 refreshes in the moving or sounding state apiece. Titles, preparing a round and theatrical interludes have separate timing.

## What the instrumented playthrough measured

The figures below come from the 2026-12-09 local speed build. The time starts when the program polls input and ends when the compiled update returns, including its screen writes. For a turn-based game the next refresh has time to fetch every changed line. The 48K has 69,888 T-states per PAL refresh. The 128K has 70,908.

| Game and workload | Slowest input and update in the full playthrough | Resident program and BASIC variables | Compressed TAP |
|---|---:|---:|---:|
| Wick and Wicker, 48K, eight moths and six lamps | 59,796 T | 4,204 B | 1,974 B |
| Chordsmith's Bench, 128K, eight teeth and three audible AY channels | 41,651 T | 4,716 B | 3,156 B |
| Cuttings at Noon, 48K, three sap paths across a 12 × 10 garden | 229,726 T | 4,936 B | 2,959 B |
| Threadbare Theatre, 48K, two four-joint figures and three acts | 41,383 T | 5,000 B | 2,725 B |
| Parcel of Seconds, 48K, four couriers and eight roadblocks | 64,794 T | 4,597 B | 2,345 B |
| The Kiln Ledger, 48K, twelve glazed pots and four heat bands | 99,652 T | 4,371 B | 2,308 B |
| An Acre of Glass, 48K, eighty flower beds | 273,448 T | 4,210 B | 2,287 B |

Wick and Wicker made one poll per active refresh in both 1,710-refresh flights. Four polls advanced the flock once. Chordsmith made one sound tick per active refresh across 1,536 refreshes per trace, playing one tooth every four ticks. The AY registers showed tone enabled with positive volume on all three channels. Threadbare polled once per active refresh across 1,921 representative and 1,551 stress refreshes. The figures swayed once every fourth poll.

The fetch trace recorded no changed same-line writes in Wick’s active flight or Chordsmith’s active playback in those runs. Threadbare recorded six such frames in its 1,921-refresh run through successive acts and zero in 1,551 refreshes of continuously pulling the strings. The six writes touched the numeric readout on scanline 121 or the text on scanlines 136–142. The live puppets occupy scanlines 96–119. Comparing the 1,920 beam-rendered pixels covering both figures together with their complete old and new poses found zero mixed poses across both traces and all 760 active frames of the win/loss playthrough. Drawing title screens and replacing entire boards also produced same-line writes. The counters report when the CPU changed a displayed bitmap or attribute on the ULA’s current line. Inspect the actual picture when judging a transition.

The four turn-based games completed their slowest poll, update and an additional full screen refresh within their respective limits of five, five, eight and six interrupts. Delay between a physical key press and the program's next poll is separate.

## Reading the memory map

The compiled games begin at 0x8000. The resident sizes above include the BASIC variables through `__zxc_bss_end` and the program’s art. Each game draws into the 6,912-byte Spectrum display. Chordsmith uses the AY and the same fixed program region as the 48K games. Its content occupies no additional pageable bank.

The Kit allocates its own 256-byte variable page at 0xBB00 and a 512-byte stack ending at 0xBE00. The unused space between the BASIC variables and the Kit page in these builds is 10,388 B for Chordsmith, 10,168 B for Cuttings, and 10,104 B for Threadbare. The minimum observed main SP was 0xBDEE for Chordsmith and Cuttings and 0xBDF0 for Threadbare. The deepest observed interrupt used 24 further bytes. The four bare projects use the loader's stack below the code. Their main SP reached 0x7FD2, with up to 16 further interrupt bytes. The displayed resident sizes exclude that stack and the machine display.

These results describe Ferrite's emulated machines. Physical hardware, player observation and the separate six-sprite 48K Game Kit demonstration have their own qualification.
