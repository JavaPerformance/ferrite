# Studio workshops

## Find your way around the Studio

Open Ferrite and look for the machine model and speed in the status bar. The Spectrum display runs a whole machine. Clicking its picture sends input to the Spectrum. Clicking an editor puts your typing back in the tool. Try this distinction before typing anything you want to keep.

![The Silkwing project beside its running 48K game.](docs/manual/figures/project-workspace.png)

1. Open the Project tab. Find the source list, Build and Build & Run. A successful build creates the game's output files. Build & Run also starts the result on the emulated target.
2. Open Music Studio or Graphics Studio from Tools. The active editor takes the main working area. Use Workspace to place the Spectrum preview beside it. A flexible layout is especially helpful when the display is small.
3. Use Back to Studio to return to your code. To finish with the game, choose File → Close project. Open it again from Recent projects when you want to continue.

### Try it

Enter Music Studio, locate the tracker, and return to the source editor. Open it again and locate the pattern you left. If a game ignores input, click its picture before trying the controls again.

## Choose the machine you are making for

The 48K Spectrum has a 16 KiB ROM and 48 KiB of RAM. A 128K Spectrum keeps a 64 KiB logical address space and can page different RAM banks into it. A machine label therefore tells you something about storage, display and sound as well as memory size.

![The 128K memory budget shows the program's regions and bank usage.](docs/manual/figures/memory-map.png)

1. Decide which model a player needs. Select that model before building or loading the game. Keep separate records if you also support another model.
2. On the 48K, the Z80 shares a visible screen with the ULA. The bitmap starts at $4000 and occupies 6,144 bytes. The 768 colour bytes follow at $5800. A complete normal screen is 6,912 bytes.
3. On a 128K target, distinguish a logical address from its physical bank. Distinct objects can occupy $C000 at different times. A shadow display can also be selected independently of what the CPU sees at that address.

### Try it

Open Memory budget for a 48K build, then inspect a 128K project that uses banks. Locate the screen and the game in both. Record the model next to any performance figure you keep.

## Play and edit an anthology game

The collection ships playable tapes alongside their sources. Open the examples directory and find `games/anthology/README.md` to browse the twenty titles by language, machine and controls. For this exercise choose Wick and Wicker, a compiled BASIC game for the 48K Spectrum.

![Wick and Wicker at its title screen and at the six lanterns on the first dusk.](docs/manual/figures/anthology-wick.png)

1. Copy the games directory to a writable location so shared sources stay beside the projects. In Project choose Open and select `anthology/wick-and-wicker/ferrite-game.toml`. Choose Build & Run, click the Spectrum picture and press Space for keyboard control.
2. Press Space to turn the first lantern. Press P twice and turn the third. Press P twice more and turn the fifth. Press Q to ring the bell. Eight moths should pass the six cottages and the round number should become two.
3. Open `main.bas` in the Editor and find `safeShutter`. Add one to its return expression before MOD 2. Save and choose Build & Run again. The window signs reverse. Read the new pattern and lead the flock through it.

### Check your change

Choose Run all under Project → Tests. The old shutter expectations should now fail. Restore the original expression, save, and rerun the same tests to see all three pass. A packaged tape in the game's build folder lets you compare with the original if you kept your work in a copy.

To explore a game that mixes C with assembly, open the bonus project `games/cinder-convoy/ferrite-game.toml`. Build and run it, press M to deploy, then hold Q. The rover climbs the screen before the road begins to scroll. In `main.c` find the movement decision and follow its calls into `terrain.asm` to see how the road is drawn.

## Load a game from your collection

A tape contains a series of recorded blocks. A snapshot starts an existing machine state. A disk stays mounted and can accumulate writes from the running program. These three ways of opening a title give you different starting conditions.

![Choose Add a folder in the Library to browse tapes and snapshots on disk.](docs/studio/ux/library/library-w1200-01-first-run.png)

1. Open Library and choose a local folder you are allowed to use. Find a title by its name. Use the detail pane to check its format and machine.
2. Open a local tape. Watch the border and the tape position while it loads. Some games need the original timing of the recorded pulses. Use real-signal loading when an accelerated attempt misses the program.
3. Restart from the same beginning when comparing two emulator settings. A snapshot made halfway through the game gives a different comparison from starting the tape after reset.

### Try it

Make a note of the local filename, model, start action and controls needed to reach the first playable scene. Use the same sequence after changing the display preset.

## Draw and check a masked sprite

Start with an editable graphics asset. A sprite has a convention for what belongs to it and what the background should show through. Black ink can be part of the drawing. Treat transparency as a separate choice when defining the mask.

![Silkwing in the pixel editor, with the current frame magnified.](docs/manual/figures/sprite-editor.png)

1. In Graphics Studio select a sprite frame. Draw a small asymmetrical shape so that accidental mirroring or a shifted hotspot will be easy to see.
2. Edit its mask and set the hotspot. Inspect one corner that should show the background through the sprite. Then inspect an opaque interior pixel that has the same ink as the background.
3. Save the editable asset. Reopen it, select the same frame and export the sprite format expected by the game. Build the game and move the sprite over two differently coloured tiles.

### What to compare

Compare outline, position and colour at native size. If every edge moves by the same amount, look at the hotspot. If only part of the background disappears, inspect the mask at that pixel and the exported frame layout.

## Bring in an Aseprite animation

An atlas packs frames together. Its PNG alone tells you the colours; the companion JSON identifies frame rectangles, timing, trim offsets and animation tags. Keep both files together when moving the export.

![Silkwing’s tagged atlas in the import preview.](docs/manual/figures/atlas-import.png)

1. Export a short tagged animation from Aseprite as PNG plus JSON. Use uneven frame times and a standing pose with a fixed foot. These make timing and alignment easy to check.
2. In Graphics Studio open the Editor's Import menu and choose Aseprite animation. Select the JSON. Inspect the converted frames and the hotspot choice, including a slice pivot when present. Decide whether a new outline mask suits this sprite.
3. Import into the editor. Scrub the poses, save the asset, reopen it and audition the sequence. A 50 Hz tick lasts 20 ms. Frame holds of 40, 100 and 60 ms should become two, five and three ticks.

### What to compare

A trimmed drawing should stay at the corresponding position on its original canvas. Watch the foot against the same baseline. If the art needs special masking or attribute work, finish that work in the native editor before game export.

## Build a room from tiles

Start with a repeated wall tile and a floor tile. Designing a small room makes it easier to see whether the same tile is reused and whether the player can reach a doorway.

![The room editor combines an editable tile map with room tools.](docs/manual/figures/room-editor.png)

1. Paint a border and leave one deliberate opening. Place the start on walkable ground and check the direction of the exit.
2. Examine collision separately from the drawing. A tile that looks solid only stops the player if the engine's flags or collision rules say so.
3. Save your room, reopen it, then run from a known start and try the doorway. Record whether collision fails on approach, when passing the threshold, or on arrival in the next room.

### Try it

Move the start nearer the doorway so you can repeat the test quickly. Once the route works, restore the intended start and repeat the complete journey.

## Bring in a Tiled room

A tile map contains identities and objects as well as pixels. Use the original map and tileset to keep repeated tiles and authored placements editable in Ferrite.

![A Tiled room preview before creating its editable asset.](docs/manual/figures/tiled-import.png)

1. Start with a finite orthogonal TMJ map, its TSJ tileset and the referenced PNG. Keep their relative paths valid. Use the supported 8×8 or 16×16 tile size. Include an identifiable tile and a named point spawn or exit.
2. In Graphics Studio choose Editor, Import, Tiled room. Read the preview before importing. Check the canvas size, the tile corresponding to your landmark and where the point objects land. Resolve warnings about unsupported features before relying on the conversion.
3. Import into the editor, save the result as a native asset and reopen it. Change one repeated tile. Run from the chosen spawn and try the exit in the game's room system.

### What to compare

A picture of the room can look right even when collision or placement is wrong. Test a solid tile, an empty position and the doorway. Keep the source TMJ and TSJ so you can diagnose differences or repeat the import.

## Enter a two-channel phrase with the mouse

In an AY tracker, time runs down the rows. Channels A, B and C each hold a voice. A blank row can leave the preceding note sounding. The order list chooses which pattern plays next.

![The tracker lays out the three AY channels along the same time axis.](docs/studio/ux/u61/u61-tracker.png)

1. Open Music Studio and choose Tracker. Click the note field in channel A, then choose a pitch in the picker. Click a later row and add a second pitch.
2. Choose a bass sample and enter a lower note in channel B. Click Pattern to hear the current pattern. Try Song to include the order list. Stop before drawing a different phrase.
3. Use the PT3 save button. Reopen the module and check both notes by pitch, row and channel. Save Ferrite song text too if you want an editable text representation for version control.

### Try it

Make the first note sound longer in Piano roll. Watch which tracker cells changed. Then place an explicit note-off between two notes and compare the resulting silence.

## Give a rhythm its own voice

On an AY, a percussive sound can use short changes in noise, tone and volume. A drum in a tracker still consumes a channel while it plays. A stock 48K beeper has a different sound path and a different CPU cost.

![The piano roll shows the time occupied by notes on each channel.](docs/manual/figures/piano-roll.png)

1. In Piano roll select the channel for percussion. Open Sound, choose a drum or add one of the available drum instruments, then place a short hit on a row you can recognise.
2. Keep a melody running on another channel. Move the hit by one row. Listen for the change in timing while watching the playhead.
3. Open Samples and inspect the drum's ticks. Try a shorter high-volume portion, audition the instrument, then undo and compare. A sample is a changing set of AY controls, rather than a recording of a drum.

### Try it

Hear the same phrase with the 48K beeper preview and the 128K AY. Write down which elements survive the conversion. In a game, also measure the cost of producing the sound while drawing.

## Read a scope while the song plays

A waveform shows amplitude across time. A spectrum groups energy by frequency. A spectrogram repeats that frequency analysis across many instants. Use the three together when a note sounds right in one arrangement and disappears in another.

![AY channel scopes, spectrum, spectrogram and register readout.](docs/manual/figures/scopes.png)

1. Put a sustained note in channel A and a shorter note in B. Start the song and open Scopes. Select the target you want to hear and enable playback following.
2. Listen for the attack and watch which channel trace changes. Pause or use the frame control to inspect a particular moment. Consult the register display for tone, noise, mixer and envelope values.
3. Switch clocks or machine targets under Machines and compare the same passage. Keep the output level and listening conditions constant. A different chip clock can change the pitch for the same register period.

### Try it

Mute one voice for comparison in Machines. If the heard mix and the displayed analysis seem different, check the selected A/B target, mute state and whether you started the song transport or an instrument audition.

## Score title, stage and game over

A cue bank keeps several arrangements with a common set of numbered AY samples and ornaments. The title screen can establish a bass sound. A short game-over sting can use that very instrument with a different note order.

![The Cues view with a stage loop and game-over cue in the same bank.](docs/manual/figures/cue-bank.png)

1. Choose Cues and Create bank from this song. Give the cue a title. In New cue name enter Stage loop, click Add cue, then create Game over. Add notes to each in Tracker or Piano roll.
2. Enter a note using the same sample number in every cue. Change that sample in Samples. Select and audition each cue to hear how the common instrument changed while each melody stayed in place.
3. Save bank to a .fcues file, close the document and open that file. The selected cue and the shared sounds should return. Export cue bank .asm to put one PT3 player and all modules into the game.

### Call a cue

Use the label displayed beside the cue. Load HL with its address, call pt3_init, and call pt3_play once per interrupt. Renaming the cue leaves the game label intact. Use a cue's PT3 export when you want just that arrangement.

## Work with the co-composer

An editable draft lets you hear a phrase before changing the pattern. Begin with a short musical direction, the current machine target and the part that must stay fixed. Listen in context before accepting anything.

1. Open the co-composer from Music Studio. Pick an available generation route and review its options. The local algorithmic route can be used without signing in to a remote provider.
2. Specify rhythm, mood, register or instrumentation in the prompt. For instance, ask for a sparse low pulse, high falling answers and room for effects on channel C. Keep the seed locked when comparing settings; unlock it to explore variants.
3. Generate a phrase and audition it. Use phrase applies the result to the pattern. Discard leaves your current notes in place. Review the changed rows and save the result as you would any other edit.

### Working locally

A remote provider needs its own configuration and can receive the material you choose to send. Review the route and any Studio-window attachment before a request. A short local audition is sufficient to compare musical ideas.

## Choose a clean display before judging art

A CRT preset affects what you see without changing the game's screen bytes. Use the clean display when checking individual pixels. Switch to a period preset when evaluating the image a player might remember.

![Picture controls and tube settings are part of the Video menu.](docs/studio/ux/u41/u41-bezel-settings.png)

1. Choose a clean modern preset. Inspect one sharp edge on your sprite, then change to a period TV preset and look at that same edge.
2. Compare the bitmap and attribute cells if a coloured edge seems to bleed. On the Spectrum, eight pixels on a normal scan line can share a foreground and background colour. A composite display can also soften transitions.
3. Return to the same preset for before-and-after screenshots. Record the machine, filter and display scale when sharing an image with a tester.

### Try it

Look at a one-pixel pattern both in motion and paused. A still image answers a question about the stored picture. Movement and line timing answer different questions about how it displays.

## Trace a wrong colour to code

A standard screen has two possible causes for a wrong-looking point. The bitmap byte selects ink or paper for eight horizontal pixels, while the attribute byte selects the colours available in the whole 8×8 cell.

![The history tab can identify writes to a chosen address.](docs/studio/ux/s4/s4-08-history-tab-who-wrote.png)

1. Enable rewind history before reproducing the bad frame. Pause and right-click the point in the Spectrum picture. Choose Who coloured this cell? for the colour attribute when the shape is correct but the cell changes colour. Choose Who drew this pixel? when individual pixels are missing.
2. Read the recorded instruction and choose Go to write to inspect the event. On a 128K also check the displayed bank at that frame. A write at the same logical address in another bank belongs to different data.
3. Follow the instruction to its source where symbols exist. Change one suspected writer, rebuild, and repeat the same input. If history does not extend back to the write, start recording before the offending event.

### Try it

Write a bitmap byte from one routine and its colour from another. Confirm that the two searches show different instructions before using this technique on a complex scene.

## Debug a routine with a repeatable fixture

A routine-level test supplies an entry point, registers or typed arguments, initial memory, and expected results. It gives you a controlled way to explore a failure that may take minutes to reach during play.

![The debugger can take you from a stopped instruction to its source.](docs/studio/ux/18-source-tab-breakpoint.png)

1. In Project open Tests, run the routine tests and select a result. Read the failing expectation and the model, arguments and RAM setup used by its test file.
2. Use Debug this test to enter the routine with the test's own setup. Inspect the program counter, stack and changed bank before stepping. A failure in a later assertion will be reached by running forward from here.
3. Step to the store or return value you suspect. Compare actual state with the expected value in the test. Fix the source and rerun the same test, followed by neighbouring tests that exercise other inputs.

### Keep the evidence

Write down the routine name, failing input, before-and-after value and T-state count. A faster version must still satisfy its register and memory contract.

## Measure one repeatable frame

A frame budget is a deadline. To test a change, use a scene whose inputs you can replay. Record the model, active sprites, motion and background changes alongside the result.

![A frame timeline breaks down where the running game spent its time.](docs/studio/ux/21-frame-budget-and-timeline.png)

1. Capture a run through the busy part of the scene. Include player steering if that changes sprite overlap or how much of the background is redrawn.
2. Compare at least typical and worst-frame costs. On the 48K the nominal budget is 69,888 T-states. Interrupts, contended accesses and work outside the drawing routine also consume that budget.
3. Watch what the display fetched while the program wrote the picture. A complete state at frame end alone cannot reveal an earlier split sprite. Record missed deadlines and visible splits separately.

### Interpret a result

Ferrite's lighter 48K example and the original five-ball-plus-ship workload exercise different scenes. A successful run qualifies the named workload. Keep the six-sprite run and its original steering as a separate target.

## Save a disk with track information intact

A sector's payload is only part of a disk. Marks, sector layout and timing details can matter to the program reading it. Keep the original image available and choose a working-copy format appropriate to the disk.

1. Mount the disk in a Beta drive. Inspect its displayed name and write status. Make a deliberate, recognisable edit in the running program before you test saving.
2. Choose Save UDI… to create a working image of the mounted tracks. Wait for successful completion before ejecting. If writing fails, keep the mounted copy available and choose a writable destination.
3. Use Export TRD… when the consumer expects TR-DOS sectors. This conversion can discard track distinctions. Reopen the intended output and check a changed sector as well as any special marks the application needs.

### What to compare

A normal data sector and a deleted-data sector can contain identical payload bytes. A useful preservation test compares their marks too. Saving a working copy preserves what the emulator represents; retain the original archival image for details outside that representation.

## Deliver and try the playable build

A successful compile proves that there is a binary. A release test also checks that a player can open it, reach the game and use the advertised controls on every named target.

![The release panel offers several forms of a game's output.](docs/manual/figures/release-options.png)

1. Build from saved sources and inspect the output names and machine selection. Reset the target, load the tape you intend to distribute, reach the first interactive scene and test controls and sound.
2. For a web output, open the generated playable page from a local HTTP server. Check its initial model, keyboard input, touch controls where relevant and the transition from loading to play.
3. Keep screenshots of the starting scene alongside a note of the model, controls, expected sound and any limits. If physical Spectrum behavior is part of the claim, repeat the load on that machine.

### Before printing

Print the cassette inlay at actual size and check it against the case before cutting. Print this manual double-sided at the paper size shown by your PDF viewer. Its contents pages and bookmarks also work on screen.

## Choose controls before changing the game

Use Controls to find out which host input Ferrite sends to the machine. A Spectrum game may expect keyboard rows, Kempston joystick bits, a Sinclair joystick or a game-specific key arrangement. The game's own selection screen and Ferrite's input settings need to agree.

![The Controls panel keeps the input mapping visible.](docs/studio/ux/10-controls-tab.png)

1. Start a game and check its printed controls. If it offers an input menu, select a keyboard or joystick mode explicitly.
2. Click the Spectrum picture and test one direction and fire separately. A host key that works in the source editor may be sent to the Spectrum only while its picture owns focus.
3. Open the Controls panel, inspect the joystick and fire mapping, and repeat. Save the setting you want to reuse with the game. On a laptop, check that function keys are reaching Ferrite if a shortcut seems silent.

### Try it

Move left, release, then move right while holding fire. Checking the release between directions helps distinguish a missing binding from a held key that never cleared.

## Rewind to the first bad frame

Use rewind to answer when a failure started. Use source stepping to answer which instruction caused it. A long play session may contain many later symptoms of a single bad update.

![The history timeline lets you scrub through the captured session.](docs/studio/ux/s4/s4-06-scrubbed-back.png)

1. Play until the defect is visible. Pause or rewind promptly so that the preceding action stays inside the history available to this session.
2. Scrub backwards across the transition. Find the last good frame and the first one that looks wrong. Compare the game input, active room, sprite coordinates and displayed bank.
3. Return to the last good state and step or replay the same input. Continuing from a rewound moment may create a new future. Save an independent snapshot or recording when you need to preserve a particular run.

### Try it

Reproduce the same failure twice. If the two runs disagree, compare starting state and input before investigating the rendering code.

## Follow a playtest finding

The robot playtester can repeat actions and record observations on the emulator. A finding points to a moment worth inspecting. A game that deliberately pauses or changes the screen slowly can also trigger detection intended for a stalled scene.

![A recorded finding in the Playtest tab.](docs/studio/ux/s5/s5-03-findings.png)

1. Select a known project or tape and use a short reproducible run. Keep a record of the starting state, model, controls and inputs.
2. Open the findings for that run. Replay the moment in context. Check whether the game was waiting for a key, a timer or a loading block, or should have continued by itself.
3. For a real failure, save the shortest repeatable sequence and add an assertion for what you expect to happen. Use a fresh run to verify that the corrected game reaches the expected state.

### Try it

Compare a run through a menu with one that enters active play. Pick an observation that should differ, such as the room number or a moving actor's coordinate.

## Read a crash report

Start with the player's symptom and the last known good event. The instruction that finally failed might be acting on a pointer or return address corrupted much earlier.

![The crash report collects the recent execution context.](docs/manual/figures/crash-report.png)

1. Pause at the reported incident. Read its reason, program counter and evidence. Inspect the instructions immediately before the event and the active memory bank.
2. Open the source line, where available. Check the current stack pointer and any address read by the suspect instruction. Look for an earlier write to that address.
3. Reproduce the failure with the original model and input. Change one cause at a time. A deliberately unusual instruction, long load or temporary interrupt routine can look different from ordinary game code while working correctly.

### Try it

Use a small copy of a project while practising. Compare a routine with a normal return against one with a deliberately unbalanced stack, then restore the original source.

## Edit an attribute without moving a pixel

A Spectrum colour cell covers eight columns by eight rows. Changing ink, paper, bright or flash affects the cell. Editing the bitmap chooses which of the cell's two colours a pixel uses.

![The converter displays the colour decisions for a Spectrum image.](docs/studio/ux/u51/u51-converter.png)

1. Draw two shapes that share one cell. Give one shape a contrasting ink and inspect what happens to the other pixels in that same cell.
2. Compare the conversion preview with the unconverted art. Set the background deliberately and examine cells along the sprite outline. An outline that looks clean enlarged can disappear against a game's actual paper colour.
3. Export a screen and reopen it. Verify both the pixel shape and the colours. For a complete standard SCR the attribute plane follows the bitmap, so retaining only the first 6,144 bytes discards the colours.

### Try it

Move a small sprite one pixel at a time across a tile boundary. Watch which colour changes follow the moving bitmap and which remain attached to a fixed screen cell.

## Use the Studio with two displays

Keep the main creative task large and give the running game a window of its own when a second display is available. The emulator still needs to receive input independently of your editor.

1. Open the desired creator workspace. In Workspace choose the separate emulator monitor, then move that window with the operating system to the second display.
2. Click the running picture and try a game control. Return to a note field or pixel canvas and make one edit. Check that the edit went to the editor and that the running picture still follows the same project.
3. Bring the preview back into the workspace and use Back to Studio. If the display arrangement changes, reopen the preview or use the layout controls so that the project remains accessible on a single screen.

### Try it

Close the separate monitor while keeping the main application open. Check where the preview returns and whether the editor retains the current file and selection.

## Work safely with the AI Designer

The Designer can read its bundled operating guide using `read_manual` with topic `studio`. Ask it to consult that guide first. The installed guide and the source checkout’s `AGENTS.md` point a command-line assistant to the same instructions in `docs/studio/AI-REFERENCE.md`.

1. Open the intended project and select its machine model. Give the Designer a narrow task, for example to explain a particular frame-budget increase or locate the source writing an unexpected colour.
2. Review the selected route and what context accompanies the request. Use a local route for work that must stay on the machine. Only attach the Studio image when its contents are appropriate for the selected provider.
3. Review proposed changes before applying them. Build the project and repeat the original scene. Keep the source change only after the observed result meets the task you set.

### A concrete brief

“On the 48K, the player turns red when the ship crosses this tile. The bitmap shape remains correct. Find the routine that wrote the attribute, explain the intended mask and suggest a small test.” This brief gives the tool a model, a visible symptom and a checkable outcome.

## Open the right kind of machine state

Use a snapshot when you need the machine at a particular instant. A tape contains input for a loader, and an RZX recording contains a replay of inputs. Each answers a different question when someone reports a bug.

1. For a snapshot, open the file and inspect the model, display, registers and current instruction. Resume briefly to check whether it starts at a title screen, a menu or a game already in progress.
2. For a tape, reset the intended model, open the recording and observe the loading process. For an RZX, watch the progress of playback. If replay diverges, keep its original starting state and recording together.
3. To hand another developer a reproducible problem, keep the source or binary identity, target machine, initial state, and the shortest necessary inputs. A screenshot explains the symptom, but usually cannot reproduce the state.

### Try it

Capture a snapshot immediately before a troublesome input. Restore it twice. If pressing the same control produces two different results, check which devices, tape position or other external inputs are involved.

## Set up a storage expansion

Ferrite can emulate several interfaces with very different media. Select the hardware that matches the program, supply the appropriate firmware where required, and start with a working copy of a disk or card.

1. Open Machine and its hardware settings. A +3 DSK belongs in a +3 disk drive. A Beta disk uses the TR-DOS interface. A DivMMC game expects a compatible SD-card image. A Microdrive cartridge belongs to Interface 1.
2. Insert the working copy. Check the displayed drive or slot and read its directory in the guest system. A successful file-open operation alone does not prove the program selected the right drive.
3. Make a small test change before relying on the setup. Save, eject, reinsert the image and read the change back. Keep the original image and firmware separately from the writable copy.

### Try it

Record the machine, interface firmware, device slot and image filename. Restore that combination when comparing two implementations of the same program.

## Find a symbol across a project

Large games usually put the code that draws an object in a different file from the state that describes it. Use project-wide search to find the symbol, then open the definition and a call site side by side.

![Find in files returns locations across the project.](docs/studio/ux/editor/editor-05-find-in-files-1920.png)

1. Open a project and select its main source. Search for the name of the failing routine, asset label or message. Check the pathname of each result when names recur across languages.
2. Open the definition and inspect its generated declaration or assembly register contract where applicable. Use Go to symbol or the editor's split view to keep the call site available.
3. Make one local change, build and return through the first relevant diagnostic. When renaming a shared label, review every reference, including assembler text, asset exports and generated include files.

### Try it

Find the same Kit call in the C and BASIC demo sources. Compare the public name, argument order and inferred types with the contract in the reference section.

## Make a shareable answer to a timing question

The easiest report for a teammate to reproduce names one exact scene and one observation. A screenshot explains the appearance. A trace, runnable test or short replay makes the timing claim repeatable.

![The performance panel can compare two captured runs.](docs/studio/ux/s1/s1-01-ab-compare.png)

1. Pick a fixed start and repeat the input that makes the problem appear. Keep the machine model, build profile, clock and attached peripherals fixed.
2. Compare two builds at the same point. Read the update or routine time, frame deadline and RAM cost. A 128K bank copy or a 48K contended screen write may affect the whole frame beyond the named routine.
3. Record the before-and-after figures with the input and duration. If only a few frames miss their deadline, keep the worst-frame detail alongside the typical frame. Describe the change a player can actually see or hear.

### Try it

Ask another person to replay the same scene using only your note and files. Any extra instruction they need belongs in the reproduction record.
