# 48K beeper music (b2_) and AY detection (snd_ay48): status (resume here)

PLAN.md §4.13 add-ons "2-channel beeper music for 48K titles" and "AY
detection on a 48K". Updated 2026-12-07.

The story: one song, written for the AY in the music studio. A 128K plays
it on its AY; a 48K with an AY interface (Melodik and clones) too, once
`snd_ay48` has found the AY; a bare 48K plays the beeper version that
zx-music's converter makes from the same song, on the Kit's `b2_` engine.
(A separate job builds the studio side: machine detection offering "Turn
on AY for the 48K". `snd_ay48` is the game-side half.)

## The 48K sound rule (the whole Kit)

**On a 48K, music only ever uses time that animation and gameplay leave
free. `b2_slice` and any K9 work must follow it.**

**On a 48K, prefer short clean single-voice beeps (jingles before
animation starts, event beeps in free time) over continuous music while
animating (user, 2026-12-07).**

(The user, 2026-12-07: "the music is less important than the animation
and gameplay".) A title or game must look and respond on a 48K exactly as
on the 128K: the same picture each frame, the same keys. If time is
short, the music gives way: fewer drums, one voice in busy frames, a
thinner arrangement, or silence in a frame. The frame never waits for
the music.

Glimmerwood 1.1 (the candidate in tmp/glimmerwood-1.1/, waiting for the
user's OK) follows it: on a 48K without an AY the title plays the tune's
first bar (A4 C5 E5 A5, 1.46 s, interrupts off, from uncontended RAM)
as the title appears, before the fireflies fly, and then nothing but a
kit effect on a page turn or a control choice, played like the game's
effects in the frame's idle time. A 48K with an AY plays the AY title
tune (`snd_ay48`); the 128K is unchanged.

What that means for `b2_`:
* `b2_play` / `b2_cont` (the CPU is the music's, interrupts off) are
  for screens that stand still: a loading screen, a static menu, a
  jingle between scenes. A screen that moves on the 128K must not use
  them: its picture would freeze (the first Glimmerwood variant did).
* A moving screen plays `b2_` only in frame_sync's idle time (the
  HALT's place), until the frame's interrupt. The Glimmerwood
  animated variant is a working example (below); `b2_slice` (proposed)
  makes it a Kit entry.

## Built

### Converter: `zx_music::beeper_music` (crates/zx-music/src/beeper_music.rs)

`to_beeper(&Song, &BeeperOptions) -> Result<BeeperSong, String>`. It works
on the AY version frame by frame (the reference player's registers:
samples, ornaments, envelopes and effects as heard), so it needs nothing
but the song:

* **Melody and bass.** Per row, the melody is the channel that sounds
  most, loudest and highest, starts notes and is not a chord arpeggio,
  with a cost for switching (it stays on a channel through a phrase and
  moves when another takes it over). The bass is the lowest other
  channel that sounds. `Choice::Channel(n)` / `Choice::Off` force them.
* **Third channel** (`fold: Some(Fold)`, off by default): a fast
  arpeggio in the bass (or melody) voice, `own:other` ticks; it plays
  alone where the voice is silent.
* **Drums** (`drums`, on): noise notes and steep tone drops become the
  engine's kick, snare and hat.
* **Volume** becomes pulse width (`sin(pi w) = level`, 1.5 dB steps;
  `volume_curve` < 1 brings quiet notes up, `min_width`). Hardware
  envelopes are followed frame by frame; a fast periodic one (the
  "buzzer" bass) becomes a tone.
* **Pitches**: a semitone table taken from the song's own note table at
  the AY clock (`ay_clock`, 1 773 450 Hz), as 16-bit phase steps of the
  128-T loop at `cpu_hz` (3 500 000). The voices' phases stand still
  while the engine works between ticks (921 T, the hook's `hook_t`, the
  events on average), so the steps are raised by that share: the mean
  pitch is the AY's. Convert with the hook's T-states (`hook_t`, default
  36 = `b2_anykey`); each 100 T off is about 2.5 cents. That holds while
  the gap is shorter than half the note's period. A longer gap (a hook
  that draws, or the idle-time player's frame of title work) is heard as
  bursts of the loop's own pitch, so those notes take the AY's pitch
  unraised. AY vibrato, slides and detune are rounded to the nearest
  semitone.
* **Tempo**: a tick is one AY frame (`tick_seconds`, the 128K's 70 908 T
  at 3 546 900 Hz), so the 48K version keeps time with the AY one.
* **Output**: `to_bytes` (format in beep2.asm's header), `to_asm`,
  `to_c`, `to_basic`, `program_source(org)` (engine + song + a driver
  that plays it until a key; previews and tests), `ticks()` (what each
  voice does each tick, decoded from the bytes), `summary()`, and a
  `ConvertReport` (melody and bass channel per row and per frame with
  their AY pitch, pitch errors, rounding, dropped frames, drums).

`zx_music::player::FrameEvents` / `Pt3Player::events()` (row, note on /
off, note, enabled per channel) were added for it.

### Engine: Kit module `beep2` (games/kit/beep2.asm, `b2_`, 884 bytes)

```
ld hl,song          ; anywhere
ld de,hook          ; 0 = b2_anykey (any key stops)
ld bc,hook_t        ; the hook's T-states (<= 30000)
call b2_play        ; A = the hook's answer, 0 = song ended (no loop)
...                 ; redraw something
call b2_cont        ; same DE, BC: goes on where it stopped
```

| | |
|---|---|
| `b2_play(HL=song, DE=hook, BC=hook_t) -> A=why` | clobbers F BC DE HL alt; IX, IY kept; stack 8 + the hook's |
| `b2_cont(DE=hook, BC=hook_t) -> A=why` | the same; the stopped tick plays without calling the hook again |
| `b2_anykey() -> A` | 36 T, the DE = 0 hook |
| `b2_hook_fn() -> A=stop:u8` | callback: once a tick (50 Hz) before its sound, A = 0 go on, else stop; may use every register and the stack |
| vars | `b2_border` (border colour while playing), `b2_ticks`, `b2_events` (read only) |
| C / BASIC | `kit_b2_play`, `kit_b2_cont`, `kit_b2_anykey`, `kit_b2_hook_fn` (typedef `uint8_t (*)(void)`; a BASIC `FUNCTION ... AS UByte` via `@name`), from the contracts |

Sound: two pulse voices in a 128-T loop (27.3 kHz), one OUT per voice
every 64 T (72 once per 256 loops), all OUT gaps multiples of 8 T so the
48K's I/O contention delays only the first OUT after a tick's work.
Pitch steps 0.42 Hz. Code must be in uncontended RAM; the song anywhere.

Costs (constant-time paths; every one is taken from the tick's loops, so
it costs tone, not tempo):

| Work | T-states |
|---|---|
| a loop (both voices) | `B2_LOOP_T` 128 (+8 per 256) |
| between two ticks' loops | `B2_TICK_T` 921 + the hook's `hook_t` |
| an event (a row with changes) | `B2_EVENT_T` 526 + 29 per note or instrument byte + 21 per drum or ticks byte + 157 per voice started |
| drums (the tones stop) | kick 10 579, snare 9 551, hat 2 831 |

A typical note row (one voice, note + instrument) costs 526 + 58 + 157 =
741 T, 1% of the tick; a tick with no event loses 921 + `hook_t` T of
tone (1.5% with a 136-T hook). The hook budget: each 700 T is 1% of a
tick's tone; `hook_t` up to 30 000 (tempo stays exact if it is right;
longer work goes a piece a tick, or stop, work, `b2_cont`).

Tempo is exact to the T-state but for: ticks whose loops fall below 513
are 8 T short (a wrap fewer), and a song's loop costs 104 T once.

Interrupts: DI while playing, EI when `b2_play` / `b2_cont` return
(always, whatever they were). IX and IY are kept for the ROM's IM 1. The
Kit's `frames` does not count while playing; `b2_ticks` does.

On the 128K family `b2_` plays 1.3% (23 cents) sharp and fast (a faster
clock) and the 228-T line lets some OUTs be delayed: use the AY there.

### AY detection: Kit module `ay48` (games/kit/ay48.asm, `snd_ay48`, 73 bytes)

`snd_ay48() -> A=present:bool`, clobbers F BC DE HL, 232 T (no AY) to
2 890 T (AY), stack 4; call it with no interrupt routine writing the AY.
It writes R0 = $5A, R2 = $A5 through $BFFD, reads both back through
$FFFD, then swapped, each read 10 times 37 T apart, and leaves both 0.
Without an AY, IN $FFFD reads the floating bus: $FF in the border and in
each line's 96 T of horizontal blanking, so ten reads over 370 T (more
than a 224-T line) always meet an $FF, whatever the screen holds.

```
ld a,(machine)      ; a 128K has its AY
or a
call z,snd_ay48     ; a 48K: is there one?
ld (have_ay),a
```

Order for a game: AY (a 128K, or a 48K where `snd_ay48` says yes), else
`b2_` on the beeper.

### Studio: Tools > Music studio

"▶ 48K beeper" next to "▶ Song" plays the song as a 48K without an AY
hears it, and the ⚙ menu next to it holds the converter's options
(melody, bass, third channel as an arpeggio, drums, dynamics, narrowest
pulse, "Automatic") and the last conversion's report (size, pitch error,
voices per row, drums). Changing an option while it plays plays it
again. The worker (crates/ferrite/src/music_preview.rs, `play_beeper`,
`beeper_machine`) converts the song, assembles `program_source` and runs
it on an emulated 48K, streaming its sound; the tracker grid follows (a
tick is an AY frame). Files: crates/ferrite/src/music_preview.rs,
crates/ferrite/src/ui/music/beeper48.rs (new), ui/music/mod.rs (button,
menu, `play_beeper48`).

### Glimmerwood A/B (scratch only; the release is untouched)

crates/ferrite-games/examples/beep_ab.rs builds the release (and checks
it against games/showcase/glimmerwood.tap/.tzx), a variant, renders and
measures. The variant's title: `b2t_select` (in title.asm, overlay) asks
`machine`, then `snd_ay48`: an AY (128K, or 48K with one) plays the PT3
title module as the release does; else `b2_`.

Memory: Glimmerwood has 4 bytes free in its cold area. But on a 48K
without an AY the PT3 player and title module ($C000-$CBA8, 3 001 bytes,
uncontended) are never used, so `b2_` (engine, song, the title loop
`title_b2` and its hook: 1 585 bytes) is assembled there and stored
zx0-packed in three pieces: 473 bytes at the end of the data area (where
the Kit-format title song was, which only the release's 48K title
played), 512 at $6000 (light map end, unused until the first title) and
150 in the IM 2 page's gap at $BF01. The first title without an AY
unpacks them once (`b2t_unpacked`). Two builds: A with the `b2_` code at
$C000 in place of the PT3 player (bytes, symbols), B the variant.

The first variant, glimmerwood-b2.tap, has its own title loop on `b2_`.
The page is drawn, then the tune plays. The hook (`b2t_hook`, 134 T plus
contention, `hook_t` 136) counts the page's time and reads the keys and
Kempston fire. A key stops the music, `menu_keys` decides, the screen is
updated, and `b2_cont` goes on. **The fireflies do not move while the
music plays, which breaks the 48K sound rule**: the animated variant
below replaces this one. It is kept for comparison only.

The folded version (third channel as an arpeggio, 2 008 bytes of code
and song) does not fit (95 bytes short); it is measured in a bare
program instead.

### Glimmerwood animated variant: `b2_` in the idle time (glimmerwood-b2-anim.tap)

The title is the release's own code, unchanged: `title_scene`'s loop
(`frame_sync`, `bg_apply`, `spr_render`, `flies_update`, `menu_keys`, the
page's time). Two lines of title.asm change. `.beep` calls `title_b2`
(on) instead of the Kit player, and `.leave` calls `b2t_leave`, which
mutes the AY or turns `b2_` off. The variant code (in the `b2_` blob,
beep_ab.rs `B2_SLICE`) does the rest:

* `b2s_on`: sets the song up. `b2_play` is called with a hook that stops
  at once, so the first tick is read but not played. It records
  `frames` and puts two hooks in place: `isr_hook` → `b2s_isr` (which
  then jumps to the Kit's `snd_isr`) and `idle_hook` → `b2s_idle`.
  `b2s_off` puts both back.
* `b2s_idle` (frame_sync's idle hook, interrupts on). If a Kit sound
  effect is playing (`snd_period` ≠ 0), it jumps to the Kit's
  `beeper_idle`, so effects come first. Otherwise it reads the ticks due
  (one per frame since the last; `b2_event` and `b2_voices`, stopping if
  the interrupt comes), then plays the tick's drum and `b2_sound` with
  65 535 loops: it runs until the interrupt. It keeps BC' DE' HL'.
* `b2s_isr`: rewrites four jumps so that the loops run to their ends:
  `b2_sound`'s `jr nz,.loop`, the snare and hat noise loops' `djnz`, and
  the kick's delay `jr nz`. Each loop then ends at its next jump (at most
  128 T after the ISR), and the next frame's work starts at once.
  `b2s_idle` restores the jumps (`b2s_go`) before it checks `frames`, so
  an interrupt in between is never lost. No DI is long enough to swallow
  an interrupt.
* The song is converted for a tick of one 48K frame (`tick_seconds` =
  69 888 / 3 500 000) and `hook_t` = 57 815 (the title's mean work), so
  every note takes its in-loop pitch (the bursts' own; converter worst
  2.0 cents). Tempo is 50.08 Hz, the 48K's frame rate: 0.12% faster
  than the 128K, as the release's 48K title is.
* Memory: code and song are 1 617 bytes, zx0-packed into 467 + 512 +
  150 bytes in the same places as before. The folded song does not fit:
  2 040 bytes, 181 short.

The frame-locked alternative failed. In that design the AY title's loop
was `b2_`'s hook (`ei; frame_sync; di; ...`, a tick per frame), and the
hook's work measured from the interrupt was a mean of 57 815 T and up to
69 849 T of the 69 888-T frame: interrupt and frame_sync 631, bg_apply +
spr_render 24 273 (max 31 996), flies_update 31 597 (max 39 600),
menu_keys 1 229. The hook alone can fill a frame, so a fixed-length
`b2_` tick cannot be one frame. No tick out of 1 150 kept to the frame,
and the fireflies got 646 updates in 1 300 frames against the AY's
1 203: half speed. Updating every second tick, or splitting the work
over two ticks (render on one, flies_update on the next, at most
39 600 T a tick), would give at most one update per two frames (25 Hz,
at most 650 in 1 300 frames). That fails "exactly as on the 128K" by
construction, so neither was built.

## Measurements (beep_ab, 2026-12-07)

48K, emulated (`Machine` + watchpoints on OUT $FE + `take_audio`),
against the AY render (zx-music Pt3Player + renderer). Pitch: per AY
melody note, over its whole ticks but the first and last, the mean
frequency of `b2_`'s melody voice (periods inside the loops times the
share of time in loops; drums left out), against the AY's mean. Release
(Kit player): median period inside its bursts. Onsets: first steady
cycles after each AY note start, drift from the first notes' offset.
Presence: share of each melody-note frame with tone. Bass: Goertzel at
the AY bass note (its first five harmonics) 9 dB above the frequencies
5-8 semitones off.

| Glimmerwood title (25.6 s) | release 48K (Kit player, beeper lead) | variant 48K `b2_` | `b2_` folded (bare) |
|---|---|---|---|
| melody pitch, median / worst | 26.2 / 30.4 cents | **1.6 / 3.0 cents** | 1.5 / 5.0 cents |
| onsets found | 17 of 71 | 71 of 71 | 71 of 71 |
| drift at the end / largest | -14.1 / 28.8 ms | **-1.0 / 7.0 ms** | +0.3 / 6.2 ms |
| tone in melody frames (median) | 4.8% | **100%** | 100% |
| frames with tone >= 90% | 0% | **99.8%** | 99.8% |
| bass line present | 25.4% | **99.4%** | 75.8% |

Variant on a 48K with an AY (`ay_on_48k`): `snd_ay48` = 1, PT3 plays,
bass present 99.7%; on a 128K: 99.7% (as the release). A title page turn
silences `b2_` for 105 ms (the page is redrawn between ticks).

Demo song (15.4 s, drums, vibrato everywhere): pitch median 5.7 cents,
worst 37 (57 of 58 notes have AY vibrato or slides: `b2_` plays the
nearest semitone); onsets 93 of 93, drift -9.0 ms at the end, trend +0.6
ms a minute; tone >= 90% in 91.6% of melody frames (drums stop it);
bass 99.3%.

Converter's own pitch error (phase step resolution): Glimmerwood worst
3.9 / median 0.6 cents, demo 2.7 / 0.2.

### Animated title (beep_ab-anim.txt)

The AY title on a 128K, the release's title on a 48K and the animated
variant on a 48K, each over 1 300 frames from the title's first frame,
with pages turning:

| | AY (128K) | release 48K | variant 48K, `b2_` in idle time |
|---|---|---|---|
| fireflies' updates in 1 300 frames | 1 203 | 1 203 | **1 203** |
| frames without an update (the loop overran) | 113 | 120 | 96 |
| updates against the AY's, per frame | | -4 … +2 | **-2 … +1** (0 at the end) |
| positions after the same update | | 1 203 of 1 203 equal | **1 203 of 1 203 equal** |
| page turns at frame | 407, 813 | 411, 815 | 408, 813 |
| sprite writes behind the beam (frames) | 384 (3 of 1 200) | 576 (5 of 1 200) | 90 (2 of 1 202) |
| key C: mode changed after / ENTER: title left after | 1 / 4 frames | 1 / 4 | 1 / 4 |
| title after the demo: updates in 300 frames | 300 | 300 | 300 |

The variant keeps closer to the AY than the release's 48K title does,
because the 48K's interrupt is lighter than the 128K's PT3 player. The
demo animates as on the release: the picture changes in 433 of 600
frames against 432. Its random seed differs, because the demo starts a
few frames apart. The mode key's click (2 frames) falls inside the
page redraw on all three, so none of them plays it.

The sound has whatever the title leaves:

| | frozen variant (`b2_play`) | animated variant (idle time) |
|---|---|---|
| title's work a frame (interrupt to the idle sound) | none (frozen) | mean 58 768 T (44 730-69 803) |
| frames with no idle time | 0 | 117 of 1 300 |
| sound a frame | 98% | mean 11 120 T, 15.9% (87 loops) |
| voice A's tone, of all the time | 98.2% | **11.9%** |
| gaps, mean / longest | 0.35 / 0.64 ms | 13.6 / 39.1 ms |
| buzz: the tone's gate at 50 Hz, against its mean | -34.9 dB (-26.1 dB with harmonics to 1 kHz) | **-0.6 dB** (+0.5 dB) |
| melody pitch measured (median / worst) | 1.6 / 3.0 cents | 31 / 93 cents* |

\* Each burst lasts about 3 ms, one or two periods of a melody note. Its
spectrum is a comb with lines 50 Hz apart around the note, so the
heard pitch is blurred by up to half a line spacing. The loop's own
pitch is exact (converter worst 2.0 cents). It cannot be anchored to
real time: the burst's start within the frame is unknown, because a 48K
has no timer.

The release's 48K title has the same structure: its Kit player lead
plays in `beeper_idle`, the idle time. Its spectrogram is equally
buzzy. The animated variant plays both voices in that time.

Files in /tmp/claude-0/s/644348934172/scratchpad/beep/ (beep_ab.txt has
all the numbers): glimmerwood-ay, glimmerwood-48k-before,
glimmerwood-48k-b2, glimmerwood-48k-b2-fold, glimmerwood-48k-ay,
glimmerwood-128k-ay, demo-ay, demo-48k-b2, glimmerwood-48k-b2-anim
(each .wav and -spectrogram.png: 30 Hz-5 kHz log, 10 ms columns; red
dots the AY melody, green the AY bass); glimmerwood-b2.tap / .tzx (the
frozen variant), glimmerwood-b2-anim.tap / .tzx (the animated one),
beep_ab-anim.txt. Copies for the user are in
/root/thingy/ferrite/tmp/beeper-ab/ (README.txt).

## Tests

* crates/zx-music/tests/beeper_music.rs (9): melody/bass choice, the
  melody moving channel, volume to width and noise to drums, folding,
  pitches within a few cents (and, for a long gap, the AY's own pitch), encoding round trip and exports, the
  engine on a flat Z80 tick by tick against `ticks()` (widths, steps,
  drums, every tick's length = the declared constants exactly, tempo
  drift <= 128 T over 800 ticks through the loop), 48K OUT gaps (97%+ at
  64/72 T), any key stops it on the 48K.
* crates/ferrite-games/tests/beep2.rs (7): every routine has a contract;
  the static checker agrees; declared costs hold (b2_sound for loops
  1..4097, every drum, b2_voices, b2_start, b2_anykey); the hook stops and
  `b2_cont` goes on (interrupts on after, either way); a song without a
  loop returns 0; tiny C and BASIC projects using `kit_b2_play` with a
  hook.
* crates/ferrite-games/tests/ay48.rs (4): contract statically; cost both
  ways (flat Z80 with and without an AY, registers left as said); all 8
  models with and without `ay_on_48k` (and the 128K family with paging
  locked), calls at phases across a frame: present exactly where an AY
  answers; the floating bus on 48K / 16K / TC2048 with screens full of
  the test values: never present (900 calls each).
* crates/ferrite/src/music_preview.rs: the preview test also plays the
  demo song's 48K beeper version and checks sound and frames.

## Limits and notes

* Semitone pitch table: AY vibrato, slides and detune become the
  nearest note (the demo song rounds by up to 53 cents). A finer table
  (one step per distinct AY pitch) would follow vibrato at the cost of
  table size.
* Pitch is tuned for one `hook_t` (2.5 cents per 100 T off).
* In idle time (a moving screen) `b2_` is a 50 Hz-gated sound. On
  Glimmerwood's title it has about 16% of the frame, and none in the 9%
  of frames where the title overruns. Only less work in the frame gives
  it more time, and that work belongs to the game (flies_update's
  masked copies: 31 600 T a frame). Changing it is the user's decision.
* In-game sound on a 48K with an AY stays on the beeper in Glimmerwood:
  the Kit 1 sound code gates AY output by `machine`. Follow-up: a
  `have_ay` byte set from `snd_ay48` (a Kit sound change).
* Ferrite's `ay_on_48k` clocks the AY at the CPU's half (1.75 MHz on a
  48K), so a PT3 module tuned for the 128K's 1.7734 MHz plays 22 cents
  flat there (the 48K+AY render shows it).
* The variant tapes are 1.1 KB longer than the release's
  (glimmerwood-b2.tap 29 749 bytes against 28 657): the packed pieces.
* kit_c's `kit_bas_matches_the_contracts` builds every Kit module at
  $6600 and overflows $9C00 at the moment (K3's work in progress; still
  over with beep2 and ay48 left out, checked at org $5E00); beep2 and
  ay48 add 957 bytes to that build.

## Proposals (not built)

* **`b2_slice`: `b2_` in idle time, as a Kit entry** (replaces the
  earlier fixed-slice idea, which took time from the frame and broke
  the 48K sound rule). The animated variant's code, moved into beep2.asm:
  * `b2_slice_on(HL=song)` installs the ISR stop and the idle hook, one
    tick per frame;
  * `b2_slice_off` removes them;
  * the four loop jumps get labels, so the ISR stop does not depend on
    offsets.

  Effects keep priority (the Kit's `beeper_idle`), and the song catches
  up after frames without idle time.

  For a game, the same rule holds: music and effects get what
  `frame_sync` leaves, never a fixed share. Two options for busy frames:
  * thin the music on purpose: the converter's `drums: false`, one
    voice, or a `b2_slice` flag that plays voice A only;
  * let a song mark ticks that may be dropped.

  About 130 bytes beyond `b2_`. Tests:
  * the flat-Z80 tick test with an interrupt;
  * the ISR stop's latency (128 T at most);
  * no interrupt lost.
* **K9 work** (frame-sliced or in-game sound) follows the same rule. Any
  design that puts OUTs into the game's own loops, or that holds the
  frame for the music, is out.
* Glimmerwood with `b2_` for real (the user decides): the animated
  variant's layout, and `have_ay` for in-game sound on a 48K with an AY.
* Studio: export the `b2_` song (asm / C / BASIC: `to_asm`, `to_c`,
  `to_basic` exist) from the Export tab.

## Resume here

* Rerun the A/B (about 40 s): `CARGO_TARGET_DIR=target/agent-beep nice
  -n 10 cargo run -j 4 -q -p ferrite-games --example beep_ab --
  /tmp/claude-0/s/644348934172/scratchpad/beep`. The animated variant's
  section is `animated()` in beep_ab.rs, and the report goes to
  beep_ab-anim.txt.
* Tests: `cargo test -p zx-music --test beeper_music`, `cargo test -p
  ferrite-games --test beep2 --test ay48`, in crates/ferrite `cargo test
  music_preview`.
* Engine constants live in beep2.asm (`B2_*`); the converter reads them
  from the source (`EngineTiming::of_engine`), and the flat-Z80 test
  fails if the code and the constants disagree.
