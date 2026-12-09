# The assembly playfield

The six assembly games share [runtime.asm](runtime.asm). Each title owns its input decisions, rules, artwork and colour table. The runtime waits for the interrupt, reads P/O/A/Q/SPACE, updates the rules and compares a new 32×14-cell playfield with the previous one. A changed cell receives eight final pixel bytes and an attribute. The 25 Hz games build the next picture during one refresh and copy changed cells immediately after the following interrupt. The Carbon Exchange and Pinwheel Foundry do both in the same refresh.

On a stock 48K the ULA fetch for character column `c` on pixel line `y` occurs at `14336 + 224*y + 4*c` T-states from /INT in Ferrite’s timing model. On the 128K use `14362 + 228*y + 4*c`. The playfield occupies character rows 5–18. The acceptance test uses each changed byte’s own deadline, including each of the eight attribute fetches for a cell. Writes at different vertical positions have different deadlines.

## Measured workloads

The test boots each compiled tape, plays via the Spectrum keyboard and runs separate 1,500-refresh traces in the first and final editions. Every trace below met its simulation cadence, every sampled changed playfield byte reached the ULA on time and every changed cell remained whole. Times cover observed changes to screen RAM in the final trace. Cold loads, whole-screen transitions and the ending use a different schedule.

| Game | Model | Updates in 1,500 refreshes | Final trace changed bytes | First–last changed write (T) | Lowest observed stack | Program RAM |
|---|---|---:|---:|---|---|---|
| [the-carbon-exchange](../the-carbon-exchange/README.md) | 48K | 1500 | 31310 | 13936–44106 | `$BDDE` | `$8000–$8876` |
| [pinwheel-foundry](../pinwheel-foundry/README.md) | 48K | 1500 | 17916 | 13868–38042 | `$BDE0` | `$8000–$879E` |
| [canvas-of-knots](../canvas-of-knots/README.md) | 48K | 750 | 20032 | 5832–29074 | `$BDD2` | `$8000–$8AD8` |
| [half-light-observatory](../half-light-observatory/README.md) | 48K | 750 | 20402 | 4907–36096 | `$BDDE` | `$8000–$876C` |
| [scullers-wake](../scullers-wake/README.md) | 128K | 750 | 6108 | 4405–36237 | `$BDD2` | `$8000–$8AEF` |
| [relay-at-red-tarn](../relay-at-red-tarn/README.md) | 128K | 750 | 5368 | 4353–26966 | `$BDD2` | `$8000–$8B2D` |

The stack starts at `$BDF0`. The test watches CPU writes below it to measure high-water use. Game state starts at `$7000` and `$7100`. The wanted and previous cell maps each occupy 448 bytes at `$D000` and `$D200`. The two 128K games use bank 0 at `$C000` during play. Red Tarn reserves 4 KiB at `$C000–$CFFF` for its two-byte trail samples. The three Kit games also use the Kit variables and interrupt vector addresses in their own `main.asm`.

In a source checkout, run `cargo test --release -p ferrite-games --test anthology_asm -- --nocapture --test-threads=1` to see the scheduler, scan and keyboard results. A separate win/loss test for each game completes all three editions, reaches a failure screen and checks that both endings can restart. The release measurements here come from Ferrite emulation.
