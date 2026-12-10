# Machine choice: which machine a file is best on

`zx::assess(name, bytes, &Known, Budget) -> Assessment` (src/machine_hint.rs)
answers "which Spectrum should this file run on, how sure is that, and why".
It has no UI, does no I/O, and runs its trials on private `Machine`s.
Completed trials are cached in memory by content hash, so assessing a file
again is instant. With `Budget::FULL` (no time limit) the answer is
deterministic. With a time limit, trials that stop early count what they
saw and are not cached.

The studio, `ferrite --detect` and the ferrite-ai `machine_hint` tool all
call this function. The same assessment also lists the hardware options a
tape uses (src/option_hint.rs; see "Hardware options" below).

## The result

* `best`: the best model. A +2 or a +3 only appears when a clue names it.
* `confidence`: the probability of `best`.
* `scores`: one probability per candidate (16K, 48K, 128K, +2A/+3, Pentagon,
  TC2048). They add up to 1.
* `evidence`: a list of items, each with a kind (`ClueReason`), the machine
  it points to, a detail for people, and a weight. The weight is the
  probability the item gives on its own (1 for certain metadata, 0 for a
  note).
* `ay`: how the file uses the AY. `plays` means it was audible for 25 or
  more frames in the 128K trial. `probes` means it touched the AY's ports,
  made a short sound, or has code that writes the AY. `none` means the
  trials saw nothing. `unknown` means no trial ran.
* `extras`: ULAplus palette writes, Timex screen modes through port $FF,
  and +2A/+3 special paging through $1FFD.
* `certain`: metadata decided. `explicit`: metadata or a name tag decided
  the machine, so the trials did not count for it. They still run, for
  the hardware options, except for a game project's tape or a library
  play. `firm`: false when only paging code points away from the 48K; that
  is never enough to switch.
* `options`: the hardware options the tape uses (TurboSound, Specdrum,
  ULAplus, a joystick...), strongest first, each with a confidence, `firm`,
  and its evidence (see "Hardware options").

## The layers, first answer wins

1. **The format, certain.** Snapshots (.sna, .z80, .szx) and RZX
   recordings: the machine named in the snapshot. +3 disks (.dsk): the +3.
   TR-DOS disks (.trd, .scl, .fdi, .udi): the Pentagon. ROM images: by size
   (16 KB: 48K, 32 KB: 128K, 64 KB: +3).
2. **Tape metadata, certain**, in this order:
   * the TZX hardware block (0x33): a 128K-family machine that "uses its
     features", or the 48K "does not run" it, means switch; the 16K/48K
     "runs" it means a veto;
   * the game project the tape belongs to (`best` / `models` in
     ferrite-game.toml; a project without a 128K `best`, such as hwtest or
     Vector, means a veto);
   * the library record (ZXDB), when the tape was opened from the library.
3. **The TOSEC name tag, 98 %.** "(128K)", "(48K-128K)", "(+2)", "(+2A-+3)",
   "(+3)", "(Pentagon 128K)" or "(TC2048)" point to that machine. "(48K)"
   vetoes; "(16K)" gives the 16K. The 16K comes only from metadata or a
   tag, never from a guess.
4. **Two trials, run in parallel.** Each lasts 3000 frames (60 s
   emulated). From frame 500, ENTER, SPACE, 0 and 1 are pressed in turn
   every 250 frames. Only the program's port accesses count, never the
   ROM's: the instruction must be in RAM (on the 128K, not the ROM's own
   paging routines at $5B00-$5BFF), or be BASIC's OUT command ($1E7D) or IN
   function ($34AB) with the 48K BASIC ROM paged in, so a BASIC loader's
   `OUT 32765,n` counts.

   **Deliberate paging** is a write to $7FFD at its full address (high
   byte $7F, A1 low) with a sensible value: bits 6 and 7 clear, and not
   locking the paging with a bank paged in. The number of writes does not
   matter: a copy between banks pages back and forth thousands of times a
   frame (Vulcan, The Hunt for Red October). Any other write that a 128K
   decodes as $7FFD (A15 and A1 low) is **stray**: Ultimate's games write
   `OUT ($FD),A` with A below $80, which gives ports such as $7EFD and
   $5EFD. Stray writes appear only as a note. On a 128K they really do page
   (Atic Atac pages bank 6 in, and its ordinary writes then land there),
   which is why they cannot count. **Deliberate AY access** is a register
   select (OUT $FFFD of 0 to 15), and the data writes ($BFFD) and reads
   (IN $FFFD) after one. Underwurlde writes $BFFD through `OUT ($FD),A`
   without ever selecting a register.
   * **128K trial**: the tape runs on a 128K, started in 128 BASIC. Two
     signals count:
     * the AY is audible for 25 frames or more (a channel with volume and
       its tone or noise on in R7);
     * RAM banks 1, 3, 4 or 6 are written after the program paged
       deliberately, or the 128K ROM paged one of them in for a 128 BASIC
       program's RAM disk (`SAVE !`; not the ROM's memory clear at start-up);
       or special paging is used ($1FFD at its full address, bit 0 set).

     A program that locks the paging with a bank paged in has crashed, and
     its run counts for nothing. For example, Terra Force (16K) writes
     $7FFD = $FE in 128 BASIC.
   * **48K probe**: the tape runs on a 48K, watching what the program does
     to look for a 128K:
     * deliberate paging with a bank or the second screen (`v & 0x0F`);
     * deliberate AY access.

     Deliberate paging that only locks the paging or picks a ROM is
     "128K-aware" and appears only as a note.
5. **The code on the tape.** AY register writes: `LD BC,$FFFD` followed
   within 10 bytes by `OUT (C),r`, together with `LD BC,$BFFD`+OUT or
   `LD B,$BF`. Paging: `LD BC,$7FFD`+OUT, or both `LD A,($5B5C)` and
   `LD ($5B5C),A`. $1FFD code is a note only.
6. **Otherwise the 48K.**

Layers 4 and 5 give five signals (`zx::signals`): AY played (1), paged (2),
probe (4), AY code (8) and paging code (16). Each combination has a
calibrated probability in `CALIBRATION`. Special paging points to the +2A.
Timex screen modes and ULAplus writes are reported as extras, never as a
machine.

## Calibration

The harness is `tests/machine_hint.rs`, `measure_against_tosec_tags`
(`#[ignore]`). It reads the collection and never writes to it:

    cargo test -p zx --release --test machine_hint measure -- --ignored --nocapture

Environment variables: `FERRITE_TAPES` (default /root/Downloads/Games/Games),
`FERRITE_SAMPLE` (per tag, default 300), `FERRITE_UNTAGGED` (default 4 ×
the sample), `FERRITE_EXT=tap` (one kind only), and `FERRITE_SIGNALS=file`
(per-tape signals as TSV).

Measured on 2026-12-07 over the 40,207 TAP/TZX files of the collection,
after the deliberate-paging rule above (the first measurement counted
every write that a 128K decodes as $7FFD, and every access to the AY's
ports). The sample is seeded:

| Tag | in the collection | sampled |
|---|---|---|
| (128K) | 2,751 | 300 |
| (48K-128K) | 6,621 | 300 |
| +2 / +3 / Pentagon | 31 | 31 |
| (16K) | 3,351 | 300 |
| untagged | 27,453 | 1,200 |

**The answer key.** Every name is hidden from the assessment as "tape.tap",
so the tag cannot be read and serves as the answer.

* "Better on a 128K": tagged (128K), (48K-128K), +2, +3 or Pentagon.
* "Not better": (16K) tapes, and untagged tapes counted as 48K, with one
  exception. An untagged tape that **played AY music in the 128K trial**
  counts as better: TOSEC leaves the tag off dual releases. 34 of the
  1,200 did this, among them Match Day II, 3D Snooker, Rex, SDI, Raw
  Recruit, Hopping Mad, and many hacks and homebrews that add AY music
  ([h San-San], [h Rajsoft], the Mojon Twins).
* The table below also gives the stricter key, where every untagged tape
  counts as 48K. That is a lower bound.

**The fit.** Each tape is weighted by its tag's share of the collection, so
the probabilities hold for a tape picked at random from it. Each cell gets
one extra "phantom" untagged 48K tape, so small cells stay modest. The
table is then made monotone: adding a signal never lowers the probability.

Rates per tag:

| Tag | tapes | TZX hardware | 128K trial | 48K probe | either trial | AY code | paging code | any signal |
|---|---|---|---|---|---|---|---|---|
| (128K) | 300 | 0.3 % | 61.7 % | 43.7 % | 66.3 % | 46.7 % | 75.0 % | 83.7 % |
| (48K-128K) | 300 | 0 % | 33.3 % | 41.0 % | 45.0 % | 42.0 % | 55.0 % | 72.7 % |
| +2/+3/Pentagon | 31 | 0 % | 45.2 % | 64.5 % | 67.7 % | 41.9 % | 32.3 % | 77.4 % |
| (16K) | 300 | 0 % | 0 % | 0 % | 0 % | 0.3 % | 0 % | 0.3 % |
| untagged | 1,200 | 0.2 % | 3.6 % | 4.2 % | 4.8 % | 3.4 % | 11.1 % | 13.6 % |

The deliberate-paging rule took the 48K probe off 10 of the 13 untagged
tapes where it fired alone (Ultimate's games, Elite's Commando and
Palace's Barbarian as hacked by Ziberov Oleg, Timex TS2068 versions), and
off 1.3 % of the (128K) tapes.

The table: tape counts per cell, the probability with every untagged tape
counted as 48K (lower bound), and the one used (`CALIBRATION`).

| AY played | paged | probe | AY code | paging code | 128K | 48K-128K | +2/+3/Pent | 16K | untagged (played AY) | P lower | P used |
|---|---|---|---|---|---|---|---|---|---|---|---|
|  |  |  |  |  | 49 | 82 | 7 | 299 | 1035 (0) | 0.077 | 0.07 |
| yes |  |  |  |  | 3 | 1 | 0 | 0 | 1 (1) | 0.520 | 0.76 |
|  | yes |  |  |  | 7 | 1 | 0 | 0 | 2 (0) | 0.557 | 0.55 |
| yes | yes |  |  |  | 2 | 0 | 0 | 0 | 0 (0) | 0.557 | 0.76 |
|  |  | yes |  |  | 2 | 7 | 0 | 0 | 3 (0) | 0.654 | 0.65 |
| yes |  | yes |  |  | 2 | 9 | 5 | 0 | 5 (5) | 0.654 | 0.93 |
|  | yes | yes |  |  | 5 | 0 | 0 | 0 | 0 (0) | 0.667 | 0.66 |
| yes | yes | yes |  |  | 0 | 0 | 0 | 0 | 0 (0) | 0.667 | 0.93 |
|  |  |  | yes |  | 4 | 12 | 3 | 1 | 5 (0) | 0.672 | 0.67 |
| yes |  |  | yes |  | 0 | 4 | 0 | 0 | 1 (1) | 0.672 | 0.82 |
|  | yes |  | yes |  | 0 | 0 | 0 | 0 | 0 (0) | 0.672 | 0.67 |
| yes | yes |  | yes |  | 0 | 0 | 0 | 0 | 0 (0) | 0.672 | 0.82 |
|  |  | yes | yes |  | 1 | 3 | 6 | 0 | 2 (0) | 0.672 | 0.67 |
| yes |  | yes | yes |  | 0 | 16 | 0 | 0 | 11 (11) | 0.672 | 0.96 |
|  | yes | yes | yes |  | 0 | 0 | 0 | 0 | 0 (0) | 0.672 | 0.67 |
| yes | yes | yes | yes |  | 0 | 0 | 0 | 0 | 0 (0) | 0.672 | 0.96 |
|  |  |  |  | yes | 21 | 42 | 0 | 0 | 97 (0) | 0.333 | 0.33 |
| yes |  |  |  | yes | 2 | 0 | 0 | 0 | 0 (0) | 0.520 | 0.76 |
|  | yes |  |  | yes | 31 | 3 | 1 | 0 | 2 (0) | 0.837 | 0.83 |
| yes | yes |  |  | yes | 5 | 0 | 0 | 0 | 1 (1) | 0.837 | 0.83 |
|  |  | yes |  | yes | 4 | 12 | 1 | 0 | 4 (0) | 0.726 | 0.72 |
| yes |  | yes |  | yes | 0 | 2 | 0 | 0 | 2 (2) | 0.726 | 0.93 |
|  | yes | yes |  | yes | 11 | 13 | 2 | 0 | 3 (0) | 0.837 | 0.83 |
| yes | yes | yes |  | yes | 16 | 2 | 2 | 0 | 2 (2) | 0.837 | 0.93 |
|  |  |  | yes | yes | 27 | 29 | 0 | 0 | 3 (0) | 0.907 | 0.90 |
| yes |  |  | yes | yes | 1 | 0 | 0 | 0 | 0 (0) | 0.907 | 0.90 |
|  | yes |  | yes | yes | 4 | 0 | 0 | 0 | 1 (0) | 0.907 | 0.90 |
| yes | yes |  | yes | yes | 13 | 3 | 0 | 0 | 0 (0) | 0.907 | 0.90 |
|  |  | yes | yes | yes | 7 | 13 | 0 | 0 | 6 (0) | 0.907 | 0.90 |
| yes |  | yes | yes | yes | 4 | 5 | 0 | 0 | 6 (6) | 0.907 | 0.96 |
|  | yes | yes | yes | yes | 23 | 13 | 1 | 0 | 1 (0) | 0.916 | 0.91 |
| yes | yes | yes | yes | yes | 55 | 28 | 3 | 0 | 5 (5) | 0.916 | 0.98 |

Against the first measurement, the probe alone went from 0.35 to 0.65 (it
no longer fires on stray writes), and probe + paging from 0.70 to 0.66.

The tags themselves are trusted at 98 % (`NAME_TAG`). They are the answer
key here, so they could not be measured against it.

### What the thresholds do

The studio defaults are: switch by itself at 90 % or more when the
evidence is firm, ask from 60 %, otherwise stay. Two sets of results are
shown. "Fitted" uses the table above on its own sample. "Held out" fits on
one half of the sample and tests on the other, in two folds. The held-out
numbers are the honest ones.

| Tag | tapes | switch (fitted) | ask (fitted) | switch (held out) | ask (held out) |
|---|---|---|---|---|---|
| (128K) | 300 | 50.7 % | 23.3 % | 40.0 % | 32.3 % |
| (48K-128K) | 300 | 40.0 % | 18.3 % | 28.7 % | 24.0 % |
| +2/+3/Pentagon | 31 | 35.5 % | 41.9 % | 25.8 % | 35.5 % |
| (16K) | 300 | 0 % | 0.3 % | 0 % | 0.3 % |
| untagged | 1,200 | 3.5 % | 1.8 % | 2.4 % | 2.5 % |

On top of these, a tape whose own tag decides is switched at 98 %. That
covers every tagged tape above when its name is not hidden, which is the
normal case.

**Wrong switches.**

* (16K) tapes: none out of 300.
* Untagged tapes: 42 out of 1,200 switched.
  * 31 of them played AY music in the 128K trial. Under the key above they
    are right.
  * 11 switched on code and trial evidence without AY music, at 90 to 91 %:
    Fireman Sam (1992), Time Out (Zafiro, 1988), Arcade Trivia Quiz
    Simulator, Football Manager World Cup Edition, Negy a Nyero, Wanderer
    3D, Cronopios y Famas (2013), Krpat (1995), Crazy Blaster (2020),
    Gyufas jatek and Pulse Warrior.
  * Several of those are known dual 48K/128K releases, for example Football
    Manager World Cup Edition. The rest were not checked by hand.
  * With every untagged tape counted as 48K, all 42 are wrong. That makes
    3.5 % of untagged tapes the upper bound on wrong switches.

### Known 48K titles

A check against famous 48K games, with names hidden and with their real
names: 177 TAP/TZX files of 40 titles in the collection (every release
without an alternate-dump mark): Atic Atac, Knight Lore, Sabre Wulf,
Underwurlde, Lunar Jetman, Alien 8, Jet Set Willy, Skool Daze, Chuckie
Egg, Ant Attack, Match Day, Manic Miner, Jetpac, Pssst, Cookie, Tranz Am,
Horace Goes Skiing, Hungry Horace, Chequered Flag, The Hobbit, The Lords
of Midnight, Doomdark's Revenge, Back to Skool, Pyjamarama, Everyone's a
Wally, Bomb Jack, Commando, Wheelie, Wanted: Monty Mole, Fred, Zzoom,
Penetrator, Daley Thompson's Decathlon, Hyper Sports, Saboteur!, Tir Na
Nog, Dun Darach, Beach-Head, Deathchase and Valhalla.

* Names hidden: all 177 score "48K, 93 %" (no signal).
* Real names: 157 score "48K, 93 %"; the 20 tagged (16K) score "16K, 98 %".
* None is in the ask band. Before the rule, Atic Atac scored "128K, 70 %"
  (stray writes: 1.3 million to $7EFD on the 48K, and bank 6 written on
  the 128K after a stray $5EFD), and Knight Lore, Sabre Wulf and
  Underwurlde "48K, 65 %" (stray $7EFD writes; Underwurlde's $BFFD writes
  without a register select read as "AY: probes").
* Stray writes remain as a note on Atic Atac, Knight Lore, Sabre Wulf,
  Underwurlde, Alien 8 and the Timex TS2068 releases of Horace and
  Penetrator.

The diagnostics behind this are in the same test file (`#[ignore]`):
`port_log` lists a tape's port accesses by instruction address, port and
value (`FERRITE_TAPE`, `FERRITE_MODEL`, `FERRITE_PORT=out:0000:8002`), and
`assess_list` assesses a list of files (`FERRITE_LIST`, `FERRITE_HIDE`).

### What did not work

* Timex screen modes (port $FF), as a machine. A (16K) tape (Hangman v1)
  and an untagged one (Rock'n Roller [h]) wrote Timex modes, and no Timex
  title was found. They are now only an extra.
* Paging code alone: 0.33. Many Game Kit-style 48K builds and 48K games
  lock the paging. It is never firm.
* Counting every write that a 128K decodes as $7FFD, and every access to
  the AY's ports, from any code: Ultimate's `OUT ($FD),A` hit both.
* Limiting deliberate paging to a plausible number of writes per frame:
  copies between banks page thousands of times a frame (Vulcan: 32,768
  writes in 23 frames), so the address and the value decide instead.
* From the earlier exploration: reads of the ROM's copyright text (16K
  games do it too), and "ends in the ROM on a 48K" (BASIC programs sit
  there legitimately).
* TZX files load turbo blocks in real time, so 60 s is not always enough.
  On TAP files alone, the 128K trial flags 78.7 % of the (128K) tapes; on
  all files, 62 %.

### Timing

Optimised build, four tapes at a time on a loaded desktop: the 128K trial
takes 135 to 150 ms per tape and the probe 132 to 143 ms (the first
measurement: 131 to 138 ms and 122 to 135 ms; the desktop's load varies). In the studio both run in parallel under a 0.3 s budget.
Over 2,131 tapes, 3 trials and 1 probe needed more than 0.3 s; such a
trial counts what it saw and is noted in the evidence. The static layers take microseconds to milliseconds,
depending on the tape's size.

## How a tape starts on the 128K

The Studio’s **Tapes on 128K models** setting controls the ROM and paging
state at load. The choices are 128 BASIC, USR 0 (48 BASIC with paging
available), and 48 BASIC with paging locked until reset. Auto checks TZX
hardware info, known game code requiring the lock, 128 BASIC commands,
paging code and the filename’s machine tag, in that order.

Knight Lore’s original tape reaches the control menu with paging unlocked.
Pressing **0** to start executes an output at `$B5F7` that puts `$7E` on
port `$7EFD`. The 128K decodes it as a paging write, selects bank 6 and
screen 7, and locks that mapping. Auto recognises the final game block on
the original and standard-speed recordings and enters 48 BASIC with
`$7FFD = $30`. The machine keeps its 128K timing and the game reaches the
first room. **Machine → Reload in 48 BASIC** selects the same mode for
other tape copies.

**Decided 2026-12-07, release 1.0.** When the studio or `ferrite
--headless` switches the machine to a 128K for a tape, the tape starts in
the 128K tape mode as set (Auto by default). Before, it always started in
128 BASIC. On Auto, a name tag that names the 16K or 48K too, such as
"(48K-128K)", now gives USR 0 unless steps 1 to 3 ask for 128 BASIC (reason
`Name48k128k`). A tag with only 128K-family machines still gives 128 BASIC.
The sweep's default policy (`ferrite-sweep --tape-policy`, `TapePolicy::STUDIO`)
is the same Auto rule. An explicit machine or tape mode (`--model`, the
Machine menu, the setting) is used as given.

**Measured** with ferrite-sweep (60 s of bot play after the load, `--threads
4`) on the 2,760 titles the sweep runs on a 128K-family machine:

| Policy | ok | not ok | became ok vs 128 BASIC | stopped being ok vs 128 BASIC |
|---|---:|---:|---:|---:|
| 128 BASIC always (the studio before) | 2,438 | 322 | – | – |
| USR 0 always | 2,230 | 530 | 83 | 291 |
| Auto, "(48K-128K)" gives 128 BASIC (the old rule) | 2,448 | 312 | 15 | 5 |
| **Auto, "(48K-128K)" gives USR 0 (chosen)** | **2,481** | **279** | **51** | **8** |

| Titles (ok) | 128 BASIC | USR 0 | old Auto | **new Auto** |
|---|---:|---:|---:|---:|
| (48K-128K) tagged, 1,380 | 1,232 | 1,228 | 1,232 | **1,265** |
| (128K) tagged, 697 | 615 | 417 | 615 | **615** |
| others, 683 | 591 | 585 | 601 | **601** |

* USR 0 for everything loses 198 (128K) titles: they need 128 BASIC's
  state.
* 2,521 titles are ok under at least one policy. New Auto gets 2,481 of
  them. It misses 32 that USR 0 runs and 8 that 128 BASIC runs (no title
  is in both groups).
* The 8 titles lost against "128 BASIC always":
  * Championship Golf (48K-128K): BASIC
  * Skateboard Kidz (48K-128K): reset
  * Stranded 2.5 (48K-128K): load error
  * Crete 1941: hang
  * Knight Lore 2: reset
  * Peter Beardsley's International Football: hang
  * Sapper: BASIC
  * Space Invaders (TC2048-TS2068): hang
* Three of the 51 gained titles are 3D-Tetris (two releases) and Back to
  the Future. Back to the Future returns from a ROM 0 statement with ROM 0
  still paged in 128 BASIC (docs/compat/SWEEP.md).

**The ask band** is the 240 titles where the assessment is 60-90 % sure. All
240 have the 128K as their best machine.

| Ask band, 240 titles | ok |
|---|---:|
| on the 48K | 200 |
| on the 128K, 128 BASIC | 201 |
| on the 128K, USR 0 | 199 |
| **on the 128K, Auto (either rule)** | **210** |

On the 128K with Auto, 21 titles are ok that fail on the 48K, and 11 fail
that are ok on the 48K. So the ask band keeps the assessment's best machine
(`--ask best`), and the studio's question keeps the 128K as the suggestion.

These policy runs used the emulator as it was after the tape-trap fixes
1 to 4 and the mid-pilot trap, the same binary for every policy. The full
sweep after all of the 2026-12-07 fixes is in docs/compat/SWEEP.md,
"Fixes".

## Hardware options

`Assessment::options` (src/option_hint.rs) lists the hardware options a tape
uses, strongest first, with the same kind of evidence as the machine: each
option has a confidence, `firm`, and evidence items with a weight (0 for a
note). Only options with some evidence appear.

| Option | id | TZX hardware block (type, id) | Name | Ports in the trials (the program's only) | Code |
|---|---|---|---|---|---|
| AY on a 16K/48K | `ay48` | sound 0, 4 (Melodik, ACB), 5 (ABC); only when no 128K-family computer runs the tape | `[AY]`, `[AY Music]`, `[Melodik]` | the 48K probe: deliberate AY access in 25+ frames (strong) or at all (weak) | none |
| TurboSound | `turbosound` | none in the spec | `[TurboSound]` | OUT $FFFD of $FE, then a non-zero volume (R8-R10) on that second AY: 25+ frames (strong), once (weak) | `LD A,$FE` and `LD BC,$FFFD`, then `OUT (C),A`: a note |
| Specdrum | `specdrum` | sound 3 | `[Specdrum]` | OUT to port $xxDF: 256+ writes of 32+ values (strong), 16+ of 4+ (weak) | none |
| Covox | `covox` | sound 7 | `[Covox]` | OUT to port $xxFB, the same rule | none |
| ULAplus | `ulaplus` | none in the spec | `[ULAplus version]`, `[ULAplus Support]`, "ULA+" in the title (not "No ULA+") | 8+ distinct palette entries and the palette mode on (strong); either alone (weak) | `LD BC,$BF3B`+OUT, then `LD BC,$FF3B` or `LD B,$FF`: 85 % without trials |
| Kempston mouse | `kempston_mouse` | mouse 1 (the AMX mouse, 0, is not emulated) | `[Kempston Mouse]` | IN from both $FBDF and $FFDF (X and Y): in 25+ frames (strong), at all (weak); one port alone is a joystick read | `LD BC,$FBDF` and `LD BC,$FFDF`: a note |
| Light gun | `light_gun` | controller 1 (ZX light gun), 3 (Defender) | `[lightgun]`, `[light gun]`, `[gunstick]` | none (guns read EAR, keyboard or joystick ports) | none |
| Joysticks | `kempston`, `cursor`, `sinclair1`, `sinclair2`, `fuller` | joystick 0-4 | `[kempston]`, `[cursor]`, `[Sinclair Joystick]`, `[fuller]` | Fuller only: IN from port $xx7F in 25+ frames | none |
| Issue 2 keyboard | `issue2` | the 48K Issue 1 (computer 2) runs it and the 48K (1) does not | `[Issue 2]` | none | none |
| DivMMC | `divmmc` | storage 0x16 (DivIDE: the same esxDOS) | `[DivMMC]`, `[esxDOS]` | none | none |
| Beta 128 | `beta128` | storage 5 (TR-DOS) | `[TR-DOS]`, `[Beta 128]` | none | none |
| Interface 1 | `interface1` | storage 0 (Microdrive), serial 0, network 0 | `[Microdrive]`, `[Interface 1]` | none | none |
| Printer | `printer` | printer 0 (ZX Printer) | `[ZX Printer]`, `[printer]`, `[Alphacom]` | none (a printer driver's few values on $FB do not make a Covox) | none |

The weights: the TZX block's "uses" is certain (1.0, firm); "runs with",
"runs but does not use" and "does not run with" are notes. A name tag is
98 % (`NAME_TAG`), firm. A strong port signal is 95 % (`OPTION_STRONG`),
firm; a weak one 70 % (`OPTION_WEAK`), an offer. Only ULAplus's code
pattern counts, at 85 % (`OPTION_CODE`, an offer), and only when no trial
ran: the trials confirmed 627 of the 727 tapes it fires on. The other
patterns are notes: the trials confirmed none of the 63 tapes with
TurboSound's select (players select the second AY every frame to be safe
on one AY and leave it silent) and 11 of the 178 with the mouse's ports.
No pattern is used for the DACs or the Fuller joystick: `OUT (n),A` and
`IN A,(n)` of $DF, $FB or $7F are too common.

A tape that belongs to a game project gets notes only (confidence 0): the
project decides its hardware. hwtest probes every device on purpose.

**Frontends only ever turn options on, never off.** The studio
(app/automodel.rs, `option_plan`) follows the machine's setting and
thresholds: with Auto, a firm option at `switch_at` (90 %) is turned on by
itself, with a message; anything from `ask_from` (60 %) is offered ("This
game drives a Specdrum: turn it on?"). Ask only offers; Never does nothing.
A light gun, an interface or the printer is only ever offered, never
attached by itself (the interfaces need their ROM; accepting one opens its
panel if the ROM is not chosen yet, and loads the tape again). A joystick
sets what gamepads act as (the arrow keys are left alone), only the
strongest, and only while the user has chosen none (gamepads as the
default Kempston, the arrow keys as cursor keys). The AY for the 48K seen in
the trials stays with the existing AY offer; the option adds TZX and name
evidence. Options on already are left alone. Detect offers the options and
turns none on. For a tape whose name or hardware block decides the machine,
the trials run anyway, after the tape starts loading, for the options.
`ferrite --detect` prints them (`"options"` in the JSON), and the ferrite-ai
`machine_hint` tool lists them; its `load_file` turns on the firm machine
options at 90 % (never one off) and names the others.

### Option calibration

The harness is `measure_options` in `tests/machine_hint.rs` (`#[ignore]`,
`FERRITE_OUT=file`). It reads the collection and never writes to it. Phase
1 reads every tape (40,207 TAP and TZX files, 40,170 readable) for its
hardware block, its tags and its code. Phase 2 runs both trials on the
positives (every tape with an entry, a tag or a code hit: 1,067) and on the
seeded samples: 300 (16K), 1,200 untagged, 300 (128K) and 300 (48K-128K).
Run on 2026-12-07; four minutes on four threads.

**Positives in the collection.** 160 of the 19,172 TZX files have a
hardware block. Their non-computer entries are all joysticks and the AY,
plus two light guns: Kempston "uses" 22 and "runs" 57, Sinclair 1 9 and 13,
cursor 5 and 34, Sinclair 2 1 and 46, Fuller 1 "uses" (Golden Axe), AY
"uses" 3 on 48K-only tapes and 9 that are the 128K's AY (notes), and the
ZX light gun "runs" 2. No tape names a Specdrum, a Covox, TurboSound,
ULAplus, a mouse, a disk or storage interface, a printer, or the Issue 1.
Tags: `[lightgun]`/`[gunstick]` 42, `[kempston]` 7, ULAplus 4 (plus "No
ULA+", excluded), `[AY]`/`[AY Music]` 3, `[Sinclair Joystick]` 1. There is
no Specdrum, Covox, TurboSound or Fuller tag, so those options' hit rates
come from the synthetic tapes only.

| Option | Hits on the positives | Fires on (16K) | untagged | (128K) | (48K-128K) |
|---|---|---|---|---|---|
| AY on a 48K (48K probe) | metadata 6 of 6; ports on 2 of 3 tags (Pengo Quest [AY] checks for a 128K first), 0 of 3 TZX | 0 | 1.6 % strong, 0.6 % weak | 6.3 %, 7.0 % | 10.3 %, 5.0 % |
| TurboSound | none in the collection | 0 | 0 | 0.3 % (1) | 0 |
| Specdrum | none in the collection | 0 | 0 | 0 | 0 |
| Covox | none in the collection | 0 | 0 | 0 | 0 |
| ULAplus | 4 of 4 tags, strong | 0 | 1.3 % | 5.0 % | 5.3 % |
| Kempston mouse | 2 strong, 9 weak (code hits) | 0 | 0 | 0 | 0 |
| Fuller (ports) | 0 of 1 TZX (Golden Axe asks in a menu; its TZX entry decides) | 0.7 % (2) | 0 | 0 | 0 |

What fires, by hand:

* **AY on a 48K.** The probe's firings are games that write the AY on a
  48K, as AY interfaces expect; the studio leaves them to the existing AY
  offer (the option itself only adds TZX and name evidence).
* **TurboSound.** The one firing is Demo Mania (2009, 4th Dimension), a
  Russian scene demo that gives the second AY a volume on the 48K probe;
  probably real. Before the volume rule, the select alone fired on more
  than 30 modern games (MPAGD-era players are TurboSound-safe).
* **Specdrum and Covox.** Nothing reaches the thresholds. Below them: the
  JSW 128K hacks write $DF once, Shoot Redux writes $DF and $FB 40 times
  with one value, and Pssst (16K) writes $FB 2,211 times with one value.
* **ULAplus.** Every firing writes all 64 palette entries and switches the
  palette mode on: games with ULAplus support. They are 2009-and-later
  homebrew (MPAGD, Mojon Twins and others), plus four untagged 1980s
  re-dumps with the same palette code: Everyone's a Wally [a], World Series
  Basketball, Auf Wiedersehen Monty [a2] and Lemmings [h The Humans],
  probably ULAplus patches. None is a 16K tape. Turning ULAplus on shows
  the palette the game sets; a game that sets none looks the same.
* **Kempston mouse.** Strong: Clash of Tanks (2023) and Figus (1998), which
  read X and Y every frame. Weak (offers): 11-a-Side Soccer [GS], BORSCH,
  Sea Dragon and ZX Football Manager 2005, which read X and Y a few times
  (looking for a mouse). Bumpy, Cred Breaks Out and Kong's Revenge read one
  of the ports every frame (a Kempston joystick read at $xxDF) and no
  longer fire.
* **Fuller.** The two 16K firings are Arcadia (1983) [a] and [a2], which
  read $7F every frame, probably its Fuller support. Reads in a few frames
  no longer count: the Alkatraz loaders read $7F 2 to 6 times.

**Known 48K titles.** The 177 files of the known-48K list (see "Known 48K
titles") turn no option on: their options lists are empty.
