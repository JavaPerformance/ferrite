# Compatibility sweep (roadmap stage S3)

Status: **done** for this round (2026-12-07). The full run, the analysis,
the cross-checks and the test suites are below. The results are in
`tmp/compat/`, which is not part of the source.

**Release update, 9 December.** The fast-load default now handles every recording in the remaining 11-file comparison via selective signal loading. See [the 11-recording result](#release-behaviour-for-the-11-recordings-2026-12-09). The desktop Open dialog, project browser and sweep now accept SLT snapshots.

## Summary

* **14,939 titles** swept: one file per title from 68,791 files in the
  TOSEC collection. 400 non-game titles were skipped.
* **38 min** wall time on 4 threads at `nice 10`, run in 5 chunks.
  7,983 s of CPU time, 1.62 million emulated seconds.
* **86.3 % ok** (12,897).
  * basic 1,336, hang 330, reset 207, load-error 113, file-error 30,
    crash 16, needs-key 10, panic 0.
  * Most basic results and many resets come from the random bot or from
    BASIC programs. They are not emulator faults.
  * Excluding those, **3.6 %** of TZX titles fail.
* **Z80 and ULA suites:** every suite on this machine passes, or matches
  real-hardware photos. The only exceptions are known and documented
  (see [Test suites](#test-suites)).
* **The largest fixable loss is policy, not emulation.**
  * The studio starts a switched (48K-128K) tape in 128 BASIC.
  * Re-run in 48 BASIC (USR 0), **80 of 294** failing 128K tape titles
    work.
* **Confirmed emulator bugs found:**
  * two ROM-trap fidelity bugs, which break protected loaders;
  * a `.z80` header case that refuses 19 titles;
  * a strict TZX version check that refuses 6 titles.
  * See [Suspected bugs](#top-20-suspected-emulator-bugs-ranked).
* **Fixed the same day** ([Fixes](#fixes-2026-12-07-for-release-10)):
  * the four confirmed bugs and 11 more, mostly in the ROM-loader trap,
    each with a regression test;
  * the 128K tape start: (48K-128K) tapes now start in USR 0.
  * Swept again: **12,974 ok** (86.8 %, +77). 209 titles became ok and 132
    stopped being ok.
  * Accuracy suites unchanged.
  * 27 titles are still ok only through the real signal. The load gives
    the same program, but the trap returns a few T-states from the ROM.

## How to re-run (one command)

```sh
cd /root/thingy/ferrite && CARGO_TARGET_DIR=target/agent-sweep nice -n 10 \
  cargo run --release -j 4 -p zx-sweep -- all --fresh --threads 4
```

`all` runs four steps: select, run, report and the contact sheets. It writes
to `tmp/compat/` (`--out DIR` to change). The run appends to
`<out>/full/results.jsonl` and resumes from it. `--stop-after SECONDS`
splits it into chunks that stop on their own. This round used
`run --out tmp/compat/full --threads 4 --stop-after 530` five times, then
`report --out tmp/compat/full`.

Other subcommands:

* `pilot`: a sample plus hand-picked titles.
* `one FILE [--machine 48k|128k|...] [--tape-mode usr0|basic128]
  [--no-traps] [--no-accel] [--load trap|exact]`: one file with full
  detail, including the host time the load took.
* `--load trap|exact` (any run): load through the ROM trap (the
  default) or through the real signal with edge acceleration. Each
  record has `load_host_ms`, the host time from opening the file to the
  first frame of the play clock.
* `tests`: the third-party test programs (see below).
* `report`: tables and sheets from `results.jsonl`.

No cron or scheduling. Run it by hand before a release.

## What it does

`ferrite-sweep` (crate `crates/zx-sweep`, not built by default) takes the
TOSEC-named game collection in `/root/Downloads/Games/Games`. The tool only
reads there; it never writes. It picks one file per title, and for each:

1. **Chooses the machine** with `zx::assess` (the full trial budget, one
   thread), the way the studio does (`crates/zx/MACHINE_CHOICE.md`).
   * From a 48K, it switches when the choice is firm and at least 90 %
     sure ("switch").
   * 60-90 % is the studio's "ask" band, where the studio would ask the
     user. The sweep runs the assessment's best machine, and all 240
     ask-band titles were 128K.
   * A 16K/48K stays 48K ("stay").
   * The file's format or TZX hardware block decides ("certain").
   * A TOSEC name tag decides ("tag").
   * A 128K-family tape that the sweep switches to starts as the studio's
     Auto tape mode decides (`zx::tape_start`; `--tape-policy`). Until
     2026-12-07 both started every such tape in 128 BASIC. See "Fixes".
2. **Loads it headless** with the studio's defaults:
   * ROM-trap fast loading;
   * edge acceleration for custom loaders;
   * auto play;
   * unlimited frame skip while loading;
   * no sound output.

   Emulation is the cycle-exact core at 1x. (The studio's fast engine is
   used only with turbo above 1x, so a default user never sees it; the
   sweep tests the default path.)
3. **Plays 60 emulated seconds** after the load ends. The load ends when
   the tape has been stopped for 4 s, or at its end. Play uses a
   deterministic random-input bot (seed = FNV hash of the file; the
   environment variable `FERRITE_SWEEP_SEED=N` gives it other keys, to
   tell the bot's luck from the emulator).
   * The bot sends Kempston joystick bursts, game keys (QAOP, digits,
     SPACE, ENTER, ...) and any key. It never presses CAPS+SPACE or
     shifted combinations.
   * When the screen has been still for 3 s, it re-presses the last inputs
     (a pause key). Then it tries every key and joystick direction once.
   * The bot does not press while the tape is playing (a multi-load).
   * Nor while the ROM's loader (LD-BYTES, $0556-$0604, 48 BASIC ROM
     paged) reads a tape that has blocks left, even after a "stop the
     tape" sign: SPACE there is BREAK. At the end of the tape it does
     press (a program waiting for a tape that never comes). Round 2.
4. **Classifies** the run from the emulator's state (see below), records
   the evidence, and takes screenshots at 5, 20 and 60 s of play.

Limits per file:

* 1500 s of emulated loading (Mystical's 128K load takes about 1400 s);
* 40 s for the tape to start;
* 120 s of host time.

**Cross-checks.** A file that does not end ok is run again with one thing
changed. The result goes in the `checks` column, and a tag is added when the
change makes it work:

* through the real tape signal instead of ROM traps (`ok-without-traps`);
* on the 48K, when a 128K-family machine was chosen (`ok-on-48k`);
* on the assessment's best machine, when the sweep stayed on the 48K
  (`ok-on-best`).

How to read them:

* A failure before play that goes away without traps points at the trap.
* One that goes away on the 48K points at the 128K emulation or at the
  machine choice.
* After the bot's presses, the timing differs between runs, so a
  bot-dependent failure can change for no deeper reason.

## Outcomes and rules

The rules look at the machine state, sampled every 5 frames: PC, SP, IFF1,
HALT, which ROM is paged, tape position, keyboard reads and the screen hash.
They also read the screen's text in the ROM font, normal and inverse. The
earliest trouble wins.

| Outcome | Rule |
|---|---|
| **load-error** | "Tape loading error" (report R) or a loader's own error text; a reset (copyright line) while the tape is midway; a BASIC report while loading, before the tape's end; the tape never started (40 s); the load never finished (cap) |
| **basic** | a ROM report after the game started (or once the tape is at its end); the 48 BASIC editor waiting for a key for 3 s (its error handler ED-ERROR on the error stack, not an INPUT) |
| **reset** | the ROM copyright line or the 128K start menu after the game started (or right after the tape's end); the 48K ROM's start-up RAM check running |
| **crash** | HALT with interrupts off for 1 s or more; PC in the 48K ROM's free space ($386E-$3CFF, all $FF) for 2 s |
| **hang** | the screen (bitmap, attributes, border) unchanged for 20 s of play despite the bot's presses (including its every-key pass) |
| **needs-key** | a still screen with "stop the tape"-style text near the freeze, or the load cap reached at such a prompt |
| **ok** | none of the above |

Tags add detail:

* `after-key`: a press in the 2 s before the drop;
* `basic-program`: the PC was in the ROM for most of play, which means a
  BASIC program;
* `program-ended`: report 0;
* `mid-tape`;
* `frozen-from-load`;
* `busy`: the frozen program runs more than 64 bytes of code;
* `ram-check`;
* `reset-in-load`;
* `right-after-load`;
* `never-finished`;
* `di-halt`;
* the cross-check tags above.

Unit tests (`crates/zx-sweep/tests/classifier.rs`) check the classifier on
synthetic programs: reset, DI+HALT, a frozen screen, report R, a BASIC
report, the editor and a busy loop. They also include a smoke test on the
repository's own tapes.

## Selection

* 68,791 files in 13,937 directories.
* Formats run: TZX, TAP, CSW, Z80, SZX and SNA. 16,456 disk images and
  files in other formats were skipped.
* Titles are grouped per directory by TOSEC title, with versions such as
  "v1.1" and the "- 48K"/"- 128K" suffixes folded together, and by original
  release (year, publisher). Re-releases join an original from the same or
  an earlier year.
* The representative for each title is chosen in this order:
  * a plain dump (no [a]/[h]/[t]/[cr]);
  * TZX over TAP over snapshots;
  * the 48K version unless only a 128K one exists;
  * side A.
* Non-game material is skipped and counted, by TOSEC name: game demos
  "(demo)", magazines, utilities and demoscene productions.

Result: **14,939 titles**:

| Format | Titles |
|---|---:|
| tzx | 9,002 |
| tap | 4,414 |
| z80 | 1,371 |
| sna | 122 |
| szx | 29 |
| csw | 1 |

Non-game titles skipped: 261 game demos, 40 magazines, 99 utility or
demoscene titles.

## Pilot (367 files: 300 sampled + 67 hand-picked well-known titles)

The pilot took 57 s wall on 4 threads (0.6 s CPU per file). First-pass
outcomes: ok 295, basic 41, load-error 16, hang 8, reset 7. Looking at the
screenshots and traces of each outcome led to these fixes:

* The bot pressed keys while a multi-load was playing the tape, and R-Type
  and SWIV then stalled at "searching". The bot now presses nothing while
  the tape plays.
* Firebird BleepLoad games (Chaos, Mad Nurse, Bubble Bobble) call the ROM's
  key routines themselves, which looked like the BASIC editor. The editor
  rule now also requires ED-ERROR on the error stack.
* 16K type-ins from books ("Rainbow Book of BASIC Programs", magazine
  listings) end on "0 OK, 0:1" straight after loading, because they were
  saved without an auto-start line. They are now basic + `program-ended`,
  not load-error.
* Starglider on the 128K ran in $386E+ of the 128K's 48 BASIC ROM, which
  holds code there. The free-space rule now checks that the ROM really is
  $FF.
* Jet Set Willy and Elite reset after the bot gave a wrong copy-protection
  code (colour card, Lenslok). This is expected and listed as such.

## Results

### Outcomes

| set | titles | ok | load-error | basic | reset | crash | hang | needs-key | file-error | not ok % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **all** | 14939 | 12897 | 113 | 1336 | 207 | 16 | 330 | 10 | 30 | 13.7 |
| 48k | 12101 | 10429 | 55 | 1249 | 138 | 10 | 212 | 8 | 0 | 13.8 |
| 128k | 2760 | 2426 | 57 | 85 | 67 | 6 | 117 | 2 | 0 | 12.1 |
| pentagon | 18 | 14 | 1 | 0 | 2 | 0 | 1 | 0 | 0 | 22.2 |
| plus2 | 12 | 11 | 0 | 1 | 0 | 0 | 0 | 0 | 0 | 8.3 |
| plus3 | 10 | 10 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0.0 |
| plus2a | 7 | 6 | 0 | 1 | 0 | 0 | 0 | 0 | 0 | 14.3 |
| tc2048 | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0.0 |
| (unopened) | 30 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 30 | 100.0 |
| tape | 13417 | 11629 | 113 | 1158 | 183 | 15 | 299 | 10 | 10 | 13.3 |
| snapshot | 1522 | 1268 | 0 | 178 | 24 | 1 | 31 | 0 | 20 | 16.7 |

There were no panics.

The most common tags:

| Outcome | Tag | Count |
|---|---|---:|
| basic | `after-key` | 756 |
| basic | `basic-program` | 696 |
| basic | `program-ended` | 605 |
| basic | `mid-tape` | 326 |
| reset | `after-key` | 184 |
| reset | `ram-check` | 168 |
| basic | `editor` | 161 |
| hang | `busy` | 150 |
| hang | `frozen-from-load` | 101 |

Cross-check tags:

| Tag | Count |
|---|---:|
| `ok-on-48k` | 115 |
| `ok-without-traps` | 86 |
| `ok-on-best` | 2 |

Of the 86 `ok-without-traps` results, 39 had their trouble before play.

### How often the machine choice was uncertain, and whether it mattered

The ask band covers 240 titles (1.6 %). The assessment's best machine was
the 128K for every one of them.

| band | machine run | titles | not ok | not ok % | bot/BASIC | **other failures** | of those ok on the 48K |
|---|---|---:|---:|---:|---:|---:|---:|
| stay | 48k | 9200 | 1061 | 11.5 | 821 | **2.6 %** | – |
| certain | 48k | 1257 | 196 | 15.6 | 130 | 5.3 % | – |
| certain | 128k | 284 | 41 | 14.4 | 25 | 5.6 % | 0 |
| tag | 48k | 1644 | 415 | 25.2 | 397 | 1.1 % | – |
| tag | 128k | 1962 | 229 | 11.7 | 70 | **8.1 %** | 82 |
| switch | 128k | 274 | 26 | 9.5 | 14 | 4.4 % | 12 |
| **ask** | 128k | 240 | 38 | 15.8 | 18 | **8.3 %** | **20** |

("bot/BASIC" = tagged `after-key`, `basic-program` or `program-ended`.)

**Yes: uncertain titles fail more.** After removing bot and BASIC drops,
8.3 % of the ask band fail, against 2.6 % of the titles that stay on the
48K and 4.4 % of the confident switches.

* **20 of the 38** failing ask-band titles work on the 48K. For about one
  ask-band title in 12, the 48K was the better answer.
* The tag band on the 128K is just as bad (8.1 %, 82 fixed by the 48K).
* Both are mostly the 128 BASIC start, described next.

### The 128 BASIC tape start (policy, not an emulator bug)

All 294 failing 128K-family tape titles were re-run on the 128K in 48 BASIC
(`--tape-mode usr0`). The results are in `tmp/compat/full/check-128k-usr0.tsv`.

**80 became ok:**

| Group | Became ok |
|---|---:|
| (48K-128K) tagged | 49 |
| (128K) tagged | 12 |
| others | 19 |

| Result before | Became ok |
|---|---:|
| hang | 29 |
| reset | 21 |
| load-error | 20 |
| basic | 8 |
| crash | 2 |

Mechanisms seen:

* **ROM 0 left paged.** Back to the Future (traced) runs a BASIC statement
  through the ROM. Under 128 BASIC, ROM 1 hands the statement loop back to
  ROM 0. ROM 0's LINE-END (`RET NZ` at ROM 0 $186E) then returns into the
  game with ROM 0 still paged, and the game's next ROM call crashes. The
  real ROMs do the same.
* **The keypad scan in the interrupt.** With FLAGS bit 4 set (128 BASIC),
  ROM 1's IM 1 handler ($386E) runs the 128K keypad scan ($3A42). 48K
  games that overwrite $5B00-$5BFF or depend on interrupt length then hang
  inside it. Examples: Battlecar Marauder, Blizzard Pass, Legend of the
  Amazon Women and Starglider, all fixed by USR 0.
* **Loaders at $5B00.** Code Masters loaders at $5B00 (Super Robin Hood,
  Fruit Machine Simulator) collide with 128 BASIC's use of that area. They
  are fixed by USR 0.

Examples fixed by USR 0:

* ATF
* Project Stealth Fighter
* Skull & Crossbones
* Barry McGuigan
* Back to the Future
* Dandy
* Transmuter
* Super Stunt Man
* Professional Snooker Simulator
* Cup Football
* Sol Negro
* Star Runner
* Sigma 7

**Recommendation** (for main and the detection agent, who own the policy):

* Start a (48K-128K) tape in 48 BASIC (USR 0), or in 128 BASIC only when
  the tape needs 128 BASIC (PLAY, the RAM disk).
* Treat the ask band as "stay on the 48K".

**Adopted 2026-12-07** (see "Fixes"): the first point became the Auto
rule. The ask band keeps the 128K: measured with Auto, 210 of its 240
titles are ok on the 128K, against 200 on the 48K
(`crates/zx/MACHINE_CHOICE.md`).

## Failure classes (with examples and evidence)

The number in brackets is how many files the title has in the collection,
which shows how popular it is.

**1. basic: BASIC programs and the bot (1,336).** These are not emulator
faults.

* `after-key` (756): the bot's input stopped a BASIC program, for example
  INPUT given nonsense or a quit key.
* `program-ended` (605): "0 OK", type-ins without an auto-start line.
* `basic-program` (696): the program is in BASIC.

87 drops are from machine code with none of those tags. Examples:

* A to snad ne: the editor after report ?, same with the real signal.
* Bitwa o Wyspe II: report 2.
* Special Operations [6]: "D BREAK - CONT repeats, 6610:4", same with the
  real signal.
* Collywobbles [5]: report D.
* El Gerente: "2 Variable not found, 1000:1".
* Zodiac Strip: the editor.
* Birdy [5]: report L; ok with the real signal.
* Afterburner (MCM, 128K): "D BREAK"; ok with the real signal. This is a
  bot SPACE press during a LOAD (BREAK).

**2. hang, a tape-wait (100):** the program polls EAR in a tight loop
(up to 5 million reads) while the tape is stopped or at its end.

* Forgotten Worlds [12]: traced. The tape is at block 17/17 when the
  game's loader starts waiting.
* Stormlord II [28]
* Moonwalker [11]
* Strider II [10]
* Dragon Spirit [9]
* Ninja Spirit [9]
* P-47 [11]
* Ramparts [15]
* Thunderceptor [7]
* Knight Rider [11]
* TT Racer [7]

85 of the 100 hang the same way through the real signal. 14 of the 128K
ones work on the 48K.
Most are multi-loads where the tape ran past the part the game wants, or
where the game needs the tape turned over. A user would stop or rewind the
tape, but the sweep cannot. A few are auto-play gaps (bug 5) or loader
problems (bug 10).

**3. hang, other (230): the bot cannot get further.**

* Dizzy 3 [30]: the screenshots show it sitting in its inventory menu.
* Text adventures waiting for words: Starship Quest, Journey's End,
  Se-Kaa of Assiah.
* Light-gun games: Lord Bromley's Estate and Q's Armoury, from the Magnum
  Light Phaser pack.
* Heroes of the Lance [11]: a key menu.
* The 128 BASIC keypad hangs in the section above.

**4. reset (207).** 184 of them are `after-key`:

* the bot gave a wrong protection answer (Jet Set Willy colour code,
  Elite Lenslok);
* a "quit" key;
* a bad move in a BASIC program.

Resets not caused by a key:

* Match Day II [17]: right after loading at 5.3 s on the 128K. It also
  resets in USR 0 and through the real signal, and is ok on the 48K. See
  bug 12.
* Alien Syndrome [12] (ask band)
* Skull & Crossbones [12]
* Blinky's Scary School [9]
* Egghead to the Rescue [9] (ask band)
* Astro Marine Corps L1 [8]
* S.A.S. Combat Simulator [6]
* Space Rider Jet Pack Co. [5]
* Thunderbirds L4 [4]

**5. load-error (113).** 58 resets while loading, 13 report-R or
loader-error texts, 13 loads that never finished.

Resets while loading:

* NeverEnding Story [23]: bug 1.
* Hyper Active [12]: bug 2.
* Thunder Blade [14]: bug 6.
* Sol Negro [17], Barry McGuigan [15], Dandy [11], Back to the Future
  [13]: the 128 BASIC start.
* Shadow Warriors [15]
* Monty is Innocent [12]

Loading errors in both modes (bug 11):

* Switchblade [13]: "TAPE LOADING ERROR" on the 128K, on the 48K and
  through the real signal.
* Escape from Krakatoa [7] and Krakatoa [2]: "Loading Error - Rewind
  Tape."
* Out of the Shadows [5]
* Flying Train [4]
* Star Attack II
* Spatial Mission 1

Loads that never finished by the 1500 s cap:

* Airborne Ranger [9]
* Twin World [8]
* Rock 'n Roll [7]
* Superman [6]
* Turbo Out Run [5]
* Final Fight [3]
* Night Hunter [3]
* Rescue from Atlantis (3,977 blocks)

**6. crash (16)**, all DI + HALT.

* Seven are at $1303, the ROM's MAIN-4 HALT. A program returned to BASIC
  with interrupts off; a real machine stops there too.
  * Timex programs: Cyclepath, Bugaboo (Timex release), Salto da Morte.
  * Others: Jail Break, Killer 3, Berzerk 2016, Alien Serch.
* Xadrez is a TC2068 title, which needs a machine Ferrite does not
  emulate.
* The rest are 128K:
  * Xenophobe [12]: $032C.
  * Out Run Europa [8]: $CE62.
  * Pro Tennis Simulator [3]: $D95C.
  * Indiana Jones 3 [4]: $5B0C.
  * Star Runner and Sigma 7 were fixed by USR 0.

**7. needs-key (10):** "STOP THE TAPE" prompts. Examples: The Sealed City,
Treble Champions, The Hit Man, Day of the Match, Golf (Microparadise), The
Great Western. ESWAT [4] shows "PLEASE STOP THE TAPE" while the tape keeps
playing; auto-play has no reason to stop it.

**8. file-error (30):**

* 19 are `.z80` files with hardware type 9 (bug 3). Examples: 21 Ochko,
  Caves of Mystery!, Colour Cells, Colour Lines, Retro Fighter.
* 6 are TZX files with a non-1 major version but valid blocks (bug 4).
* 5 are truncated or corrupt files:
  * Summer Games (unknown block $9F);
  * Summer Games II (overrun);
  * Tusker (block $0C);
  * The Very Big Cave Adventure (overrun);
  * Crap Galge Game (truncated .z80).

  These titles have other dumps. The selection could fall back to the next
  file of the title.

## Top 20 suspected emulator bugs (ranked)

Confidence:

* **confirmed**: the mechanism was traced in this session;
* **likely**: the evidence isolates one feature;
* **open**: needs a trace.

These were reports when the sweep ran. Items 1-9 and 18 have since been
fixed or explained, and item 12 is not an emulator bug: see
[Fixes](#fixes-2026-12-07-for-release-10).

1. **confirmed: the LD-BYTES trap stops one byte short when the request
   is longer than the block.**
   * The ROM stores the block's last byte, the checksum, as data. IX and
     DE then advance one more before LD-BYTES times out and returns A=$00,
     F=$50.
   * The trap stops at the data length. Traced on NeverEnding Story:
     * trap: IX=$AB3D, DE=$5443;
     * real signal: IX=$AB3E, DE=$5442.

     The game resets with the trap and loads through the real signal.
   * In Starstrike II, $4000 + $1C3E = $5C3E, so the missing byte is the
     high byte of ERR_SP: the protection's error redirect.
   * Found in 6 of the 86 trap-sensitive tapes: NeverEnding Story [23],
     Starstrike II [10], Loco-Motion, GUP, The Warren, Scaramouche.
   * Location: `crates/zx/src/machine.rs` `load_trap`, the copy loop
     bounded by `data_len`.
2. **confirmed: the LD-BYTES trap runs when SP is in ROM.**
   * Hyper Active (Sinclair User, 2 files) calls $0556 with SP=$1AC8 and
     later with SP=$0066.
   * On a real machine, LD-BYTES's `CALL LD-EDGE-1` cannot push its return
     address, so the first RET pops a ROM word ($0622, then $FFFF): an
     obfuscated jump. The trap loads a whole block instead, then resets.
   * Fix: decline the trap unless SP-6..SP-1 is RAM (`rom_trap`).
3. **confirmed: `.z80` version 2 (23-byte extended header) with hardware
   type 9 (Pentagon) is refused.** 19 titles fail to open. The `ext_len ==
   23` branch of `crates/zx/src/snapshot.rs` (~line 311) accepts only 0-4.
   The `.z80` spec gives values 7-15 the same meaning in v2 and v3.
4. **confirmed: a TZX with a major version other than 1 is refused even
   though its blocks parse.**
   * `crates/zx-tape/src/tzx.rs:34`.
   * 6 titles: H.A.T.E. (SU covertape), Legend of Avalon, Murder!,
     Paranoid Pete, Apocalyptic Asteroid Bombardment Death 2, Len's
     Chuntey Challenge.
   * The version bytes are 10.1 and "x1"; the block chain parses
     cleanly. Accepting any major version with a warning would open them.
5. **likely: auto-play never restarts a tape that a trap stopped, when the
   program's own loader polls EAR without counting edges in B.**
   * After a trapped block followed by a standard block, `rom_trap` stops
     the tape. Loader detection (Fuse's heuristic) only starts it again
     for INC/DEC B loops.
   * Gold Mine [8] spins at $5B28-$5B2C (5 million reads); Touchdown USA
     at $5B19-$5B25; Letris at $5B28-$5B2C. Gold Mine and Touchdown USA
     are ok through the real signal.
   * Fix idea: also start on a sustained EAR polling rate.
6. **likely: Thunder Blade (U.S. Gold) on the 128K fails only with traps.**
   * The custom loader fails on block 3: a 47,631-byte turbo block with a
     140-pulse pilot.
   * It is ok through the real signal and ok on the 48K with traps.
   * Memory matches at the start of block 3, and copying the real-signal
     registers does not help. So this is the loader's timing against the
     tape after a trap.
7. **open: trap-only failures before play, without a cause yet.** These
   are ok through the real signal and reset during or just after loading
   with traps. Light Cycle II and Shadows of Mordor ran on the 128K and
   fail on the 48K as well.
   * Hilow: a 400-byte block over $FE56-$FFE5, around the stack.
   * Road Race (Your Sinclair Smash Tape 2).
   * Super Monster.
   * Shadows of Mordor - Game Two.
   * Light Cycle II.

   The trap-call scan (`tmp/compat/full/check-trap-calls.txt`) found no
   over-long call and no SP in ROM for these.
8. **open: trap-only failures on the 128K.** These work through the real
   signal, and most also work on the 48K.
   * Skull & Crossbones [12] (fixed by USR 0 too)
   * Tank Battle
   * Operation Labyrinth Fall
   * Ghostbusters (Proein)
   * Pengo Mono (hangs in ROM 1 $386E/$3A42)
   * Terrapins (hangs in ROM at $0E4A)
   * Lorna (reset at 664 s)
   * Willy in the Islands of Mystery
9. **open: Removal Deluxe on the Pentagon** hangs only with traps: $5D51
   loop, blank screen, 3.7 million EAR reads.
10. **open: Go! loaders (Ramparts [15], Thunderceptor [7]).**
    * The last block is about 47.6 KB (pilot 2157, sync 705/705, bits
      579/1158 T) and ends with pause 0.
    * The program then sits on a blank screen polling EAR, on the 48K,
      with traps and through the real signal.
    * Ferrite already adds the closing edge at the tape's end
      (`zx-tape/src/generator.rs`), so this is something else.
    * The loader family (largest turbo block ~2175/725/725/575/1125-1175 T)
      fails 22 of 165 titles (13 %), against a 3.6 % baseline. Many of
      those are multi-load waits.
11. **open: custom-loader read errors in every mode.**
    * Switchblade [13]: 128K, 48K and real signal.
    * Escape from Krakatoa [7] and Krakatoa (same loader).
    * Out of the Shadows [5]
    * Flying Train [4]
    * Star Attack II
    * Spatial Mission 1
    * On the Burgle!
    * Dredd Over Eels

    These could be bad dumps. Try the title's other files first, then
    compare the pulses with another emulator.
12. **explained, not an emulator bug: Match Day II [17] resets on the 128K
    in every mode** (128 BASIC, USR 0, real signal) right after loading,
    and is ok on the 48K.
    * The assessment chose the 128K firmly (switch band).
    * Traced after the sweep (see Fixes). The game's 128K music code
      (RAM 1, $C010-$C01D) selects AY register 15, reads it back and
      expects $5E. If it reads anything else, it jumps to a loop at $A6E5
      that fills memory with $03, and the program crashes.
    * The original tape's SpeedLock loader writes that $5E: register 15
      selected at $5B10, $5E written at $5B16. The swept file has standard
      blocks only. It is a copy without that loader, so the value is never
      written.
    * The original `[SpeedLock 5]` tape and both `(128K)` tapes are ok on
      the 128K. The protection relies on the read giving back the value
      written, and Ferrite's AY does that.
13. **explained (rounds 1-3): early 128K resets in both BASIC modes, ok
    on the 48K.** All eight are the tape or the program (see "Items
    13-17" and "Round 3"). Most of these are tagged (48K-128K).
    * Astro Marine Corps L1 (7.1 s)
    * Blinky's Scary School (6.2 s, the 128K menu)
    * Thunderbirds L4 (5.0 s)
    * DJ Puff's Volcanic Erruption (6.9 s)
    * Indoor Soccer (5.0 s)
    * Space Rider Jet Pack Co. (7.5 s)
    * Psycho Hopper (5.0 s)

    One of the same group, Professional BMX Simulator (Standard), was
    traced. It turned out to be the tape: the game's 128K path asks
    LD-BYTES for 2,946 bytes at $C000 (RAM 1), and the next block on that
    side has 1,000 data bytes. LD-BYTES fails and the game calls address 0
    on purpose (SP drops by 2 at the jump). Check these
    the same way before suspecting the 128K.
14. **open: 128K-only crashes, ok on the 48K.**
    * Xenophobe [12]: DI+HALT at $032C (in the ROM) in 128 BASIC, in
      USR 0 and through the real signal. Ok on the 48K. Round 3: the
      tape (a crack's 128K loader pages ROM 0), see "Round 3".
    * Alien Syndrome [12] (ask band): a reset in 128 BASIC, then a crash in
      USR 0. Ok on the 48K.
15. **open: J.H.C.S. 1995 titles (Falling Down, Skladana, Fervor)** reset
    while loading on the 128K in both modes (22-34 s) and are ok on the
    48K. Same publisher, so probably one loader.
16. **open: 128K loader resets in both modes, ok on the 48K:**
    * Shadow Warriors [15]: at 215 s, at the tape's end.
    * Koronis Rift [4]: 203 s.
    * Pit-Fighter (Arcade Collection 56): 230 s.
    * Nodes of Yesod Side B.
17. **open: 128K hangs in both modes, ok on the 48K, not bot-related:**
    * Ninja Warriors [12]: blank screen, code all over memory.
    * Super Hero [9]: $5B98-$5BEE.
    * Heroes '92.
    * Popeye 2 [8]: an EAR wait at 483 s.
18. **open: Purple Saturn Day (Erbe, 128K)** hangs inside the ROM's
    LD-EDGE ($056B/$05E7) after a 1,017 s load, with traps on the 128K and
    the 48K, and is ok through the real signal. This looks like a trapped
    ROM load that cannot be served while the tape is stopped: possibly
    bug 5 again. Times of Lore hangs in the same ROM loop, but on every
    machine and mode, so it may be the tape.
19. **open: the IR Contention test (Woodmass, 48K)** differs from the
    real-hardware photo by 3,072 pixels. `compare_refs.py` already lists
    it as INFO, a known difference.
20. **open: the same DI+HALT crash on every machine and mode.** This
    points at the dump or at something shared by both machines.
    * Pro Tennis Simulator [3]: $D95C on the 128K, on the 48K and through
      the real signal.
    * Out Run Europa [8]:
      * 128K: crash at $CE62;
      * 48K: reset;
      * real signal: the load never finishes.
    * Indiana Jones 3 (Proxima) [4]:
      * 128K: crash at $5B0C;
      * 48K: "3 Subscript wrong".

    Try the titles' other files first.

Not counted as bugs:

* the 128 BASIC tape start (policy, above);
* the tape-wait hangs of multi-loads;
* the light-gun titles;
* the bot's menu limits;
* the Butler 128K timing results, which match the early-timing photo
  exactly (see below).

## Fixes (2026-12-07, for release 1.0)

The bugs above were fixed after the sweep. Every fix has a regression test.
Each fix was checked on the titles it affects against the ROM reading the
real signal (`one FILE --no-traps`). The whole collection was then swept
again with the final binary (below).

**The rule for the ROM-loader trap:** it must never change a game's outcome
against the real tape signal. Where it cannot give what the ROM gives, it
declines, and the ROM reads the real signal.

### What was fixed

| # | Bug | Cause | Fix | Test |
|---|---|---|---|---|
| 1 | The trap stopped one byte short (item 1) | `load_trap` copied the block's data length. The ROM reads as long as DE asks: it stores the checksum as data, then times out | `src/ld_bytes.rs` follows LD-BYTES instruction by instruction: each exit's registers and flags, the stores, AF', the time-out | `ld_bytes_trap::trap_gives_what_the_rom_gives`: 22 cases on the 48K and the 128K against the ROM reading the signal (registers, memory, the 6 bytes below SP, the border, the frame phase) |
| 2 | The trap ran with SP in the ROM (item 2) | not checked | the trap declines unless SP-6..SP-1 is RAM | `ld_bytes_trap::no_trap_with_the_stack_in_rom` |
| 3 | `.z80` v2 with hardware type 9 refused (item 3) | the 23-byte header branch accepted only types 0-4 | types 7-15 mean the same in v2 and v3 (9 = Pentagon) | `snapshot::tests::z80_v2_hardware_types` |
| 4 | TZX with a major version other than 1 refused (item 4) | `zx-tape/src/tzx.rs` checked the version first | the file is read when its blocks parse, with a note ("the TZX header says version 10.1"); the version is named in the error when they do not | `tzx_blocks::other_major_versions_are_read_with_a_note` |
| 5 | A trapped block stopped an auto-played tape (items 5, 18) | `rom_trap` stopped the tape after a trapped block, and loader detection restarts it only for INC/DEC B loops | the tape plays on after a trap, as after a real load; auto-play's rules stop it | `machine::breakpoint_on_trapped_rom_routine` (updated) |
| 6 | The trap took no time (items 6-8) | the block arrived at once, so the program's interrupts met it at points a real load never gives (AGD Musicizer's player races 128 BASIC's BANKM: Terrapins) | LD-BYTES returns at the point in the frame where the ROM returns. The whole frames pass at once (interrupts are off in LD-BYTES); the rest runs | `trap_gives_what_the_rom_gives` (phase), `trapped_blocks_in_a_row_keep_time` |
| 7 | No trap in a pilot tone already playing | the trap fired only at a block's start; a tape that plays on (fix 5) is often in the next pilot | the trap fires in a pilot with at least 5.2 million T of it left (the ROM's 1 s wait plus 256 leader cycles). With less, the ROM misses the block, and the trap declines | `trap_gives_what_the_rom_gives` (lead cases); `zx-tape` `trap::only_at_a_block_start` |
| 8 | A short request skipped the whole block (item 9) | the trap moved the tape to the next block | the tape stays just after the last edge read, and the rest of the block plays on (Removal Deluxe reads 272 of 31,038 bytes; its own loader reads the rest) | `ld_bytes_trap::the_tape_goes_on_from_where_the_rom_left_it` |
| 9 | The tape stood at the block's last edge | the ROM returns about 200 T (plus its time-out wait) after that edge, so each trapped block made the next return that much later (Stop Virus - 2021: 25 blocks, 5,000 T late, reset) | the tape plays on by the same time | `trapped_blocks_in_a_row_keep_time` (before: +170, +374, +629 T; after: within 30 T) |
| 10 | The typed ENTER of `LOAD ""` reached the loaded program | ENTER is held for 4 frames, and the trap passed whole frames without letting it go | typed keys due in the skipped frames go up or down at once | `loaders::typed_enter_is_let_go_during_a_trapped_load` |
| 11 | An Issue 2 could not load through the real signal | `ear_level` ORed the tape with the MIC feedback. LD-BYTES sets MIC (`OUT $0F`), which an Issue 2 reads back as EAR 1 | tape XOR feedback, as in Fuse | `loaders::issue2_loads_through_the_real_signal` |
| 12 | A stop point before a short read | the short-read positioning (fix 8) stopped at a "stop the tape" block on its way. The header stayed on the tape, and the next call failed on its flag (Snake, whose headers have a byte after the checksum) | stop points pass, as `standard_block_time` counts them (`TapePlayer::advance_through_stops`) | `ld_bytes_trap::a_stop_point_before_a_short_read` |
| 13 | Auto-play kept a tape playing while a BASIC loader waited for a key | the ROM's keyboard scan steps B once per scan. That looks like a loader read, and each one reset the stop count | only runs of loader-like reads count | `loaders::tape_stops_while_a_basic_loader_waits_for_a_key` |
| 14 | Late ULA timings on machines without them | the option applied to every model | only the 16K, 48K, TC2048, 128K and +2 use it | `bus::tests::late_timings_only_on_ula_machines` |
| 15 | `.z80` header options ignored | the header's "AY on a 48K" flag and joystick were not read | option hints from the header | `option_hint::tests::z80_header_options` |

**The trap's limit.** The trap returns within one EAR sample of the ROM,
not at the exact T-state: −58 to +6 T over the differential cases above.
An exact return would need a T-exact model of LD-BYTES, with contention on
the stack, the IX stores and the port reads. Below that limit, a program's
outcome can still depend on where the trap returns. See "What is left".

### The 128K tape start (policy)

A tape on a 128K-family machine now starts as the Auto tape mode decides,
in the studio, `ferrite --headless` and the sweep alike. On Auto, a name tag
that also names the 16K or 48K, such as "(48K-128K)", gives USR 0, unless
the tape's hardware block, its BASIC or its paging code asks for 128 BASIC
(reason `Name48k128k`). Measured on the sweep's 2,760 titles on a 128K-family
machine, 2,481 are ok, against 2,438 when every tape starts in 128 BASIC
(51 gained, 8 lost). The comparison of every policy is in
`crates/zx/MACHINE_CHOICE.md`, "How a tape starts on the 128K". Tests:
`tape_start::tests::file_name_tags`,
`loaders::game_using_the_128k_stays_in_128_basic`.

### Goldens

`games/hwtest` now loads through the real signal (`every_model`), the
path real hardware takes. The Pentagon golden changed. Its "INT to ISR"
line reads T 29, the real-signal value. With the trap it read T 32: the
Pentagon has no contention to lock the frame phase, so the interrupt
latency shows the trap's few T-states. **This is a real-signal load,
independent of the trap tolerance.** Every other hwtest golden (48K, 128K,
+2A and the rest) and `games/hwtest/tests/codes.txt` are byte-identical to
the originals.

The whole `ferrite-games` suite was run with the final emulator. Showcase
(all 17 tests, including `release_tapes_match_the_sources`), gauges,
hwtest, kit, sprite_actors, tile_maps, kit_basic, kit_c and swarm pass. Two tests fail
because of Kit work that was going on at the same time: Rooms' picture test,
and front_end's temporary `zz_strip_tmp`, which needs an environment variable.
The Kit work also rewrote the Swarm and Rooms goldens; these fixes did
not. On both, the trapped load and the real-signal load give
the same RAM at `_main` and the same picture 50, 700, 3,000, 6,000 and
9,000 frames later, on the 48K and the 128K. The only exception is Swarm on
the 128K, where 4 stale bytes at $659A differ at `_main`; the pictures
are still the same. No golden was rewritten to make a test pass.

### Titles of the top 20, sweep → now

`one` with default settings.

| Item | Before → after | Titles |
|---|---|---|
| 1 | not ok → ok | NeverEnding Story, Starstrike II, Loco-Motion, GUP, Scaramouche |
| 1 | hang → hang | The Warren: ok through the real signal (open, below) |
| 2 | load-error → ok | Hyper Active (2 files) |
| 4 | file-error → ok | H.A.T.E., Murder!, Paranoid Pete, Apocalyptic Asteroid Bombardment Death 2 |
| 4 | file-error → reset, load-error | Legend of Avalon (`[passworded]`: the bot has no password), Len's Chuntey Challenge (the same through the real signal) |
| 5 | hang → ok | Gold Mine; Letris (by the USR 0 start; it hangs in 128 BASIC through the real signal too) |
| 5 | hang → hang | Touchdown USA: ok through the real signal (open, below) |
| 6 | load-error → ok | Thunder Blade |
| 7 | not ok → ok | Hilow, Road Race, Super Monster, Shadows of Mordor - Game Two, Light Cycle II |
| 8 | not ok → ok | Skull & Crossbones, Tank Battle, Operation Labyrinth Fall, Ghostbusters, Terrapins, Lorna |
| 8 | hang → hang | Pengo Mono, Willy in the Islands of Mystery: the same through the real signal |
| 9 | hang → ok | Removal Deluxe |
| 11 | load-error → ok | Switchblade, Dredd Over Eels |
| 12 | reset → reset | Match Day II: not an emulator bug (item 12) |
| 13-17 | not ok → not ok | Of the 16 titles still failing, 15 have the same outcome through the real signal, and 14 are ok on the 48K: 128K-only failures, still open. Popeye 2 (item 17) is now ok |
| 18 | hang → ok | Purple Saturn Day |

### The whole collection again

The same 14,939 files and the same bot as the first run, with the final
binary (`ferrite-sweep run --threads 4`, 37 min):

| set | titles | ok | load-error | basic | reset | crash | hang | needs-key | file-error | not ok % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| all, first run | 14939 | 12897 | 113 | 1336 | 207 | 16 | 330 | 10 | 30 | 13.7 |
| **all, after the fixes** | 14939 | **12974** | 99 | 1349 | 177 | 14 | 314 | 7 | 5 | **13.2** |
| 48k | 12112 | 10441 | 57 | 1258 | 128 | 10 | 212 | 6 | 0 | 13.8 |
| 128k | 2755 | 2474 | 41 | 86 | 47 | 4 | 102 | 1 | 0 | 10.2 |
| pentagon | 37 | 31 | 1 | 3 | 2 | 0 | 0 | 0 | 0 | 16.2 |
| plus2 | 12 | 11 | 0 | 1 | 0 | 0 | 0 | 0 | 0 | 8.3 |
| plus3 | 10 | 10 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0.0 |
| plus2a | 7 | 6 | 0 | 1 | 0 | 0 | 0 | 0 | 0 | 14.3 |
| tc2048 | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0.0 |
| (unopened) | 5 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 5 | 100.0 |
| tape | 13417 | 11690 | 99 | 1168 | 153 | 13 | 283 | 7 | 4 | 12.9 |
| snapshot | 1522 | 1284 | 0 | 181 | 24 | 1 | 31 | 0 | 1 | 15.6 |

The 19 titles added to the Pentagon are the `.z80` files of bug 3, and 6 of
the titles added to the 48K are the TZX files of bug 4. With the current
assessment, 11 tape titles run on another machine than in the first run:
8 moved to the 48K and 3 to the 128K. There were no panics.

| Cross-check tag | First run | After the fixes |
|---|---:|---:|
| `ok-without-traps` (fails, ok through the real signal) | 86 | 55 |
| `ok-on-48k` | 115 | 67 |
| `ok-on-best` | 2 | 2 |

**209 titles became ok and 132 stopped being ok** (net +77). Each title
that changed was run again through the real signal:

* **Became ok, 209:** 185 are ok through the real signal too. The other 24
  are ok only with the trap.
* **Stopped being ok, 132:**
  * 101 have the same outcome through the real signal: 75 on the 48K (42
    of them bot or BASIC results), 26 on the 128K. The trap now agrees
    with the real signal; the first run's ok came from the old trap's
    timing, the ENTER it left down (fix 10), the old auto-play rule or the
    128 BASIC start.
  * 4 differ in another way (11-a-Side Soccer, Brad - The Game, Echelon:
    load-error through the real signal; Alien Insects: needs-key).
  * **27 are ok only through the real signal.** For each, RAM was compared
    at every LD-BYTES call and return, trap against real signal, from
    power-on (no bot). In 12 it is identical at every event. In 13 the
    only differences are stale bytes below SP: return addresses that the
    interrupt pushed at a different instruction, since the trap returns a
    few T-states from the ROM. In Escape to Kharkhan the keyboard state
    (KSTATE) and the frame count also differ, and in Railtour Scotland one
    byte ($EA8C). So the load itself gives the same program. The outcome
    differs later, through the frame phase and R (the trap's limit), and
    the bot then sees a different game.
    * The 27: Admiral Graf Spee, Alien Blaster, Anagrams, Area 51, BMX
      Jungle Bike, Bob the Space Janitor, City, Dalek Attack, Escape to
      Kharkhan, Everyone's a Wally, Galaxis, Games - Summer Edition,
      Gardener of Doom, Hajoverseny, Knight Fall, Locodriver 7, Master
      Mind, Masterchess, Nightflite, North & South, Pitfall ZX, Railtour
      Scotland, Spideron, Stop Virus, Thompson Twins Adventure, The Trap
      Door, Xen.

The 27 lost and the 24 gained are about the same size. They are titles
whose result depends on a few T-states of load timing, and real tapes vary
far more than that. They still break the rule above, so they are listed
under "What is left".

### Accuracy, before and after

| Suite | Before | After |
|---|---|---|
| FUSE Z80 tests | 1356: 1345 identical, 11 documented | the same |
| SingleStepTests Z80 v1 | 1,604,000 on all 8 checks | the same |
| ZEXDOC, ZEXALL | 67/67 each | the same |
| Z80 interrupt tests | 20/20 | the same |
| z80test 1.2a | 6/6 | the same |
| Butler 48K | 73 Pass | the same |
| `crates/zx` `machine`, `zxtests` | 30/30, 2/2 | the same |
| `compare_refs.py` (real-hardware photos) | 41 PASS, 1 INFO | the same |
| `ferrite-sweep tests` (231 programs) | 223 ran, 0 panics | identical results, `last_screen` included |
| `crates/zx`, `crates/zx-tape` (all tests) | – | all pass, with the regression tests above |

### What is left

* **The trap is not T-exact** (−58 to +6 T). The 27 titles above, plus
  The Warren and Touchdown USA (top 20), are ok only through the real
  signal. In Touchdown USA, RAM matches at all 8 LD-BYTES events, within
  30 T. Closing this needs an LD-BYTES model exact to the T-state,
  contention included.
* **The real-signal reference is not clean either.** Auto-play stops and
  restarts the tape when a program reads the port without looking like a
  loader (more than 10 such reads). In Stop Virus (`.tap`) this happens at
  the 7th call, so the real-signal run that the trap is compared with is
  itself not what a deck would give.
* **The trap declines inside a block** after a short read, and the ROM
  reads the rest of the block in real time. This is correct but slow.
* **128K-only failures** (items 13-17): of the 16 titles still failing, 15
  have the same outcome through the real signal, and 14 are ok on the 48K.
  The trap is not involved, and the 128K cause is still open
  (`tmp/compat/fixes/items13-17-*.tsv`). Match Day II (item 12) is
  not an emulator bug, and Professional BMX Simulator (item 13) is the
  tape.
* `.slt` files, the hang after a "stop the tape" block and the
  kit_detect 16K case: see "Round 2" below.

## Round 2 (2026-12-07): exact loading, `.slt`, leftovers

### Exact loading as the default (measured; not adopted)

Written by the coordinator: the agent was stopped at the user's request
(2026-12-07, about 11:00) before writing this part up.

* Full sweep through the real tape signal with edge acceleration
  (`tmp/compat/round2/exact-full/`, finished 10:13), against round 1's
  fast-load trap (`tmp/compat/fixes/`):

  | | trap | exact |
  |---|---|---|
  | ok | 12,969 | 12,837 |
  | basic | 1,348 | 1,446 |
  | hang | 314 | 302 |
  | reset | 177 | 186 |

* The exact path does not do at least as well, so by the rule set for
  this round **the fast-load trap stays the default**. Loading through
  the real signal stays available (`--no-traps` in the sweep, fast load
  off in the studio). The cross-check re-run of the 1,744 titles whose
  outcome differs (`scratchpad/fix/runs/L2-trap`) was stopped before it
  finished, so why the exact path ends at BASIC more often (bot timing
  during long real-time loads, or a real effect) is not known.


### `.slt` files (done)

An `.slt` file is a version 2/3 `.z80` snapshot of a multi-load game with
the game's levels after it: an empty page header (three zero bytes),
"SLT", a table of 8-byte entries (type, level, length; type 0 ends it)
and the entries' data in table order, each compressed as a `.z80` page
is (`ED ED n b`). Type 1 is a level, type 3 a loading screen. The game
asks for a level with the instruction ED FB (A = level, HL = where it
goes), which does nothing on a Z80. The layout was checked on all 69
`.slt` files in the collection with a separate parser.

* `files.rs`: `.slt` opens as a `.z80` (inside a `.zip` too).
* `snapshot.rs`: `load_z80` stops at the empty page header (before, an
  `.slt` failed with "truncated .z80 memory block"); `load_slt_levels`
  reads the table and unpacks the levels.
* `machine.rs`: the levels are kept with the snapshot and dropped with
  the next file. ED FB with level A known writes the level at HL as the
  instruction runs (Fuse's `slt_trap`); an unknown level writes nothing;
  the instruction then takes its usual 8 T. The hook is in both frame
  loops and `step_instruction`; while levels are loaded the fast turbo
  engine is not used (ED FB can be anywhere), as with the Interface 1.
* Checks: `crates/zx/tests/slt.rs` (a built `.slt`: the level arrives at
  1x and in turbo; an unknown level writes nothing; a plain `.z80` and
  the next file are unaffected; the turbo case fails without the engine
  exclusion). All 69 collection files open (`ferrite-sweep one`: 69 ok).
  Over 8,000 frames with keys pressed now and then, 30 of the 69 asked
  for levels; all 47 requests seen wrote the level's own first bytes at
  HL (compared with the separate parser), none asked for a missing
  level. The other 39 did not reach a level change in that time.

### The hang after "stop the tape" (not reproduced)

Chase H.Q. (48K) and Super Monaco GP (48K and 128K, all three files) are
ok with the round-1 binary, the final binary and the exact path. The
prompt "STOP THE TAPE / PRESS ANY KEY TO CONTINUE" waits in two loops:
$E90F for a key (`XOR A; IN A,($FE); CPL; AND $1F; JR Z`), then $E91A
for every key to be released (the same with `JR NZ`); $EE9E waits for
the next interrupt. A SPACE press of 10 frames reaches the menu, through
the real signal and on an Issue 2 as well. A harness that holds a key
down and never lets go stays in the release loop, which is what a real
machine does too. The original report's harness is not known. The
"needs-key" titles of this kind (Day of the Match etc.) go past the
prompt to a BASIC menu that the bot does not answer: the bot, not the
emulator.

Seen on the way, still open: Chase H.Q. Side A hangs on the 128K (also
with the round-1 binary); ESWAT Side A on the 48K went from needs-key to
a blank-screen hang (trap and exact alike).

### The kit_detect 16K case (confirmed, not changed: the Kit's files)

`kit_detect` (games/kit/core.asm) takes a 16K for a 128K: $C000 reads
$FF in both "banks", so the paging test sees no change. Measured with
`tests/frame.rs` (`fr_detect_names_every_model`, which prints it): on
the 16K `fr_detect` answers 5 but `machine` stays 1. That is not
harmless here because `db_enable` turns double
buffering on (drawing into a bank 7 that is not there), `snd_init` takes
the AY path (silence on a 16K, no beeper) and `bankres` tries bank
copies. Not changed here: the base Kit must stay bit-identical
(`kit_image_identity.rs`, Glimmerwood's release tapes) and `frame.asm` is in
HWTEST, whose goldens must not change. Suggested fix for the Kit's
owner: in `fr_detect`'s 16K branch also store 0 in `machine` (Kit
programs call it), or an opt-in `IFDEF` RAM test at $C000 in
`kit_detect`.

### Items 13-17 (128K only): six more are the tape or the program

Traced instruction by instruction (`paging_writes`, `reset_trace`,
`paging_change` in a throwaway test):

* **Psycho Hopper** (item 13): the loader's 128K test passes and copies
  the tape's 4,720-byte block from $8000 into bank 1 at $C000; the game's
  own test passes too, and its IM 2 routine pages bank 1 and calls
  $C004. That block (the same in all three dumps) begins `E5 F5 F5 F5`:
  a run of PUSHes, not a player. Run with SP = $B268, it overwrites
  $9DF0-$B268, and the game ends in the ROM's NMI routine at $0066 with
  NMIADD = 0, a jump to 0. Plain data from the tape, no timing involved.
* **Indoor Soccer (Code Masters Gold)** (item 13): the `.tap`'s BASIC
  loader has no CLEAR, so `RANDOMIZE USR 26950` runs with the stack at
  $FF3C. The game's first act pages bank 1 inside a CALL ($72DC), and the
  RET reads bank 1: 0. The other five dumps have a different (Magnificent
  7) loader. A real 128K does the same.
* **Thunderbirds - Level 4** (item 13): a level tape on its own. Its
  128K path pages bank 6 and runs code there that the main program's
  load would have put there; alone, bank 6 is empty and the CPU slides
  through zeros into the ROM.
* **Space Rider Jet Pack Co.** (item 13): its 128K test compares $C000 in
  bank 0 with $C000 in bank 3. Both are 0: the tape's byte there is 0,
  and the 128K ROM's start-up overwrites every bank (measured: banks
  filled with $55 at power-on hold none after the menu; on the 128K and
  +2 they read 0 at $C000, on the +2A $E5). The test then decides "48K"
  but leaves bank 3 paged, and the code at $C000+ is gone. On the +2A,
  where the bytes differ, it is ok. A program bug a real 128K shows too.
* **Astro Marine Corps - Level 1 [h Oav]** (item 13): a 1996 crack
  ("Loader by OAV 1996") of one level. Its 128K test passes, then it
  pages bank 1 and calls $D302 there, the 128K music that Dinamic's own
  loader would have put in bank 1; this tape loads nothing there, so the
  CPU slides through zeros into the ROM.
* **Blinky's Scary School** (item 13, open): its 128K path ORs 4 into
  BANK_M ($5B5C), which is 0 in both modes (USR 0's 48 BASIC start-up
  clears it on a real machine as well), so it pages ROM 0 with bank 4
  and jumps to $FB45 in bank 4, which is empty. Whether the game should
  have put code there first is not yet known.
* **Xenophobe** (item 14, open): the DI+HALT does not happen without the
  bot's presses (2,000 frames in both modes); it needs the sweep's press
  sequence to trace.
* **Falling Down (J.H.C.S.)** (item 15): ok on the 48K and the Pentagon
  (3.5 MHz), a reset on the 128K, +2 and +2A (3.5469 MHz). The game's own
  loader at $FDE8 reads the 15,494-byte block, a standard-timing block in
  the TZX, and calls a bit a one when its count B is above $8A. The
  counts of the zero bits (B at $FE62, the whole load): 48K $87-$8A, 594
  of them at exactly $8A; Pentagon $88-$8A; 128K $88-$8B, 95 at $8B,
  which read as ones. The parity then fails and the loader's caller does
  `JP NC,0`. The tape's timings are played in real time on every model
  (scaled to the CPU clock), so a real 128K given this signal counts the
  same: the image's zero bits sit at the loader's limit (the original
  tape was probably faster than the standard timing the TZX block has).
  Skladana and Fervor (same publisher) are likely the same loader.

With Professional BMX Simulator (round 1), six of item 13's eight
titles are the tape or the program; none of them is an emulator fault.
Blinky's Scary School and DJ Puff's Volcanic Erruption remain.

## Round 3 (2026-12-08): the last three titles, auto-play, the trap's limit

**Applied 05:19 2026-12-08 (the user took the recommendation).** The auto-play patch (`tmp/compat/round3/autoplay-deck-run-on.patch`) is now in the tree. `zx` and `zx-tape` pass (170 tests). Only `games/hwtest/tests/golden-pentagon.png` was re-blessed: "INT to ISR" now reads T 32 (was T 31) and the beam bars moved with it, because the program starts at deck timing; the CODE and HW lines are unchanged. The originals are backed up in the session scratchpad (`autoplay-apply/`).

Binaries, runs and the patch are in `tmp/compat/round3/`. Traces were
made with throwaway tests that replay the sweep's own run, presses
included (`zx-sweep` `recorder::Recorder` and the bot, seeded as in the
sweep), and are deleted.

### The three open titles: the tape or the program, not Ferrite

Each was compared with the title's other dumps in the collection
(`one FILE`, then `--machine` 48k / 128k / plus2 / plus2a / plus3).

| Title | Dumps | Conclusion |
|---|---|---|
| Blinky's Scary School | 9 tapes and snapshots | **The tape.** Two releases. The failing one (`(48K-128K).tzx`, `[a2].tap`, `[a].tap` with 222 empty blocks, `[h Rajsoft]`, `[h Roma Presents]`: all the same 40,374-byte block `bl1`, loaded at 24700) has a single code block. Its 128K test (`$5CCB` in the REM line: bank 0's `$C000` against bank 4's) passes on any 128K, and it then pages bank 4 (`BANK_M` OR 4) and calls `$FB45` there (`$D8CC LD HL,$FB45 : CALL $5CCB`, `JP (HL)`). Nothing ever writes bank 4 (every `$7FFD` write traced: only the test's own byte at `$C000`), so the CPU runs zeros to `$FFFF` and wraps to `$0000`, ROM 0: the 128K reset. The other release (`(128K).tzx`, `(48K-128K).tap`: a 646-byte loader and headerless blocks of 6,914, 5,538 and 40,538 bytes) loads the 5,538-byte block into bank 4. At `$FB45` that bank then holds `CD 51 FB … C3 C7 FB`, a music player's entry points, and the game is ok. The single-block dump dropped the 128K block but kept the code that calls it. A real 128K does the same: the ROM's start-up clears bank 4 (round 2). On the 48K the test fails and the game is ok. |
| DJ Puff's Volcanic Erruption | `.tzx`, `[m tzxtools].tap` (the same data), 2 TR-DOS hacks | **The program.** It is ok on the 48K, the +2A and the +3, and resets on the 128K and the grey +2. At `$7800` it pages bank 0 with the 48 BASIC ROM (`OUT ($7FFD),$10`) and then writes `OUT ($1FFD),$04`: on a +2A/+3 that selects ROM 3 (48 BASIC). A 128K or a grey +2 decodes `$7FFD` from A15 = 0 and A1 = 0 only, so `$1FFD` is the same port there. Ferrite decodes it that way (`bus.rs`: `port & 0x8002 == 0`), as Fuse does. The write pages bank 4 with ROM 0, and `CALL $A435` → `CALL $F3C8` (the game's code in bank 0: `F3 21 00 85 …`) runs bank 4's zeros into ROM 0's reset. The loader at `$7000` makes the same write and copes with it: it sets up its IM 2 table in banks 3, 4 and 0. The game was evidently tested on a +2A/+3, the 128K then on sale. With paging locked (48 BASIC from the 128K menu) the game takes its 48K path and works. |
| Xenophobe (item 14) | 12 tapes | **The tape.** Two releases. The original Micro Style tapes (`(Side A).tzx` and `[a]`, `(128K).tap`, `[cr Matasoft]`) are ok. The failing five (`(48K-128K).tzx` and `.tap`, `[h Andy Tacker]`, `[h Smok]`, `[h Bill Gilbert]`) and `(128K).tzx` are one crack: their BASIC says "BROKEN BY BILL GILBERT 1991", and they share the 31,620-byte block `XENOPHOB.2`. The crack's own level loader (`$8000`, run when the game starts after the title screen) has a 128K path. If paging works (bank 0's `$C000` against bank 1's), it loads each block with `LD A,bank : CALL $80D5`, and `$80D5` does `OUT ($7FFD),A` and then `JP $0562`, into the ROM's LD-BYTES. A holds only the bank number (0, then 1, 3, 4, 6, 7), so bit 4 is clear and ROM 0, the 128K editor ROM, is paged. `$0562` in that ROM is other code: `CALL NZ,$5215`, then `RST $38`, then zeros, then `$0000`, which ends in the DI+HALT at `$032C`. This is the sweep's crash, traced with its own presses: they reach the game's start at play frame 1,887 and the crash at 1,969. A real 128K runs the same code. The crack's 48K path works, so it is ok on the 48K. `(128K).tzx` adds `RANDOMIZE USR 23789` to the BASIC. Started in 128 BASIC, that code runs with its stack in `$5B00-$5BFF`, the 128K ROM's paging routine and `BANK_M`. The ROM 0 interrupt path (`$0038`, then the swap routine at `$5B00`) pushes over `BANK_M` (`$FD`) and then writes it, XOR `$10`, to `$7FFD`: `$ED`, which is ROM 0 with paging locked. The program then crashes at `$9C6A`, the same with every seed. In USR 0 it reaches the same loader bug. |

**None of the three is an emulator fault**, so there is no fix and no new
regression test. With round 1's Professional BMX Simulator and round 2's
five, all eight titles of item 13 are now the tape or the program; so are
Xenophobe (item 14) and Falling Down (item 15, round 2). Item 14's other
titles, and items 16 and 17, were not part of this round.

### Auto-play's stop rule: fixed, but not applied (it moves a golden)

**What misfires.** A BASIC loader running its next lines between two
LOADs reads the keyboard: the ROM's BREAK test between statements on the
48K (`$1F54`), the keyboard scan in the interrupt on the 128K (`$0298`).
Each scan steps B by −1, −2, −4, …, which does not look like a loader.
After 10 such reads the rule stops the tape, and the next LOAD starts it
again from there. A deck plays on. In Stop Virus (`.tap`), through the real
signal, the tape stops at frame 711 (after call 2, the BASIC) and starts
again at frame 715 (call 3). Every later block then arrives 4 frames
later than on a deck. The same happens with the trap, and in any BASIC
loader with several LOADs.

**The change** (`tmp/compat/round3/autoplay-deck-run-on.patch`: machine.rs,
machine/exact.rs, zx-tape player.rs, a test). The rule still stops the tape
at the same moment, so every case it exists for keeps its timing. It notes
when the stop happened. If a loader comes back within 2 s (the start rule,
or an LD-BYTES call, trapped or not), the tape first moves to where a deck
that kept playing would be by then. It moves only if a loader can still
find the next block from there (`TapePlayer::before_a_block`: between
blocks, in a pause, at a block's first pulse, or in a pilot tone with the
5.2 million T the ROM needs). Otherwise, or later than 2 s, it starts
where it stopped, as before. User tape actions clear the note, and save
states carry it (`MachineExtras`).

Test: `loaders::a_short_stop_between_two_loads_keeps_the_deck_time`.
The program is `10 PAUSE 20 : LOAD "" CODE : POKE …`. Through the real
signal, LD-BYTES returns from the code block at the same frame as on a
deck started at the same moment, within 30 T. With the trap, it returns
at the same T-state of the frame, within 100 T. Without the change, the
real signal is 18 frames and 12,945 T late. `crates/zx` and `zx-tape`
passed with the change, as did Kit, `kit_image_identity` and showcase.

**Why it is not applied:** `hwtest::every_model` fails on the Pentagon
golden. The hardware test's real-signal load has a BASIC loader between
LOADs, and with deck timing the program starts at another frame phase.
The Pentagon has no contention to lock that phase, so "INT to ISR" reads
T 32 instead of T 31, and the BEAM bars move. All the other models are
unchanged. By this round's rules a fix that moves a golden is reported,
not re-blessed, so the tree is unchanged, and the final binary is
byte-identical to the one this round started with. To adopt it: apply
the patch, then re-bless `games/hwtest/tests/golden-pentagon.png`, which
is the user's decision.

**Before and after** (`tmp/compat/round3/autoplay-before-after.txt`; with
the bot as in the sweep):

| Set | Load | Files | ok before | ok after | Changed |
|---|---|---:|---:|---:|---|
| The 29 "ok only through the real signal" titles (27 + The Warren + Touchdown USA; 48 files) | trap | 48 | 18 | **28** | +10, −0: Area 51, BMX Jungle Bike, Bob the Space Janitor, Everyone's a Wally, Knight Fall, Masterchess, North & South, Railtour Scotland, Stop Virus, The Trap Door |
| the same | real signal | 48 | 44 | 37 | −7: City, Dalek Attack, Escape to Kharkhan, Locodriver 7, Masterchess, Nightflite, Spideron |
| 200-title sample (`--sample 200`) | trap | 200 | 168 | 169 | +1 (Running Stick Man); Nodes of Yesod Side B reset → load-error |
| the same | real signal | 200 | 167 | 168 | +1 (Running Stick Man) |

The trap and the real signal agree on ok / not ok for 35 of the 48 files,
against 20 before. The 7 real-signal losses were run again with seeds 0, 1
and 2, before and after. All 7 depend on the seed (6 are ok after with
seed 1). Kharkhan already failed with 2 of 3 seeds before; it crashes with
all 3 after. So they are the bot's timing on a shifted timeline: these
loads take 2-13 minutes in real time, and the loads now end earlier, as on
a deck. They are not loads that break: no title lost its load.

### The trap's limit (item 3, measured only)

`ld_bytes_trap::trap_gives_what_the_rom_gives` prints the offset of the
trap's return from the ROM's, per case (`tmp/compat/round3/trap-offsets.txt`):

* **48K:** −58 to +31 T. The four time-out cases with an edge 1 ms after
  the block, or with the tape ending there, are all at −58 T, one whole
  LD-SAMPLE period (59 T): the 1 ms edge, the tape end, the 3 ms pause
  and "D FF". The others are at −38 to +31 T.
* **128K:** −22 to +34 T.

There is no constant bias to remove: the mean is −14 T on the 48K and
+8 T on the 128K, and the spread is about one sampling period. Two
parts:

1. The time-out cases are one sample late on the 48K only: contention
   on the `IN` of the last samples. A model of that could move those
   cases to near 0.
2. The rest is the phase of the ROM's 59-T sampling grid against each
   edge. It is set again at every edge, so it depends on the block's
   whole history.

So a cheap contention model would narrow the range (the −58 cases) but
not close it. Closing it means walking the block's edges arithmetically,
with the per-sample I/O contention that `accelerate_ld_sample` already
computes (`io_cycle_end`), plus the stack and IX stores in contended
RAM. That is a few operations per edge, no instructions, so it is cheap
to run but not to write. It was not written or tried on the 27 titles in
this round (20-minute limit).

The trap's T-states are also not the main reason for those titles. With
the auto-play patch alone, 10 of the 48 files become ok with the trap,
and the trap and the real signal then agree for 35 of them. In those
titles, auto-play stopped and restarted the tape at different moments
with the trap and with the real signal. 11 files still need the real
signal: Admiral Graf Spee, Alien Blaster, Anagrams (Times), Galaxis,
Gardener of Doom, Hajoverseny, Master Mind, Pitfall ZX, Thompson Twins
Adventure, The Warren and Xen. These are the cases for a T-exact model.

### Release behaviour for the 11 recordings, 2026-12-09

The emulator recognises these 11 recordings by uncompressed file size and
64-bit content fingerprint. On insertion it uses the ROM's real-signal reader
for that recording and reports the choice. The fast-load preference applies
again to the next ordinary tape. A filename change preserves the match. A
different edition is matched independently. This covers the measured files
without claiming that the instant LD-BYTES implementation is T-exact.

With fast loading enabled, the local compatibility sweep reached its
60-second play criterion on all 11. All 33 captured screens and the load times matched forced real-signal loading. All 200 files in the historical control sample retained their previous outcome classifications. That criterion records progress under
scripted input. It does not cover a complete playthrough.

## Test suites

Every test suite already on this machine was run through Ferrite on
2026-12-07, with nothing downloaded. For the same suites after the
2026-12-07 fixes, see "Fixes".

| Suite | Where | How run | Result |
|---|---|---|---|
| FUSE Z80 core tests (`tests.in`/`tests.expected`, state + bus events) | `crates/z80/tests/data` | `cargo test -p z80 --test fuse` | 1356 tests: 1345 identical, 11 documented FUSE simplifications (5 JR/DJNZ-not-taken MR, HALT PC, 5 block-repeat 2018 rule), 0 failed |
| SingleStepTests Z80 v1 (1,604,000 cases) | `/root/thingy/third_party/sst-z80/v1` | `cargo test -p z80 --test sst` | 1,604,000 / 1,604,000 on all 8 checks (registers, memory, Q, MEMPTR, EI/LD A,I latches, T-states, per-T-state bus, I/O) |
| ZEXDOC, ZEXALL (CP/M) | `crates/z80/tests/data/zex` | `cargo test -p z80 --test zex -- --include-ignored` | 67/67 OK each |
| Z80 interrupt unit tests | `crates/z80/tests/interrupts.rs` | `cargo test -p z80 --test interrupts` | 20/20 |
| z80test 1.2a (Rak): full, doc, flags, docflags, ccf, memptr | `/root/thingy/third_party/z80test` | `cargo test --release -p zx --test machine -- --include-ignored z80test` | 6/6 "all tests passed": 156 OK + 4 Skipped (NEC/ST SCF/CCF variants) of 160 each, 0 failed |
| Butler timing tests 48K (73 checks) | zx test data | `cargo test --release -p zx --test zxtests -- --include-ignored` | 73 Pass, 0 Fail; the Spectaculator RZX plays in sync |
| All of `crates/zx`'s `machine` and `zxtests` test files | `crates/zx/tests` | `--test machine --test zxtests -- --include-ignored` | 30/30 and 2/2 (the 6 z80test runs and Butler 48K included), 19 s |
| Real-hardware photo comparisons (`tools/compare_refs.py`) | `/root/thingy/third_party/zxtests/x` + photos | `python3 tools/compare_refs.py --keep tmp/compat/suites/refs` | **41/41 PASS with 0 pixels different**: Rak Timing Test v0.3 ×27 (48K/128K/+3), Floating Spy ×4, HALT2INT v3 ×2, ULA Test 3 ×3, ULA 48/128/+3 (azesmbog) ×3, IM0-2, HALT Contention; 1 INFO (IR Contention, 3,072 px, known) |
| ZX Spectrum test collection, all 231 runnable programs (`ferrite-sweep tests`) | `/root/thingy/third_party/zxtests/x` | `ferrite-sweep tests --threads 4` (41 s) | 223 ran, 0 panics. Self-reporting ones: Zilog Z80 CPU Test Suite v1.2a (Rak) pass 46/fail 0; Harston Spectrum ZEXDOC and ZEXALL (2018) 121/0 each; Z80 Speed Test v0.2 48K 110/0; v0.1 Pentagon 93/0; v0.1 48K "uncalibrated" 108 OK + EI/DI "Error" (fixed in v0.2, which passes); Butler 128K: 44 Pass + 3 Fail (tests 4, 17, 18 contended), **identical numbers to the real early-timing 128K photo**, which fails the same three |
| TR-DOS test disks (Test SCF 9, ULA vs SJS v1.1 .trd, Z80 Speed Test v0.2 Pentagon) | same, plus the local `/root/thingy/third_party/trdos/trdos505.rom` | `ferrite-sweep tests` (Beta 128 attached on demand) | The Beta 128 boots and lists the disks correctly (e.g. "TstSCF9 <B>, TstSCF9 <C>, 2541 Free"). The disks have no "boot" file and the harness does not type RUN, so there is no verdict yet. The same tests' TAP/SNA versions ran |
| Photo match for the rest (`tools/compare_shots.py`) | photos in `zxtests/x/screenshots` | `python3 crates/zx-sweep/tools/compare_shots.py tmp/compat/suites` | Not a pass/fail measure: of 107 programs with photos, 1 identical, 1 close, 91 differ. Many Woodmass tapes have no auto-start, so the harness shows the listing, and screenshot moments differ. Use `compare_refs.py` (curated keys and moments) for verdicts |
| Ferrite's hardware test tape (HWTEST) | `docs/HWTEST.md` | – | **No real-machine codes recorded yet** ("not yet run on real hardware"), so there is nothing to compare |

Not runnable as found (sources only, no Spectrum file in the archive):

* Fuse Test 2010 sources (the 2008 binary ran);
* KeyJoyTest sources;
* TSTR (Gimeno Fortea);
* Harston's exerciser sources (the 2018 binaries ran);
* Woodmass Z80 Test Suite 2023 sources.

### Well-known suites not on this machine (need the user's OK to fetch)

Nothing was downloaded.

| Suite | Why | Where |
|---|---|---|
| Woodmass "Z80 Test Suite" (2023) built binaries | Only the sources are here | the author's release thread on the World of Spectrum forums; or assemble the local sources with Ferrite's `z80-asm`, which needs no fetch |
| Fuse `fusetest` (current) and libspectrum's tape/snapshot test files | Format edge cases (TZX/TAP/Z80/SZX parsing), which would have caught bugs 3 and 4 | https://sourceforge.net/projects/fuse-emulator/ (fuse `fusetest/`, libspectrum `test/`) |
| SingleStepTests Z80 v2 / newer revision | Only v1 is here | https://github.com/SingleStepTests/z80 |
| "ZX Spectrum Tests" depot (newer additions since the local copy) | Updates to the local `zxtests` collection | https://zxe.io/depot/download/ |
| Raxoft z80test newer than 1.2a, if any | 1.2a is here | https://github.com/raxoft/z80test |
| +3 FDC / disk timing tests | Only MemTest+3 and Float+3 are local | location to be confirmed (World of Spectrum archive) |

## Files

| Path | What |
|---|---|
| `crates/zx-sweep/` | the tool (`src/`: catalog, run, bot, classify, sweep, report, sheet, ocr, suites; `tests/classifier.rs`; `tools/compare_shots.py`) |
| `tmp/compat/bin/ferrite-sweep` | the binary frozen for the full run |
| `tmp/compat/full/results.tsv`, `results.jsonl`, `summary.json` | per-title results (TSV columns: file, title, size, machine, best, confidence, band, outcome, evidence, tags, first_trouble_frame, first_trouble_s, load_s, play_s, host_ms, shot_5s, shot_20s, shot_60s, checks) |
| `tmp/compat/full/sheets/` | 326 contact sheets: `flagged-*.png` first, then pages per letter; badges carry a word and a colour |
| `tmp/compat/full/shots/` | 5/20/60 s screenshots |
| `tmp/compat/full/selection.tsv`, `selection.json` | the chosen files and the skip counts |
| `tmp/compat/full/analysis.txt` | the tables and example lists this document was written from |
| `tmp/compat/full/check-128k-usr0.tsv` | the USR 0 re-run of the 294 flagged 128K tapes |
| `tmp/compat/full/check-trap-calls.txt` | every trapped LD-BYTES call of the 86 trap-sensitive tapes (over-long and SP-in-ROM flagged) |
| `tmp/compat/dev/trapscan.rs` | the scanner that produced it (a throwaway test, kept for reference) |
| `tmp/compat/suites/` | `zx.log` (z80test/Butler), `compare_refs.log` + `refs/`, `tests.tsv`/`tests.json`/`shots/`, `photos.tsv` |
| `tmp/compat/trdos/suites/` | the TR-DOS disk attempt |
| `tmp/compat/pilot/` | the pilot |
| `tmp/compat/round3/` | round 3: the binaries before and after the auto-play change, its patch (`autoplay-deck-run-on.patch`), the before/after runs (`before-aff*`, `after-aff*`, `before200*`, `after200*`) and their comparison (`autoplay-before-after.txt`), the trap's offsets, the test programs again (`suites-run/`) |
| `tmp/compat/fixes/` | after the fixes: the final binary (`ferrite-sweep`), the full run's `results.jsonl` and `selection.tsv`, the titles that became or stopped being ok, each one again through the real signal (`*-real-signal.tsv`), the top-20 titles (`top20-items.tsv`: item, first binary, final in 128 BASIC, the same through the real signal, final with the Auto start), items 13-17, and RAM at every LD-BYTES call and return, trap against real signal (`ldbytes-ram-trap-vs-real.txt`) |

## Historical round 3 handover (8 December)

- [x] crate, catalog, classifier, bot, sheets, tests
- [x] selection, pilot, rule fixes, pilot re-run
- [x] full run (38 min, 5 chunks, frozen binary), report, sheets
- [x] cross-checks (real signal, 48K, best machine) and the USR 0 re-run
- [x] Z80 CPU suites, machine-level suites, photo comparisons, test collection
- [x] analysis, suspected bugs
- [x] fixes (bugs 1-4, trap items 5-9 and 18, the 128K tape start), each
  checked against the real signal; full re-run (37 min); suites again
- [x] round 2: exact loading measured over the whole collection (see
  "Round 2"), `.slt` support, the "stop the tape" hang (not reproduced),
  kit_detect 16K (confirmed, handed to the Kit's owner), items 13 and 15
  traced (six titles: the tape or the program)
- [x] round 3 (2026-12-08): Blinky's Scary School, DJ Puff and Xenophobe
  traced (the tape or the program); auto-play's stop rule fixed and
  measured but not applied (it moves the Pentagon hwtest golden; patch in
  `tmp/compat/round3/`); the trap's offsets measured
- [ ] next round as proposed on 8 December (see the newer results at the top):
  - the user's decision on the auto-play patch (and the Pentagon golden);
  - the 27 titles that are ok only through the real signal (a T-exact
    LD-BYTES: an edge walk with contention, see "Round 3"), and items 16
    and 17;
  - `.slt` as a sweep format (`catalog.rs` FORMATS) and in the studio's
    file lists (`app.rs`, `ui/project_files.rs`);
  - re-run with `all --fresh`;
  - add "type RUN" for non-auto-start test tapes, and RUN for TR-DOS
    disks, in `suites.rs`;
  - fall back to the next file of a title when the representative cannot
    be opened.
