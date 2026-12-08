# 2.5D road racing for the Kit: research and design (K10)

Status: **research for review** (K10's first step, PLAN.md §4.15). There is
no K10 code yet. This document changes no other file: changes it proposes
for PLAN.md are listed in §8.

Written 2026-12-07 from:

* contemporary reviews and developer accounts (References; every fact is
  marked, see "How to read §1");
* measurements in Ferrite of 24 runs of 20 classic Spectrum racers, loaded
  read-only from the user's local archive and driven with scripted keys, by
  the method in §2.1;
* the Kit as it is: PLAN.md, PROGRESS.md, FLIGHT.md (the model for this
  document), games/kit/README.md, docs/IDEAS.md.

No code, data or graphics were taken from any game. Methods are described
in our own words, and every game concept in §5 is our own. Screenshots and
frame sequences stay in the scratch folder (§2.5), outside the repository.

## 0. Summary

**What the classics did.** Spectrum road racers updated their picture 4.6
to 12.9 times a second. Measured in Ferrite, while racing (§2.2):

| Game | Model | Updates per second |
|---|---|---:|
| Pole Position (1984) | 48K | 4.6 |
| Out Run (1987) | 48K / 128K | 5.2 / 4.7 |
| Cisco Heat (1991, attract demo) | 128K | 4.8 |
| Road Blasters (1988) | 128K | 4.8 |
| Chase H.Q. II (1990) | 128K | 5.5 |
| Lotus Esprit Turbo Challenge (1990) | 128K | 6.2 |
| Out Run Europa (1991) | 128K | 6.2 |
| Enduro Racer (1987) | 48K / 128K | 6.6 / 7.5 |
| Turbo Out Run (1989) | 128K | 6.9 |
| Super Hang-On (1987) | 128K | 8.4 (3.3 on the starting grid) |
| Continental Circus (1989) | 128K | 9.0 |
| Power Drift (1989) | 128K | 9.6 |
| Chase H.Q. (1989) | 48K / 128K | 10.0 / 10.3 |
| Chequered Flag (1983) | 48K | 10.9 |
| WEC Le Mans (1989) | 48K / 128K | 11.8 / 11.4 |
| Full Throttle (1984) | 48K | 12.9 |

**How they did it** (§1, §2):

* A **monochrome playfield**: ink on one paper colour, with dither patterns
  for the ground bands, kerbs and road. Colour lives in the sky band, the
  HUD and sometimes the player's car.
* The road is **built off screen** and then written out. WEC Le Mans, Chase
  H.Q. and Power Drift build a 4 KB picture in RAM and write only about half
  of the view's bytes to the screen each update. Continental Circus rewrites
  all 5 KB of its view directly.
* **Roadside objects at 5-8 pre-drawn sizes**, each size held for 2-4
  updates as the object approaches. The developers stored "each graphic at a
  range of different sizes" and drew the small ones by hand.
* **The 128K bought sound and one-load games, not speed.** Only Cisco Heat
  double-buffers, at 4.8 updates a second. WEC and Chase H.Q. run at the
  same rate on both machines, and Out Run is slower on the 128K.
* **Steering** first shows on screen 4-8 frames after the key at best
  (Continental Circus, Chase H.Q.) and 10-39 frames at worst (Road Blasters,
  Out Run Europa) (§2.4).

**What to beat** (§3). The best classics set these bars:

* rate: 10-13 updates a second (WEC, Full Throttle, Chase H.Q.);
* response: 4-8 frames;
* objects: 7-8 sizes (Chase H.Q.), dense scenery (Enduro Racer), 3-5
  rivals in view (Power Drift);
* hills with a horizon that rises and falls (WEC);
* a clean monochrome playfield with colour around it (Chase H.Q.).

They lost marks for:

* stripes that do not speed up with the car (Pole Position, Speed King 2);
* slowdowns in busy scenes (Out Run, Super Hang-On);
* inconsistent collisions (Power Drift, WEC);
* multi-loads (Out Run, Turbo Out Run).

K10's targets:

* **25 updates a second on the 128K** and **16.7 on the 48K**: 2.2 and
  1.4 times the best classic;
* steering visible within 3 frames (128K) and 4 frames (48K);
* 8 sprite sizes, 6 rivals and 8 roadside objects in view without a drop;
* one load on both machines.

**The proposed module.** One new Kit file and one extension:

| File | Prefix | What |
|---|---|---|
| `road.asm` | `road_` | the course walker, slot projection with curves, hills, crests, width changes, forks and tunnels; row spans; a PUSH row writer with distance stripes; the sky, skyline and horizon attributes; objects collected far to near; lane and distance collision; rival movers |
| `scale.asm` (behind `SPR_SCALE`, on K3's sprites) | `rsp_` | scaled masked sprites: the size chosen from the slot's scale, clipping at crests and screen edges, mirroring, pattern-span drawing for the largest sizes, a magnified fallback on the 48K |

The 128K draws into the hidden screen. The 48K draws into a 3.5 KB shadow
buffer and copies it behind the beam, so no frame is torn. §4.10 lists the
risky estimates and nine spikes. Spikes R1-R5 are the go/no-go on the frame
rates.

**The game.** Four original concepts are in §5. The recommendation is
***Tideway***: a courier racing the tide across causeways between islands.
The rising water narrows the road from its low edges. It uses every road
feature, and is fun in the first five minutes: one crossing before the sea
closes it.

**Size.** K10 as described here is 6 in the plan's units, against 4 in the
plan. §7 shows what to cut to stay at 4.

## 1. Survey: what the classic racers drew and how

### How to read §1

* **C:** a source says it; the URL is given (review transcripts as ZXSR n,
  see below).
* **M:** measured by us in Ferrite (§2).
* **I:** inferred: our reading of screenshots and frame sequences taken in
  Ferrite, or of indirect evidence; the evidence is named.

Most Spectrum sources are magazine reviews. Their transcripts were read on
the ZXSR mirror at games.speccy.cz, cited here as **ZXSR n** =
`https://games.speccy.cz/zxsr/zxsr.php?id=n`. Each n is the game's
Spectrum Computing database number. CRASH, Your Sinclair and Sinclair User
are abbreviated C, YS and SU, with the issue number and score. Every quote
was checked word for word against the raw text of its page (not against
search snippets). "(sic)" marks a typo that is in the transcript.

Developer accounts of methods are rare, and every one found is used. None
was found for WEC Le Mans, Super Hang-On, Chequered Flag or Deathchase.

"View rows" are the screen pixel rows (0-191) that the game's road drawing
wrote, from our write watchpoints (§2.1). Sizes in pixels are from our
screenshots.

### 1.1 The games

**Deathchase** (Micromega 1983; 16K).

* **Drew:**
  * no road: a forest floor with trees that grow as they approach;
  * cyan sky, green ground, the handlebars at the bottom;
  * a boxed HUD below the view.

  I: our screenshots. View rows 16-159 (M).
* **Method:** the author reused the "planar 3D" of his earlier Luna Crabs,
  in which objects simply grow as they approach. A reverse-engineer calls the
  engine "not strictly 3D". C: Retro Gamer reprint,
  <https://www.wizwords.net/deathchase-a-celebration> (secondary).
* **Speed:**
  * C 1 (Feb 84), 92%: "Fantastic graphics, exceptionally smooth movement,
    the bike handles really well". C: ZXSR 1303.
  * YS 43 (Jul 89, budget), 69%: "Graphics are rubbish, gameplay is jerky".
    C: ZXSR 1303.
  * M: 6.6 updates a second, but the screen changes in 33 frames a second.
    The trees are moved between full updates.
  * M: one routine takes 81% of the time, about 427 kT an update.
    Contention is 19% (the code runs in contended RAM).

**Chequered Flag** (Psion for Sinclair 1983; 48K).

* **Drew:**
  * a cockpit view: the road and the horizon above a large dashboard of
    dials (revs, speed, gear);
  * a black road on green grass, a cyan sky, red stands at the roadside.

  I: our screenshots. View rows 12-95 (M); the dashboard below.
* **Road:**
  * "The road ahead is seen in full perspective, although the horizon is
    flat, and includes bends and hills." C: C 3 (Apr 84), 71%, ZXSR 912.
  * The later YS 59 (Nov 90), 64%, says the opposite about hills: "the road
    is one of the best around (although there are no hills)". C: ZXSR 912.
* **Rivals:** "the lack of any other cars on the circuit with you." C: C 3,
  ZXSR 912.
* **Speed:** M: 10.9 updates a second (4-5 frames each). Per update:
  * a geometry routine called 79 times: about 98 kT (30%);
  * the view redrawn: 121 kT (38%).

**Full Throttle** (Micromega 1984; 48K).

* **Drew:**
  * a motorbike race on a black road over green ground, with a cyan sky;
  * the player's bike in yellow;
  * text HUD above the view.

  I: our screenshots. Road rows 104-167, 64 rows (M).
* **Colour:** the other riders are green like the grass, so "it avoids
  those ugly Spectrum colour attribute problems that tend to so bedevil 3D
  road games." C: C 7 (Aug 84), 91%, ZXSR 1908.
* **Rivals:** "The bikes themselves flicker, but with at least three or
  four in view at a time that is not surprising." C: SU 31 (Oct 84), 8/10,
  ZXSR 1908.
* **Speed:**
  * M: 12.9 updates a second (3-4 frames), the fastest measured.
  * M: one line routine runs 64 times an update, 2.9 kT a line: 189 kT,
    70% of the time.
  * M: the road is drawn top to bottom straight onto the shown screen, over
    3-4 frames; the screen changes in every frame.

**Pole Position** (Atarisoft 1984; 48K).

* **Drew:**
  * a black road with white centre dashes and red and white kerbs;
  * a blue sky with a band of mountains;
  * the player's car in colour at the bottom; HUD on top.

  I: our screenshots. Road rows 96-191 (M).
* **Speed and cues:**
  * "The road, for instance, scrolls past at the same speed, whatever speed
    your car is doing". C: C 12 (Jan 85), 68%, ZXSR 3807.
  * "the 3D animation of the other cars is a little bit jerky". C: the same.
  * "Flickering red and white lines mark the edge of the circuit". C: SU 43
    (Oct 85), 3/5, ZXSR 3807.
  * M: 4.6 updates a second (10-12 frames).
  * M: the interrupt routine takes 24.7% of the CPU. Every second interrupt
    it rewrites the road's attributes, so the red and white kerbs appear to
    move about 25 times a second, while the road geometry changes 4.6 times
    a second.

**Speed King 2** (Mastertronic 1987; 128K file).

* **Drew:** motorbikes on a black road over green ground, a red band at the
  horizon, a text HUD. I: our screenshots. Road rows 112-190 (M).
* **Cues:** "the white lines in the road go virtually the same speed [...]
  at 60mph as they do at 190mph". C: C 36 (Jan 87), 42%, ZXSR 4738.
* **Speed:** M: 9.4 updates a second (5-6 frames).

**Enduro Racer** (Activision 1987; 48K and 128K).

* **Drew:**
  * dirt-bike racing on a green ground with dense rows of trees on both
    sides of a straight road with dashed edges;
  * mountains in cyan and black on the horizon; a black rider; HUD on top.

  I: our frame sequence (`enduro-racer-48k-and-power-drift-128k-sequences.png`).
  View rows 64-191 (M).
* **Colour:** "generally monochromatic, with background colour changed for
  each course". C: C 40 (May 87), 92%, ZXSR 1628.
* **Road:** "When you approach a hill for the first time, you find you're
  over it before you con say Evel Knievel, let alone react." (sic) C: YS 16
  (Apr 87), 9/10, ZXSR 1628.
* **Speed:**
  * "large, beautifully drawn, fast and with very smooth scrolling". C: C 40.
  * "The jerky graphics show their age a bit". C: C 47 (Dec 87,
    retrospective).
  * M: 6.6 a second on the 48K (ISR 16%), 7.5 on the 128K (ISR 2%), single
    screen on both.
  * M: on the 48K, about 13 object draws an update at about 10.5 kT each:
    136 kT, 26% of the time.
* **Sprites:** the trees grow in steps. I: our sequence.

**Out Run** (U.S. Gold, by Probe 1987; 48K and 128K).

* **Drew:**
  * a blue sky in dithered bands, cyan mountains, green ground;
  * a road drawn with edge lines and stripes; a black car;
  * palm trees and signs; HUD on top.

  I: our screenshots. Road rows 112-191 (M).
* **Method** (C: Alan Laird, Probe programmer, interview,
  <https://reassembler.blogspot.com/2010/05/interview-with-alan-laird.html>):
  * with no scaling hardware, "we had to store each graphic at a range of
    different sizes", "in steps of say 10%";
  * the largest sizes were dropped first to save memory;
  * all maths was 8.8 fixed point, with lookup tables;
  * the game was "averaging about 3fps in the end".
* **Speed:**
  * on roadside objects: "if they total more than about four, the poor old
    Z80 begins to cough and protest and slows down noticeably." C: SU 70
    (Jan 88), 8/10, ZXSR 3563.
  * "the road itself isn't exactly the paragon of smoothness." C: C 49
    (Feb 88), 72%, ZXSR 3563.
  * in the tunnels "the whole thing slows down to the speed of a Commodore
    owner's brain waves." C: YS 27 (Mar 88), 8/10, ZXSR 3563. So it has
    tunnels.
  * M: 5.2 a second on the 48K (672 kT an update), 4.7 on the 128K.
  * M: on the 128K, about 14 object draws an update at about 7.9 kT each,
    15% of the time.
  * M: the 128K version draws into bank 7 as a buffer and copies to the
    shown screen; it never flips.
* **Loading:** "This must have one of the worst multiloads in history!" and
  "On the 48K you also have to load each track separately ... the problem is
  resolved on the 128". C: C 49, ZXSR 3563. For the 128K snapshot in
  Ferrite, see §2.6.

**Super Hang-On** (Electric Dreams 1987; 128K measured).

* **Drew:**
  * a motorbike on a yellow ground with a yellow road drawn by black lines
    and dashes;
  * a cyan sky in attribute bands, black mountains;
  * the player's bike in colour; a colourful HUD on top.

  I: our screenshots. View rows 48-191 (M).
* **Colour:** "All the items on the screen have a colour of their own, with
  some very tricky attribute cheating going on." C: YS 26 (Feb 88), 8/10,
  ZXSR 5019. The game has an option to switch colour off: "I found only one
  combination useful: high sensitivity with attributes off." C: C 49
  (Feb 88), 85%, ZXSR 5019.
* **Speed:**
  * "The illusion of speed is achieved by road-side objects which scroll
    past and the way the road twists and turns." C: SU 70 (Jan 88), 10/10,
    ZXSR 5019.
  * "large detailed bikes, with jerky but fast animation". C: C 49.
  * M: 8.4 updates a second while racing, but only 3.3 a second on the
    starting grid, with the whole field in view.
  * M: inside one routine of 100 kT an update (24% of the time), another
    runs about 135 times an update. I: once per row of the 144-row view.
  * M: the interrupt routine takes 32%. The picture is built in a buffer in
    bank 0 and copied.
* **Loading:** "Each continent requires a separate Load". C: SU 70.

**Crazy Cars II** (Titus 1988; 48K measured).

* **Drew:** a black road with grey dithered distance bands on white ground;
  HUD panels on top. I: our screenshots. View rows 64-191 (M).
* **Speed:**
  * "you still don't get much of an impression of speed." C: SU 88
    (Jul 89), 53%, ZXSR 1123.
  * M: 8.2 updates a second.
  * M: contention 14.6%: the main loop is at $5BC2, in contended RAM.

**Road Blasters** (U.S. Gold 1988; 128K measured).

* **Drew:**
  * a green road and ground with black distance stripes;
  * white mountains on a blue surround; HUD panels below the view.

  I: our screenshots.
* **Speed:**
  * "the monochromatic track scrolls fairy smoothly till you come to a
    bend, when everything gets quite jerky." (sic) C: C 55 (Aug 88), 84%,
    ZXSR 4157.
  * "the control is a little over sensitive". C: YS 34 (Oct 88), 8/10,
    ZXSR 4157.
  * M: 4.8 updates a second (8-20 frames apart), yet the screen changes in
    every frame.
  * M: the interrupt routine takes 38%. It moves a few rows of ground
    stripes each frame, so bands run towards the horizon at 50 Hz. The full
    view is redrawn every 8-9 frames.

**WEC Le Mans** (Imagine 1989; 48K and 128K).

* **Drew:**
  * a cyan sky with a cloud pattern and a band of hills;
  * a yellow ground with black dithered bands as distance stripes;
  * kerbs in black and white checks;
  * chevron signs in rows of 4-6 and billboards in overlapping groups;
  * the player's car in blue; a big red timer in the HUD.

  I: our screenshots and sequence (`wec-le-mans-128k-sequence.png`,
  `wec-billboards-and-power-drift-zoom.png`). View rows 64-191 (M).
* **Road:** "These scroll towards you very smoothly. The horizon lifts and
  falls as you climb and descend the hills." C: SU 83 (Feb 89), 91%,
  ZXSR 5648. I: in our sequence the ground bands recede and the sky grows as
  the car crests a hill.
* **Colour and collisions:** "The colour clash on the sides of the road is
  pretty unpleasant, and as for the collision detection - well!" C: C 62
  (Mar 89), 66%, ZXSR 5648.
* **Collisions:** "no matter how slow you're going, whenever you hit
  something you skid to a complete halt." C: YS 63 (Mar 91, budget), 94%,
  ZXSR 5648.
* **Speed:**
  * M: 11.4 updates a second on the 128K, 11.8 on the 48K.
  * M: paced by HALT, never faster than one update every 4 frames (12.5 a
    second): the CPU is idle 9-11% of the time.
  * M: about 278 kT an update (128K), 269 kT (48K). It stays at 10.0 a
    second with the car standing still.
  * I (write watchpoints by code page, §2.3): the view is built in a 4 KB
    buffer at $F000-$FFFF, about half of the CPU. Then about 2,100 bytes an
    update are written to the screen: half the view, which suggests that
    only changed bytes are written.
* **Sprites:** billboards in about 5-6 sizes, about 16-48 px tall. I: our
  sequence.
* **Machines:** "the 128 is the only machine with in-game effects". C: SU 83.

**Chase H.Q.** (Ocean 1989; 48K and 128K).

* **Drew:**
  * a white-framed HUD on top with a red and a blue light;
  * a cyan sky with mountains, a yellow ground with dithered distance bands;
  * a road with dashed lane lines and a striped kerb; the black car, which
    throws smoke clouds in hard turns.

  I: our sequence (`chase-hq-128k-sequence.png`). View rows 64-191 (M).
* **Speed and colour:**
  * roadside objects "do jerk somewhat as they're approached, but the road
    itself is plotted in perfect perspective and moves smoothly and
    quickly." C: C 71 (Dec 89), 95%, ZXSR 903.
  * "Colour is added in the status area." C: the same.
  * "the astounding undulating hills, the ultra-smooth scrolling and the
    excellent speech (128K only)." C: SU 94 (Jan 90), 96%, ZXSR 903.
  * "the controls are a bit hard to use with pinpoint accuracy" and "it
    takes an age to load". C: YS 50 (Feb 90), 94%, ZXSR 903.
  * M: 10.3 updates a second on the 128K (344 kT an update), 10.0 on the
    48K (349 kT).
  * I (writes by code page): like WEC, a 4 KB buffer at $F000-$FFFF, with
    about 1,900 screen bytes written an update.
* **Method:**
  * The artist: his sprite editor could not scale, so "all the smaller
    frames of the cars and roadside objects had to be drawn from scratch".
    "Any background elements that required colour attributes were drawn on
    the Spectrum". C: Bill Harbison interview,
    <https://reassembler.blogspot.com/2012/06/interview-with-spectrum-legend-bill.html>.
  * Third-party reverse-engineering notes (secondary: not by the team, and
    the repository holds AI-agent files, so the write-up may be
    AI-assisted). C:
    <https://raw.githubusercontent.com/dpt/ChaseHQ/main/C/docs/road-drawing.md>,
    `stretchy-objects.md` in the same folder:
    * the road is drawn a scanline at a time from the bottom of a
      128-pixel playfield;
    * 21 distance slots hold curvature, height, lane layout and roadside
      objects;
    * the tables are rebuilt every frame, then the screen is filled with
      stack-pointer (PUSH) writes, with "no maths at all during the actual
      scanline rendering";
    * roadside objects are fixed bitmaps chosen by distance, plus bands
      that stretch.
* **Sprites:**
  * I (`chase-hq-128k-tree-approach-zoom.png`): a roadside tree passes
    through about 7-8 sizes, from about 16 px to more than 72 px tall.
    Each size is held for 2-4 updates while the tree slides down and
    outwards.
  * I: the canopy looks tiled from one small pattern, which fits the
    "stretchy objects" note.

**Power Drift** (Activision 1989; 128K measured).

* **Drew:**
  * a row of driver portraits in colour above the view;
  * a yellow track and ground under a cyan sky, with tall striped posts
    along both sides;
  * black karts.

  I: our sequence. View rows 64-191 (M).
* **Rivals:** 3-5 karts in view, in about 3-4 sizes. The posts vary in
  height. I: our sequence and zoom.
* **Speed and collisions:**
  * "it all moves so fast you don't even get time to moan about the use of
    colour". C: C 71 (Dec 89), 81%, ZXSR 3854.
  * "Why can you drive through the tyres of the other cars some times, but
    get bumped off after a tiny knock at others?" C: SU 93 (Dec 89), 79%,
    ZXSR 3854.
  * M: 9.6 updates a second, 9.7 in the pack at the start and 9.3 later:
    traffic hardly slows it.
  * M: the CPU is idle 4.6% of the time.
  * I (writes by code page): a 4 KB buffer at $F000-$FFFF, about 2,200
    screen bytes written an update.
* **Machines:** "In 128K the whole game loads in one, but in 48K the five
  main courses need to be multiloaded". C: YS 49 (Jan 90), 82%, ZXSR 3854.

**Continental Circus** (Virgin 1989; 128K measured).

* **Drew:** "The screen is split into two monochrome colours": a black
  road on white ground. C: C 69 (Oct 89), 90%, ZXSR 1057. I: cyan and white
  HUD text on top. View rows 32-191 (M).
* **Speed:**
  * "the scrolling isn't particularly smooth". C: YS 47 (Nov 89), 60%,
    ZXSR 1057.
  * M: 9.0 updates a second (10.0 at the start, 9.5 later); the CPU is
    idle 9.7% of the time.
  * I (writes by code page): it writes 5,120 bytes to the screen each
    update, exactly its 160-row view, directly and with no buffer.

**Turbo Out Run** (U.S. Gold, by Probe 1989; 128K measured).

* **Drew:** a cyan sky with a black city skyline, a green ground, a road
  with edge lines, the black car, a yellow and red HUD. I: our screenshots.
* **Road:** Probe's later racers added "infinitely variable curves and
  hills in the road". C: the Laird interview.
* **Speed:**
  * "There was very little impression of speed at all." C: YS 50 (Feb 90),
    70%, ZXSR 3565.
  * "a few more roadside objects would have given the player a better sense
    of speed." C: C 73 (Feb 90), 79%, ZXSR 3565.
  * "it very difficult to see cars directly ahead of you" (sic). C: SU 94
    (Jan 90), 78%, ZXSR 3565.
  * M: 6.9 updates a second (8.7 in the first 5 s, 5.8 later).
  * M: the screen bit of port $7FFD is written twice a frame, both times in
    the top border (lines 1-22), so the paper always shows the same screen.
    These are paging writes, not double buffering. The drawing routines
    write equal numbers of bytes to both screens.
* **Loading:** "There are 16 (count 'em - 16!) stages, and that means 16
  loads!" C: YS 50. "the 48K Spectrum will have to load in each section
  whilst 128K machines will load a few stages at a time". C: SU 94.

**Chase H.Q. II: Special Criminal Investigation** (Ocean 1990; 128K only).

* **Drew:** a cyan sky, a black city skyline, a magenta ground. I: our
  screenshots.
* **Machines:** "It's a 128K only game". C: SU 108 (Feb 91), 76%,
  ZXSR 906.
* **Speed:**
  * "there isn't any real sense of speed". C: YS 63 (Mar 91), 71%,
    ZXSR 906.
  * M: 5.5 updates a second; the screen bit is written in the top border
    as in Turbo Out Run.

**Lotus Esprit Turbo Challenge** (Gremlin 1990; 128K measured).

* **Drew:** a split-screen design. In one-player mode, the top view rows
  8-71 (64 rows) show the road, with a large picture of the car below.
  I: our screenshots; M: the rows.
* **Speed:**
  * "the fact that the window is relatively small may go some way to
    explaining how they got such impressive speed out of it". C: YS 61
    (Jan 91), 90%, ZXSR 2937.
  * In two-player mode, "the Speccy just can't cope with moving both
    rolling roads at a decent sort of speed". C: the same.
  * M: 6.2 updates a second in one-player mode; the interrupt routine takes
    42%.
* **Road:** "Going over a hill is a little tricky, though, as it's
  impossible to see what's coming up on the other side." C: C 84 (Jan 91),
  90%, ZXSR 2937.

**Days of Thunder** (Mindscape 1990; 128K measured).

* **Drew:** "the track is a vector graphics thingie, the cars are actually
  little sprites". C: YS 61 (Jan 91), 70%, ZXSR 1274. "a badly animated car
  trundling around a poor vector graphic track." C: C 84 (Jan 91), 43%. I: a
  dashboard below the view.
* **Speed:** M: 8.9 updates a second; the CPU is idle 7.5% of the time.

**Out Run Europa** (U.S. Gold, by Probe 1991; 128K measured).

* **Drew:** a monochrome white and black view inside a black frame, with a
  blue-framed HUD. I: our screenshots. View rows 24-135 (M).
* **Colour:** "this causes a wee bit of colour clash occasionally, but
  nothing too drastic." C: YS 71 (Nov 91), 83%, ZXSR 3567 (the mirror's
  only review).
* **Speed:**
  * M: 6.2 updates a second.
  * M: one drawing routine at $61xx takes 55% of the CPU and writes the
    screen directly. It sits in contended RAM, and contention costs 14% of
    the frame.

**Cisco Heat** (Image Works 1991; 128K, measured in the attract demo).

* **Drew:**
  * a colour playfield: a white and black city skyline, a red car, trees;
  * a cyan sea band at the bottom on the bridge section;
  * a large yellow HUD.

  I: our screenshots.
* **Speed:**
  * "flickering straight lines which scroll past with astonishing
    jerkiness" and "It makes the car unresponsive". C: YS 74 (Feb 92), 68%,
    ZXSR 968.
  * "terrible colour clash". C: C 95 (Jan 92), 49%.
  * M: 4.8 updates a second. It is the only true double buffer we saw: it
    draws the whole screen into bank 7, and flips once per update.

**Not measured:**

* *Buggy Boy*: our scripted keys did not pass the menu. "Elite has chosen
  to magnify the sprites to make them get bigger, leading to a definite
  chunky look." C: YS 31 (Jul 88), 7/10, ZXSR 746. "the game suffers
  terribly from locking up when too much appears on the screen". C: C 53
  (Jun 88), 71%.
* *Super Monaco GP*: our keys did not reach a race from the 128K snapshot
  (it runs its attract mode), and the tape hung at its "press any key"
  prompt (§2.6). "it doesn't quite capture the sensation of speed". C: C 88
  (May 91), 74%, ZXSR 5026.
* *TT Racer*: a race was not reached.
* *Miami Chase*: top-down, not a road racer.
* *Power Drift* 48K: it multi-loads its courses from the tape's second side.

### 1.2 Technique sources beyond the Spectrum

* **Lou's Pseudo 3d Page**, <https://www.extentofthejam.com/pseudo/> (C):
  * raster roads work by changing "some variable per line";
  * curves come from shifting each line sideways by an amount that grows
    with distance;
  * a per-line distance table (the "Z-map") also gives each line's sprite
    scale;
  * invisible "road segments" give smooth entries and exits of curves, and
    S-bends;
  * hills are made by moving where each segment is drawn.

  This is the arcade method that the Spectrum games follow.
* **Revs** (BBC Micro, true 3D, for contrast), C:
  * the track is "1024 segments" with elevation,
    <https://revs.bbcelite.com/deep_dives/building_a_3d_track_from_sections_and_segments.html>;
  * "there are no sprites anywhere in Revs": its objects are scalable
    vector shapes,
    <https://revs.bbcelite.com/deep_dives/scaling_objects_with_scaffolds.html>.

### 1.3 The survey at a glance

Pixel sizes and counts are from our screenshots and sequences (I). View
rows are from the write watchpoints (M). Rival counts are the most seen in
our frames, not the games' maxima.

| Game | View rows | Playfield | Player's vehicle (px) | Rivals seen | Roadside scenery | HUD |
|---|---|---|---|---|---|---|
| Deathchase | 16-159 | green ground, cyan sky, no road | handlebars | 1-2 | trees, dense | below |
| Chequered Flag | 12-95 | black road on green, cyan sky | cockpit view | none (C) | stands | dashboard below |
| Full Throttle | 104-167 | black road on green, cyan sky | 12 x 24 bike | 3-4 (C) | sparse | text above |
| Pole Position | 96-191 | black road, red and white kerbs, blue sky | 48 x 28 | 1-2 | sparse | above |
| Speed King 2 | 112-190 | black road on green, red horizon band | 16 x 28 bike | 2-3 | sparse | text above |
| Enduro Racer | 64-191 | green, one ink | 16 x 40 rider | 0-2 | tree rows both sides, dense | above |
| Out Run | 112-191 | green ground, blue sky bands | 56 x 36 | 1-2 | palms and signs, sparse | above |
| Super Hang-On | 48-191 | yellow, one ink; the bike in colour | 16 x 40 bike | the grid | posts and signs | above |
| Crazy Cars II | 64-191 | black road on white | 48 x 36 | 1 | lamp posts, a city band | panels above |
| Road Blasters | | green road and ground, black stripes | 40 x 32 | 1-2 | sparse | panels below |
| WEC Le Mans | 64-191 | yellow, one ink; the car in blue | 44 x 28 | 1-2 | billboard groups, chevron rows | above |
| Chase H.Q. | 64-191 | yellow, one ink | 48 x 32 | 1-2 | large trees, posts | framed, above |
| Power Drift | 64-191 | yellow, one ink | 40 x 32 kart | 3-5 | striped posts, dense | portraits above |
| Continental Circus | 32-191 | black road on white | 40 x 32 | 2-3 | lamp posts | above |
| Turbo Out Run | | green ground, city skyline | 64 x 40 | 1 | sparse (C) | above |
| Chase H.Q. II | | magenta ground, city skyline | 48 x 24 | 1 | city | above |
| Lotus Esprit TC | 8-71 | one ink, cyan hills | a picture of the car below the view | 1-3 | sparse | beside the car |
| Out Run Europa | 24-135 | white and black | | | | framed |
| Cisco Heat | | colour | | 1-2 | trees, city | large, above |

The common shape: a view of 128-160 rows under a HUD band, a vehicle of
40-64 x 24-40 px (bikes 12-16 x 24-40), and one to three rivals.

### 1.4 What the survey teaches

1. **A steady 10-12 a second was praised as smooth.** Chase H.Q. (10.3)
   was "ultra-smooth" and WEC (11.4) "very smoothly". The games under 6 a
   second were called jerky or unresponsive (Cisco Heat, Road Blasters,
   Out Run). The bar for rate is low; the bar for steadiness is not.
2. **Monochrome playfields won.** Colour goes in the sky, the HUD and
   sometimes the player's car. Clash at the road's edge cost WEC marks.
   Power Drift's monochrome "moves so fast you don't even get time to moan
   about the use of colour". Super Hang-On offered a switch to turn colour
   off.
3. **Speed comes from cues, not from the rate.**
   * Stripes that do not speed up with the car were criticised twice (Pole
     Position, Speed King 2).
   * Sparse scenery was criticised (Turbo Out Run).
   * Dense scenery was praised (Enduro Racer, Super Hang-On's "road-side
     objects which scroll past").
4. **Busy scenes must not slow the game.** Out Run slowed with more than
   about four objects and in tunnels. Super Hang-On fell from 8.4 to 3.3 on
   the grid. Buggy Boy "locked up". Power Drift, by contrast, held 9.3-9.7
   with a pack in view.
5. **Objects step through 5-8 sizes**, drawn by hand at each size. The
   steps were noticed ("do jerk somewhat") and forgiven.
6. **Hills sell the 3D.** WEC's rising and falling horizon and Chase H.Q.'s
   "undulating hills" were praised. Crests that hide the road were a
   challenge players noticed (Lotus, Enduro Racer).
7. **Collisions must be consistent.** Power Drift's inconsistent bumps and
   WEC's full stop on any touch were criticised.
8. **The 128K was used for sound and one load, not for speed.** Only Cisco
   Heat double-buffered. Multi-loads were hated (Out Run, Turbo Out Run,
   Super Hang-On).
9. **Contended RAM cost real time.** Out Run Europa (14%), Crazy Cars II
   (15%) and Deathchase (19%) ran their main code in contended RAM (M).

## 2. Measurements

### 2.1 Method

Every game was loaded read-only from the user's archive
(`/root/Downloads/Games/Games/...`) into Ferrite's `zx` crate, the same
cycle-exact machine the studio runs. A small scratch meter (Rust, on `zx`
and `zx-gfx`, built from FLIGHT.md's meter) did the work:

1. It pressed scripted keys or joystick directions to pass the menus.
2. It saved a state at the start of a race.
3. From that state it held "accelerate" (and steered, for Lotus, whose fire
   button brakes), so every measurement could be repeated exactly.

Over a 10 s window (500 frames, starting 100 frames into the race; 200 for
Out Run Europa, whose first frames are slow) it took six signals:

1. **The main loop.** The profiler (`PerfConfig { profile: true }`) counts
   executions per address. Straight-line code in the main loop runs once
   per update, so the execution count shared by the most addresses is the
   number of updates. The arrivals of that cluster's lowest address (the
   "loop probe") give the frames between updates.
2. **Screen flips** (128K): `PerfKind::Flip` events, with the beam line of
   each.
3. **The call tree** (`PerfFrame.calls`): each routine's own and inclusive
   T-states per update, interrupt entries marked. Also the shares of busy,
   halted, interrupt and contention time.
4. **Who writes the screen.** Write watchpoints on $4000-$5AFF, and on the
   128K also on $C000-$DAFF with the paged bank decoded. Each write is
   assigned to its code page (PC / 256) and its destination (screen pixels,
   attributes, bank 7's screen, or a 1 KB block of RAM). This tells
   "building a picture in RAM" from "writing the screen", even when we
   cannot name the routines.
5. **Screen changes.** Which frames, and which rows, changed. On a single
   screen this tells progressive drawing from whole-picture updates.
6. **Input lag** (§2.4): two runs from the same state, identical except for
   one steering press; the first frame whose picture differs.

Rates were also checked between the first 5 s and the next 5 s of each race
(a pack at the start against a spread field). "Updates/s" means new
pictures a second. The scenes are those we could reach with scripted keys;
each is described.

### 2.2 Classic games

| Game (archive file) | Model | Updates/s | Frames between | Screen changes/s | CPU | Notes |
|---|---|---:|---|---:|---|---|
| Deathchase 1983 (`(Micromega)(16K).z80`) | 48K | 6.6 | 6-7 | 32.9 | contention 19% | 427 kT in one routine (81%); objects moved between updates |
| Chequered Flag 1983 (`(Sinclair Research).tap`) | 48K | 10.9 | 4-5 | 21.8 | ISR 2% | 321 kT an update: geometry 98 kT, view 121 kT |
| Full Throttle 1984 (`(Micromega).tap`) | 48K | 12.9 | 3-4 | 50.0 | ISR 6%, contention 9% | 271 kT; 64 line calls of 2.9 kT; drawn onto the shown screen over 3-4 frames |
| Pole Position 1984 (`(Atarisoft).z80`) | 48K | 4.6 | 10-12 | 31.4 | ISR 25% | 760 kT; the ISR recolours the kerbs every 2nd frame |
| Speed King 2 1987 (`(Mastertronic)(128K).z80`) | 128K | 9.4 | 5-6 | 19.4 | ISR 6% | 377 kT |
| Enduro Racer 1987 (`(48K-128K).sna`) | 48K | 6.6 | 7-8 (6-9) | 20.7 | ISR 16% | 530 kT; objects 136 kT |
| Enduro Racer (`(128K).z80`) | 128K | 7.5 | 6-7 | 21.3 | ISR 2% | 473 kT; single screen |
| Out Run 1987 (`(48K-128K).tap`) | 48K | 5.2 | 8-12 | 8.6 | ISR 3% | 672 kT |
| Out Run (the same `.tap`) | 128K | 4.7 | 9-12 | 9.5 | ISR 6% | 754 kT; draws in bank 7, copies to the shown screen |
| Super Hang-On 1987 (`(Electric Dreams).tzx`) | 128K | 8.4 | 6 (5-8) | 16.8 | ISR 32% | 422 kT; 3.3/s on the grid; buffer in bank 0, copied |
| Crazy Cars II 1988 (`(Titus)(48K-128K).z80`) | 48K | 8.2 | 5-7 | 17.8 | contention 15% | 426 kT; 9.3/s in the first 5 s, 7.5 later |
| Road Blasters 1988 (`(U.S. Gold)(128K).z80`) | 128K | 4.8 | 8-20 | 49.8 | ISR 38% | 739 kT; ground stripes moved every frame by the ISR |
| WEC Le Mans 1989 (`(Imagine)(128K).z80`) | 128K | 11.4 | 4 (4-6) | 35.4 | idle 11% | 278 kT; 4 KB buffer; 10.0/s standing still |
| WEC Le Mans (`(48K-128K).z80`) | 48K | 11.8 | 4 (4-6) | 36.9 | idle 9% | 269 kT |
| Chase H.Q. 1989 (`(Ocean)(128K).z80`) | 128K | 10.3 | 5 (4-7) | 19.5 | | 344 kT; 4 KB buffer |
| Chase H.Q. (`(48K-128K).z80`) | 48K | 10.0 | 5 (4-6) | 19.2 | | 349 kT |
| Power Drift 1989 (`(Activision)(128K).z80`) | 128K | 9.6 | 5 (5-6) | 25.5 | idle 5% | 352 kT; 9.7/s in the pack, 9.3 later |
| Continental Circus 1989 (`(Virgin Games)(128K).z80`) | 128K | 9.0 | 5-6 | 17.9 | idle 10% | 356 kT; whole 5 KB view rewritten; 10.0 at the start, 9.5 later |
| Turbo Out Run 1989 (`(48K-128K).tap`) | 128K | 6.9 | 6-10 | 6.9 | idle 7% | 479 kT; 8.7 in the first 5 s, 5.8 later |
| Chase H.Q. II 1990 (`(Erbe)(128K)...tzx`) | 128K | 5.5 | 9-10 (7-11) | 7.0 | ISR 6% | 645 kT |
| Lotus Esprit Turbo Challenge 1990 (`(Gremlin Graphics)(128K).z80`) | 128K | 6.2 | 8 (6-10) | 9.6 | ISR 42% | 572 kT; one player, 64-row view |
| Days of Thunder 1990 (`(Mindscape International)(128K).z80`) | 128K | 8.9 | 5 (5-7) | 17.3 | idle 8% | 369 kT |
| Out Run Europa 1991 (`(48K-128K).tap`) | 128K | 6.2 | 7-8 (6-10) | 27.3 | contention 14% | 572 kT; main draw in contended RAM |
| Cisco Heat 1991 (`(Image Works)(128K)...z80`), attract demo | 128K | 4.8 | 10-11 | 4.8 | ISR 6% | 739 kT; double buffered: 4.8 flips/s |

"kT" is thousands of T-states per update, busy time including interrupts.
A 48K frame is 69,888 T and a 128K frame 70,908 T. "Screen changes/s" is
the number of frames a second whose shown picture differed from the frame
before.

**What the numbers show:**

* **The 128K was not faster.**
  * WEC: 11.8 on the 48K, 11.4 on the 128K.
  * Chase H.Q.: 10.0 and 10.3.
  * Out Run: 5.2 and 4.7.
  * Only Enduro Racer gains (6.6 to 7.5), because its 48K interrupt routine
    costs 16% against 2% (I: beeper sound in the interrupt; the 128K has
    the AY).
* **The fastest games idle.**
  * WEC (9-11% halted) is held to one update every 4 frames by HALT.
  * Continental Circus (10%) and Power Drift (5%) also wait.
  * Steady pacing was chosen over the odd faster update.
* **Busy scenes.**
  * Super Hang-On's grid start (3.3 a second) is the worst drop.
  * Turbo Out Run and Crazy Cars II lose about a quarter as the race
    develops.
  * Power Drift and Continental Circus barely change (a 4-5% drop).
* **Single screen almost everywhere.**
  * The shown picture changes more often than the update rate (WEC 35 times
    a second at 11.4 updates; Deathchase 33 at 6.6; Full Throttle in every
    frame), so the drawing is visible as it happens.
  * Only Cisco Heat flips.
  * Turbo Out Run and Chase H.Q. II write the screen bit only in the top
    border (§1.1).

### 2.3 Where the time goes

From the call tree (named by address; what a routine does is our inference
from its call count and the writes it makes) and from the writes by code
page. Percentages are of all T-states.

| Game | Building the picture | Writing the screen | Objects | Other |
|---|---|---|---|---|
| WEC Le Mans (128K) | ~51%: pages writing a 4 KB block at $F000-$FFFF (about 4,200 writes an update) | ~21%: ~2,100 bytes an update | | 11% idle |
| Chase H.Q. (128K) | ~39%: the same 4 KB block at $F000-$FFFF | ~17%: ~1,900 bytes an update | probably two routines called 12 and 8 times an update, 2.1 and 1.7 kT a call | |
| Power Drift (128K) | ~30%: a 4 KB block at $F000 | ~24%: ~2,200 bytes an update | | 5% idle |
| Continental Circus (128K) | ~51%: tables and buffers in RAM | ~28%: all 5,120 bytes of the view, every update | | 10% idle |
| Out Run Europa (128K) | | 55%: one routine in contended RAM draws onto the screen | | contention 14% |
| Enduro Racer (48K) | a routine with 24 sub-calls an update, 109 kT (21%) | | 13 draws, 136 kT (26%) | ISR 16% |
| Out Run (128K) | | | ~14 draws, ~110 kT (15%) | |
| Super Hang-On (128K) | a routine called ~135 times an update (probably per row of its 144-row view) inside one of 100 kT (24%) | | probably 3 large draws, 29 kT | ISR 32% |
| Full Throttle (48K) | | 64 line calls, 189 kT (70%), drawn in place | | |
| Chequered Flag (48K) | geometry, 79 calls, 98 kT (30%) | the view, 121 kT (38%) | none (no rivals) | |

I: WEC, Chase H.Q. and Power Drift share one shape:

* a 4 KB block at $F000-$FFFF is written in four equal 1 KB parts, about
  once per update: the 256 x 128 view built off screen;
* roughly half of the view's 4,096 bytes then reach the screen.

Writing only the changed bytes would explain it.

On the 128K, $C000-$FFFF is then bank 0, so the buffer is not the second
screen. WEC and Chase H.Q. shared their artist (C: the Harbison
interview), so a shared engine is possible but not shown.

**The costs to beat.** The best classics spent 270-350 kT on an update.
At 25 updates a second the 128K has 141.8 kT per update. At 16.7 a second
the 48K has 209.7 kT. K10's whole update must cost 40-60% of the classics'.

### 2.4 Input lag

**Method:** two runs from the same race state, with the same keys, except
that the second also presses steering at frame P. We hash the shown picture
every frame and record the first frame that differs, minus P. This was
repeated for five values of P, 13-14 frames apart, to cover the phases of
the update cycle. Only the first visible response is measured (the car
leaning, the road shifting, or the HUD), which is what the player sees
first.

| Game | Model | Updates/s | Frames to the first response (5 phases) |
|---|---|---:|---|
| Enduro Racer | 128K | 7.5 | 3-7 |
| Continental Circus | 128K | 9.0 | 4-8 |
| Chase H.Q. | 128K | 10.3 | 5-8 (one 27) |
| Chase H.Q. | 48K | 10.0 | 5-8 |
| Speed King 2 | 128K | 9.4 | 5-8 |
| WEC Le Mans | 128K | 11.4 | 6-8 |
| WEC Le Mans | 48K | 11.8 | 6-10 |
| Crazy Cars II | 48K | 8.2 | 5-10 |
| Enduro Racer | 48K | 6.6 | 7-9 |
| Super Hang-On | 128K | 8.4 | 7-10 |
| Power Drift | 128K | 9.6 | 8-12 |
| Days of Thunder | 128K | 8.9 | 10-12 |
| Chase H.Q. II | 128K | 5.5 | 10-16 |
| Turbo Out Run | 128K | 6.9 | 9-19 |
| Out Run | 128K | 4.7 | 10-20 |
| Lotus Esprit Turbo Challenge | 128K | 6.2 | 12-27 |
| Road Blasters | 128K | 4.8 | 10-39 |
| Out Run Europa | 128K | 6.2 | 20 and 34; no response within 60 frames in 3 phases |
| Full Throttle | 48K | 12.9 | 0-4 (draws continuously) |

Not comparable:

* Chequered Flag (0 in every phase) and Pole Position (0-10): their keys
  change something on the screen at once, so the first difference is not the
  steering.
* Out Run 48K: 10 frames in one phase, and no response within 60 frames in
  the others.

**Reading:** the first response comes one to two update periods after the
key. Games that read the keys more than once per update respond sooner
than their rate suggests (Enduro Racer 128K). At 25 updates a second, K10's
period is 2 frames, so a response within 3 frames is a fair target (§3).

### 2.5 Screenshots and frame sequences

These are in the scratch folder, outside the repository, because they show
the games' graphics:

* `/tmp/claude-0/s/644348934172/scratchpad/road/sheets/overview-all-racers.png`:
  24 labelled screenshots, one per run, in a race.
* `.../sheets/wec-le-mans-128k-sequence.png`: 32 consecutive frames;
  billboards, chevrons, and a crest at the end.
* `.../sheets/wec-billboards-and-power-drift-zoom.png`: the billboards'
  sizes, enlarged; Power Drift's karts and posts.
* `.../sheets/chase-hq-128k-sequence.png`: 32 consecutive frames; a tree's
  approach, smoke, curves.
* `.../sheets/chase-hq-128k-tree-approach-zoom.png`: the tree's sizes,
  enlarged.
* `.../sheets/enduro-racer-48k-and-power-drift-128k-sequences.png`: 32
  frames of each.

(`...` = `/tmp/claude-0/s/644348934172/scratchpad/road`.)

### 2.6 Emulator notes found on the way

* **Out Run's 128K snapshot** (`Out Run (1987)(U.S. Gold)(128K).z80`):
  * The game multi-loads its stages from tape. The snapshot holds only the
    first load.
  * Started without its tape, selecting a game resets the machine to the
    "© 1982 Sinclair Research" screen.
  * The tape version (`(48K-128K).tap`) plays in Ferrite on the 128K (the
    stage arrives at about frame 5,000) and on the 48K.

  So this is a limit of the snapshot, not a CPU or paging bug in Ferrite.
* **`.slt` files** (`Out Run (1987)(U.S. Gold)(128K).slt`, a snapshot with
  the level data attached) are rejected as "unrecognised file type". Worth
  adding: they exist for several multi-load games.
* **"Stop the tape, press any key" hangs.** On Chase H.Q.'s 48K tape
  (`(48K-128K)(Side A).tzx`) and Super Monaco GP's tape (`(48K-128K)...tzx`),
  the prompt never continues:
  * a loop at $EF13-$EF16 runs about 2,100 times a frame;
  * it reads port $FE about 6 times a frame with all keyboard rows
    selected, and ignores the keys;
  * with Issue 2 selected the loader fails earlier.

  Not diagnosed. It is a candidate Ferrite issue; the repro is in this
  paragraph. The snapshots of both games run (Chase H.Q.'s 48K snapshot
  is the one measured in §2.2).
* **Screen-bit writes in the border.** Turbo Out Run and Chase H.Q. II
  write $7FFD's screen bit twice a frame, in the top border. `PerfKind::Flip`
  reports each one, correctly, so a flip count alone overstates double
  buffering. The beam line of each flip tells them apart.

## 3. What to beat, in function and in form

Each item names the game that sets the bar (from §1 and §2) and K10's
target. The targets are acceptance items for K10 (§7), checked by scripted
runs in Ferrite, like the measurements in §2.

### 3.1 Function: how it plays

| # | Item | The bar (game, evidence) | K10 target |
|---|---|---|---|
| F1 | Update rate, cruising | WEC 11.4-11.8 (M), Full Throttle 12.9 (M; a simpler scene), Chase H.Q. 10.0-10.3 (M) | **25 on the 128K, 16.7 on the 48K**, with the scene of F6/F7 in view |
| F2 | Steadiness | WEC: HALT-paced, 4 frames for 67% of updates (M) | a fixed pace: ≥ 95% of updates on time over a 60 s scripted lap; overruns reported by `fr_` |
| F3 | Busy scenes | Power Drift: 9.7 in the pack, 9.3 later (M); Super Hang-On fell to 3.3 on the grid (M) | no drop below the target rate on the starting grid with the full field; a detail ladder (§4.7) absorbs the worst case |
| F4 | Steering response | Enduro Racer 128K 3-7, Continental Circus 4-8, Chase H.Q. 5-8 frames (M) | first visible response ≤ 3 frames on the 128K, ≤ 4 on the 48K, by the §2.4 test |
| F5 | Speed cues | stripes not tied to speed criticised (Pole Position, Speed King 2: C); Road Blasters moves ground bands at 50 Hz (M) | every stripe (ground bands, kerbs, road bands, centre dashes) is placed from the course distance, so its motion is exactly proportional to speed; at 25 updates a second the stripes move in every second frame |
| F6 | Scenery density | Enduro Racer: dense tree rows (I); Turbo Out Run criticised for too few objects (C) | 8 roadside objects in view on straights without loss of rate |
| F7 | Rivals in view | Power Drift: 3-5 karts at 9.6 (M, I); Full Throttle 3-4 riders (C) | 6 rivals in view (plus the 8 objects) |
| F8 | Hills | WEC: the horizon "lifts and falls" (C, I); Chase H.Q.'s "undulating hills" (C) | hills with crests that hide the road and the objects beyond them (objects clipped at the crest); the horizon moves with the slope under the car |
| F9 | Curves | Probe's later games: "infinitely variable curves and hills" (C) | curves of any strength per segment, with smooth entries and exits; S-bends |
| F10 | Road features | Out Run's tunnels slowed it (C) | width changes, forks and tunnels at the full rate |
| F11 | Collision | Power Drift inconsistent (C); WEC "skid to a complete halt" (C), "collision detection - well!" (C) | one rule (lane overlap and distance), the same every time; graded results (a brush slows, a full hit spins) with a visible cause |
| F12 | Loading | Power Drift 128K loads in one (C); Out Run's multiload "one of the worst" (C) | one load on both machines: all courses on the 128K, a smaller set on the 48K; no multi-load |
| F13 | 128K extras | Chase H.Q.'s speech and WEC's in-game effects, 128K only (C) | AY music and effects in the interrupt, at no cost to the rate (budgeted, §4.7) |

### 3.2 Form: how it looks

| # | Item | The bar | K10 target |
|---|---|---|---|
| L1 | Playfield colour | Chase H.Q. and WEC: a monochrome ground with dithered bands, colour in the HUD and sky (I, C); WEC's clash at the road's edge criticised (C) | no attribute clash inside the playfield; colour in the HUD, the sky's attribute bands and per-course palettes (C: Enduro Racer changed the background colour each course) |
| L2 | View size | WEC, Chase H.Q., Power Drift: 256 x 128 (M) | 256 x 128 on both machines (the 48K may fall back to 256 x 96, §4.6) |
| L3 | Object size steps | Chase H.Q.: 7-8 sizes per tree (I); WEC billboards 5-6 (I) | 8 sizes per object; posts and poles stretch at run time between sizes; the largest sizes drawn as pattern spans (§4.4) |
| L4 | Object placement | Chase H.Q.'s objects "do jerk somewhat" (C) | objects placed on every update to 1 px (wide sizes, shifted at run time) or 2 px (small sizes, pre-shifted); only the bitmap steps |
| L5 | Horizon and skyline | WEC and Chase H.Q.: a hill band that moves with the curves (I) | a skyline band that shifts with the curves (2-pixel steps on the 128K, 4 on the 48K) and moves up and down with the slope |
| L6 | The player's vehicle | Chase H.Q.: 48 x 32, smoke in hard turns, brake lights (I); Out Run 56 x 36 (I) | 48 x 32 px with left, straight and right frames, bump jiggle, smoke and brake lights (bikes 16 x 40) |
| L7 | Crest occlusion | Lotus: "impossible to see what's coming up on the other side" (C) | exact: the road and objects behind a crest are hidden by row, from the projection |
| L8 | HUD | Chase H.Q.'s framed panel (I) | speed, time, position and lap, a tacho bar and a course map; updated by scheduler tasks at 5-12.5 Hz, never in the road's way |

**Where we do not try to beat them:** hand-drawn art at every size (Chase
H.Q.'s artist drew each one, C). K10's pipeline generates the sizes and
takes hand-fixed overrides (§4.5). Speech is out of scope.

## 4. The module

### 4.1 Overview and what is reused

```
   maths.asm (mx_)   pixel.asm (gx_)   frame.asm + sched.asm (fr_)   bank.asm (bk_)
         \                 |                    |                        |
          +------------ road.asm (road_): walker, projection, rows, writer, sky,
          |                                  objects, collision, rivals
   sprites.asm (K3 spr_, anim_) --- scale.asm (rsp_): sizes, crest clip, spans, magnify
          |
   K5: scn_, ui_, hs_, rec_, sav_          (the game: C or BASIC)
```

Reused as is:

* **maths:** QSQ multiplies (`mx_mul8u`, `mx_mul8s`, `mx_mul16x8u`) and
  `mx_recip` (each slot's depth to its scale).
* **pixel:** the PUSH machinery and `GX_GUARD` of `gx_clear_view` (writing
  with PUSH while interrupts stay on); `gx_copy_view` for the 48K shadow
  copy; `gx_hline` for HUD bars.
* **frame:** `fr_update` (elapsed frames), `fr_tasks` for the HUD, the
  double buffer (`db_begin`, `db_end`, `scr_hi`), `db_other` for the HUD on
  both screens, the mirror region for sprite graphics (games/kit/README.md:
  "Sprites and glyphs go there").
* **bank:** `bk_unzx0` to unpack a stage's scenery set and courses on the
  128K.
* **K3 (Sprites 2):**
  * clipping entry points: top and bottom clips enter the blit part-way
    down, as `spr_unblit` does (PLAN §4.7);
  * frame headers of 8-32 px; build-time mirroring;
  * `anim_` for the player's car frames, smoke and spins.
* **K5:**
  * `scn_` and `ui_` for menus;
  * `hs_` for best times;
  * `rec_` for ghost cars and the replay parity test;
  * `sav_` for the season.
* **K7, if built first:** `pn_` instruments for the HUD (digits, a tacho
  bar, lights).

Every routine follows the Kit rules (PLAN §3):

* a `;@` contract with its cost;
* zx-unit tests with `max_cost`;
* a Rust reference model, bit-exact for drawing (`zx_gfx::road`, like
  `zx_gfx::wire`);
* page-aligned tables in uncontended RAM, never contended (the lesson of
  §1.4 item 9);
* EQU switches;
* `kit_` bindings for C and BASIC.

### 4.2 Units and coordinates

| Quantity | Format | Range / step |
|---|---|---|
| Position along the course z | u16.8 slots (3 bytes) | a slot is 4 m by default: 262 km, 1.6 cm |
| Lateral position x (car, objects), widths | i16 in 1/8 m (the car keeps a fraction byte) | ±4 km |
| Road half-width | u8 in 1/8 m | 0-32 m |
| Eye height | u8 in 1/8 m | default 1.25 m |
| Road height h | i16 in 1/8 m, accumulated per slot | ±4 km |
| Curve | i8 per segment: the change of the road's sideways slope per slot, screen space | |
| Slope change | i8 per segment: the change of the road's slope per slot | |
| Speed | u8.8 m/s | 0-255 m/s; the walker converts to slots |
| Scale of slot k | u8.8 px per 1/8 m at the slot's depth | from `mx_recip` or the per-phase table |

**Slots.** The road ahead is cut into slots of fixed length: 24 by default,
16-32 by EQU. Slot boundaries move with the camera's fraction of a slot.
Each slot carries:

* its segment's curve, slope and width;
* its stripe parity (from the slot's absolute number);
* its objects.

This is the arcade "segment" method (C: Lou's page) and the "distance
slots" of the Chase H.Q. notes (C, secondary). The road's sideways bend is
pseudo-3D: it is applied in screen space, so a course need not close as a
2D map. The course tool integrates the curves to draw a map, and shows the
closing error for lap courses.

### 4.3 `road_`: the road (road.asm)

**Projection.**

* For each slot k from near to far:
  * screen depth scale `s_k` comes from a table per camera fraction (16
    phases x 24 slots, 0.75 KB);
  * `dx += curve; x += dx` (screen-space bend);
  * `dh += slope; h += dh` (height);
  * `y_k = horizon + (eye + h_car - h_k) * s_k`;
  * `cx_k = 128 + x_k - x_cam * s_k`;
  * `w_k = halfwidth_k * s_k`.

  That is two or three 8 x 16 multiplies a slot.
* **Crest clipping:** walking near to far, a slot whose `y_k` is not above
  the highest row drawn so far is hidden (C: Lou's method). Its objects
  keep a clip row: they are drawn only above the crest.
* **Rows:** between consecutive visible slots, each ground row gets its
  left and right road edges, kerb width and patterns by linear stepping.
  The step is computed once per slot pair, from a 1/n table and two
  multiplies. Per row, only adds and stores. As in the Chase H.Q. notes:
  all maths before the fill, none during it.

```
;@ struct road_cam
;@ field z:u24 +0            ; position along the course, slots 16.8
;@ field x:i16 +3            ; lateral offset from the road centre, 1/8 m
;@ field eye:u8 +5           ; eye height, 1/8 m
;@ field pitch:i8 +6         ; horizon offset from the slope under the car, px
;@ field branch:u8 +7        ; fork branch being followed

;@ road_init(HL=course:ptr<road_course>)       ; per-phase scale tables, walker reset
;@   cost ~40000 (once per course; tables could instead be assembled)
;@ road_view(HL=box:ptr)                       ; view rows (y0, rows), horizon limits, slot count
;@ road_project(IX=cam:ptr<road_cam>) -> A=ground_rows:u8
;@   cost ~2000 + ~550 a slot + ~80 a ground row (24 slots, 96 rows: ~23000)     RISK R2
```

**The row writer.** Each ground row is written once, left to right in
runs: the verge, a kerb, the road, the centre line, the road, a kerb, the
verge. In a fork the road run appears twice, with an island between.

* Long runs are PUSHes of the row's pattern word: 11 T for 2 bytes, entered
  part-way into an unrolled chain.
* The byte at each run boundary is merged from a mask table.
* Patterns are chosen by the slot's stripe parity:
  * the ground in two dithers (distance bands, I: WEC and Chase H.Q.);
  * kerbs solid or clear;
  * the road in two shades of dither;
  * centre dashes on every other slot.

  So the stripes are exact in perspective for free, and move exactly with
  the course distance (F5).
* Writing with PUSH while interrupts stay on uses Kit 1's guard
  (`GX_GUARD`).
* On the 48K the target is the shadow buffer: linear rows, so a row's
  address is base + 32 x row, with no screen-layout table.

```
;@ road_draw()                                 ; ground rows into the drawing screen (scr_hi) or the 48K shadow
;@   cost ~300 + ~450 a row (~500 in a fork) (96 rows: ~43500)                   RISK R1
;@ road_patterns(HL=set:ptr)                   ; 8 patterns x 8 rows: ground A/B, road A/B, kerb, line, wall, water
```

**Sky, skyline, horizon.**

* The view's rows above the horizon are sky. A skyline band (16 rows,
  taken from a 512-px-wide panorama) shifts sideways as the road curves,
  and moves up and down with `pitch`.
* Sky rows are redrawn only when the skyline moved or an object touched
  them on this screen (row marks, like FLIGHT.md's `sd_mark`).
* The attribute rows for sky and ground are written only when the
  horizon's character row changes. The skyline band always covers the
  horizon's character row, so the 8-pixel attribute step never shows (I:
  WEC's hill band does this).

```
;@ road_sky(IX=cam)                            ; skyline shift, dirty sky rows, horizon attributes
;@   cost ~200 (nothing moved) .. ~600 a row redrawn (16-row skyline: ~9800)
;@ road_mark(A=y0:u8, E=y1:u8)                 ; sky rows to redraw on this screen next time
```

**Objects.**

* Scenery comes from the course's scenery runs, and rivals from their
  table.
* Each lands in the bucket of the slot it stands in.
* `road_collect` walks the slots far to near, so no sort is needed. For
  each object it computes the screen x (the slot's centre plus the
  object's offset times the slot's scale), its base row (the slot's y),
  its size (`rsp_size`) and its clip row (the crest).
* `road_objects` then draws the list.

```
;@ road_collect() -> A=count:u8                ; visible slots' objects -> draw list, far to near
;@   cost ~500 + ~60 a slot + ~180 an object kept
;@ road_objects()                              ; rsp_draw / rsp_spans for each, in order
;@   cost ~100 + the objects
```

**Course, cars, collision.**

```
;@ road_advance(IX=cam, A=elapsed) -> A=events:u8   ; moves z; segment change, checkpoint, fork, lap, tunnel
;@   cost ~300 (~700 at a segment change)
;@ road_at(DE=ahead:u16) -> HL=seg:ptr, A=curve:i8, E=halfwidth:u8   ; the road at a distance ahead
;@   cost ~250                                ; for AI, physics, pace notes
;@ struct road_car
;@ field z:u24 +0
;@ field x:i16 +3
;@ field speed:u16 +5        ; u8.8 m/s
;@ field lane:i8 +7          ; target lane (AI)
;@ field kind:u8 +8          ; sprite set, width, top speed, grip
;@ field state:u8 +9         ; normal, spinning, off-road, finished
;@ road_cars(A=elapsed)                        ; rivals: speed profile, lanes, overtaking, blocking
;@   cost ~250 a car (~400 changing lane); far cars every 4th update (fr_ task)
;@ road_hit(IX=car:ptr<road_car>) -> NZ=hit:bool, A=kind:u8, E=side:i8
;@   cost ~200 + ~120 an object or car in the car's two slots
```

**Collision** is lane and distance:

* A hit needs a lateral overlap of the two widths, in 1/8 m, from the
  object table.
* For cars, the two must also be within one car length along the course.
* A brush (overlap under a third of the width) pushes the car sideways and
  costs 10% of its speed.
* A full hit on a car spins the slower one for about a second.
* A solid object hit head-on at speed stops the car. That is the only full
  stop, unlike WEC's stop on every touch (C).

**Rivals:**

* Each segment has a speed limit, computed by the course tool from its
  curve.
* Rivals change lane when the car ahead is slower and the lane beside it
  is clear.
* Each rival has a skill (top speed and cornering, in per cent) and an
  aggression (how often it blocks a player who is close behind).
* Only rivals within the visible slots are drawn. The others run as a
  scheduler task at a lower rate.

**Forks and tunnels:**

* **Fork.** A fork segment ends the course list in two branches.
  * Inside the fork region the projection walks both branches. The row
    writer then draws two road runs per row, with the island between in
    the verge pattern.
  * `road_advance` picks the branch from the car's side of the island
    when the island is passed.
* **Tunnel.** The sky rows take the wall pattern, and the verge becomes
  the tunnel wall. The ceiling line rises by `wall_height * s_k` per slot,
  a run in the sky rows. The portal is a span object at the entry slot.
  The palette darkens through the attribute rows. A tunnel costs the same
  rows as open road (F10: Out Run's tunnels slowed it).

### 4.4 `rsp_`: scaled sprites (scale.asm, on K3)

**Sizes.**

* Each object has up to 8 sizes, at a ratio of about 1.32 between steps,
  for example 64, 48, 36, 27, 20, 15, 11 and 8 px tall. The scale table
  maps a slot's scale to a size index, so sizes change exactly at slot
  boundaries.
* Objects marked *stretch* (posts, poles, trunks, gantry legs) repeat
  their middle rows by a row table. Their height follows the scale
  smoothly while the width keeps the size's step: the "bands that stretch"
  of the Chase H.Q. notes (C, secondary).

**Drawing.**

* **Small and middle sizes (up to 32 px wide):** masked K3 frames,
  clipped at the sides, at the top and at the crest row (K3's top/bottom
  entry).
* **Horizontal position:**
  * up to 16 px wide: 4 pre-shifts (2-pixel steps);
  * wider: shifted at run time through 8 page-aligned 256-byte tables
    (2 KB, 128K; optional on the 48K).
* **The largest 1-2 sizes** are stored as pattern spans: per row, up to 4
  runs of (start, length, pattern). They are drawn with the row writer's
  PUSH machinery.

  A near tree is mostly canopy dither and trunk, so spans cost a fraction
  of a masked blit: about 7 T a byte instead of about 55 (K1's 16 x 16
  costs 2.67 kT for 48 bytes, 55 T a byte all in). Fine detail is lost at
  the sizes where the object moves fastest.
* **48K option `RSP_MAGNIFY`:** the near sizes are drawn from the 6th size
  doubled through a 512-byte table, so the two largest need no memory. It
  is the chunky look that YS criticised in Buggy Boy (C), so it is the
  fallback and not the default.

```
;@ struct rsp_obj                              ; made by make_scaled
;@ field nsizes:u8 +0                          ; 4-8
;@ field flags:u8 +1                           ; 1 mirrored copies, 2 stretch, 4 span sizes, 8 magnify (48K)
;@ field width:u8 +2                           ; collision width, 1/8 m
;@ field frames:ptr[8] +3                      ; per size: width bytes, height, anchor, data or spans

;@ rsp_size(HL=obj:ptr<rsp_obj>, A=scale:u8) -> A=size:u8, HL=frame:ptr
;@   cost ~120
;@ rsp_draw(HL=frame:ptr, BC=x:i16, DE=ybase:i16, A=cliprow:u8)   ; masked, clipped; into scr_hi or the shadow
;@   cost ~250 + ~16 a row + ~40 a byte pre-shifted, ~58 a byte shifted at run time   RISK R3
;@ rsp_spans(HL=frame:ptr, BC=x:i16, DE=ybase:i16, A=cliprow:u8)
;@   cost ~200 + ~90 a row + ~7 a byte                                               RISK R3
```

**Typical costs** (estimates):

| Object | Size | Cost |
|---|---|---|
| far (8-16 px) | 2 bytes x 8-15 rows | 0.6-1.4 kT |
| middle (20-27 px) | 3-4 bytes x 20-27 rows | 3-5 kT |
| near (36 px, masked) | 5 bytes x 36 rows | ~8 kT |
| nearest (48-64 px, spans) | 6-8 bytes x 48-64 rows | 5-8 kT |
| the player's car (48 x 32, byte-aligned, fixed position) | 6 bytes x 32 rows | ~6 kT |

A typical busy scene has 14 objects: 6 far, 5 middle and 3 near. It costs
about 6 + 20 + 14 = **~40 kT**, plus the player's car.

### 4.5 The course format and the asset pipeline

**Course** (made by `make_course` from text, §7; ZX0-packed in banks on
the 128K):

```
header (16 B)    length in slots u16, laps u8, start slot u16, default half-width u8,
                 palette u8 (sky bands, ground, HUD), skyline u8, pattern set u8,
                 scenery set u8, pointers: segments, runs, forks, rivals
segment (4 B)    length in slots u8, curve i8, slope change i8, flags u8
  + 2 B          if flags.width: target half-width u8, slots to reach it u8
  + 1 B          if flags.fork: fork number
  + 1 B          speed limit u8 (written by the tool, for rivals and pace notes)
  flags          width change, fork, tunnel in/out, checkpoint, no stripes,
                 surface (2 bits: road, gravel, sand, water/ice)
scenery run (6 B) first slot u16, object u8, side and offset u8, spacing u8, count u8
fork (5 B)       branch side u8, left segments ptr, right segments ptr
rival (6 B)      kind u8, start slot u16, lane i8, skill u8, aggression u8
```

A 5 km course (1,250 slots) with 80-120 segments and 40-80 scenery runs
takes about 1 KB.

**`make_scaled`** (zx-gfx; the AI designer tool and the strip editor of
§7). It turns one master image per object into its sizes:

* **Input:** a PNG drawn at the nearest size (for example 48 x 64), with
  transparency; the anchor (the base centre); options:
  * the number of sizes and the ratio;
  * stretch rows;
  * which sizes become spans;
  * mirroring;
  * the threshold or dither bias.
* **Scaling:** area averaging to grey, then a threshold or an ordered
  dither. The mask is dilated by one pixel, so every object keeps a dark
  outline against the dithered ground (I: Chase H.Q.'s trees and WEC's
  billboards are outlined).
* **Hand fixes:** any size can be replaced by a hand-drawn PNG
  (`<object>/<size>.png`). Generated sizes are a draft, as the classics'
  artists knew (C: Harbison).
* **Output:**
  * K3 frame records with masks (pre-shifted where the size is small) and
    span records for the largest sizes;
  * the scale-to-size table;
  * a memory report per object and per scenery set.
* **Preview:** the strip of sizes, and an approach animation over a test
  road at 25 updates a second, drawn by the Rust reference model.

**Memory per object** (masked, unshifted, 8 sizes of a 48 x 64 tree): 896
+ 576 + 360 + 216 + 120 + 90 + 44 + 32 = **about 2.3 KB**. As spans, the
two largest drop to about 0.6 KB, so about 1.4 KB in all. A car (40 x 24
nearest, straight and turning, the other turn mirrored): **about 1.4 KB**.

### 4.6 The two machines

**128K, double buffered.**

* Every update draws the whole view into the hidden screen: ground rows,
  dirty sky rows, objects, the player's car.
* The HUD and the static sky reach both screens through `db_other`.
* The flip happens in the interrupt (Kit 1).
* While bank 7 is paged at $C000 for drawing, everything the drawing reads
  must be below $C000 or in the mirror ($DB00-$FFFF, 9.25 KB): code,
  tables, the current stage's sprites. So scenery comes in **stage sets**:
  * all sets live ZX0-packed in banks 1, 3, 4 and 6;
  * a set is unpacked into the mirror and uncontended RAM by `bk_unzx0` at
    a stage start, behind a title card (8 KB at 21-150 T a byte: 0.2-1.2 s).
* Game logic, AI and course data use bank 0 at $C000, never while bank 7
  is paged.
* AY music and effects play in the interrupt.
* **Pace: 25 updates a second** (2 frames).

**48K, shadow buffer and a beam-timed copy.**

* The view's changing rows (96 ground rows and the 16-row skyline: 112
  rows, 3.5 KB) are drawn into a linear shadow buffer at an aligned
  address. The rows of plain sky are drawn straight to the screen, and
  only when dirty.
* The copy (`gx_copy_view`, about 530 T a row) runs top to bottom. It
  starts after the beam has passed the view's first row, and no later
  than about 35 kT after that.
  * The copy is more than twice as slow as the beam (224 T a line), so the
    beam does not overtake it before it ends, 59 kT later.
  * Each row therefore changes between two passes of the beam, and no
    frame is torn.
* The wait for the start window costs 0-35 kT (RISK R5).
* Beeper effects are short and run from the idle hook. There is no
  continuous engine note: Enduro Racer's 16% interrupt load is the price
  of one (I).
* **Pace: 16.7 updates a second** (3 frames).
* Fallbacks, chosen by R5:
  * a 256 x 96 window (72 ground rows and the skyline: copy 2.75 KB,
    46 kT; road 32 kT);
  * **variant B, no shadow:** the rows are written in 8-row bands behind
    the beam, each band's road rows first and then the objects' pieces
    clipped to the band (K3's clipping; +~150 T a piece). This needs no
    copy and no 3.5 KB buffer. The beam constraint holds if a band costs
    under about 5.9 kT on average (16 bands in at most ~95 kT). It is
    FLIGHT.md's S4 idea, extended to sprites. If it works, the 48K could
    reach 25 updates a second.

### 4.7 The frame: budgets per update

**128K, 25 updates a second** (141.8 kT; two interrupts with AY 4.4 kT):

| Work | Typical | Worst |
|---|---:|---:|
| controls, car physics, `road_advance`, 6 rivals | 6 kT | 8 kT |
| `road_project` (24 slots, 96 / 128 ground rows) | 23 kT | 26 kT |
| `road_draw` | 43 kT | 58 kT (a dip: 128 ground rows) |
| `road_sky` (still / curving) | 1 kT | 10 kT |
| `road_collect` | 4 kT | 5 kT |
| objects: 8 scenery + 6 rivals | 40 kT | 50 kT |
| the player's car, smoke | 6 kT | 7 kT |
| HUD tasks | 2 kT | 4 kT |
| game logic | 2 kT | 3 kT |
| interrupts (AY) | 4.4 kT | 4.4 kT |
| **total** | **~131 kT** | **~175 kT** |

Typical scenes fit with about 11 kT to spare. The worst case is a dip with
a crowded grid ahead, and the **detail ladder** absorbs it, rung by rung:

1. The skyline shifts every other update.
2. Objects beyond slot 18 are drawn only as their smallest size.
3. The slot count drops from 24 to 18 (fewer rows near the horizon and
   fewer far objects).
4. Only then is the update late (16.7 for that update; counted as an
   overrun).

R4 decides whether 25 holds. If not, the fallback is 16.7 on the 128K too:
1.5 times WEC, with about 80 kT an update to spare.

**48K, 16.7 updates a second** (209.7 kT; interrupts without AY 1.8 kT):

| Work | Typical |
|---|---:|
| controls, physics, rivals | 6 kT |
| `road_project` + rows | 23 kT |
| `road_draw` into the shadow | 43 kT |
| sky and skyline | 4 kT |
| `road_collect` + objects (6 object types, 6 sizes + spans) | 40 kT |
| the player's car | 6 kT |
| HUD, game | 4 kT |
| the shadow copy (3.5 KB) | 59 kT |
| waiting for the copy's start window (average) | ~12 kT |
| interrupts | 1.8 kT |
| **total** | **~199 kT** of 209.7 |

That is tight. The 256 x 96 window brings it to about 165 kT. Variant B
(no copy) to about 130 kT, which would be 25 updates a second with a
lighter scene. R5 measures all three.

### 4.8 Memory

| Block | Code | Tables, buffers |
|---|---:|---:|
| Kit 1 used (core, screen, input, sound, util, sprites) | ~5 KB | ~1 KB + glyphs 2 KB |
| maths, pixel, frame, sched, bank | ~5.5 KB | QSQ 1 KB, RECIP 0.5 KB, GX_TAB 1.25 KB |
| K3 Sprites 2 (parts used) | ~1.5 KB | slots 0.25 KB |
| road | ~3.5 KB | scale per phase 0.75 KB, rows 128 x 8 B = 1 KB, 1/n 0.25 KB, patterns 0.13 KB, slot buckets 0.2 KB |
| rsp | ~1 KB | shift tables 2 KB (128K), size tables 0.25 KB, magnify 0.5 KB (48K) |
| K5 used (scn_, ui_, hs_, rec_) | ~2 KB | |
| **Kit total** | **~18.5 KB** | **~11 KB (128K), ~9 KB (48K)** |
| Game (C or BASIC), strings | 6-10 KB | |
| Courses | | ~1 KB each |
| Scenery and cars | | 128K: one stage set of 8-12 KB unpacked; all sets up to ~48 KB packed in banks |
| 48K shadow | | 3.5 KB |

* **128K:** the code and tables used while drawing go in $8000-$BFFF; the
  stage set goes in the mirror and the rest of $8000-$BFFF. Contended
  $5B00-$7FFF holds cold code, menus, variables and the AY player (which
  runs in the border). Courses, AI and logic go in bank 0. There is room
  for 16-24 courses and 4-6 stage sets.
* **48K:** $5B00-$FFFF is 42.25 KB. Kit 18.5 + tables 9 + game 6 + shadow
  3.5 + one scenery set of 6 objects and 2 cars (about 8 KB with spans and
  `RSP_MAGNIFY`) + 4 courses (4 KB) = **49 KB: over**. The 48K build
  therefore:
  * drops the shift tables (pre-shifts only for small sizes, byte steps
    for wide ones);
  * drops K5's replay;
  * builds tables at start rather than assembling them (PLAN §3.5);
  * keeps 3 courses.

  That gives about 42 KB: as tight as FLIGHT.md's 48K, so the layout
  tool's free-memory report is part of acceptance (R8). This matches PLAN
  §7: "128K first, 48K if the spike allows".

### 4.9 Generic: what else it serves, what it leaves out

**At little extra cost:**

* motorbikes (lean frames for the player; a narrower collision width);
* karts and buggies on dirt (surface flags; bumps as row jiggle);
* boats on a river (the road is water between banks, and the verge is the
  bank);
* sledges, horses, runners (any vehicle on a track);
* oncoming traffic (cars with negative relative speed);
* a 3D "corridor" shooter (the tunnel mode, with targets as objects);
* motion-heavy title screens (the road in attract mode).

**Deliberately left out:**

* true 3D tracks with crossings and loops;
* split-screen two-player (Lotus showed the cost, C);
* a free camera or replays from other angles (the chase view only);
* colour inside the playfield beyond the player's car cells;
* speech.

### 4.10 Risks and the spikes to run first

| # | Spike (a small program measured in Ferrite, like PLAN §6.3's experiments) | Decides | Pass |
|---|---|---|---|
| R1 | `road_draw`: 96 and 128 ground rows of 7 runs, PUSH chains with merged boundary bytes, into bank 7, bank 5 and a linear shadow; fork rows; near rows written twice from one computed row (an option) | the row writer's real cost | ≤ 450 T a row average (≤ 43 kT for 96 rows), ≤ 500 in forks |
| R2 | `road_project`: 24 slots with curves, hills, crests and width changes, per-phase tables vs `mx_recip` per slot; rows by stepping | projection cost and accuracy | ≤ 23 kT for 24 slots and 96 rows; equal to the Rust model |
| R3 | `rsp_draw` at 8 sizes (pre-shifted and run-time shifted) and `rsp_spans` for the 2 largest; crest clipping | sprite costs; the span look | within the §4.4 table; the user accepts the span look in motion |
| R4 | the full 128K update: road + 6 rivals + 8 objects + HUD + AY, on a scripted 60 s lap with a grid start and a dip | **go/no-go: 25 on the 128K** | ≥ 95% of updates on time; lag ≤ 3 frames (§2.4 test) |
| R5 | 48K: the shadow and beam-timed copy; the 256 x 96 window; variant B (bands behind the beam) | **go/no-go: 16.7 on the 48K**, and whether 25 is possible | no torn frames (row diffs per frame); rates measured |
| R6 | size steps: 6 vs 8 sizes vs 8 with stretch, shown in motion as golden sequences | the look of the approach | the user picks |
| R7 | the input-lag test of §2.4 on the spike builds | responsiveness | ≤ 3 frames (128K), ≤ 4 (48K) |
| R8 | 48K layout: §4.8's 48K set through the M4 layout step | that a 48K build fits | ≥ 1.5 KB free |
| R9 | C and BASIC skeletons of the update loop (all Kit calls, no art) | the glue cost and parity | ≤ 3% apart |

The riskiest estimates:

* **R1:** the row writer, at ~450 T a row. FLIGHT.md's horizon fill with
  one split is ~300-330 T, and a road row has 3-6 boundaries.
* **R3:** objects at ~40 kT for a busy scene.
* **R5:** the 48K copy window.

Together R1, R3 and R4 decide 25 updates a second on the 128K. R5 is the
only one that could change the 48K's rate class. Everything in §4 marked
"RISK" is an estimate until these run. As PLAN §8 says, K10 revises its
targets from them before the module is built.

**Results (K10, 2026-12-07; the details are in PROGRESS.md "K10"):**

* **R1:** the writers cost ~525 T a row. Building the runs costs ~950 T
  a row more, which this section did not count. The 112-row view costs
  ~166 kT.
* **R2:** projection ~54 kT for 21 boundaries, exactly equal to
  `zx_gfx::road`.
* **R3:** objects ~40 kT a busy update, as estimated (pre-shifted only).
* **R4:** no-go for 25. *Tideway* runs at 10 updates a second on the
  128K (median 292 kT, none late in the soak), with steering after 5-9
  frames.
* **R5:** no-go for 16.7. `road_copy` shows no torn frames. *Tideway* on
  the 48K, one tape with the 128K's, runs at 8.1 updates a second with
  steering after 8-13 frames.
* **R8:** met, tightly (the shadow and the 48K's short recording).
* **R6 and the BASIC half of R9:** not done.

The targets are revised to the classics' level (§2.2: WEC 11.4, Chase
H.Q. 10.3).

## 5. Game concepts

Four original concepts. All names are working titles; none was found among
the 13,937 titles in the user's archive. The mechanics are general genre
mechanics. None recreates an existing game's names, look, vehicles or
courses.

### 5.1 *Tideway*: racing the tide to the islands (recommended)

**Hook.** The islands are reached by causeways that the sea covers twice a
day. You drive the island courier van, and the tide does not wait. As the
water rises, the road narrows from its low edges, puddles become pools,
and the low sands close first.

**What the player does.**

1. Picks up the day's parcels on the mainland.
2. Reads the tide clock on the HUD.
3. Drives the causeway:
   * curves between sandbanks;
   * dunes and bridge humps that hide what is beyond;
   * slow tractors with trailers, horse riders and the island bus to pass;
   * rival couriers who want the same jobs.
4. At forks, chooses the long dry high road or the short low sands.
5. Splashes through shallow water (spray and lost speed); deep water
   stalls the van.
6. Delivers on the island, with a score and its reason ("beat the tide by
   40 s", "two parcels soaked").

**The road itself is the twist.** Each segment has a height. The width at
any moment is the base width minus the depth of water over the segment's
edges. So the same course is wide and fast at low water, and a thread of
road at the turn of the tide. One extra subtraction per slot.

**Fun in 5 minutes.** One crossing to the nearest island, with the tide
already turning. Overtake the tractor before the narrow bridge. Arrive
with the waves at the wheels.

**Fun after 5 hours:**

* ten islands, each with its own causeway, and a timetable whose tides
  move by about 50 minutes a day;
* contracts and a reputation that opens new islands;
* van upgrades (tyres for sand, a snorkel for deep water);
* night crossings with headlights;
* fog, which shortens the view and makes the drawing cheaper;
* a **best-crossing ghost** per causeway (K5 `rec_`).

**Module features exercised:**

* curves, hills and crests;
* width changes driven at run time;
* forks (high road and sands), and a tunnel (a rock arch, and the harbour
  underpass);
* dense scenery: marker poles in long rows as the speed cue, refuge towers
  on stilts, buoys, wrecks, lighthouses on the skyline;
* rivals and slow traffic;
* surface flags (sand, water);
* palettes for dawn, day, dusk and night;
* graded collisions;
* stage sets in banks.

**Fit.** 128K: ten causeways, AY sea and engine, 25 updates a second.
48K: three causeways, one scenery set, 16.7 a second.

**Risks:**

* water on the road must read clearly in monochrome: a pattern choice,
  checked in R6;
* the tide must be fair: the tool shows each course's open window;
* the van is slower than a sports car, so the speed sense must come from
  the cues (F5, F6).

**Family.** The setting fits *Skerry Post* (K7's islands, tides and mail).
The two games could share an archipelago without sharing any code beyond
the Kit.

### 5.2 *Freewheel*: gravity carts down the mountain

**Hook.** No engine. Six home-built carts start at the top of a mountain
road, and gravity is the throttle.

**What the player does:**

* steers, brakes, and tucks in to cut the drag;
* drafts behind other carts on the straights;
* bumps through the pack (carts are light, and contact is part of the
  race);
* keeps enough speed for the next rise;
* loses grip on wet stones; hay bales guard the hairpins.

**Fun in 5 minutes.** One descent against five rivals, 2 minutes,
position-based.

**Fun after 5 hours:**

* a twelve-road championship;
* cart building (wheels, weight, brakes), with trade-offs on each road
  type;
* rain;
* a time-trial ghost of your best descent.

**Module features exercised:**

* hills become the physics: slope drives acceleration, so the course
  editor's elevation is the game design;
* crests and jumps;
* pack racing with six rivals and frequent contact (F7, F11);
* dense scenery (spectators, bales, fences, chapels on the skyline).

It uses fewer road features: one fork per road and no tunnels.

**Fit.** The best 48K fit of the four: no engine sound is needed. 25 a
second on the 128K, 16.7 on the 48K.

**Risks:**

* no throttle can feel passive, so tucking, braking and drafting need
  tuning;
* uphill stretches can stall a slow cart: the course tool checks that
  every rise can be climbed from the speed limit before it.

### 5.3 *Pace Notes*: a night rally by headlights

**Hook.** Forest special stages at night. The headlights light the nearest
dozen slots. Beyond them only reflector posts trace the road's line. The
co-driver's calls appear as icons ("left 4, crest, don't cut"), and they
can be trusted or not.

**What the player does.** Drives timed stages one car at a time. Reads the
calls. Manages damage between stages with a service-time budget. Surfaces
change: gravel, tarmac, snow.

**Fun in 5 minutes.** One 2-minute night stage, chasing a target time.

**Fun after 5 hours:**

* a rally of four legs of four stages, through day, dusk, night and fog;
* setting up the car;
* ghosts of rival crews;
* pace notes you write yourself on a recce run.

**Module features exercised:**

* crests and curves graded by the course tool, which also generates the
  pace notes from the curve and slope values;
* the dark playfield: rows beyond the headlights are one black fill;
* reflector posts as the cheapest objects;
* surfaces and palettes;
* `rec_` ghosts.

**Fit.** The cheapest view to draw, so it is the best candidate for 25
updates a second on the 48K (R5 variant B).

**Risks:**

* lonely: no rivals on the road, only ghosts;
* the dark view must still read as speed: the posts and the near stripes
  carry it.

### 5.4 *Floe Road*: hauling across the frozen lakes

**Hook.** In the far north, a heavy truck runs the winter ice roads
between camps. The road is a ploughed lane marked by poles. The danger is
the ice itself:

* drive too fast and the wave under the ice cracks it ahead of you, so
  there is a speed limit you can feel;
* pressure ridges are hills;
* snow drifts narrow the lane;
* whiteouts hide everything beyond a few slots.

**What the player does.** Hauls loads against a deadline. Manages speed
against the ice. Passes oncoming trucks on a narrow lane. Picks routes at
lake junctions.

**Fun in 5 minutes.** One 20 km haul to a camp before the storm.

**Fun after 5 hours:**

* a season in which the ice thickens and then thaws, opening and closing
  routes;
* contracts;
* night driving under the aurora: the sky's attribute bands cycle, a
  128K showcase.

**Module features exercised:**

* oncoming traffic (cars with negative relative speed);
* width changes from drifts;
* forks at junctions;
* fog;
* the sky effects;
* the speed-limit mechanic, over `road_at`.

**Fit.** Both machines. A white playfield with black ink is clean on the
Spectrum.

**Risks:** a slow truck is less exciting. The cracking ice and the
oncoming traffic must supply the tension.

### 5.5 Recommendation

**Build *Tideway*.** It proves the most of the module with the fewest
special cases:

* every road feature in PLAN §4.15 and more: curves, hills, crests,
  **width changes driven at run time**, forks, a tunnel;
* dense scenery as the speed cue;
* rivals and slow traffic;
* surfaces and palettes;
* `rec_` ghosts.

Its twist is original, and it is readable in five minutes: get across
before the sea. It shares a world with *Skerry Post* (K7), so the studio's
two showcases feel like one place. The assets are cheap: posts, towers,
buoys, a van.

**The alternatives in one line each:**

* *Freewheel* is the purest racer and the best pack racing, with hills as
  the core mechanic. It uses fewer road features.
* *Pace Notes* is the cheapest to draw and the best 48K showcase, but it
  is lonely on the road.
* *Floe Road* is the most unusual setting, with a feelable speed limit and
  oncoming traffic, but its pace is slower.

The user chooses. Any of them can borrow its neighbours' features later,
because they share the module.

## 6. C and BASIC: the update as calls

As in K7 (FLIGHT.md §6), the game is written in C and in BASIC on the same
Kit and data:

* shared generated sources: `gen/course_*.asm`, `gen/scenery_*.asm` from
  `make_scaled`, and `data.asm` for patterns, palettes and sound;
* every per-row, per-slot and per-object loop is in the Kit;
* the game does scenes, rules, scoring and reactions to events.

```
elapsed = fr_update(2)                  ; 3 on the 48K
car_controls(&van, in_now, in_new)      ; game: steering, brake, gear (or a Kit helper)
events  = road_advance(&cam, elapsed)   ; segments, checkpoints, forks, laps
road_cars(elapsed)                      ; rivals
hit     = road_hit(&van)
fr_begin()
road_project(&cam); road_draw(); road_sky(&cam)
road_collect(); road_objects(); rsp_draw(player_frame, ...)
db_end()                                ; 48K: the beam-timed shadow copy instead
fr_tasks(elapsed)                       ; HUD groups (asm tasks)
game_logic(events, hit)                 ; C or BASIC: a few hundred T on most updates
```

Parity test, as in K7:

* one recorded race (K5 `rec_`, inputs latched per update) is replayed in
  asm, C and BASIC;
* the car and rival state must be equal at every update;
* the mean update times must be within 3%.

## 7. K10: breakdown, tools, tests, acceptance

Sizes are in the plan's units (DESIGN §9; smallest milestone = 2; parts as
fractions).

| Step | Contents | Acceptance | Size |
|---|---|---|---:|
| K10.0 | This research; the user chooses the concept | accepted | done |
| K10.1 | Spikes R1-R9 (§4.10): the road and 8 scaled sprites measured on both machines; go/no-go | numbers recorded; targets in §3 and §4 revised before building | 1 |
| K10.2 | `road_` (walker, projection, rows, writer, sky, objects, collision, rivals, forks, tunnels); Rust reference `zx_gfx::road` | 1,000 random positions on 3 test courses equal the reference byte for byte; costs within the revised targets | 1.5 |
| K10.3 | `rsp_` on K3 (sizes, stretch, spans, crest clipping, magnify); `make_scaled` with hand-fix overrides and the strip preview | the approach sequences equal the reference; memory report per set | 1 |
| K10.4 | Course editor and `make_course` (text format, AI designer tool) | text ⇄ editor round trips; the preview equals the Z80's frame | 1 |
| K10.5 | The game in C and BASIC, its tests, a "racer" genre template | below | 1.5 |
| | | **Total** | **6** |

**The course editor (K10.4)** stores text files the AI can edit, like
`models/*.toml`. It provides:

* the course as a ribbon seen from above (the curves integrated, with the
  closing error for lap courses) and as an elevation profile below it;
* segments edited in either view: length, curve, slope, width, surface,
  tunnel, checkpoint;
* forks as branches;
* scenery runs dragged along the ribbon, from the stage set's objects;
* the rivals' table;
* a **live preview**: drive the course with the keys through the Rust
  reference renderer, at any tide or time of day;
* a **cost profile** along the course: ground rows, objects in view and
  the predicted update cost from the `;@ cost` lines. The worst places are
  flagged before the game is ever run. This is the design-time check of F3
  (FLIGHT.md's sparseness check, for roads);
* speed limits per segment written for the rivals and pace notes.

It exports `gen/course_*.asm` and the zx-pack bank blocks.

**Acceptance for K10** (refining PLAN §8):

1. The user accepts this research and chooses the concept before the
   module is built.
2. Every routine has a `;@` contract, zx-unit tests with `max_cost` and its
   Rust model; the contract checker is clean.
3. **Against the classics (§3):**
   * F1-F4, F11 and L1-L4 checked on scripted runs;
   * the §2.2 table re-run on the game with the same meter.
4. **25 updates a second on the 128K** and **16.7 on the 48K**, on a
   scripted lap with a full grid start (detail ladder allowed, overruns
   reported); or the targets revised with the spike's measurements.
5. **Steering response** ≤ 3 frames (128K) and ≤ 4 (48K) by the §2.4
   replay test.
6. C and BASIC parity: equal state at every update, mean update times
   within 3%.
7. Golden PNG sequences for scripted laps on both machines. No torn frames
   on the 48K (per-frame row diffs). The 128K's two screens agree.
8. Kit 1, the Kit demos, Glimmerwood and the earlier K stages unchanged.

**Dependencies:**

* K3 (Sprites 2: clipping, sizes, flips, `anim_`);
* K5 (`scn_`, `ui_`, `hs_`, `rec_`);
* `bk_unzx0` (K1) and zx-pack bank blocks (K4);
* K7's `pn_` (optional, for the HUD).

**If K10 must stay at 4:**

* text formats, the AI tools and the preview only, with the course editor
  later: −1;
* `make_scaled` without the strip editor (hand fixes as files only), and
  spans later (the near sizes masked, slower): −0.5;
* forks and tunnels later (the format keeps their flags): −0.5.

## 8. Proposed changes to PLAN.md (applied 2026-12-07: the user chose *Tideway*; K10 at 6 units)

1. **§1 and §8, K10's size:** 4 → 6, or keep 4 with the cuts in §7.
2. **§4.15:**
   * the module is `road_` (road.asm) plus `rsp_` (scale.asm, behind
     `SPR_SCALE`, on K3);
   * "about 6 sizes" becomes 8 sizes, with run-time stretch for posts and
     pattern spans for the largest sizes;
   * the 48K line "uses a smaller window" becomes "a 3.5 KB shadow with a
     beam-timed copy at 16.7 fps; a 256 x 96 window or band writing behind
     the beam if spike R5 says so";
   * add width changes, forks and tunnels to the road's list;
   * the bullets there are replaced by §4 of this document.
3. **§7, K10's demo:** the chosen concept's working title (recommended:
   *Tideway*).
4. **§8, K10's acceptance:**
   * add the classics' table (§2.2) as the benchmark;
   * add the steering-response test (§2.4) with ≤ 3 / ≤ 4 frames;
   * add the replay parity test;
   * add no torn frames on the 48K.
5. **§8, dependencies:** K10 needs K3 and K5 (as now), plus zx-pack bank
   blocks (K4) for stage sets on the 128K.
6. **§4.7 (K3):** note that K10 needs frame heights up to 64 rows, and
   widths up to 48 px through the run-time shift or spans. K3's 8-32 px
   frames remain the base.
7. **§6.3, methods:** add the input-lag replay test and the
   writes-by-code-page attribution (§2.1) as ways to measure unmodified
   games, next to FLIGHT.md's main-loop cluster.
8. **§6.3, emulator gaps:** `.slt` snapshots are not supported; the "stop
   the tape, press any key" hang on two tapes (§2.6) needs a look.

## References (public sources consulted)

All review quotes in §1 were checked word for word against the raw text of
their pages.

* ZXSR review transcripts, mirrored at games.speccy.cz:
  `https://games.speccy.cz/zxsr/zxsr.php?id=n`.

  | n | Game |
  |---|---|
  | 746 | Buggy Boy |
  | 903 | Chase H.Q. |
  | 906 | Chase H.Q. II: Special Criminal Investigation |
  | 912 | Chequered Flag |
  | 968 | Cisco Heat |
  | 1057 | Continental Circus |
  | 1123 | Crazy Cars II |
  | 1274 | Days of Thunder |
  | 1303 | Deathchase |
  | 1628 | Enduro Racer |
  | 1908 | Full Throttle |
  | 2937 | Lotus Esprit Turbo Challenge |
  | 3563 | Out Run |
  | 3565 | Turbo Out Run |
  | 3567 | Out Run Europa |
  | 3807 | Pole Position |
  | 3854 | Power Drift |
  | 4157 | Road Blasters |
  | 4738 | Speed King 2 |
  | 5019 | Super Hang-On |
  | 5026 | Super Monaco GP |
  | 5648 | WEC Le Mans |
* Alan Laird interview (Probe: Out Run, Enduro Racer, Turbo Out Run, Out
  Run Europa): <https://reassembler.blogspot.com/2010/05/interview-with-alan-laird.html>
* Bill Harbison interview (Chase H.Q., WEC Le Mans):
  <https://reassembler.blogspot.com/2012/06/interview-with-spectrum-legend-bill.html>
* Chase H.Q. reverse-engineering notes (third party, secondary):
  <https://raw.githubusercontent.com/dpt/ChaseHQ/main/C/docs/road-drawing.md>
  and `stretchy-objects.md` in the same folder
* Lou's Pseudo 3d Page: <https://www.extentofthejam.com/pseudo/>
* Revs deep dives: <https://revs.bbcelite.com/deep_dives/building_a_3d_track_from_sections_and_segments.html>,
  <https://revs.bbcelite.com/deep_dives/scaling_objects_with_scaffolds.html>
* Deathchase, Retro Gamer article reprint (secondary):
  <https://www.wizwords.net/deathchase-a-celebration>

Not reachable without bypassing bot checks, and therefore not used:
segaretro.org and spectrumcomputing.co.uk.
