# Compiler measurements on the emulated Spectrum

These comparisons were recorded on 8 December 2026. A T-state is one Z80 clock cycle. The blitter rows measure standalone routines. The Glimmerwood 2 (GW2) rows measure updates during gameplay.

## First register-allocation changes

| | before | after | change |
|---|---:|---:|---:|
| c/blit T / bytes | 1,175,498 / 273 | 568,241 / 197 | −51.7 % / −76 B |
| c/blit_step T / bytes | 1,034,208 / 298 | 474,176 / 223 | −54.2 % / −75 B |
| the twin split: c/blit over asm/blit | 2.62x = algorithm 1.14x × compiler 2.30x | 1.26x = algorithm 1.20x × compiler **1.06x** | |
| benchmark geometric mean over M1 (32 programs) | 2.374x | 2.433x | +2.5 % |
| benchmark T sum / code bytes (C and BASIC rows) | 174,129,918 / 13,286 | 172,699,127 / 13,122 | −0.8 % / −1.2 % |
| benchmark rows changed | | c/blit, c/blit_step, c/line −3.4 %, bas/line −1.9 %, c/entities, bas/garc: all faster, none bigger | |
| scoreboard: T of `main` against SDCC's 15,405,862 | 12,632,648, 0.820x | 12,632,036, 0.820x | −612 T |
| scoreboard: compiled C release / `-Os` | 20,821 / 20,644 | 20,814 / 20,633 | −7 / −11 B |
| scoreboard: C + runtime against SDCC's 21,672 | 26,652, 1.230x | 26,645, 1.229x | −7 B |
| GW2 C bytes (bank 1 + main) | 6,658 + 1,846 = 8,504 | 6,632 + 1,827 = 8,459 | −45 B (−0.5 %) |
| GW2 replay, bank 4: `step` T (2,997 calls) | 41,575,359 (13,872 a call) | 41,380,790 (13,807 a call) | −0.47 % |
| GW2 replay, bank 4: `enemies_update` T | 10,128,800 | 10,073,701 | −0.54 % |
| GW2 replay, bank 4: updates T | 193,817,922 | 193,213,672 | −0.31 % |
| GW2 replay, bank 1 (as shipped): `step` / `enemies_update` / updates T | 48,830,441 / 11,882,375 / 192,100,363 | 48,625,631 / 11,841,692 / 191,827,931 | −0.42 / −0.34 / −0.14 % |
| GW2 attract (`m9r2_update_costs`): work / step median T | 83,349 / 24,675 | 82,955 / 24,536 | −0.47 / −0.56 % |
| Saltglass C bytes | 8,371 | 8,345 | −26 B |
| Saltglass update work median / 90 % / most T | 270,916 / 335,049 / 688,251 | 270,849 / 334,894 / 683,599 | −67 / −155 / −4,652 T |
| debug quality (bench `debug_quality`): statements with a breakpoint / (variable, statement) locations known | 91.1 % / 80.1 % | 91.1 % / 80.0 % | −0.1 point |

## Subsequent register-allocation changes

| | before (round 1) | after (round 2 defaults) | change |
|---|---:|---:|---:|
| c/blit_step T / bytes | 474,176 / 223 | 453,280 / 220 | −4.4 % / −3 B |
| twin split (`c/blit` 1.26x `asm/blit`): the compiler's share | 1.06x | **1.01x** | |
| benchmark geometric mean over M1 | 2.433x | **2.460x** | +1.1 % |
| SDCC scoreboard: T (70 programs) | 12,632,036 (0.820x SDCC) | 12,630,172 (0.820x) | −0.01 % |
| SDCC scoreboard: code (C + runtime) | 26,645 B (1.229x SDCC) | 26,645 B (1.229x) | = |
| GW2 C bytes (m9 sizes: bank 1 + main) | 6,632 + 1,827 = 8,459 | 6,611 + 1,811 = **8,422** | −37 B |
| GW2 replay bank 1: `step` / `enemies_update` / updates T | 48,625,631 / 11,841,692 / 191,827,931 | 47,047,829 / 11,579,198 / 188,965,455 | **−3.24 / −2.22 / −1.49 %** |
| GW2 replay bank 4: `step` / `enemies_update` / updates T | 41,380,790 / 10,073,701 / 193,213,672 | 39,882,742 / 9,841,721 / 191,426,381 | −3.62 / −2.30 / −0.93 % |
| GW2 attract (bank 1, `m9r2_update_costs`): work / step median | 82,955 / 24,536 | 81,109 / 23,764 | −2.23 / −3.15 % |
| Saltglass C bytes | 8,345 | 8,342 | −3 B |
| Saltglass work median / 90 % / most (48K, 6,000 frames) | 270,849 / 334,894 / 683,599 | 270,817 / 334,877 / 683,317 | −0.01 / −0.01 / −0.04 % |
| debug quality (release): statements with a breakpoint / locations known | 91.1 % of 762 / 80.0 % of 6,687 | 91.1 % / 80.0 % | = |

The checked-in benchmark results list cycles and code size for each workload. The scoreboard records the comparison toolchain and options. [Benchmark baseline](../../crates/zxc/bench/baseline.txt) · [Compiler scoreboard](../../crates/zxc/bench/scoreboard.txt)
