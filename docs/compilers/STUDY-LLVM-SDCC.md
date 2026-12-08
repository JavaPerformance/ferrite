# M12 study: what LLVM and SDCC can teach zxc about C code size

Date 2026-12-08. Time box 1.5 hours. A measurement study: no compiler
code was changed. Tools: SDCC 4.5.0 (`-mz80 --std-c99 -c`), LLVM 23
(`clang --target=msp430 -funsigned-char -Oz`, then `opt
-passes='default<O2>'` on the `minsize` IR: LLVM 23's `opt` no longer
takes `-Oz`), zxc release and `-Os` built from the tree at 04:02.

**Measured** means counted from listings. **Estimated** means a
heuristic count or a hand calculation, with its method given.

> **Decision (user, 2026-12-08):** candidates 1 and 2 ("no brainers")
> are being built as M12a, with 9 for the scoreboard. 3-6b are proposed
> as M12b; register allocation (8) is recommended for after 1.0. Plan and
> status: PROGRESS.md, "M12".

## Findings in brief

1. **The scoreboard's 1.8x size gap is mostly the runtime library, not
   the compiled C.** In the 70 scoreboard programs, the C alone is
   22,750 B (zxc release) against 17,375 B (SDCC as the scoreboard
   runs it), which is 1.31x. zxc's runtime is 16,096 B; SDCC's library
   is 2,424 B plus 1,873 B of crt0. zxc links whole runtime modules.
   Across the 76 corpus programs, 10,513 of the 17,021 runtime bytes
   linked (62 %) are never reachable from the program (measured; no
   routine falls through into the next).
2. **On game code SDCC is no smaller than zxc.** On Glimmerwood 2, zxc
   is 8,634 B. SDCC is 9,731 B with `--opt-code-size` and 8,664 B with
   `--max-allocs-per-node 100000` added. On Saltglass, zxc is 8,401 B
   and SDCC is 7,762 B and 7,187 B. SDCC is at a disadvantage on Kit
   calls: it passes arguments on the stack because it cannot see the
   `__contract` registers.
3. **Most of the remaining corpus gap comes from speed-mode policy and
   whole-program bookkeeping, not missing optimisations:**
   - release inlining and unrolling: `-Os` gives -1,356 B;
   - 27 non-static functions that are inlined everywhere but still
     emitted: 1,405 B.
4. **Frame and local traffic is the largest byte class for both
   compilers.** It is 39.5 % of zxc's corpus code and 39.4 % of SDCC's,
   and 27.7 % of zxc's game code against 26.0 % for SDCC. SDCC's own
   allocator-effort knob (3,000 to 100,000 allocations per node) cuts
   its frame bytes by 17 % and its total by 7 %. Nothing else moved.
   This puts a measured number on what a better register allocator is
   worth: 5-10 % of code.
5. **SDCC saves values across a call with `push`/`pop`; zxc stores them
   to the static home and loads them back.** The `push`/`pop` form is
   2 B and 21 T. zxc's form is 6-8 B and 32-40 T. Estimated saving:
   at least 396 B on the corpus and 73 B on the games, and the code is
   faster too.
6. **zxc passes 32-bit helper arguments through memory, and copies
   stack arguments into static frames in the prologue.**
   - 32-bit helpers: operands go home → `__zxc_l`/`__zxc_r` → home,
     684 B of scratch traffic on the corpus.
   - Stack arguments: functions with arguments on the stack copy them
     into the static frame with a 24-byte `push`×4 / `ldir` / `pop`×4
     prologue (about 17 in the corpus, 4 in the games).
7. **LLVM's machine-independent headroom on game code is small.** On
   the functions both compilers keep, LLVM's `-Oz` IR has 3 % fewer
   instructions than zxc's `-Os` IR (2,356 against 2,435 on GW2). The
   larger totals (26-28 % fewer) come from different inlining and
   unrolling choices. The passes that do things zxc lacks touch very
   little game code. Applied by hand and measured with zxc:
   - MemCpyOpt (zeroing loops into `memset`): −52 B on GW2;
   - DeadArgElim: −7 B;
   - cross-block sinking of a load past an early return: −79 B and
     −12 % T on corpus `qs`, but the games have only 2-3 such sites.

   About 100 B per game in all.
8. **SDCC's signed-compare idiom is the same as zxc's**
   (`sub/sbc/jp po/xor 80h/jp m`). zxc's `jp cc` bytes are mostly
   `po`/`m`/`p`, which have no `jr` form. There is no branch-encoding
   trick to copy.
9. **Raising SDCC's allocator effort costs about 17x compile time on
   GW2** (2.4 s to 40 s) for a 7 % saving. An optimal-allocation search
   has to be bounded to small or hot regions to stay inside zxc's
   live-reload budget.
10. **Ranked M12:** runtime dead-stripping, then dropping unreferenced
    functions (both cheap, scoreboard only), then `push`/`pop` around
    calls and register arguments for helpers (small and safe-ish wins on
    games too). The real game lever is still register allocation.

## Method and scripts

> **Scripts kept:** the scripts, the shim headers and the full listings are copied to `docs/compilers/study/`. The scratch paths below were the working copies.

All the scripts are in `/tmp/claude-0/s/644348934172/scratchpad/study/`
(session scratch). Copy them if they should be kept.

| script | what |
|---|---|
| `collect.py OUT FILE.c...` | builds every program with zxc (`--release`, `-Os`; `--emit lst,fdbg`) and SDCC (default, `--opt-code-size`, `--opt-code-size --max-allocs-per-node $HI_ALLOCS`) and writes a JSON list of (bytes, normalised instruction) per C function; 2 jobs |
| `classify.py DIR A B [--top N] [--list prog:fn...]` | puts each instruction into a class (below), prints class tables, per-program and per-function gaps and side-by-side listings |
| `z80size.py check DIR` / `game ASM TABLE NAME` | Z80 instruction size from text, used for the games' `build.asm`, which has no listing. **Checked: 0 errors over 13,390 corpus instructions** |
| `sdcc_maps.py MAPDIR` | SDCC's `_CODE` split into the program, crt0 and the library (from the scoreboard's link maps) |
| `rt_reach.py DIR` | zxc runtime bytes linked against bytes reachable from the C (calls, jumps and symbol references, followed through the runtime) |
| `dead_fns.py FILE.lst...` | C functions that no instruction references |
| `callsave.py DIR CFG` | store to own home, then a call, then a reload of the same home within 8 instructions with no branch in between |
| `ircount.py ZXC.ir LLVM.ll` | IR instructions per function: zxc `--emit ir` against LLVM `-Oz` |
| `llvm/run_llvm.sh OUT FILE.c` | clang to `minsize` IR, opt `default<O2>`, and the passes that changed each function (`-print-changed=quiet`) |
| `llvm/passes.py *.changes` | which passes changed which functions |
| `games/shim.h` | erases `__bank(n)`, `__cold`, `__noinline`, `__contract(...)` and `__at(...)`, and `__attribute__` under SDCC |

The games were compiled as follows:

- **SDCC and clang:** `main.c` plus the shim, with the generated
  `kit.h`/`asm.h` taken from the `m9_dump_builds` output.
- **GW2's `gen/levels.h`:** replaced by a stub of 8 copies of one small
  level. This is data, but LLVM then folds `level_setup`'s header reads.
  That is an artifact, so `level_setup` is left out of the LLVM
  comparison.
- **zxc, real builds:** sizes come from the `m9_size_tables` build,
  using the agent-m3 binary from 00:24, which ran in memory and wrote
  only to scratch.
- **zxc, A/B experiments:** a standalone `zxc main.c stubs.asm` (Kit
  symbols as `equ`), with the ROM runtime, so `loop-iy` is off. GW2 is
  9,156 B this way against 8,634 B in the real build, so the standalone
  build serves only for A/B deltas.

Classes (`classify.py`):

- **args+calls:** `call` or tail `jp` to a C function; pushes before a
  call that are not popped back into the same register after it; `pop
  af`, `inc sp` and `ld hl,n / add hl,sp / ld sp,hl` after a call;
  stores into another function's static frame.
- **frame/local:** `(ix+d)`, `(iy+d)`, the function's own `__f_` home,
  frame set-up and SP arithmetic.
- **moves+push/pop:** `ld r,r'`, `ex`, matched save and restore
  push/pop.
- **16-bit arith:** `add`, `adc` and `sbc` on HL/IX/IY; `inc` and `dec`
  on register pairs.
- **helper calls:** calls to `__*` routines, and zxc's `__zxc_l` and
  `__zxc_r` scratch.
- **branches+compares:** `jp`, `jr`, `djnz`, `ret`, `cp`, `bit`, `or a`.
- **constants:** `ld r,n`, `ld rr,nn` (address constants included),
  `xor a`.
- **other:** split into 8-bit ALU, global memory, pointer memory and
  misc.

Data in code areas is left out.

## Part 2: SDCC, where its bytes are saved

### The scoreboard total, split (70 programs, measured)

| | zxc release | SDCC (scoreboard flags) |
|---|---:|---:|
| compiled C | 22,750 | 17,375 |
| runtime / library | 16,096 | 2,424 |
| crt0 / start-up | (3,360 not counted) | 1,873 |
| scoreboard "code" | 38,846 | 21,672 |

The runtime is linked by module:

- every program with a multiply gets `mul16`, `mul32` and
  `umul16x32`, 366 B;
- every program with a divide gets 16- and 32-bit, signed and unsigned
  divides and negation, 335 B;
- every program with a string function gets the whole string module,
  about 160 B.

Measured over the 76 programs: 17,021 B linked, 6,508 B reachable. The
reachability walk does not model fall-through from one runtime routine
into the next, so 10,513 B is an upper bound on the saving.

### C only, by class (70 programs, measured)

| class | zxc rel | % | zxc -Os | SDCC -os | SDCC -os hi | % (hi) | rel − hi |
|---|---:|---:|---:|---:|---:|---:|---:|
| args+calls | 348 | 1.5 | 436 | 1,036 | 1,047 | 6.2 | -699 |
| frame/local | 8,997 | 39.5 | 8,290 | 8,045 | 6,670 | 39.4 | +2,327 |
| moves+push/pop | 2,638 | 11.6 | 2,491 | 2,060 | 2,152 | 12.7 | +486 |
| 16-bit arith | 1,738 | 7.6 | 1,621 | 1,526 | 1,562 | 9.2 | +176 |
| helper calls | 1,188 | 5.2 | 1,068 | 276 | 276 | 1.6 | +912 |
| branches+compares | 2,527 | 11.1 | 2,460 | 1,311 | 1,276 | 7.5 | +1,251 |
| constants | 2,567 | 11.3 | 2,498 | 1,798 | 1,820 | 10.8 | +747 |
| other: 8-bit ALU | 1,843 | 8.1 | 1,780 | 1,142 | 1,131 | 6.7 | +712 |
| other: global / pointer / misc | 904 | 4.0 | 750 | 981 | 985 | 5.8 | -81 |
| **total** | **22,750** | | **21,394** | **18,175** | **16,919** | | **+5,831** |

What the corpus table says:

- **SDCC's two settings.** `--opt-code-size` alone gains 1 % over
  SDCC's default (18,375 B). Raising `--max-allocs-per-node` from the
  default 3,000 to 100,000 gains 7 %, and the saving is −1,375 B of
  frame/local and nothing else.
- **zxc with `-Os` saves 1,356 B on its own** (inlining and unrolling).
- **zxc emits more `jp cc` than SDCC:** 747 B against 294 B. The
  conditions are `po` 137, `m` 109, `nz` 104, `p` 28 and `z` 11, so
  70 % are signed-compare branches, which cannot be `jr`.

### Games (measured; zxc = real build sizes)

| | zxc | SDCC -os | SDCC -os hi |
|---|---:|---:|---:|
| Glimmerwood 2 | 8,634 | 9,731 | 8,664 |
| Saltglass | 8,401 | 7,762 | 7,187 |

| class (both games) | zxc | % | SDCC -os hi | % | diff |
|---|---:|---:|---:|---:|---:|
| args+calls | 1,005 | 5.9 | 1,499 | 9.5 | -494 |
| frame/local | 4,725 | 27.7 | 4,127 | 26.0 | +598 |
| moves+push/pop | 2,095 | 12.3 | 1,529 | 9.6 | +566 |
| branches+compares | 2,175 | 12.8 | 1,686 | 10.6 | +489 |
| global memory | 2,003 | 11.8 | 1,274 | 8.0 | +729 |
| pointer memory | 442 | 2.6 | 841 | 5.3 | -399 |
| 8-bit ALU | 1,316 | 7.7 | 1,671 | 10.5 | -355 |
| constants, 16-bit, helpers, misc | 3,274 | 19.2 | 3,224 | 20.3 | +50 |
| total | 17,035 | | 15,851 | | +1,184 |

Per-function gaps on the games mostly measure inlining. zxc inlines into
`step`, `enemies_update` and `new_game`, which SDCC never does: 6,359 B
of SDCC's functions do not exist in zxc's build. So the games are
compared as whole programs only.

The class mix is consistent with M9's diagnosis:

- **SDCC side:** global-memory traffic moves into pointer traffic and
  `(ix+d)`; fewer register moves.
- **zxc side:** more `ld a,(nn)` (globals), more moves.

The −494 B in args+calls is SDCC paying for stack arguments to
contract-called Kit routines.

### The 10 largest gaps (corpus, zxc release against SDCC -os hi)

| function | zxc | SDCC | gap | what SDCC does better |
|---|---:|---:|---:|---|
| 073_bitfields:main | 1,463 | 14 | +1,449 | SDCC folds the program, and its result is wrong (2, expect 0: the scoreboard's "disagrees" list). Not a lesson |
| 004_arith32:main | 1,090 | 627 | +463 | 32-bit temporaries: zxc homes each one (+397 frame) and copies operands into `__zxc_l/r` for helpers (+144); SDCC keeps them in (ix+d) and passes them by push |
| 050_xorshift:main | 414 | 115 | +299 | zxc inlined and unrolled `xs16`/`xs32` into main and still emits both (291 B dead); SDCC calls them |
| 006_shifts:main | 533 | 236 | +297 | straight-line 32-bit shifts: zxc homes every intermediate value (+253 frame) |
| 056_matrix:main | 548 | 289 | +259 | unrolling and inlining (release) |
| 005_bitwise:main | 359 | 142 | +217 | 32-bit and 16-bit expression temporaries go to homes (+183); same size at -Os |
| 047_quicksort:qs | 625 | 414 | +211 | both use an IX frame (recursion); zxc 2-byte loads `ld e,(ix-4) / ld d,(ix-3)` and reloads; SDCC computes in A straight from (ix+d) (`ld a,(ix-6) / sub (ix-14)`) |
| 068_div_mod_signs:main | 545 | 376 | +169 | helper operands through memory scratch (+84) |
| 055_gcd_lcm:main | 241 | 72 | +169 | inlined `lcm`/`lgcd` (still emitted); `gcd` 42 vs 18 B and `lcm` 140 vs 65 B standalone (listings below) |
| 044_static_local:main | 239 | 83 | +156 | release unrolls both loops and inlines; zxc -Os is 100 B |

And where zxc wins by a lot:

| function | zxc | SDCC | gap | why zxc wins |
|---|---:|---:|---:|---|
| 007_shift_ir_rules:main | 4 | 131 | -127 | zxc's globals and constant folding evaluates the program; SDCC does not |
| 042_init_local:f | 237 | 354 | -117 | static frame: `ld (nn),a` without IX set-up; SDCC builds the array on the stack through (ix+d) |
| 053_many_params:main | 21 | 136 | -115 | zxc folds the calls (constant arguments into inlined bodies) |
| 066_struct_ptr_chain:main | 98 | 205 | -107 | absolute addresses for fields of static structs; SDCC goes through (ix+d) |
| 052_state_machine:sum_numbers | 247 | 341 | -94 | static frame against (ix+d) (-165 frame) |
| 027_struct_by_value:main | 236 | 330 | -94 | struct copies and arguments through static frames |

### Listings (short; full ones in `out/listings_rel_vs_hi.md`)

**`gcd` (055, zxc -Os 42 B, SDCC 18 B).** zxc saves `a` and `b` around
the divide into its home with `ld (nn),bc` / `ld (nn),de` (4 B each) and
reloads them. It also enters the rotated loop twice:

```
zxc -Os (42 B)                     | SDCC -os hi (18 B)
ld a,d / or e / jr z,.e1           | ld a,d / or a,e / jr z,00103$
ld b,h / ld c,l / jr .b1           | push de                  ; save across the call
ld b,h / ld c,l / jr .b2           | call __moduint
ld (__f_gcd),bc        4 B         | ld c,e / ld b,d
ld (__f_gcd+2),de      4 B         | pop de                   ; restore
ld h,b / ld l,c                    | ex de,hl / ld e,c / ld d,b
call __zxc_udiv16                  | jr 00101$
ld a,d / or e / jr z,.e2           | ex de,hl / ret
ld bc,(__f_gcd+2)      4 B         |
jr .b1                             |
ld bc,(__f_gcd+2)      4 B         |
ld h,b / ld l,c / ret              |
```

**`lcm` (055, 140 B against 65 B).** The callee copies its stack
arguments into its static frame (24 B), and the 32-bit helper operands
go home → `__zxc_l`/`__zxc_r` → home:

```
zxc -Os                            | SDCC -os hi
push af/bc/de/hl                   | push ix / ld ix,0 / add ix,sp
ld hl,10 / add hl,sp               | push hl / push de
ld de,__f_lcm / ld bc,4 / ldir     | ld c,(ix+6) / ld b,(ix+7) / push bc
pop hl/de/bc/af                    | ld c,(ix+4) / ld b,(ix+5) / push bc
ld (__f_lcm+4),hl                  | call _lgcd
ld (__f_lcm+6),de                  | pop af / ex (sp),hl / pop iy ...
...                                | push iy / push bc
ld hl,(__f_lcm+4) / ld (__zxc_l),hl  | call __divslong
ld hl,(__f_lcm+6) / ld (__zxc_l+2),hl| ...
ld hl,(__f_lcm+8) / ld (__zxc_r),hl  | call __mullong
ld hl,(__f_lcm+10)/ ld (__zxc_r+2),hl| pop af / pop af / pop ix / ret
call __zxc_sdiv32                  |
ld hl,(__zxc_l) / ld (__f_lcm+12),hl |
...                                |
```

**`xorshift` main (050).** The release build inlined `xs32` and unrolled
the shift by 5 bit by bit (`sla h / rl e / rl d` ×5, 30 B), with homes
in between. SDCC calls `_xs32`, which uses a helper-free shift loop.
The `-Os` build is 144 B against SDCC's 115 B, but zxc still emits the
dead `xs16` and `xs32` (291 B).

**`044_static_local` main (release 239 B, -Os 100 B, SDCC 83 B).**
This one is unrolling and inlining policy only. SDCC keeps the two
loops and the calls (`push bc / push de / call _counter / pop de / pop
bc`).

## Part 1: LLVM, the machine-independent headroom

Which LLVM passes changed which functions (`opt default<O2>` on
`minsize` IR, measured):

| pass | corpus functions changed | game functions changed | zxc has it? |
|---|---:|---:|---|
| InstCombine / InstSimplify / EarlyCSE / GVN / Reassociate | 129 / 55 / 89 / 64 / 81 | 101 / 8 / 75 / 31 / 41 | simplify, gvn, idioms (largely) |
| SROA / mem2reg | 163 | 93 | mem2reg |
| SimplifyCFG / JumpThreading | 80 / 12 | 75 / 21 | simplify, `thread_consts` |
| CorrelatedValuePropagation / SCCP | 20 / 6 | 27 / 6 | range, simplify |
| IPSCCP (module) | 53 programs | 2 | globals pass (corpus mains folded by both) |
| GlobalOpt (module) | 76 programs | 2: GW2 `sh_and` shrunk to `i1`; `fastcc` on internal functions | globals; IPRA contracts play the `fastcc` role |
| DeadArgumentElimination | 0 | 1: GW2 `set_paint(56, x)`, the constant first argument removed | no |
| MemCpyOpt | 1 | 3: store runs into `memset` (`level_setup`, `start`, Saltglass `new_game`) | no |
| BDCE / ConstraintElimination / AggressiveInstCombine | 0 | 3 / 1 / 1 | partly (narrowing, range) |
| LoopUnroll / LICM | 57 / 0 | 12 / 0 | unroll, sink |
| MergeFunctions, FunctionSpecialization, ArgumentPromotion | not in the `minsize` O2 pipeline, and no changes seen | | no |
| SimplifyCFG switch-to-lookup-table | no change seen on msp430 | | no |

IR instructions per function (constants not counted; measured):

| | zxc release IR | zxc -Os IR | LLVM -Oz IR | functions in both: zxc -Os / LLVM |
|---|---:|---:|---:|---:|
| Glimmerwood 2 | 3,168 | 3,047 | 2,356 | 2,435 / 2,356 (-3 %) |
| Saltglass | 2,034 | 1,930 | 1,473 | 848 / 1,473 (LLVM inlined 13 more) |

The largest per-function differences are inlining and unrolling (LLVM
`-Oz` keeps `hud_full`'s loops that zxc release unrolls) and the
stub-data artifact in `level_setup`. Leaving those aside, `pilot`
(225/173), `start` (53/29), `score_add` (62/41) and `sync_sprites`
(111/88) are where LLVM is leaner. Reading the IR side by side, the
differences there are:

- store runs merged into `memset`;
- loads sunk below early returns: zxc computes `a[(lo+hi)/2]` before
  `if (lo >= hi) return;` in `qs`;
- `(x/2)*2` simplified.

Candidates, applied by hand to scratch copies of the C and compiled
with zxc. The GW2 rows use the standalone build, so they are deltas
only.

| candidate | evidence | measured / estimated |
|---|---|---|
| dead-argument elimination / IPSCCP of constant arguments | 1 argument (`set_paint(0x38, x)`), 2 call sites | **M: −7 B** on GW2 (`set_paint` 42 → 40, `sync_sprites` 332 → 327); 0 on Saltglass |
| GlobalOpt: bool or constant globals | 1 global (`sh_and`) | E: 0-5 B |
| MemCpyOpt: zeroing loops and store runs into `memset` | GW2 `level_setup`'s `sh_img` loop and the 6 × 7-field `lant` zeroing into `kit_memset` | **M: −52 B (release) / −56 B (`-Os`)** on GW2 (`level_setup` 569 → 517); E ~10 B on Saltglass. Cold code, so no speed cost that matters |
| cross-block sinking: a load or computation used only after an early exit moves into the successor that uses it (zxc's `sink` works within one statement only) | `qs`: `p = a[(lo+hi)/2]` before `if (lo >= hi) return;` | **M: `qs` 625 → 546 B (−13 %) and 741,041 → 651,005 T (−12 %)**, release and `-Os` alike. The games have 2-3 such sites (GW2 lines 699 and 1255, Saltglass 691): E 10-30 B |
| MergeFunctions, switch tables, specialisation | nothing found in these programs | 0 |

**Conclusion:** LLVM's machine-independent pipeline would buy about
100 B per game: MemCpyOpt about 50 B, sinking 10-30 B, DeadArgElim
7 B. Cross-block sinking is the one idea that also makes code
noticeably faster where it applies. zxc's IR passes already cover
the rest, and the remaining gap is in the back end: allocation, ABI and
spills. This agrees with M9 and M11.

## Part 3: ranked M12 candidates

Bytes are for the corpus (76 programs) and the games (GW2 / Saltglass).
"M" means measured, "E" estimated. Hours are implementation and tests.

| # | candidate | corpus | games | speed | risk | hours |
|---|---|---:|---:|---|---|---:|
| 1 | **Runtime dead-stripping**: link runtime routines by reachability, not by module (split `mul`, `div`, `string` into per-routine units or GC unreferenced labels at link) | −10.5 KB (M, upper bound) | GW2 ~0, Saltglass ~−119 B (E: `mul32` unused) | none | low: routines that fall through into each other or share labels must stay together | 2-3 |
| 2 | **Drop unreferenced C functions at link** (whole-program: no symbol reference anywhere, not `main`, not exported to asm or hooks) | −1,405 B (M, 27 functions) | 0 (games use `static`; Kit hooks are referenced) | none | low | 1-2 |
| 3 | **`push`/`pop` instead of home store and reload around calls** (a value live across a call, in a register before and needed right after) | ≥ −396 B (E, 83 pairs) | ≥ −73 B (E, 13 pairs) | faster: 21 T vs 32-40 T a value | medium: stack-depth contracts, CFA in debug info, IPRA sets | 4-6 |
| 4 | **Register arguments for 32-bit helpers** (DEHL + BC'DE' or a pointer to the operand, results in DEHL), or compute operands straight into `__zxc_l/r` instead of home → scratch | −300 to −400 B (E: half of 684 B of scratch traffic) | ~0 (Saltglass 2 calls) | faster | medium: zxc-rt contracts and tests | 3-4 |
| 5 | **Stack-argument functions use the arguments where they are** (`(ix+d)` or SP-relative) instead of the 24 B `ldir` copy into the static frame, or have callers store straight into the callee's static slots (the documented ABI) when it is not reentrant | −150 to −250 B (E, ~15 prologues) | −40 to −60 B (E, 4) | faster | low-medium | 2-3 |
| 6 | **Store runs and zeroing loops into a `memset` call** (MemCpyOpt; `-Os`, or cold code in any profile) | small | GW2 −52 to −56 B (M, by hand), Saltglass ~−10 B (E) | slower in cold code only | low | 1-2 |
| 6b | **Cross-block sinking** of loads and pure computations into the one successor that uses them, past early exits (no store or call in between) | `qs` −79 B and −12 % T (M, by hand) | −10 to −30 B (E, 2-3 sites) | faster | low-medium: alias rules for loads | 2-3 |
| 7 | **Dead / constant argument elimination** (LLVM DeadArgElim, IPSCCP) | ~0 (corpus mains already folded) | GW2 −7 B (M, by hand) | slightly faster | low | 1-2 |
| 8 | **Register allocation, stage 3 (bounded optimal search, below)** | −5 to −10 % of C (E from SDCC's own 3,000 → 100,000 knob: −17 % frame bytes; zxc's frame class is the same share) | −400 to −850 B (E) | faster (fewer home accesses) | high | 20-40 |
| 9 | Scoreboard hygiene: report `-Os` next to release, and C apart from the runtime | (−1,356 B is `-Os`'s, M) | — | — | none | 0.5 |

Items 1, 2 and 9 change the scoreboard's 1.8x to about 1.25x without
touching game code; that is honest accounting more than optimisation.
For the games, items 3-7 together are an estimated 200-300 B per game
(about 3 %). Only item 8 reaches the M9 targets, and M9 round 2 showed that
hand allocation of the hot loops gets 10-40 % in those functions.

## Register allocation: known techniques against `ra.rs`

`ra.rs` (stage 2) works in three steps:

- a register cache inside each block;
- a location choice (`choose`) for the values that live across blocks,
  greedy by weighted benefit, with `block_freq` weights as an option;
- parallel copies at the edges.

Every value has a static home. M7 added the bytewise pieces
(`dead-regs`, `bytes`, `known-bytes`, `next-use`) and M9 round 2 added
the IY loop pointer.

* **llvm-mos (static stack, imaginary registers, whole-program
  inlining).** zxc already has the static stack: static frames
  overlaid by call-graph colouring. It also has whole-program inlining,
  because every build is the whole program.
  - **Imaginary registers:** llvm-mos treats zero-page bytes as
    registers inside the allocator. That pays on the 6502 because
    zero page is 2-byte and 3-cycle. On the Z80, `(nn)` costs 3-4 B
    and 13-20 T, much like zxc's homes, so making homes into
    allocator-visible registers changes little by itself.
  - **What zxc could take:** the coalescing. In llvm-mos, two values
    with the same home get no copy. In zxc, `ld (__f_x+6),hl / ld
    hl,(__f_x+6)` pairs with the next use in the same block show the
    cache writing back values it reloads at once (006 and 004 above).
    A "dirty until the end of the block" rule in the cache would cut
    those. Estimate 4-8 hours, and a part of item 8's gain.
* **Live-range splitting.** Item 3 is live-range splitting at calls,
  using the stack instead of the home. It fits `ra.rs` as one more
  `Place` (a stack slot owned by the call site) that the cache can use
  between the instruction before a call and the one after it. A
  general split, with a different location in different blocks for
  the same value, is what `choose` does at block boundaries already.
  Splitting inside a block, around a register-hungry stretch, is the
  missing part.
* **Rematerialisation.** Partly built: constants, addresses, `Remat::Iy`
  and `Remat::Byte`. The listings show few rematerialisable reloads, so
  it is not the lever.
* **PBQP (LLVM's allocator for irregular register files).** Each value
  gets a cost vector over the allowed locations (A, B…L, pairs, homes),
  and each pair of interfering or copy-related values gets a cost
  matrix. That models the Z80's A-only ALU and HL-only 16-bit add
  directly. It fits `choose`, the cross-block decision: today a greedy
  pass, PBQP would pick all the boundary locations together, with the
  parallel-copy costs as edge matrices. It does not fix the in-block
  cache's decisions.
  - Cost: 8-12 hours for the solver (the R0/R1/R2 reductions are
    simple, plus a heuristic RN), and the costs come from the existing
    table.
  - Payoff: probably a part of the moves class (+486 B on the corpus,
    +566 B on the games against SDCC).
* **Krause's tree-decomposition optimal allocation (SDCC).** This is
  what SDCC's `--max-allocs-per-node` bounds, and DESIGN.md's planned
  stage 3. Measured here: raising the bound saves 7 % of SDCC's code,
  all of it frame traffic, at about 17x compile time (GW2: 2.4 s to
  40 s). zxc's live-reload budget of 300 ms for 5,000 lines rules it
  out for whole programs. It would fit as an opt-in or profile-guided
  pass:
  - which functions: hot functions (PGO's hot set, or those `--release`
    unrolls), or functions under N instructions;
  - what it decides: per instruction, which of A/BC/DE/HL/IY (or the
    home) each live byte is in, searched over the CFG's tree
    decomposition with the exact cost table;
  - how it plugs in: the result replaces the cache's choices in those
    blocks. The cache stays the fallback at the bound, as DESIGN.md
    planned.
  - Cost: 20-40 hours. Risk: high (debug-info locations per
    instruction, IPRA, banking calls). This is the one technique that
    reaches the hand-allocated loops of M9 round 2.

**Recommended order:**

1. Items 1, 2 and 9 (half a day, scoreboard).
2. Items 3, 4 and 5 (a day; small but sure, and faster code too).
3. The cache's write-back rule (a day).
4. A bounded optimal search for hot functions, measured on GW2's
   `step` and `enemies_update` first, as in M9 round 2's phase 1.

## Caveats

- **The runtime saving assumes no routine falls through into the
  next.** The reachability walk follows calls, jumps and symbol
  references. A check of `div.asm`, `mul.asm`, `string.asm` and
  `shift.asm` (each routine ends in `ret`, `jp` or `jr` before the next
  `__zxc_` label) found none, so the 10.5 KB should hold, give or take
  routines that share local data.
- **The `callsave` count is a lower-bound heuristic.** It looks at most
  8 instructions either side and only at HL, DE and BC.
- **The games' SDCC builds use stubs, and so does GW2's LLVM run.** The
  level data is a stub (data only), and `__at` variables became plain
  externals; both are the same size per access in SDCC. In LLVM the
  stub data lets `level_setup` fold, as noted in Method.
- **SDCC's `073_bitfields` result is wrong**, so that row is not a
  lesson.
- **Six corpus programs do not build with SDCC 4.5**, the same six the
  scoreboard skips: 041, 043, 067, 074 (bit-field wider than 16 bits)
  and 075 (designated initialisers) fail, and 069 times out.
