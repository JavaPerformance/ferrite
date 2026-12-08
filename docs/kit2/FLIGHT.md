# Flight simulation for the Kit: research and design (K7)

Status: **research for review** (K7's first step, PLAN.md §4.6). There is no
K7 code yet. This document changes no other file: changes it proposes for
PLAN.md are listed in §8.

Written 2026-12-06/07 from:

* public sources on classic flight simulators (References; every fact is
  marked, see "How to read §1");
* measurements in Ferrite of eleven classic games, taken read-only from the
  user's local archive, and of Ferrite Flight (`/root/ferrite-games/flight-sim`,
  read-only), by the method in §2.1;
* the Kit as it is: PLAN.md, PROGRESS.md, games/kit/README.md, `wire.asm`,
  *Gauges*, *Vector*, the C and BASIC Kit demos, docs/IDEAS.md.

No code, data or graphics were taken from any game. Methods are described
in our own words, and every game concept in §5 is our own.

## 0. Summary

**What the classics did.** Spectrum flight simulators updated their
picture 2 to 12 times a second. Measured in Ferrite, while flying:

| Game | Model | Updates per second |
|---|---|---:|
| Chuck Yeager's AFT (1989) | 128K | 1.7-1.9 |
| F-16 Combat Pilot (1991) | 128K | 3.1 |
| Tomahawk (1985) | 48K | 4.0 |
| Fighter Pilot (1983) | 48K | 4.2 |
| Psion Flight Simulation (1982) | 48K | 4.6 |
| Starstrike II (1986, filled 3D) | 48K | 6.3 |
| ACE (1986) | 48K | about 7 |
| Strike Force Harrier (1986) | 48K | 7.5 |
| ATF (1988) | 48K and 128K | 11.5-11.8 |
| **Ferrite Flight (2026)** | **128K** | **25** (20 on the runway) |

The documented 8-bit classics elsewhere were in the same range: "single
digits" for subLOGIC's first Flight Simulator, 2-3 fps for Flight Simulator II
on the C64, 5-10 fps for Elite's planets (§1.2).

They felt right anyway, because they gave the eye a few strong, cheap cues:

* a horizon that banks;
* something on the ground that rushes past when low: dashes, dots, a grid,
  a shadow;
* instruments that are easy to read;
* a flight model that punishes stalls and rewards a good flare.

The games remembered badly were the ones that lagged behind the controls.

**What Ferrite already beats.** Ferrite Flight runs at 2-14 times the
classics' rate, and K7 must match or beat its measured costs (§2.3). Two of
its costs are the targets to attack:

* the full-screen horizon, 50-62 kT to set up and fill;
* runways close up: 72 kT to prepare and draw, which drops it to 20 fps on
  the take-off roll, the moment the eye needs speed most.

**The proposed module.** Four Kit files on top of K1/K2:

| File | Prefix | What |
|---|---|---|
| `solid.asm` | `sd_` | banked horizon fill with ground bands, redrawing only the rows that changed; convex and ground polygons; ground dots; a depth-sorted draw list |
| `world.asm` | `wd_` | 24-bit world, sectors banked on the 128K, objects with distance LOD, airfields, terrain height, rising air for gliders, navigation |
| `flight.asm` | `fl_` | fixed-step 25 Hz flight model for fixed-wing, gliders, rotorcraft and surface vehicles; key-friendly controls; camera and horizon; landing judgement |
| `panel.asm` | `pn_` | instruments from a layout table: dials, tapes, bars, digits, lights, HUD ladder, a moving map, each at its own rate through the `fr_` scheduler |

Targets: 25 fps on the 128K with a world, objects and the panel; 12.5 fps on
the 48K (shadow buffer). §4.10 lists the risky estimates and nine spikes to
run first.

**The game.** Five original concepts are in §5. The recommendation is
***Skerry Post***, an island mail run in a small bush plane. It exercises
nearly the whole module and is fun in the first five minutes: one hop, one
landing, a score with its reason.

**Size.** K7 as described here is 8 in the plan's units, against 6 in the
plan. §7 shows what to cut to stay at 6.

## 1. Survey: what the classic flight simulators drew and how

### How to read §1

* **C:** a source says it; the URL is given.
* **M:** measured by us in Ferrite (§2).
* **I:** inferred: our reading of screenshots taken in Ferrite, or of
  indirect evidence; the evidence is named.

Frame rates in reviews are usually adjectives; they are quoted as such.
Our measured rates are in §2.2.

Every quote in §1.1, and a sample of those in §1.2, was checked against
the raw text of its page. Sources seen only in search results are not
used.

### 1.1 ZX Spectrum

Most Spectrum sources are magazine reviews. Their transcripts were read on
the ZXSR mirror at games.speccy.cz, cited here as **ZXSR n** =
`https://games.speccy.cz/zxsr/zxsr.php?id=n`. Reviewers' speed words
disagree as often as they agree; our measured rates are in §2.2. Developer
accounts of methods are rare, and every one found is quoted. Every quote
below was checked against the page's raw text.

**Flight Simulation** (Psion, published by Sinclair, 1982; 48K).

* **Authors:** Charles Davies wrote the ZX81 original. For the Spectrum,
  Luigi Ronchetti worked full-time for over four months, then eight more
  programmers took parts. "It took one person two weeks to design the
  dials." C: Sinclair User 22, <https://sinclairuser.com/022/htsquad.htm>.
* **Method:** "Everything had to be worked-out from first principles, from
  the aerodynamics to the perspective and 3-D transformations of the view."
  C: the same page.
* **Drew:** the cockpit window above a panel of dials; runways and lakes
  "in true perspective"; light-blue sky and "a disappointing uniform dark
  blue" ground. C: ZXSR 1797.
  I (our screenshots): a two-colour pixel horizon, an ILS cross, bar
  gauges.
* **Speed:** "despite the fact that it's largely written in Basic, the
  game moves along at a fair old rate". C: ZXSR 1797.
  M: 4.6 updates a second.
  I (our profile): the update loop runs in machine code from $802C, so
  BASIC can only be the outer shell.

**Fighter Pilot** (Digital Integration 1983, D. K. Marshall; 48K).

* **Drew:**
  * "The green line of the horizon and the blue of the sky lurch and
    spin"; another review: "divided into blue and yellow depicting the air
    and ground". C: ZXSR 1754.
  * Runways "in full, correct perspective with centre lines, distance
    markers and end lights". C: ZXSR 1754.
  * Wireframe enemy aircraft; a radar compass; a panel of instruments. C:
    ZXSR 1754.
  * I (our screenshots): the sky/ground split is done with attributes, on
    character rows.
* **Speed:** "What struck me about this simulation is its overall speed."
  C: ZXSR 1754. M: 4.2 a second.

**TLL** (Vortex 1984, Costa Panayi; 48K). An isometric low-level flight
game: not a simulator, but its height cue is instructive.

* **Drew:** a quasi-3D landscape with solid buildings. The plane lines up
  on 45° bearings but animates through 16 phases. The screen scrolling is
  "absolutely smooth and flicker-free". C: ZXSR 5302.
* **Height cue:** the plane's shadow "climbs up the wall" of buildings,
  and "suddenly it has to move faster than the plane to keep up. 'It took
  a bit of doing that'" (Panayi). C: Sinclair User 32,
  <https://sinclairuser.com/032/htsquad.htm>.

**Combat Lynx** (Durell 1984; helicopter).

* "although you can fly in any direction, the view of the landscape is
  always North, South, East or West, with the helicopter graphic turning
  through up to 45 degrees". Turning further blacks the screen out and
  redraws it. C: ZXSR 1026.
* I: four fixed view directions avoid free rotation of the terrain
  altogether.

**Tomahawk** (Digital Integration 1985; helicopter; 48K/128K).

* **Drew:** wire-frame 3D; "Over 7,000 ground features"; "up to 1024
  targets on a large map". C: ZXSR 5317. I (our screenshots): hills and
  trees as line outlines over the ground.
* **Speed:** "the update on the horizon is about the quickest you'll get
  on the Spectrum" (a reader's review). C: ZXSR 5317. M: 4.0 a second, on
  the ground with hills in view.

**Elite** (Firebird 1985). "flicker free"; "only slowing down a little, if
at all, when the screen gets chock a block". C: ZXSR 1601. M: 5.9 a second
in the rear view (docs/studio/PERF.md).

**Spitfire 40** (Mirrorsoft, 1985-86; 48K). "All he can see from the
cockpit ... is a completely flat blanket of green"; the enemy planes "are
small and stay small". C: ZXSR 4763. I: sprites.

**Starstrike II** (Realtime 1986; 48K).

* **History:** the developers call it "the first game on the Spectrum to
  use 3D graphics with filled areas". They first planned line graphics,
  then "found out a trick for realizing the filled areas with sufficient
  speed", threw the code away and started again. C: Power Play, June
  1988, translated on
  <https://whereweretheynow.blogspot.com/2023/04/power-play-magazine-realtime-games.html>.
* **Speed:** "the 3D graphics are shaded and though it slows them down
  rather and creates one or two jerky patches". C: ZXSR 4881.
  M: 6.3 updates a second with one filled ship.
* **Trade-off:** in 1986 the team saw 3D as "a straight play-off between
  speed and memory space". C: CRASH 29,
  <https://www.crashonline.org.uk/29/realtime.htm>.

**Strike Force Harrier** (Mirrorsoft 1986, Rod Hyde).

* **Method:** "Harrier uses the 'sprites growing bigger by frames'
  technique and it works rather well". Another review: "very small sprites
  which never seem to get especially close". C: ZXSR 4949.
* **Speed:** "jerky scrolling, but otherwise fast and realistic". C: ZXSR
  4949. M: 7.5 a second.

**ACE** (Cascade 1986; 48K). Reviews disagree: "the speed is unbelievable"
against "very jerky and slow moving". C: ZXSR 56. M: about 7 a second,
with 35 % of the CPU idle in HALTs (it waits for the interrupt).

**Acro Jet** (US Gold, 1986-87). A "'behind the plane' view" that "shows
the jet's bank and climb"; "very responsive to frantic joystick movements".
C: ZXSR 69.

**Top Gun** (Ocean 1986). Two cockpits side by side, a black night
background, "a dotted line for the horizon" and "an occasional 3D vector
graphics glance of your opponent". C: ZXSR 5332.

**Starglider** (Rainbird 1986, Spectrum by Realtime). No hidden-line
removal: "a shame that no one's worked out a way of erasing objects and
horizons that appear behind other objects". "In terms of smoothness of
animation Starglider easily outclasses Elite." C: ZXSR 4863.

**Mercenary** (Novagen 1987, converted by David Aubrey-Jones).

* **Method:** "the intricate vector graphics routines had to be changed to
  get round the Spectrum attribute problems ... But most of the
  mathematics have remained unchanged"; "more of a rewrite than a straight
  conversion". C: CRASH 44, <https://crashonline.org.uk/44/david_aj.htm>.
* **Speed:** "Much quicker than on the C64, coming close to the speed of
  the ST version." C: ZXSR 3126.

**F-15 Strike Eagle** (MicroProse 1987).

* Enemy planes are drawn as triangles, and "if they're too far away to be
  seen, little squares pop up around them". C: ZXSR 1702.
* "Gameplay is slow". C: ZXSR 1702.

**Gunship** (MicroProse 1987; 48K/128K, on two cassettes). The reviews
contradict each other: "wire-frame hills and trees" against "Mountains are
property [sic] filled in". One says "vector graphics updated superquick".
C: ZXSR 2183.

**ATF** (Digital Integration 1988; Ian Benyon, Neil Coxhead, Kevin Bezant;
48K/128K).

* **Drew:** "you view your plane from above and behind. The viewpoint is
  fixed so that the horizon stays level no matter how you climb, dive or
  bank". The landscape contours can be switched off, and "without them the
  game runs even faster". "The 3D landscape scrolls past at an enormous
  speed". C: ZXSR 305.
* **Method, in the developers' own account** (Sinclair User 73, April
  1988, OCR text at
  <https://archive.org/stream/sinclair-user-magazine-073/SinclairUser_073_Apr_1988_djvu.txt>):
  * Calculating "all of the visible points for every frame ... was simply
    too slow to ever pass as 'arcade action'". It was replaced by "a
    complex co-ordinate referencing system which avoided the need for time
    consuming division and multiplication".
  * "each frame of the action was generated in a dummy screen, and when
    complete was copied at full speed into the real screen."
  * "The dummy screen was actually larger than the real screen and only a
    window of it was copied", which gives "neat, gradual vanishing of
    objects and terrain" at the edges: clipping by a guard band.
* M: 11.8 a second on the 48K and 11.5 on the 128K, the fastest classic we
  measured.

**Chuck Yeager's Advanced Flight Trainer** (EA 1989, Spectrum by Stefan
Walker).

* **Drew:** "Chuck is displayed via filled vectors"; "the various shades
  of grey gang up against you so it's very hard to see what's going on".
  C: ZXSR 956.
* **Speed:** reviews range from fast to "the game moves along at a snail's
  pace". C: ZXSR 956. M: 1.7-1.9 pictures a second.
* **48K:** "a mere shadow of his former self"; one menu option of five.
  C: ZXSR 956.

**Carrier Command** (Rainbird/Realtime 1989; 128K only).

* "in glorious monochrome"; "up to ST standards in speed although the
  graphics are obviously not as smooth flowing". C: ZXSR 825.
* **Methods** (Realtime, Power Play June 1988, link above):
  * The ST's island network needed 64 KB; "On the Spectrum we squeezed a
    simple mini version of the island network into 768 bytes."
  * "On the Spectrum we manage a maximum of 37,500 pixels per second".
    I: that is about 93 T a pixel, the same class as the Kit's `gx_line`
    at 74-110 T a pixel.
  * The ST version manages at most 17 frames a second even with nothing on
    screen, because "more than 50 percent" of the time goes to the
    strategy.

**Project Stealth Fighter** (MicroProse 1989-90; 128K). "Check out the three
frames per second." "the whole screen goes blue when you're flying over
sea, and green when you're flying over land": colour by attributes for the
whole view. When an enemy plane appears, "the game goes over to slow
motion". C: ZXSR 3900.

**Fighter Bomber** (Activision / Vektor Grafix 1990). "solid-filled 3D
graphics", "updating everything at quite a rate". C: ZXSR 1752.

**F-16 Combat Pilot** (Digital Integration 1991). "Like in ATF all the
topographical features and targets are indicated by grid lines";
"scrolling is fast and though ground detail is sparse, cockpit displays are
detailed". CRASH reviewed it as "128K Only". C: ZXSR 1704.
M: 3.1 a second.

**Smaller titles.**

* *747 Flight Simulator*: runways "simply parallel lines", no landmarks.
  C: ZXSR 43.
* *Flight Path 737*: "Keyboard play: very unresponsive". C: ZXSR 1796.

**What the 128K bought.** The sources describe more content, not more speed:

* Elite: "three special missions" (C: ZXSR 1601);
* Starglider: "digitised speech", a "three-voice title tune" and extra
  missions (C: ZXSR 4863);
* Fighter Bomber: "less loads, and some extra game sequences" (C: CRASH
  64, <https://crashonline.org.uk/64/bomber.htm>);
* Chuck Yeager's AFT: on the 48K, one menu option of five and "a mere
  shadow of his former self" (C: ZXSR 956);
* ATF ran at the same rate on both machines (M).

Of the games we measured, only Chuck Yeager's AFT used the 128K's second
screen (M: flips), and it drew under 2 pictures a second. Ferrite Flight
uses the second screen for 25 fps.

### 1.2 Other 8-bit machines

**Aviator** (BBC Micro, Geoff Crammond, Acornsoft 1983).

* **Drew:** a wireframe canopy view of exactly 193 fixed lines (runway
  outline and centre dashes, a bridge, a town, trees, hills). C:
  <https://aviator.bbcelite.com/deep_dives/lines_and_points.html>.
* **Cockpit:** dials, an artificial horizon and a radar. C:
  <https://aviator.bbcelite.com/about_site/about_this_project.html>.
* **Flicker-free with one screen:** in four-colour mode 5, colours 1 and 2
  act as two screens and a palette swap flips between them. Old lines are
  erased by redrawing them from a line buffer. C:
  <https://aviator.bbcelite.com/deep_dives/flicker-free_animation_through_colour_cycling.html>.
* **Objects:** an anchor point plus 4-bit offsets scaled by a power of two,
  each point's status cached between frames. C:
  <https://aviator.bbcelite.com/deep_dives/3d_objects.html>.
* **Visibility work is time-capped** per loop. C:
  <https://aviator.bbcelite.com/deep_dives/visibility_checks.html>.
* **Flight model:** forces in the aircraft's own frame, scaled by a power of
  two; a stall cuts lift to a quarter. C:
  <https://aviator.bbcelite.com/deep_dives/the_flight_model.html>.
* **Colour:** giving up colour for flicker-free motion "was a compromise",
  and the controls go slack at low airspeed (Crammond, Acorn Programs,
  June 1984). C:
  <https://everygamegoing.com/larticle/flying-high-on-the-wings-of-a-spitfire-simulator/81870>.
* **Frame rate:** no stated figure was found.

**subLOGIC Flight Simulator (FS1, Apple II, 1979-80) and Flight Simulator II
(1983-84).**

* **Origins:** Bruce Artwick's 1976 thesis display, "A Versatile
  Computer-Generated Dynamic Flight Display", ran on a PDP-11 with a PLATO
  terminal, not a microprocessor. C:
  <https://airandspace.si.edu/air-and-space-quarterly/spring-2023/pilot-program>,
  <https://filfre.net/2021/01/the-dream-of-flight/>.
* **FS1:** wireframe in black and white, on a 6x6 grid of 36 tiles. C:
  <https://en.wikipedia.org/wiki/Flight_Simulator_(1980_video_game)>.
  Its frame rate was "in the single digits". C:
  <https://spectrum.ieee.org/microsoft-flight-simulator>.
* **Methods:** hand-written assembly with his own multiply and divide, cycle
  counting, and physics from *Aerodynamics for Naval Aviators* ("There are
  no tables involved"). C: Smithsonian, above.
* **FS2 on the C64:** "you were lucky to get two or three" frames a second,
  and after a key press "nothing happens for several long seconds"
  (Jimmy Maher's own estimate). C: filfre, above.

**Solo Flight** (Sid Meier, MicroProse, Atari 8-bit 1983).

* **The view:** a rear view of your own aircraft against the horizon.
  Height is judged from the aircraft's size against runways and ground
  checkpoints, and **below 600 ft a ground shadow appears**. C: Antic,
  Nov. 1984, <https://atarimagazines.com/v3n7/SimulationAdventures.php>.
* **Mail Pilot mode:** five mail bags to airports chosen from 21. C:
  <https://en.wikipedia.org/wiki/Solo_Flight_(video_game)>.
  The game ends with a map of the route. C:
  <https://atarimagazines.com/compute/issue58/review_solo_flight.html>.
* **Instruments:** mostly digital, with dual VOR and ILS. C: same review.
* **Language:** Meier's own compiled game language, driven from BASIC. C:
  <https://www.atarimagazines.com/rom/issue3/interview.php>.

  This is the closest ancestor of our recommended concept's *theme*. Its
  mechanics are not ours (§5.1 says what differs).

**Rescue on Fractalus!** (Lucasfilm Games, Atari 8-bit 1984-85).

* **Terrain:** Loren Carpenter's fractal terrain demo ran "at about 8-10
  frames per second". C: Retro Gamer making-of,
  <https://www.electriceggplant.com/media/RG44_RescueOnFractalus.pdf>.
* **Speed:** loops unrolled into inline code, with the critical routines
  profiled for frame rate. C: <https://dadgum.com/halcyon/BOOK/FOX.HTM>.
* **Tuning:** the flight dynamics were tuned on an Evans & Sutherland
  system before the Atari graphics existed. C:
  <http://www.langston.com/Papers/vidgam.pdf>.

**Elite** (BBC Micro 1984), documented in depth by Mark Moxon.

* **Line drawing:** an XOR line routine that skips each line's first pixel,
  so shared corners survive; drawn lines are kept to be redrawn as the
  erase. C: <https://elite.bbcelite.com/deep_dives/elites_line-drawing_algorithm.html>,
  <https://elite.bbcelite.com/deep_dives/drawing_ships.html>.
* **Visibility distances** per vertex, edge and face, and a dot when far.
  C: same pages.
* **Scheduling:** a main-loop counter spreads work. Speed, pitch, roll,
  scanner and compass update every pass, the other dials every 4th, and
  enemy tactics run for 1-2 ships a pass. C:
  <https://elite.bbcelite.com/deep_dives/scheduling_tasks_with_the_main_loop_counter.html>.
  This is the Kit's `fr_` scheduler, 40 years earlier.
* **Scanner:** a 3D "dot on a stick" in an ellipse, "not true perspective".
  C: <https://elite.bbcelite.com/deep_dives/the_3d_scanner.html>.
* **Measured speed:** planets at "about 5 to 10 fps". C:
  <https://repository.essex.ac.uk/43577/1/CoG_EliteCraterMeridianPlanets-1.pdf>.

**Mercenary** (Paul Woakes, Novagen, Atari 8-bit 1985). A making-of written
for Edge says:

* no hidden-line removal, which was "significantly faster";
* "keeping the game running at a high frame rate was vital";
* buildings spaced so only one group is in view at a time.

C: <https://sockmonsters.com/TheMakingOfMercenary.html>.

**F-15 Strike Eagle, Gunship** (MicroProse 1984-86).

* MicroProse knew it could not truly simulate an F-15 on a 64K machine and
  aimed for "a feeling of really 'being there'" at "a decent clip". C:
  <https://www.filfre.net/?p=1755>.
* A reviewer praised F-15's "smooth scrolling and rolling action". C:
  <https://www.atarimagazines.com/creative/v11n8/68_F15_Strike_Eagle.php>.
* No method or frame rate was found for either game.

**Chuck Yeager's Advanced Flight Trainer** (Ned Lerner, EA 1987).

* **Flight model:** designed by an aerodynamic engineer Lerner hired. C:
  <https://www.filfre.net/2019/01/life-off-the-grid-part-1-making-ultima-underworld/>.
* **The Z80 versions** (Stefan Walker): the Amstrad "runs about two frames
  faster than the relatively-quick C64 game" and the Spectrum is "a touch
  faster still"; the Spectrum's code came from the Amstrad's except the
  graphics. C: CRASH 64, <https://crashonline.org.uk/64/yeager.htm>.
* **M:** we measured 1.7-1.9 pictures a second on the 128K (§2.2), so in
  1989 "relatively quick" meant about two frames a second.

**Revs** (BBC, Crammond 1984). Driving, but its view method matters here:

* the frame is built in a buffer that holds only colour *edges*, where a
  zero byte means "the colour on the left continues";
* the unrolled copy to the screen also clears the buffer.

So solid areas cost nothing to fill. C:
<https://revs.bbcelite.com/deep_dives/drawing_the_track_view.html>.

### 1.3 What the survey teaches

1. **Single-digit frame rates were normal and accepted** (C: FS1, FS2,
   Elite, Fractalus; M: §2.2). Lag between the controls and the picture
   was what players hated (C: FS2 on the C64). 25 fps is luxury; 12.5 fps
   is already better than every classic we measured.
2. **Erase by redrawing or by tracked rows, never by clearing everything**
   (C: Elite, Aviator, Revs). The Kit already has REDRAW and per-row
   shadows (*Gauges*); K7 extends this to the filled view (`sd_`, §4.3).
3. **Cheap cues carry the feeling:**
   * runway centre dashes (C: Aviator);
   * the shadow below 600 ft and the aircraft's apparent size (C: Solo
     Flight);
   * a repeating terrain mesh (C: Fractalus);
   * ground dots (M: Ferrite Flight);
   * a perspective ground grid (C: ATF and F-16 Combat Pilot, §1.1);
   * a shadow that climbs walls (C: TLL);
   * colour by attributes for the whole view: blue over sea, green over
     land (C: Project Stealth Fighter).
4. **Budget the loop and spread the work** (C: Elite's loop counter,
   Aviator's time cap). This is the `fr_` scheduler (PLAN §4.3) and K2.5's
   per-object rates.
5. **Cull hard and keep scenes sparse** (C: Elite's dots, Mercenary's
   spacing). The world format should *design* sparseness in (§4.4).
6. **Honest physics, tuned for play, off the target machine** (C: Artwick,
   Lerner, Lucasfilm). K7 gets an f64 reference model in Rust beside the
   fixed-point one (§4.5).
7. **Take multiplies and divides out of the per-frame loop** (C: ATF's
   "co-ordinate referencing system"). Step along regular structures
   (grids, bands, runway edges) instead of transforming every point
   (§4.3's dots and bands).
8. **Restrict the camera where the game allows it** (C: ATF's level
   horizon, Combat Lynx's four views, TLL's 45° bearings, Harrier's
   pre-scaled sprites). The module offers a level-horizon chase camera as
   an option (`fl_camera`), but does not depend on it.
9. **Draw off-screen with a margin** (C: ATF's dummy screen, larger than
   the view, so objects vanish neatly at the edges). This is a guard band:
   it saves clipping work for small objects near the edges, where the
   `w3_` clipper's cost is per edge (§4.3).
10. **Keep the view monochrome, and spend colour on large areas** (C:
    Mercenary's rewrite "to get round the Spectrum attribute problems";
    Elite, Carrier Command, Chuck Yeager's AFT, Project Stealth Fighter;
    I: Fighter Pilot's attribute horizon).
11. **On the 128K, the classics bought content, not speed** (C: Elite,
    Starglider, Fighter Bomber, Chuck Yeager's AFT; M: ATF 11.5 vs 11.8). Ferrite Flight's 25 fps with
    the second screen has no precedent among the games we measured.

## 2. Measurements

### 2.1 Method

Every game was loaded read-only from the user's archive
(`/root/Downloads/Games/Games/...`) into Ferrite's `zx` crate (the same
cycle-exact machine the studio runs). A small meter,
`/tmp/claude-0/s/644348934172/scratchpad/flight/meter/src/main.rs` (adapted
from tonight's Elite meter), presses scripted keys to reach flight and takes
PNG screenshots. Then, over a window of 400-1,000 frames, it measures three
independent signals:

1. **The main loop.** The Ferrite profiler (`PerfConfig { profile: true }`)
   counts executions per address. Straight-line code in the main loop runs
   exactly once per update, so the execution count shared by the most
   addresses (hundreds to thousands of them) is the number of updates.
   The arrivals of the cluster's first address give the frames between
   updates.
2. **Screen flips** (128K games): `PerfKind::Flip` events. Each frame with a
   flip is one new picture.
3. **RAM counters** that step by exactly ±1 (the Elite method in
   docs/studio/PERF.md), and the frames in which the view's rows changed.
   These are a cross-check.

Two games left their main loop inside the window (ATF crashes after
about 10 s; ACE ends a take-off with the wheels down at speed). For those,
the rate comes from the gaps between arrivals while flying: ATF every 4.25
frames on average (11.8 a second), ACE every 7 (7.1 a second).

The signals agreed wherever more than one applied. The scenes are those we
could reach with scripted keys; the rate depends on the scene (an empty sky
is cheaper than a runway), so each is described. "Updates/s" means new
pictures a second.

### 2.2 Classic games

| Game (archive file) | Model | Scene | Updates/s | Frames between updates | Notes |
|---|---|---|---:|---|---|
| Flight Simulation, Psion for Sinclair 1982-83 (`(Sinclair Research).z80`) | 48K | final approach, runway far ahead | 4.6 | 10-11 | 904 addresses in the loop cluster, all machine code from $802C |
| Fighter Pilot, Digital Integration 1983 (`.z80`) | 48K | landing practice, descending | 4.2 | 12 | 2,484 addresses; a RAM counter at $91C4 in lockstep |
| Tomahawk, DI 1985 (`[a][aka Thunderbird].z80`) | 48K | on the pad, hills and trees in view | 4.0 | 12 (some 14) | 3,031 addresses in the cluster |
| Strike Force Harrier, Mirrorsoft 1986 (`(48K-128K).z80`) | 48K | combat, on the pad | 7.5 | 6-7 | 1,047 addresses; two RAM counters in lockstep |
| ACE, Cascade 1986 (`[a2].z80`) | 48K | take-off roll | 7.1 | 7 | paced by HALT: 35 % of the CPU idle |
| Starstrike II, Realtime 1986 (`.z80`) | 48K | attract mode: one filled, dithered ship turning, stars | 6.3 | 7-11, mostly 8 | filled 3D, for comparison; a RAM counter in lockstep |
| ATF, DI 1988 (`(48K-128K)[a2].z80`) | 48K | low flight over the terrain, chase view | 11.8 | 3-6, mostly 4 | |
| ATF (`(128K).z80`) | 128K | the same | 11.5 | 4-5 | single screen; the 128K version is no faster |
| F-16 Combat Pilot, DI 1991 (`(128K)[cr].tap`) | 128K | quick start: take-off and climb | 3.1 | 16 | 2,243 addresses; a RAM counter in lockstep; on the runway too: 3.1 |
| Chuck Yeager's AFT, EA 1989 (`(128K).z80`) | 128K | intro flight: take-off roll, climb, bank | 1.7-1.9 | 19-34 | double buffered (counted by flips and RAM counters); inner loop 3.3-3.8 a second |
| Elite, Firebird 1985 (measured earlier tonight) | 48K | rear view | 5.9 | | docs/studio/PERF.md |

Screenshots of these runs are in
`/tmp/claude-0/s/644348934172/scratchpad/flight/shots/` (scratch, outside
the repository: they show the games' graphics, which must not be copied in).
The files are:

* `psion-flight-simulation.png`, `fighter-pilot.png`, `tomahawk.png`;
* `ace.png` (the measured take-off roll) and `ace-cockpit-before-roll.png`;
* `strike-force-harrier.png`, `starstrike-2.png`, `atf-48k.png`,
  `atf-128k.png`, `f16-combat-pilot.png`, `chuck-yeager-aft.png`;
* Ferrite Flight: `ferrite-flight-takeoff-roll.png`,
  `ferrite-flight-climb.png`, `ferrite-flight-banked-turn.png`,
  `ferrite-flight-approach.png`.

The ATF, F-16, Harrier, Starstrike II, Chuck Yeager and before-roll ACE
files are montages of three or four frames from the runs.

**What the screens show** (I: our screenshots):

* **Fighter Pilot and Tomahawk:** a sky/ground split done with
  *attributes*, on character-row boundaries. Tomahawk draws a line skyline
  of hills and trees over its ground.
* **Psion:** a two-colour pixel horizon over a panel of analogue dials, an
  ILS cross and bar gauges.
* **ATF:** a third-person chase view. A perspective ground of line-drawn
  field boundaries and hills, the aircraft as a sprite with a dithered
  shadow below it, and a HUD of tapes.
* **F-16 Combat Pilot:** a narrow out-of-the-window view with a HUD, inside
  a large cockpit (radar, map, digital readouts).
* **Chuck Yeager's AFT:** a monochrome filled view (white ground, dithered
  buildings) over a full analogue panel.
* **Strike Force Harrier:** a coloured cockpit frame round a horizon with
  small wireframe ground objects.

### 2.3 Ferrite Flight: the cost benchmark

Ferrite Flight's `build/flight-sim.tap` was loaded on the emulated 128K and
flown through its own menu. Its routines were timed by entry address from
`build/flight-sim.fdbg`, through `PerfConfig::routines`: T-states with
contention, as the machine ran them. It runs at **25.0 updates a second**
in the air and **20.1 on the runway roll**.

| Routine (per update) | Cruise, dots on | Banked turn | Runway roll | Approach, airfield in view (2 runs) |
|---|---:|---:|---:|---:|
| `flight_update` (flight model) | 24.5 kT | 25.4 kT | 16.9 kT | 24.5 kT |
| `set_camera` + `camera_basis` | 2.2 + 6.3 kT (both constant in every scene) | | | |
| `horizon_prep` | 10.4 kT | 14.4 kT | 10.4 kT | 10.5 kT |
| `fill_view` (256 x 128 horizon fill) | 39.6-43.2 kT | 45.7-48.0 kT | 40.5-44.1 kT | 40.2-43.8 kT |
| `world_prep` (fields) | 0.3-10.7 kT | 0.3-11.9 kT | **54.2-55.8 kT** | 27.9-30.1 kT |
| `draw_world` (runway spans) | 0.08 kT | 0.08 kT | **16.9-17.9 kT** | 1.2-2.8 kT |
| `draw_dots` (16 ground dots) | up to 27.5 kT, average 17.0 | off | off | off |
| `draw_marker` | 2.2 kT | 2.2 kT | 2.2 kT | 2.1 kT |
| `panel_update` (4 dials, digits, lights) | 6.5-45.0 kT, average 15.5 | 6.5-46.0, average 18.4 | 6.5-36.5, average 15.9 | 6.5-49.8, average 14.4 |
| ISR (`kit_isr` with AY sound) | 2.2 kT a frame | | | |
| `render_flight` in total | 57-119 kT | 57-96 kT | 121-152 kT | 79-125 kT |
| idle (`frame_cap` spins) | 11.0 kT average | 16.3 kT | 0.2 kT | 1.0-1.8 kT |
| updates a second | 25.0 | 25.0 | 20.1 | 25.0 |

Notes:

* The panel now has four analogue dials (speed, altitude, heading,
  vertical speed). Its DESIGN.md says the dials were dropped; panel.asm
  was changed afterwards.
* The adaptive detail switches the dots off in turns and with a runway in
  view, as its DESIGN.md says.
* The flight model costs about twice the 13 kT that DESIGN.md gives.
* Measured flips: exactly one per update, in the interrupt. (The `zx`
  crate's `flip_count()` reports more than that; per-frame Flip events are
  the reliable count.)
* Also measured: `read_controls` 1.1 kT, `adapt_detail` 0.2 kT.

**The benchmark the new module must match or beat** (PLAN §8: "at least
match Ferrite Flight's measured costs"):

| Element | Ferrite Flight | K7 target | Risk |
|---|---:|---:|---|
| Camera (`set_camera` + `camera_basis` / `fl_camera`) | 8.5 kT | ≤ 6 kT | low (`w3_matrix` is 4.8 kT today) |
| Horizon set-up + fill, 256 x 128, every row: level / banked | 50-55 / 60-62 kT | ≤ 42 / ≤ 46 kT | medium |
| Horizon fill, cruise average with unchanged rows skipped | (always full) | ≤ 15 kT | **high (S1)** |
| A runway close up (prepare + draw) | 72 kT | ≤ 30 kT | **high (S2)** |
| A distant field | 29-33 kT | ≤ 6 kT | medium |
| A field out of view | 0.35-12 kT | ≤ 1 kT | low |
| 16 ground dots | 27.5 kT | ≤ 10 kT | medium (S8) |
| Flight model and controls per update (25 fps) | 25.6-26.5 kT | ≤ 9 kT (one 1/25 s step + `fl_controls`) | **high (S3)** |
| Panel per update, average / worst | 15.5 / 50 kT | ≤ 8 / ≤ 20 kT | medium (S5) |
| Whole update on the runway roll | 121-152 kT (20 fps) | ≤ 135 kT (25 fps) | follows from the above |

## 3. What makes a flight simulator feel right on small hardware

Design reasoning, from the survey and from Ferrite Flight's play-test log.
Statements about classics carry their §1 marks; the rest is our proposal.

### 3.1 Speed and height

The eye reads speed as how fast the texture under it moves, and height as
how coarse that texture looks and how fast it moves. Both depend on
speed / height. What each cue costs, and what it tells the player:

| Cue | Tells | Cost (estimate) | Notes |
|---|---|---|---|
| **Ground bands**: dither stripes parallel to the horizon at fixed ground distances, sliding towards the viewer | forward speed; height (spacing) | almost free: part of the horizon fill (§4.3) | the pseudo-3D racer's road-stripe idea applied to the whole ground. Gives no sideways cue. |
| **Ground dots** on a world grid, spacing chosen by height (Ferrite Flight: 128-2048 m) | speed, drift, turn, height | ≤ 600 T a dot (S8) | the only cue that shows sideways drift. Erase by redraw. |
| **Shadow** under the aircraft | height (size and offset), touchdown point | 1-3 kT (a dithered ellipse) | C: Solo Flight below 600 ft. Visible in the chase view, in turns, and in low passes over water. |
| **Near objects**: trees, posts, windsock, lighthouse | speed (parallax), scale | 3-15 kT each (wire or flat-shaded) | the strongest cue near the ground; spread sparsely. |
| **Far objects and skyline** | heading, position | cached at low rates | islands and hills on the horizon. |
| **Clouds**: flat dithered discs at their height | height in cruise; speed when passing; inside: the view dithers white | 1-4 kT each | also the glider's thermal markers (§5.2). |
| **Haze**: lighter ground dither towards the horizon | distance | free: band patterns | |
| **Sound**: wind ∝ V², engine pitch ∝ RPM | speed, power | ISR, already costed | |
| **Buffet**: the view shaken ±1 px near the stall | stall warning | free: the fill's origin | |

**The flare matters most.** In the last 30 m before touchdown the ground
cues move fastest, and that is where the player judges the landing.
Ferrite Flight drops to 20 fps exactly there (runway close up, §2.3). K7's
detail rule is the reverse: as the ground comes close, drop far detail
first and keep near detail at full rate (§4.7).

### 3.2 Instruments and controls

**Readable instruments**

* Analogue needles for quantities read by angle and trend (speed, altitude,
  vertical speed). Tapes or digits for exact values (heading, altitude on
  the HUD).
* Fixed positions; few colours; warnings as attribute changes. FLASH costs
  nothing and attributes cost one byte.
* **Digits must not change too often:** above about 6 Hz they become
  unreadable flicker. Updating them at 4-6 Hz is cheaper *and* better.
  Needles look smooth at about 12 Hz.
* Faces are drawn once. Needles are XORed off and on, only when they move,
  staggered by the scheduler. C: Elite updates the other dials every 4th
  pass; the Kit's *Gauges* already does this.

**Controls on keys and joystick.** Keys are on/off, so the stick must
command an *attitude*, not a surface deflection. Ferrite Flight's
play-test log shows why:

* a spring-centred elevator was unflyable on keys: "stalled within half a
  second";
* a pitch attitude that stays where it is put worked.

K7's `fl_controls` makes this the default:

* **Pitch and bank:** held keys move the target pitch and bank at a set
  rate. The aircraft holds the target when the key is released, and bank
  settles level within ±5°.
* **Rate:** the rate grows the longer a key is held, so taps give fine
  corrections.
* **Coordination:** automatic rudder in turns (yaw rate g·tan φ / V).
* **Throttle and flaps:** in steps.
* **Joystick:** the same mapping on the same bits (Kit 1 `read_input`).
* **Expert mode:** a direct rate mode, for aerobatics (§5.3).

**Latency** is worse than a low frame rate (C: FS2). Inputs are read once
per physics step and shown at the next flip: 40-80 ms at 25 fps.

### 3.3 A flight model that is honest but cheap

A point mass flying along its path. Ferrite Flight's structure works, and
was confirmed in play. It has:

* airspeed V;
* path angle γ, heading ψ, bank φ, pitch θ;
* angle of attack α = θ − γ;
* lift and drag from a lift curve and a drag polar;
* thrust from throttle and speed.

What it must get right, and what may be faked:

| Behaviour | Model | Why the player cares |
|---|---|---|
| **Stall** | the lift curve breaks above α_stall; the nose drops by itself; buffet and a horn before it | the main danger; must be predictable |
| **Energy** | dV/dt = g (T/W − D/W − sin γ): diving gains speed, climbing loses it | gliding, aerobatics, the approach |
| **Turns** | load factor n = L/W; turn rate = g·n·sin φ / (V cos γ); induced drag ∝ CL² bleeds speed in steep turns | steep turns cost height or speed |
| **Glide** | thrust 0: the best glide ratio comes from the polar | engine failure, the glider |
| **Landing** | on the ground: rolling friction, brakes, rotation speed. At touchdown, judge sink rate, bank, pitch, drift and the point on the runway; bounce above a limit | the score |
| **Wind** | the air mass moves: wind, gusts, thermals and ridge lift added to the ground track and vertical speed | crosswind landings, gliding |
| Faked or left out | spins, sideslip dynamics, propeller torque, asymmetric thrust, compressibility | not worth the cycles on keys |

A fixed step of 1/25 s keeps the model deterministic whatever the frame
rate. Replays, ghosts and the C/BASIC parity test (§6) all need that.
Every constant comes from an aircraft record (§4.5), so the same code flies
a bush plane, a glider or an aerobatic biplane.

### 3.4 Frame rate, and an update rate for each element

The classics show 4-8 fps is playable for cruising and 12 fps feels quick
(§2.2). Landing and low flying want more, because the ground cues move
fastest there. Proposed rates (128K target 25 fps; 48K 12.5 fps):

| Element | Rate | Mechanism |
|---|---|---|
| Physics, inputs | 25 Hz fixed steps (2 a 12.5 fps update) | `fl_run` |
| Horizon, bands, near objects, HUD ladder | every update | main loop |
| Far objects (1-8 km) | every 2nd-8th update, cached lines shifted (K2.5) and turned by the camera's roll (K2.6) | `w3_period` |
| Skyline (beyond 8 km) | when the heading or roll moved a pixel | `sd_` panorama |
| Primary needles (speed, altitude) | 12.5 Hz, staggered | `fr_` tasks |
| Other dials | 6 Hz | `fr_` tasks |
| Digits | 4-6 Hz | `fr_` tasks |
| Navigation (bearing, distance), map symbol | 2 Hz | `fr_` tasks |
| Sector loading (128K banks) | idle time | `fr_spare`; an idle-chunk queue (noted in K1) |
| Sound: engine, wind, stall horn, variometer | 50 Hz | ISR |

**Detail ladder** (from `fr_spare`, Ferrite Flight's `adapt_detail`
generalised). When time runs short, degrade in this order:

1. longer periods for far objects;
2. fewer dots;
3. fewer bands;
4. far objects become dots;
5. slower dials.

Never degraded: the horizon, near objects, the HUD and physics.

## 4. The module

### 4.1 Overview and what is reused

```
            maths.asm (mx_)   pixel.asm (gx_)   frame.asm + sched.asm (fr_)   bank.asm (bk_)
                  \                |                    |                        |
                   +----------- wire.asm (w3_): matrices, camera, objects, caches
                                   |
   solid.asm (sd_) --- world.asm (wd_) --- flight.asm (fl_) --- panel.asm (pn_)
   fill, polygons,     sectors, objects,   model, controls,     instruments, HUD,
   dots, draw list     airfields, lift     camera, judgement    map
```

Reused as is:

* **maths:** QSQ multiplies, sines, `mx_atan2_16` for bearings, `mx_dist16`,
  `mx_recip`.
* **pixel:** `gx_line`/`gx_line_clip` for needles, the HUD and wire
  objects; `gx_disc` for clouds; `gx_clear_view` and `gx_copy_view` for the
  48K shadow buffer.
* **frame:** `fr_update` (elapsed frames), the flip in the ISR, `fr_spare`,
  and the scheduler with `fr_dirty` for every instrument.
* **wire:** `w3_matrix`/`w3_turn` for the camera's axes, and `w3_draw` for
  objects, with K2.5's caches and periods for far ones.
* **bank:** `bk_unzx0` to load sectors.

New in `wire.asm`: a fill output (`W3_FILL`). For convex objects back-face
culling already removes hidden faces, so each visible face's projected
polygon can go to `sd_poly`. Its pattern is chosen from the face normal and
a fixed light: flat shading in 3-4 dither levels. Between objects the
order is painter's, by distance.

Every routine follows the Kit rules (PLAN §3): `;@` contracts with costs,
zx-unit tests with `max_cost`, a Rust reference model (bit-exact for
drawing, as `zx_gfx::wire` is), page-aligned tables in uncontended RAM,
EQU switches, and `kit_` bindings for C and BASIC.

### 4.2 Units and coordinates

| Quantity | Format | Range / step |
|---|---|---|
| World x, y (east, north) | u16.8 metres (3 bytes) | 65.5 km, 4 mm |
| Altitude h | u16.8 metres | 0-65 km |
| Airspeed V | u8.8 m/s | 0-255 m/s (495 kt) |
| Angles ψ, γ, φ, θ | ang16 (65,536 a turn) | the Kit's direction: +x towards +y |
| Load factor, CL | s4.12 | |
| Vertical speeds | s7.8 m/s | |
| Camera space for `w3_` | i16 metres relative to the eye | ±16,383 m: beyond, only the skyline |

A sector is 4,096 m square, and a world up to 16 x 16 sectors (65.5 km).
Objects store positions within their sector in 16 m steps (u8 x, u8 y), so
a sector's object list stays small. The camera-relative subtraction is one
24-bit subtract per axis, kept to 16 bits after culling by sector.

### 4.3 `sd_`: the solid view (solid.asm)

**The view.** Up to 256 x 128 pixels (rows 0-15), the panel below. One
attribute for the view: set pixels are ink (ground, objects), clear ones
paper (sky). Everything else is dither patterns, as in Chuck Yeager's AFT
(I: our screenshots) and Ferrite Flight. Ferrite Flight's runway in sky
colour shows what colour costs; a game may still colour the panel and the
HUD freely.

**Horizon with bands.** For a flat ground, a line of constant distance on
the ground projects to a line *parallel to the horizon*. So bands of
ground pattern are the horizon fill with more split lines per row. Each row
is written once, as runs of pattern words by PUSH plus one mask byte at
each split. This generalises the method of Ferrite Flight and *Gauges*.

Per screen, the Kit keeps each row's splits and patterns. **A row whose
splits did not move and that no object touched last time on that screen
is skipped.** Objects mark their rows (`sd_mark`, done by `sd_poly` and
`w3_draw` themselves).

In steady flight, only the rows where band edges cross get redrawn. Inverted
flight swaps the sky and ground patterns.

```
;@ struct sd_hz
;@ field roll:u8 +0          ; the horizon's angle (256 a turn)
;@ field cy:i16 +1           ; signed distance of the horizon from the view centre, 8.8 px
;@ field flags:u8 +3         ; 1 inverted (sky below), 2 redraw every row
;@ field sky:u8 +4           ; pattern numbers (sd_patterns)
;@ field ground:u8 +5
;@ field nbands:u8 +6        ; 0-6
;@ field bands:u8[12] +7     ; per band: distance below the horizon (px, perpendicular), pattern

;@ sd_init()                                   ; tables, the unrolled row writer
;@   cost ~50000 (once)
;@ sd_view(HL=box:ptr)                         ; x0 column, y0, columns, rows (sets gx_view too)
;@ sd_patterns(HL=pats:ptr)                    ; up to 16 patterns x 8 rows
;@ sd_horizon(HL=hz:ptr<sd_hz>)
;@   cost ~2500 + ~200 a row skipped + ~300-330 a row written (~44000 all 128 rows, banked)   RISK S1
;@ sd_mark(A=y0:u8, E=y1:u8)                   ; rows to redraw on this screen next time
```

**Polygons.**

```
;@ struct sd_poly
;@ field n:u8 +0             ; 3-8 vertices
;@ field pattern:u8 +1
;@ field xy:i16[16] +2       ; screen x, y pairs, any 16-bit values (clipped)

;@ sd_poly(HL=poly:ptr<sd_poly>) -> NZ=drawn:bool
;@   cost ~1200 + ~150 a row + ~11 a byte (+~1500 an edge clipped)              RISK S2
;@ sd_ground(IX=g:ptr<sd_gpoly>, HL=cam:ptr<w3_inst>) -> NZ=drawn:bool
;@   cost ~1500 + ~900 a vertex + sd_poly
```

`sd_gpoly` is a flat polygon on the ground: runways, islands, fields,
beaches, the flare path's rectangle. Its vertices are relative to its
anchor (i8 x 16 m, or i16 m for runways). It is clipped against the near
plane in 3D before projection, as `w3_draw` does.

Runways get two cheap extras drawn as `w3_` lines: centre dashes and
threshold bars. Ferrite Flight's 72 kT runway close up is the case to beat:
there, half the cost was re-filling rows the horizon fill had just drawn.
With the draw list, the ground polygons come before objects, and their rows
are marked so that the next frame redraws them.

**Dots, discs, the draw list.**

```
;@ sd_dots(HL=grid:ptr<sd_grid>)               ; ground grid dots (speed cue), ink, redraw-erased
;@   cost ~1500 + ~600 a dot                                                     RISK S8
;@ sd_disc(HL=centre:u16, A=r:u8, E=pattern:u8, C=squash:u8)   ; clouds, the shadow, sun/moon
;@   cost ~300 + ~250 a row + ~11 a byte
;@ sd_list_reset()
;@ sd_list_add(HL=item:ptr, DE=depth:u16, A=kind:u8) -> NC=added:bool
;@   cost ~150
;@ sd_list_draw()                               ; far to near: ground polys, discs, w3_ objects, billboards
;@   cost ~200 + ~120 an item + the items (insertion sort, at most 24 items)
```

Dots step along the grid's lines in camera space. Points on a ground line
are p0 + k·d, so each dot costs two adds per axis and one division
(`w3_project`'s 7-step divide, about 400 T), not a full transform.
`W3_STARS` costs 1.43 kT a star today, which is the figure to beat.

**On the 48K.** The view is drawn into the 4 KB shadow buffer and copied
(`gx_copy_view`, 67 kT). This is *Vector*'s SHADOW path, and it caps the 48K
at 12.5 fps. Spike S4 tests the alternative:

* Build each row's spans first (horizon, bands, ground polygons and the
  objects' filled faces) without touching the screen.
* Then write the rows top to bottom, **behind the beam**: start just after
  the beam has passed the view's top row.
* A written row costs about 330 T and the beam takes 224 T a line, so the
  writer never overtakes the beam. The 128 rows take about 42 kT and end
  long before the beam returns at the next frame (69.9 kT later).
* So every row changes between two passes of the beam, and no frame shows
  a torn view. Writing *ahead* of the beam does not work for a full view:
  even started at the interrupt, the beam catches up near row 132.
* This needs no buffer and no copy.

The hard part is lines: wire objects, needles over the view, and the HUD.
They must also be drawn behind the beam, in row order, after the rows they
cross are written. That is why S4 is a spike.

It is Revs' "edges only" idea in Spectrum form. If it works, the 48K could
reach 16.7-25 fps.

### 4.4 `wd_`: the world (world.asm)

**Format** (made by `make_world` from text, §7; packed with ZX0 into
banks on the 128K):

```
world header   sectors_w, sectors_h (1-16), sea/ground patterns, panorama ptr,
               sector table: per sector (bank, address, packed length)
sector (~100-400 B unpacked)
  flags        terrain class, has-heights, has-lift
  heights      optional 8 x 8 u8 samples (8 m steps): terrain height, ridge lift
  gpolys       n x (pattern, kind, nverts, anchor x/y u8, verts i8 x/y x 16 m)
                 kinds: land, field, beach (tidal), water, runway surface
  airfields    n x (threshold x/y u16 m in world, heading ang16, length/8 u8,
                    width u8, elevation u8, surface u8, lights u8, id u8)
  objects      n x (model u8, x u8, y u8, z u8 x 4 m, heading u8, flags u8)   6 B each
  zones        n x (kind u8, x u8, y u8, radius u8, value u8): thermals, beacons,
                    mail drops, triggers
panorama       64 bearings x (top u8, pattern u8): hills and islands beyond 8-16 km
```

**Routines**

```
;@ struct wd_world ...                         ; header above
;@ wd_init(HL=world:ptr<wd_world>)
;@ wd_update(IX=state:ptr<fl_state>) -> NZ=moved:bool  ; 3 x 3 live sectors; queues loads
;@   cost ~300 (same sector) .. ~2000 (crossing: queues up to 3 loads)
;@ wd_load()                                   ; one queued sector: bk_unzx0 into its live slot
;@   cost ~600 + ~25 a byte (a 300 B sector ~8000)    ; run from idle time or a task
;@ wd_collect(HL=cam:ptr<w3_inst>) -> A=count:u8   ; cull, LOD, sd_list_add
;@   cost ~500 + ~120 an item culled + ~400 an item kept
;@ wd_height(HL=x:u16, DE=y:u16) -> A=h:u8       ; bilinear from the samples (8 m)
;@   cost ~350
;@ wd_lift(IX=state) -> A=lift:i8                ; thermals + ridge + sink, 0.1 m/s
;@   cost ~300 + ~250 a zone within 2 km
;@ wd_nearest(IX=state, A=kind:u8) -> HL=item:ptr, DE=dist:u16, A=bearing:u8
;@   cost ~1500 + ~250 an item of the kind
;@ wd_runway(IX=state, HL=rwy:ptr) -> BC=along:i16, DE=across:i16, A=height:u8
;@   cost ~1500        ; the aircraft in the runway's frame: judging, ILS/PAPI, guidance
;@ wd_skyline(A=heading:u8, E=roll:u8)          ; panorama silhouette as spans on the horizon
;@   cost ~3000-6000 (when it moved)
```

**LOD by distance**, per object:

* full model (wire or `W3_FILL`) near;
* with a period 2-8 in the middle distance (K2.5);
* a dot beyond its range (C: Elite);
* culled beyond the sector ring.

Ground polygons get coarser outlines far away: the tool writes two outlines
per island.

**Sparseness by design** (C: Mercenary): the world tool warns when more
than N objects can be in view from any point. The game's budget per update
becomes a design-time check, not a play-time surprise.

### 4.5 `fl_`: the flight model (flight.asm)

**Kinds of craft** (one code path per kind, shared integration):

| Kind | State used | Notes |
|---|---|---|
| Fixed-wing | V, γ, ψ, φ, θ, throttle, flaps, gear, brakes | §3.3 |
| Glider | fixed-wing with no thrust; air brakes; total-energy variometer | `wd_lift` adds the air's vertical speed |
| Rotorcraft | body velocities u, v, w; θ and φ from the cyclic (attitude hold); collective → thrust along body up, plus translational lift and ground effect; pedals → yaw rate | hover assistance: a velocity hold on keys (§5.5) |
| Surface (car, boat) | speed along the heading, steering → yaw rate ∝ V, height from `wd_height` or the sea, wave bob for boats | reuses the world, camera, panel |
| Space | thrust along the nose, `w3_turn` attitude, no lift or gravity | free with the above (*Vector*'s flight) |

**Records**

```
;@ struct fl_craft               ; constants: generated by the aircraft tuner (§7)
;@ field kind:u8                 ; 0 fixed-wing, 1 glider, 2 rotor, 3 surface, 4 space
;@ field kl:u16                  ; ½ρS/(m g): lift per unit CL·V², s0.16
;@ field cl:ptr                  ; CL(α) table: 32 x s4.12, α -8..+23.5 deg in 1 deg steps
;@ field cd0:u16, k:u16          ; drag polar CD0 + k·CL²
;@ field a_stall:u8, a_max:u8
;@ field thrust:ptr              ; T/W by throttle (8) x speed (8), u0.8
;@ field flaps:ptr               ; per notch: dCL, dCD, max speed
;@ field gear_cd:u16, v_rot:u8, mu_roll:u8, mu_brake:u8
;@ field p_rate:u8, r_rate:u8    ; pitch and roll rates of the controls
;@ field land:ptr                ; judgement limits: sink, bank, pitch, drift, gear height

;@ struct fl_state               ; ~56 bytes; the game reads and writes fields
;@ field x:u24, y:u24, h:u24     ; u16.8 m
;@ field v:u16                   ; u8.8 m/s
;@ field gam:u16, psi:u16, phi:u16, the:u16   ; ang16
;@ field alpha:i8, n:i16, vs:i16, agl:u16, lift:i8
;@ field thr:u8, flaps:u8, gear:u8, brakes:u8, stick_p:i8, stick_r:i8, pedal:i8, coll:u8
;@ field flags:u8                ; on ground, stalled, overspeed, crashed, landed, in cloud
;@ field steps:u16, frac:u8      ; physics steps done; frames carried
;@ field craft:ptr<fl_craft>
```

**Routines**

```
;@ fl_init(IX=state:ptr<fl_state>, HL=craft:ptr<fl_craft>)
;@ fl_controls(IX=state, A=now:u8, E=new:u8)    ; Kit input bits -> control targets (§3.2)
;@   cost ~600-1200
;@ fl_run(IX=state, A=elapsed:u8) -> A=events:u8 ; elapsed frames -> 25 Hz steps (frames / 2, rest kept)
;@   cost ~200 + fl_step x steps
;@ fl_step(IX=state) -> A=events:u8             ; one 1/25 s step; events: touchdown, stall, crash...
;@   cost ~4000-8000 (fixed-wing, glider), ~5000-9000 (rotor), ~2500 (surface)   RISK S3
;@ fl_camera(IX=state, HL=cam:ptr<w3_inst>, DE=hz:ptr<sd_hz>)
;@   cost ~3000-6000          ; eye offset (cockpit or chase), axes, horizon line, band offsets from h
;@ fl_judge(IX=state, HL=rwy:ptr) -> A=score:u8, E=reason:u8
;@   cost ~2500
;@ fl_energy(IX=state) -> HL=te_rate:i16          ; total-energy climb rate (variometer)
;@   cost ~600
;@ fl_shadow(IX=state, HL=cam:ptr<w3_inst>) -> NZ=visible:bool, HL=centre:u16, A=r:u8
;@   cost ~1500
```

**The step** (fixed-wing; per 1/25 s, about 13 products of 8 or 16 bits,
3 sine lookups and one reciprocal):

1. q = V²; α from θ − γ (rate-limited towards the target); CL from the table
   (+ flaps); stalled if α > α_stall (the nose drops).
2. n = kl·q·CL; D/W = kl·q·(CD0 + k·CL² + flaps + gear); T/W from the table.
3. V += g·dt·(T/W − D/W − sin γ).
4. γ += (g·dt / V)·(n·cos φ − cos γ); ψ += (g·dt / V)·n·sin φ / cos γ.
5. Position: V·dt split by cos γ, sin ψ, cos ψ, sin γ; plus wind; h += air
   lift.
6. Ground: agl = h − `wd_height` − gear height. On contact: friction and
   brakes, γ = 0, and the touchdown judgement from the last step's sink,
   bank and pitch.

**Determinism.** `fl_run` takes 2 frames per step and carries odd frames.
With inputs latched per step (K5's `rec_` records per step, not per
update), the same inputs give the same flight at any frame rate and in asm,
C or BASIC. §6's parity test rests on this.

**Reference.** `zx_sim::flight` (a new Rust crate, or a module of an
existing one) carries two models:

* an exact twin of the fixed-point step, equal bit for bit;
* an f64 model of the same equations.

Tests compare them on stall speed, best glide, turn rate at 30° and 60°
bank, take-off distance and climb rate (within 5 %). Lucasfilm and Lerner
tuned off the target machine (C, §1.2); this is how K7 does it.

### 4.6 `pn_`: instruments, HUD, map (panel.asm)

A panel is a **layout table** made by the panel tool (§7). `pn_init` draws
every face and label on both screens and registers the instruments with the
scheduler, grouped by period and phase. The groups' tasks are asm, so C and
BASIC games run none of the panel's code themselves (§6).

```
;@ struct pn_inst                ; 16 bytes
;@ field kind:u8                 ; dial, dial2 (two hands), tape, bar, digits, light, ai, map
;@ field x:u8, y:u8, size:u8     ; centre or top-left; radius or length
;@ field src:ptr                 ; the variable shown (byte or word, signed flag in kind)
;@ field scale:u8, offset:i16    ; value -> needle angle / tape position / digits
;@ field a0:u8, sweep:u8         ; dial start angle and sweep
;@ field period:u8, phase:u8     ; scheduler rate
;@ field shadow:u8[2]            ; what each screen shows (fr_dirty)
;@ field attr:u8

;@ pn_init(HL=layout:ptr<pn_inst[]>)            ; faces, labels; fr_task_add per group
;@   cost ~20000-60000 (once)
;@ pn_needle(HL=inst:ptr<pn_inst>, A=angle:u8)  ; XOR the old needle off, the new one on
;@   cost ~600 + ~60 a pixel, both needles (~3000 for 20 px)                     RISK S5
;@ pn_tape(HL=inst, DE=value:i16)               ; glyph-cell tape and pointer
;@   cost ~200 unchanged, ~2500 moved a cell
;@ pn_digits(HL=inst, DE=value:u16)             ; print through glyph planes
;@   cost ~150 unchanged, ~1500 changed
;@ pn_light(HL=inst, A=state:u8)                ; attribute: off / on / flashing
;@   cost ~150
;@ pn_ai(HL=inst, IX=state)                     ; a small attitude ball: sd_horizon in a box
;@   cost ~4000-8000 (a 40 x 40 box)
;@ pn_hud(IX=state, HL=cam)                     ; pitch ladder, heading tape, flight-path marker, XOR on the view
;@   cost ~5000-9000
;@ pn_map(HL=inst, IX=state)                    ; aircraft symbol on a static map, XOR
;@   cost ~1500
```

**Needles.** The plan is a needle drawn from a per-dial table of octant
steps: one bit per pixel says "step the minor axis too". That is 64 angles
x 3 bytes = 192 B per needle length. The loop does a shift, a move and an
XOR, against `gx_line`'s 74-110 T a pixel. S5 decides whether the table
pays; if not, `gx_line` stays.

### 4.7 The frame: budgets per update

**128K, 25 fps** (141.8 kT; 2 interrupts 4.4 kT):

| Work | Estimate | Ferrite Flight (same scene) |
|---|---:|---:|
| `fl_controls` + `fl_run` (1 step) | 9 kT | 25.6-26.5 kT |
| `fl_camera` | 5 kT | 8.5 kT |
| `sd_horizon` (cruise, rows skipped / worst) | 15 / 46 kT | 50-62 kT (with `horizon_prep`) |
| ground dots (16) | 10 kT | 27.5 kT (or off) |
| `wd_update` + `wd_collect` | 4 kT | 0.3-12 kT |
| objects: 1 runway or island close + 3 objects (one full, two cached) | 45 kT | 72 kT (runway alone) |
| shadow, clouds | 4 kT | |
| `pn_hud` | 7 kT | 2.2 kT (marker only) |
| panel tasks (average / worst) | 8 / 20 kT | 15.5 / 50 kT |
| game logic | 5 kT | |
| **total (cruise / worst)** | **~112 / ~155 kT** | 57-152 kT (`render_flight` alone) |

The worst case over 137 kT is what the detail ladder (§3.4) absorbs. In
cruise there are about 25 kT to spare, for a second object or for sector
loading.

**48K, 12.5 fps** (279.6 kT; 4 interrupts 2.4 kT without AY):

| Work | Estimate |
|---|---:|
| 2 physics steps | 16 kT |
| camera | 5 kT |
| horizon into the shadow (every row is redrawn: the buffer is single) | 30-45 kT |
| `gx_copy_view` 4 KB | 67 kT |
| dots, objects (as above) | 55 kT |
| HUD, panel, game | 25 kT |
| **total** | **~200-215 kT**, 65 kT to spare |

On the 48K the spare time buys more objects, or 16.7 fps with a 256 x 96
view (copy 50 kT). S4's beam-raced path would remove the copy altogether.

### 4.8 Memory

Code sizes from the K2 builds (wire.asm 4.9 KB, pixel 2.3 KB, maths
1.9-2.5 KB, frame and sched 0.6 KB); the new modules are estimates.

| Block | Code | Tables, buffers, variables |
|---|---:|---:|
| Kit 1 used (core, screen, input, sound, util) | ~4.5 KB | ~0.5 KB + glyphs 2 KB |
| maths, pixel, frame, sched, bank | ~5.5 KB | QSQ 1 KB, SIN 0.75 KB, RECIP 0.5 KB, GX_TAB 1.25 KB, tasks 0.1 KB |
| wire (with caches, fill output) | ~5.5 KB | VARS 0.25, VC 0.5, 4 caches 1.3 KB |
| solid | ~3 KB | patterns 0.13, row states 2 x 0.5 KB, list 0.2 KB |
| world | ~1.5 KB | 3 x 3 live sectors ~2.5 KB, panorama 0.13 KB |
| flight | ~2.5 KB | craft records 0.2 KB each, state 0.06 KB |
| panel | ~1.5 KB | layout 0.3 KB, needle tables 0.8 KB |
| **Kit total** | **~24 KB** | **~12 KB** |
| Game (C or BASIC), strings, menus (K5) | 8-12 KB | |
| World data | | 48K: 3-6 KB; 128K: up to 64 KB packed in banks 1, 3, 4, 6 |
| 48K shadow buffer | | 4 KB, $2000-aligned |

* **128K:** the code and tables used while drawing go in $8000-$BFFF
  (16 KB) and the mirror ($DB00-$FFFF, 9.25 KB). The flight model, world
  logic and game logic run from bank 0 at $C000, never while bank 7 is
  paged (Ferrite Flight does the same). Contended $5B00-$7FFF holds Kit
  variables, cold code and the music player (run in the ISR in the
  border). It fits with room to spare.
* **48K:** $5B00-$FFFF is 42.25 KB. Kit 36 + shadow 4 + world 4 + game 8 =
  52 KB does **not** fit with everything. A 48K build drops the wire
  caches, the rotorcraft and surface kinds, `pn_ai`, the panorama and the
  AY player, and takes tables generated at start rather than assembled
  (PLAN §3.5). That gives about 40 KB: tight, so the layout tool's
  free-memory report is part of acceptance (S9). This matches PLAN §7:
  "128K first, 48K if it fits".

### 4.9 Generic: what else it serves, what it leaves out

**At little extra cost:**

* **Gliders and helicopters:** in the module (§4.5).
* **Space flight:** `fl_` space kind and `w3_`. *Vector* already flies
  this way.
* **Boats:** surface kind with the sea as the ground. Ground bands become
  waves, the wind vector already exists, and islands and buoys are world
  objects. Sailing needs a sail-force table, which is game data.
* **Driving:** surface kind with roads as chains of ground polygons (the
  runway path). A rally across the islands is the same world. Steep 3D
  terrain under the wheels is left out.
* **Tanks, submarines, a periscope:** a horizon plus objects, no lift.
* **The glider's rising air** (`wd_lift`) also serves balloons and
  paragliders.

**Deliberately left out:**

* textured or photographic terrain, and true 3D terrain meshes with hidden
  surfaces (hills are convex objects, the skyline a panorama);
* a curved earth;
* spins and sideslip dynamics, torque and asymmetric thrust;
* virtual 3D cockpits;
* weapons and combat (game code over `wd_` zones and `w3_` objects);
* real navigation databases;
* replays from free cameras: the chase and cockpit views only;
* networking.

### 4.10 Risks and the spikes to run first

| # | Spike (a small program measured in Ferrite, like PLAN §6.3's experiments) | Decides | Pass |
|---|---|---|---|
| S1 | `sd_horizon` with 3 bands and per-screen row skipping, on 128K and 48K, level, banked, rolling, inverted; a 60 s scripted flight | the fill's real cost and whether row skipping pays with bands moving | every row: ≤ 42 kT level, ≤ 46 kT banked (set-up included); cruise average ≤ 15 kT |
| S2 | ground polygon (runway 30 x 800 m) from 5 km to the roll, painter's with row marks vs a span buffer | runway costs; whether a span buffer is needed | ≤ 30 kT close up, ≤ 6 kT far |
| S3 | `fl_step` fixed-point against the f64 model: stall speed, glide, turns, take-off | cost and accuracy of 8.8/s4.12 | ≤ 8 kT a step; within 5 % |
| S4 | 48K: spans per row written behind the beam, no shadow buffer | whether the 48K gets 16.7-25 fps | no torn rows; fps measured |
| S5 | needle by octant table vs `gx_line`; 4 dials staggered | panel cost | ≤ 3 kT a needle update |
| S6 | 128K sector streaming: `bk_unzx0` of 300 B sectors from idle time while flying straight across 10 sectors | streaming without late updates | 0 overruns caused |
| S7 | C and BASIC skeletons of the same loop (all Kit calls, no art) | the glue cost and parity | ≤ 3 % apart |
| S8 | `sd_dots` incremental projection vs `w3_stars` | dot cost | ≤ 600 T a dot |
| S9 | 48K layout: the module set of §4.8 through the M4 layout step | that a 48K build fits | ≥ 2 KB free |

The highest risks are S1, S2 and S3: together they decide 25 fps on the
128K. S4 is the only one that could change the 48K's rate class. Everything
in §4 marked "RISK" is an estimate until these run, and K7 revises its
targets from them before the module is built (as K6 and K8 do).

### 4.11 Spike results and what changed (K7 core, 2026-12-07)

The spikes were measured on the flat Z80 (no contention: crates/ferrite-games
tests kit7.rs and kit7_flight.rs; Skerry Post on the emulated 128K,
tests/skerry.rs). Only S1, S2 and S3 ran; S4-S9 did not.

| # | Result | Against the pass |
|---|---|---|
| S1 | `sd_horizon` v2 (PUSH rows, uniform rows by pattern, one split inline): every row, level 77.6 kT, 3 bands level 78.6 kT; banked 30 degrees, horizon only, 166 kT; 3 bands sliding in a steady 30-degree turn 610 kT; level cruise with rows skipped about 20 kT | fails (42 / 46 kT); cruise near the 15 kT target |
| S2 | `sd_poly` runway close up (64 rows, full width at the bottom) 181 kT; `wd_ground` a distant runway 53 kT, the runway under the eye (clipped) 229 kT, behind the eye 1.8 kT | fails (30 / 6 kT) in pixels |
| S3 | `fl_step` against the f64 model: cruise speed 1.9 %, turn rate 2.6 %, stall speed 1.05 %, take-off run to 10 m 4.1 %; 18.1 kT a step | accuracy passes (5 %); cost fails (8 kT) but beats Ferrite Flight's 25.6 kT an update |

**What changed (from S1/S2, 2026-12-07).** Pixel fills cannot reach the
budget on a Z80, so the view went to whole cells: a new module,
`cells.asm`, with no self-modifying code, opt-in. The sky, sea and land are
attributes, one byte a cell. Pixels are drawn only in the cells the
horizon crosses, and those are exact (`sd_cells`, equal to a Rust model
in every case tested). Ground polygons are drawn as cells too
(`sd_cpoly`, or `wd_ground` with a pattern of $80 + attribute).

| Element (flat Z80) | Cells | Ferrite Flight (§2.3) |
|---|---:|---:|
| horizon, 32 x 16 cells, wings level | 16.6 kT at most | 50-55 kT |
| horizon, banked up to 45 degrees | 93 kT at most | 60-62 kT |
| `sd_cpoly`, a rectangle of 66 cells | 24.6 kT | (spans) |
| `wd_ground` culled off the side or behind | 1.8 kT | 0.35-12 kT |

`wd_ground` gained these:
* A side cull: the circle beyond the plane |right| = 0.8 forward.
* For polygons of radius 508 m or less, every corner 128 m or more ahead
  is taken from the centre's camera space with 8-bit offsets in 4 m. That
  is 2.9 m or less off, so 3.5 px or less anywhere on its edges, clipped
  or not.
* 1/z comes from `mx_recip` (no 32-bit divide for a corner), as an
  8-bit mantissa and a shift, so each coordinate costs one 16 x 8
  multiply.

In cells, `sd2_edge` uses two 16 / 8 divisions for an edge of fewer than
256 rows, however wide; the 32-bit divide is left for taller edges.

What remains is the corners. In Skerry, an update near an island spends about
half its time on them (profiled on Ness, 2026-12-07, before the last
three changes). The 16 x 8 multiplies (`mx_mul16s8`: 6 a corner) took
about 25 %, and the projection's `mx_mul16` products about 9 %. The
32-bit divides took 7 %: clipping (two a near-plane crossing) and wide
cell edges. After the changes, `wd_ground`'s own code is the largest
part (about 20 %: IY-indexed loads and stores, the clip loop and the
glue).
The next round should take `w3_`'s kernel approach: table multiplies on
7-bit halves, one restoring division for each coordinate, and cached
projections.

**Second pass (2026-12-07, PROGRESS.md "K7 second pass").**

* **Edges:** `sd_cpoly`'s edges are now exact pixels: whole cells inside;
  in the cells an edge crosses, ink the polygon and paper what was behind;
  where three colours meet, the two that cover most of the cell. It equals
  its Rust model over 753 random polygons.
* **Cost:** about 2 kT for each edge cell. Near an island that is 60-70
  of them, so it roughly doubles the update there. In Skerry, the update
  work is:

  | Scene | Work |
  |---|---|
  | take-off | 671 kT |
  | over the island | 610 kT |
  | banked by Holm | 791 kT |
  | approach | 335 kT |
  | open sea | 119 kT |

  The budget is 280 kT at 12.5 fps.
* **Landmarks and waves:** landmarks (`wd_post`) and wave crests
  (`wd_waves`, nine points: 20-60 kT at low level, against the hoped-for
  15 kT) were added.
* **S9:** Skerry's module set builds for the 48K with about 9.6 KB free,
  but it runs at a median of 449 kT an update. So 12.5 fps on the 48K is
  a no-go.
* **Order of work** for the speed: the corners first (about 28 % near an
  island), then the edge cells (about 30 %), then the banked horizon
  (97 kT).

**Third pass (2026-12-07, PROGRESS.md "K7 third pass"): K7.5 and K7.6
in part.**

* **The game in BASIC:** games/skerry-bas uses the same assets and Kit
  modules as the C game.
* **Acceptance 5 is met.** A 700-update recording of the attract pilot
  (1,837 steps) gives equal `fl_state` at every step in asm, C and
  BASIC, and so does a crash-and-respawn recording.
  * Mean update work: BASIC 347.1 kT against C's 353.5 kT (−1.8 %).
* **The four editors of §7** are a graphics studio plug-in, `flight`
  items. All four round-trip their records byte for byte with the
  game's assembled data:
  * the world editor (`wd_poly`, `wd_rwy`, `wd_mark`);
  * the aircraft tuner (`fl_craft`, with S3's four checks plotted: the
    Z80 against the f64 model, 0.8-2.7 % apart);
  * the flight recorder view (a `rec_` file replayed through flight.asm);
  * the panel layout tool (`pn_inst`). Its preview is drawn by panel.asm
    on a Z80, with a value sweep, and it equals the C game's frame in
    every instrument's cells.
* **Not built from §7's lists:**
  * convex splitting, height painting, the 3D preview, the sector meter
    and the sparseness check;
  * the panel's `fl_state` sources and periods (`pn_inst` has no source
    field);
  * the CL(α) and polar plots;
  * `make_world`, `make_panel` and `make_craft`.

**Speed pass (2026-12-07, PROGRESS.md "K7 speed pass").** The goal was
12.5 fps near the islands. **It is not reached.**

* **Lateness:** it is now measured by the emulator's clock, not by
  `overruns`:
  * an update is late if it starts more than 4.5 frames after the one
    before;
  * it is over the budget if its work exceeds 280.6 kT.
* **Update work:** median before and after, then updates a second over
  60 frames:

  | Scene | Before | After | Updates a second |
  |---|---:|---:|---|
  | take-off | 677 kT | 520 kT | 5.0 to 6.7 |
  | climb-out over Ness | 603 kT | 554 kT | 5.8 to 6.7 |
  | banked by Holm | 795 kT | 705 kT | 4.2 to 5.0 |
  | approach | 335 kT | 325 kT | 10.8 |
  | open sea | 119 kT | 116 kT | 12.5, 0 late, 0 over the budget |

  * Near the islands, nearly every update is still late.
  * The attract's 1,500-frame cruise soak was 0 late and 4 over the
    budget before; it is 0 late and 0 over the budget now.
* **Drawing only:** the pinned bench, the median of 24 draws, with
  pictures byte-identical before and after:
  * take-off 567 to 438 kT;
  * climb-out 542 to 489 kT;
  * banked 30 degrees 782 to 757 kT;
  * banked 45 degrees 389 to 377 kT;
  * approach 272 to 265 kT;
  * sea 78 to 77 kT.
* **What helped:**
  * the sub-pixel cull of the far slivers low over the sea (−78 to
    −92 kT at take-off);
  * off-view edges, with no step (−25 to −33 kT);
  * the rewritten `sd3_lines` (−4 to −11 kT);
  * the horizon's g' by a DDA (−10 kT banked);
  * one division for each near-plane crossing (−8 kT);
  * the cached eye terms (−5 kT);
  * a SWAR popcount (−1 to −3 kT).
* **Why it is short:** every object carries a fixed cost:
  * about 2.8 kT a corner;
  * 3 divisions an edge;
  * about 180 T a pixel row for each edge, and 320 T a line.

  So a 2 x 2 px bar costs 56 kT and a post 35-40 kT. The drawing would
  have to fall by 52-72 %.
* **Next:** a cheap path for objects of a cell or two, a per-cell-row
  edge walk with left/right chains (a change to the model), and table
  multiplies for the corners.

## 5. Game concepts

Five original concepts. All names are working titles, and none was found
among the 13,900 titles in the user's archive. The mechanics are general
genre mechanics; none recreates an existing game's missions, characters,
look or levels.

### 5.1 *Skerry Post*: island mail by bush plane (recommended)

**Hook.** Twelve small islands, one high-wing taildragger, and the post
must get through. Each island has its own strip:

* a hilltop meadow with a slope;
* a beach that is only a runway at low tide (a tide clock on the panel);
* a harbour where, later, the floatplane lands on the water;
* a lighthouse rock with no strip at all, where the bag is dropped in a
  low pass.

**What the player does.**

1. Loads the day's bags, which have weight: fuel against payload against
   short strips.
2. Reads the windsock and the sea's wind lanes (the band patterns run with
   the wind).
3. Takes off and navigates by compass and landmarks: a church spire, a
   radio mast, lighthouses.
4. Lands, with a score and its reason: "floated 120 m", "landed downwind",
   "bounced".
5. Unloads and flies on.

Weather builds through the day: crosswinds, squalls drawn as cloud discs
that grey the view while inside, and gusts.

**Fun in 5 minutes.** One hop: take off from the home strip, fly 3 km to
the next island, land into wind on its grass. The landing report is the
reward.

**Fun after 5 hours.**

* The full round of all twelve islands against a clock and the tides.
* Islanders' letters and reputation that open new requests.
* A **best-time ghost per route** (from §5.3): your previous best drawn as
  a wire aircraft, replayed from its inputs.
* The floatplane, with water landings.
* Night runs to lit strips (from §5.4).

**Module features exercised:**

* the horizon with sea bands;
* ground polygons (islands, beaches, strips, harbour water);
* `w3_` objects (lighthouse, church, houses, a windsock turned by the wind);
* airfields of four surfaces and landing judgement;
* wind and gusts, and weight and fuel in the model;
* the shadow on the water (cockpit and chase views);
* the map and navigation;
* sectors in banks, the panel, the detail ladder and sound hooks;
* `rec_` ghosts.

**Fit.** 128K: 12 islands in banks, AY engine and title music, 25 fps.
48K: 6 islands, beeper effects, 12.5 fps.

**Risks.**

* Islands as thin slivers near the horizon at low altitude: the coarse
  outlines and painter's order handle them, but S2 checks.
* The tide changes a polygon's pattern and its surface flag: cheap.
* Crosswind landings need drift, judged at touchdown. The model has crab
  and drift, not sideslip.

**Not Solo Flight.** Its *theme* (mail runs) is shared with a 1983 game
(§1.2). Everything in *Skerry Post* differs:

* islands, tides and weight instead of airports and radio navigation;
* no radio navigation at all;
* our own aircraft, world and look.

### 5.2 *Updraught*: a glider and the air you cannot see

**Hook.** No engine: every metre of height is earned.

**What the player does.**

1. Is launched by winch or aerotow.
2. Reads the sky for lift: cumulus clouds mark thermals, circling birds
   (dots) mark small ones, and wind on a ridge means ridge lift.
3. Circles to climb, listening to the variometer: a tone whose pitch rises
   with the climb (AY, or the beeper in idle time).
4. Glides to the next turn point and lands back, or lands out in any flat
   field. The landing is judged anywhere.

**5 minutes.** A winch launch, one thermal under a cloud, 300 m gained,
back on the field.

**5 hours.**

* Cross-country tasks of 20-100 km round turn points.
* Weather days: cloud streets, blue days without clouds, a sea-breeze
  front.
* Our own badge legs for distance, height and duration.
* Ghost flights to race.

**Exercises:** the energy-honest model (glide polar, speed-to-fly),
`wd_lift`, clouds and birds, terrain heights and ridges, `fl_energy` and its
audio, outlanding judgement, a large world in banks.

**Fit.** The cheapest view of all five (mostly sky, few objects): 25 fps
on the 128K and possibly 16.7 on the 48K.

**Risks.** Thermals must be *findable*: a tuning job, with the f64 model
off the machine. Flat land gives few height cues, so the ground bands and
the shadow carry them.

### 5.3 *Smoke Ribbon*: aerobatics against your own ghost

**Hook.** Fly a figure; next time, race the smoke trail of your best.

**What the player does.** Flies an aerobatic biplane in a box above an
airfield, through gates (wire hoops), and flies figures (loop, roll,
Cuban eight, stall turn), judged on radius, wings level and heading.

The ghost of the best run flies beside you as a wire biplane trailing a
**dotted smoke ribbon**. The ribbon is 3D points through `sd_dots`, and the
ghost is a second `fl_state` replayed from recorded inputs.

**5 minutes.** Eight hoops in under a minute; then the ghost appears.

**5 hours.** A figure syllabus with judges, freestyle sequences built from
figures, and a ghost league: ghosts saved to tape or DivMMC (K5's `sav_`)
and swapped.

**Exercises:**

* full attitude, inverted flight included (the horizon's inverted flag);
* `w3_` objects;
* deterministic replay;
* a G-meter and the HUD;
* energy in vertical figures: a stall turn needs the energy model to be
  honest.

**Fit.** 128K 25 fps; 48K 12.5 fps, which is fine for gates, rougher for
judged figures.

**Risks:**

* continuous rolling defeats cached object rates (needs K2.6's roll
  rotation);
* judging from the path needs careful maths;
* attitude near the vertical: `w3_turn` axes, not Euler angles.

### 5.4 *Lamplight Mail*: the night mail by instruments

**Hook.** A 1930s mail plane at night. Outside is black, apart from lamps.

**What the player does.**

* Keeps the aircraft level by the instruments: attitude ball, turn and
  slip, direction gyro, altimeter, airspeed, clock.
* Follows a radio range by ear: a steady tone on the beam, Morse letters
  off it, on the AY or the beeper.
* Spots rotating light beacons and the towns' lights.
* Finds the flare path, a row of lamps in perspective, and lands.
* Copes with cloud, which hides the lights, and with fuel and icing.

**5 minutes.** One leg: a lit strip, a beacon line, a landing on the next
flare path.

**5 hours.**

* A route across a country of our own invention, a worsening winter and a
  schedule.
* Instrument failures, such as the vacuum gyro toppling, leave a partial
  panel.

**Exercises:**

* the panel at its fullest (`pn_ai`, needles at 12.5 Hz);
* lights as `sd_dots` and flashing beacons;
* `wd_` beacons and zones, and audio guidance;
* landing judgement against a flare path.

**Fit.** The black view needs no fill and no copy; only the dots are
erased. **25 fps on the 48K looks possible.** It is the best 48K concept.

**Risks.**

* Austere for players who want scenery.
* Spatial disorientation must stay fun: a gentle model, and a "recovery"
  aid on the easiest level.

### 5.5 *Stack Rock*: lighthouse relief by helicopter

**Hook.** The hover is the game: supplies to lighthouses on sea stacks, in
gusting wind.

**What the player does.**

1. Lifts a slung load.
2. Flies to the stack and hovers inside a marked circle over a tiny pad for
   N seconds.
3. Sets down gently.

Later come rescues from moving boats, storms, night, and an autorotation
after an engine failure.

**5 minutes.** One delivery in calm air.

**5 hours.** Weather, swinging loads (a pendulum on the hook), moving
targets, autorotation.

**Exercises:**

* the rotor kind with hover assistance on keys (velocity hold);
* height cues at the hover: the shadow and the pad's marks scaling in the
  chase view;
* gusts, sea bands and filled-column objects;
* pad judgement.

**Fit.** 128K 25 fps; 48K 12.5 fps.

**Risks.** Helicopters are hard on keys: the assistance must be good from
day one. Pendulum physics is extra game code.

### 5.6 Recommendation

**Build *Skerry Post*.** It proves the most of the module with the fewest
special cases:

* every `sd_` primitive, all of `wd_` (sectors, airfields, objects, zones,
  banks), the fixed-wing model with wind, weight and landing judgement,
  and `pn_` with a map;
* `rec_` ghosts (from *Smoke Ribbon*) and night runs (from *Lamplight
  Mail*) as late additions on the same assets.

It is readable in five minutes and has depth for five hours, and its world
is cheap to draw: a flat sea, flat islands, sparse objects. Its features
are the ones other genres reuse: boats and driving on the same islands
(§4.9).

**The alternatives in one line each:**

* *Updraught* is the most original and the cheapest to draw, but uses less
  of the world module.
* *Smoke Ribbon* is the best showcase for determinism and the C/BASIC
  parity, but its world is thin.
* *Lamplight Mail* is the best 48K game and the best for instruments, but
  austere.
* *Stack Rock* is the only one that proves the rotorcraft kind, but it is
  the hardest to make playable on keys.

The user chooses. Any of the five can borrow its neighbours' features
later, because they share the module.

## 6. One game, written twice: C and BASIC

The Kit demos already do this. `games/kit/demo-c` and `games/kit/demo-bas`
are the same program in C and BASIC on the same Kit and data (`sources =
["data.asm", "mirror.asm"]`, the same `[kit]` section), and they stay
within 2 % per frame of each other (games/kit/README.md). K7 follows the
same pattern at a larger scale.

**Shared, as asm sources in both manifests** (generated by the tools, §7):

| File | Contents |
|---|---|
| `gen/world.asm` | sectors, islands, airfields, objects, zones, panorama; bank blocks on the 128K |
| `gen/models.asm` | `make_model` objects (lighthouse, church, windsock, ghost aircraft) |
| `gen/panel.asm` | the panel layout table |
| `gen/craft.asm` | aircraft records (bush plane, floatplane) |
| `data.asm` | patterns, glyph tiles, sound effects, music (zx-music) |
| `mirror.asm` | the 128K mirror block |

**In the Kit:** every per-pixel, per-vertex and per-object loop; the flight
step; the instruments' tasks; sector loading.

**In the game (C or BASIC):** scenes and menus (K5 `scn_`, `ui_`), mission
and tide logic, bags and scoring, messages, and reactions to `fl_run`'s
events.

**The update, as calls only** (both languages):

```
elapsed = fr_update(4)
fl_controls(&plane, in_now, in_new)
events  = fl_run(&plane, elapsed)       ; physics
wd_update(&plane)
fl_camera(&plane, &cam, &hz)
fr_begin()
sd_horizon(&hz); wd_collect(&cam); sd_list_draw(); pn_hud(&plane, &cam)
db_end()
fr_tasks(elapsed)                        ; panel groups (asm tasks), navigation
game_logic(events)                       ; C or BASIC: ~100-300 T on most updates
```

**Keeping C and BASIC within a few per cent:**

1. No per-object or per-pixel loop in game code: the Kit iterates its own
   lists.
2. Instrument tasks are asm, registered by `pn_init`. Game-language tasks
   only run at low rates (mission checks at 2 Hz).
3. Game logic reacts to events (touchdown, stall, zone entered) instead of
   polling every field every update.
4. Records are reached through `;@ struct` fields (PLAN decision 7), so both
   languages get typed access, not `PEEK` arithmetic in BASIC.
5. **Parity test:** one recorded flight (K5 `rec_`, latched per physics
   step) replayed through the asm, C and BASIC builds.
   * the `fl_state` hash must be equal at every step;
   * the mean update time must be within 3 % (`fr_stats` telemetry);
   * both machines are run.

   Because the model is fixed-step (§4.5), equal state is a hard check,
   independent of each build's frame rate.

## 7. K7: breakdown, tools, tests, acceptance

Sizes in the plan's units (DESIGN §9; smallest milestone = 2; parts as
fractions).

| Step | Contents | Acceptance | Size |
|---|---|---|---:|
| K7.0 | This research; the user chooses the concept | accepted | done |
| K7.1 | Spikes S1-S9 (§4.10) | numbers recorded; the targets in §4 revised before building | 1 |
| K7.2 | `sd_` (horizon with bands and row skipping, polygons, ground polygons, dots, discs, draw list); `W3_FILL` in wire.asm; Rust reference `zx_gfx::solid` | 1,000 random scenes equal the reference byte for byte; costs within the revised targets | 1.5 |
| K7.3 | `fl_` (fixed-wing, glider, rotor, surface), `fl_controls`, `fl_camera`, `fl_judge`; Rust fixed-point twin and f64 model | twin equal bit for bit; f64 within 5 % on the §4.5 checks; determinism across elapsed patterns | 1 |
| K7.4 | `wd_` (sectors, banks, LOD, airfields, lift, navigation), `pn_` (instruments, HUD, map) | streaming with no update made late by it; panel costs; both 128K screens equal | 1.5 |
| K7.5 | Tools (below) and AI designer tools `make_world`, `make_panel`, `make_craft` | text ⇄ editor round trips; previews equal the Z80's frame | 1.5 |
| K7.6 | The game in C and BASIC, its tests, a genre template "flight" | below | 1.5 |
| | | **Total** | **8** |

**Tools (K7.5)**, each storing text files the AI can edit, like
`models/*.toml`:

* **World editor:**
  * a top-down map of the sector grid; islands, fields and beaches drawn as
    polygons (split into convex parts by the tool);
  * airfields placed by threshold, heading, length, width and surface;
    objects from the model library; zones (thermals, beacons, drops);
  * height painting;
  * a 3D preview from any point through the Rust reference renderer, like
    the model preview window;
  * a size and bank meter per sector;
  * the sparseness check (§4.4).

  Exports `gen/world.asm` and zx-pack bank blocks.
* **Panel layout tool:**
  * instruments dragged onto the panel area at Spectrum resolution;
  * sources picked from `fl_state`'s `;@ field` list; ranges, periods and
    phases;
  * a live preview sweeping the values;
  * the cost per instrument and per update from the `;@ cost` lines and the
    periods.

  Exports `gen/panel.asm`.
* **Aircraft tuner:**
  * the craft record with its plotted curves: CL(α), the drag polar, the
    sink polar for gliders, thrust;
  * computed stall speed, best glide and turn rates from the f64 model.

  Exports `gen/craft.asm`.
* **Flight recorder view:** a `rec_` file played back as a path from above
  and from the side, with the touchdown points. For ghosts, for tests, and
  for tuning.

**Acceptance for K7** (refining PLAN §8):

1. The user accepts this research and chooses the concept before the
   module is built.
2. Every routine has a `;@` contract, zx-unit tests with `max_cost` and its
   Rust model; the contract checker is clean.
3. **Against Ferrite Flight's measured costs (§2.3).** The horizon, a
   runway close up, a distant field, 16 dots, the flight step and the panel
   each cost no more, in the same scenes, on the 128K.
4. The game holds **25 fps on the 128K** in cruise, on approach and on the
   runway roll, for scripted flights (detail ladder allowed; overruns
   reported). **12.5 fps on the 48K**, if the 48K build fits (S9).
5. **C and BASIC parity:** a recorded flight gives equal `fl_state` at every
   step in asm, C and BASIC; mean update times within 3 %.
6. Golden PNGs for scripted flights on both machines; the 128K's two
   screens equal; no lost interrupts through sector loading.
7. Kit 1, *Gauges*, *Vector*, Glimmerwood and the Kit demos unchanged.

**Dependencies:**

* K2 (wire); K2.6's roll-rotated caches (or fold them into K7.4: +0.5);
* K3 (sprites, for the chase-view aircraft; optional);
* K4 (`bk_load`, zx-pack bank blocks);
* K5 (`scn_`, `ui_`, `rec_`, `sav_`).

**If K7 must stay at 6:**

* text formats and the AI tools only, with the editors later: −1;
* rotorcraft and surface kinds later (keep fixed-wing and glider): −0.5;
* the glider's `wd_lift` later: −0.5.

## 8. Proposed changes to PLAN.md (applied 2026-12-07: the user took the recommendations, *Skerry Post* and K7 at 8 units)

1. **§1 and §8, K7 size:** 6 → 8, or keep 6 with the cuts in §7.
2. **§4.6:**
   * the module is four files: `sd_` (solid.asm), `wd_` (world.asm), `fl_`
     (flight.asm), `pn_` (panel.asm), plus `W3_FILL` in wire.asm;
   * the "candidates" list there is replaced by §4 of this document.
3. **§7, K7's demo:** the chosen concept's working title (recommended:
   *Skerry Post*). The machines line changes to "128K first (25 fps), 48K
   at 12.5 fps if S9 shows it fits".
4. **§8, K7's acceptance:**
   * add the replay parity test (equal state per step in asm, C and BASIC);
   * add the Ferrite Flight cost table (this document §2.3) as the
     benchmark.
5. **§8, dependencies:** K7 needs K4 (`bk_load`) and K5 (`rec_`), and
   K2.6 or its roll rotation folded in.
6. **§6.3:** add the meter's method (main-loop execution clusters, flips,
   RAM counters) as the way to measure unmodified games. docs/studio/PERF.md
   already proposes a *Find game loop* helper; the execution-count cluster
   is a second, stronger signal for it.

## References (public sources consulted)

ZX Spectrum (all quotes in §1.1 were checked against the pages' text):

* ZXSR review transcripts, mirrored at games.speccy.cz:
  `https://games.speccy.cz/zxsr/zxsr.php?id=n`.

  | n | Game |
  |---|---|
  | 43 | 747 Flight Simulator |
  | 56 | ACE |
  | 69 | Acro Jet |
  | 305 | ATF |
  | 825 | Carrier Command |
  | 956 | Chuck Yeager's AFT |
  | 1026 | Combat Lynx |
  | 1601 | Elite |
  | 1702 | F-15 Strike Eagle |
  | 1704 | F-16 Combat Pilot |
  | 1752 | Fighter Bomber |
  | 1754 | Fighter Pilot |
  | 1796 | Flight Path 737 |
  | 1797 | Flight Simulation (Psion) |
  | 2183 | Gunship |
  | 3126 | Mercenary |
  | 3900 | Project Stealth Fighter |
  | 4763 | Spitfire 40 |
  | 4863 | Starglider |
  | 4881 | Starstrike II |
  | 4949 | Strike Force Harrier |
  | 5302 | TLL |
  | 5317 | Tomahawk |
  | 5332 | Top Gun |
* Sinclair User 22, Psion and Charles Davies: <https://sinclairuser.com/022/htsquad.htm>
* Sinclair User 32, Vortex and Costa Panayi: <https://sinclairuser.com/032/htsquad.htm>
* Sinclair User 73 (April 1988), ATF's development, OCR text: <https://archive.org/stream/sinclair-user-magazine-073/SinclairUser_073_Apr_1988_djvu.txt>
* CRASH 29, Realtime: <https://www.crashonline.org.uk/29/realtime.htm>; CRASH 44, David Aubrey-Jones: <https://crashonline.org.uk/44/david_aj.htm>; CRASH 64, Fighter Bomber: <https://crashonline.org.uk/64/bomber.htm>
* Power Play, June 1988, Realtime interview (English translation): <https://whereweretheynow.blogspot.com/2023/04/power-play-magazine-realtime-games.html>

Other 8-bit machines and general:

* Aviator deep dives, Mark Moxon: <https://aviator.bbcelite.com/> (lines and points, 3D objects, visibility checks, the flight model, colour-cycling animation)
* Acorn Programs, June 1984, Crammond interview: <https://everygamegoing.com/larticle/flying-high-on-the-wings-of-a-spitfire-simulator/81870>
* Smithsonian Air & Space, "Pilot Program" (Artwick): <https://airandspace.si.edu/air-and-space-quarterly/spring-2023/pilot-program>
* The Digital Antiquarian, "The Dream of Flight": <https://filfre.net/2021/01/the-dream-of-flight/>; MicroProse history: <https://www.filfre.net/?p=1755>; Ultima Underworld / Lerner: <https://www.filfre.net/2019/01/life-off-the-grid-part-1-making-ultima-underworld/>
* IEEE Spectrum on Flight Simulator's history: <https://spectrum.ieee.org/microsoft-flight-simulator>
* Wikipedia: Flight Simulator (1980), Flight Simulator II, Solo Flight, Hellcat Ace, Rescue on Fractalus!, F-15 Strike Eagle, Chuck Yeager's Advanced Flight Trainer, Jet, Bruce Artwick
* Antic, Nov. 1984 (Solo Flight, the Ace series): <https://atarimagazines.com/v3n7/SimulationAdventures.php>; COMPUTE! Mar. 1985: <https://atarimagazines.com/compute/issue58/review_solo_flight.html>; ROM #3, Sid Meier interview: <https://www.atarimagazines.com/rom/issue3/interview.php>; Creative Computing, Aug. 1985 (F-15): <https://www.atarimagazines.com/creative/v11n8/68_F15_Strike_Eagle.php>
* Rescue on Fractalus!: Retro Gamer making-of <https://www.electriceggplant.com/media/RG44_RescueOnFractalus.pdf>; Halcyon Days, David Fox <https://dadgum.com/halcyon/BOOK/FOX.HTM>; Peter Langston <http://www.langston.com/Papers/vidgam.pdf>
* Elite deep dives: <https://elite.bbcelite.com/deep_dives/> (line drawing, drawing ships, flicker-free drawing, the 3D scanner, the dashboard, the split screen, scheduling with the main loop counter); Fairbank & Moxon <https://repository.essex.ac.uk/43577/1/CoG_EliteCraterMeridianPlanets-1.pdf>
* The making of Mercenary: <https://sockmonsters.com/TheMakingOfMercenary.html>
* Skyfox: Apple User, Sep. 1985 <https://everygamegoing.com/larticle/Skyfox-000/40751>; COMPUTE! <https://atarimagazines.com/compute/issue73/review_skyfox.php>
* Gunship overview: <https://retroflightsim.blogspot.com/2014/04/gunship-1-overview.html>
* CRASH 64, Chuck Yeager's AFT: <https://crashonline.org.uk/64/yeager.htm>
* Revs deep dives: <https://revs.bbcelite.com/deep_dives/drawing_the_track_view.html>, <https://revs.bbcelite.com/deep_dives/summary_of_the_driving_model.html>
