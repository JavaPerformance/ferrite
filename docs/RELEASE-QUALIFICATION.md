# Ferrite release qualification

## Scope of the claims

| Subject | What the evidence supports | Evidence |
|---|---|---|
| 48K Kit sprites | On the emulated 48K, the shipped asm, C and BASIC demos sustained a nominal 50 updates per second with five balls, a steerable ship and a playfield beginning at scanline 16. The 128K demo uses the same workload. | [Workload, detector and repeat command](kit/BEAMRACE-48K.md) |
| Glimmerwood | Frame cadence and tearing are separate measurements. The autoplay frame-budget test measures updates on 48K and 128K. Validation of other games or scenes needs their own trace. | [Game](../games/showcase/README.md), [display-fetch measurements](kit/BEAMRACE-48K.md) |
| Tape loading | Eleven particular recordings automatically use the real signal with the fast-load preference enabled. Each reached the sweep's 60-second play criterion. The full historical corpus and the targeted release retest have different denominators. | [Compatibility sweep](compat/SWEEP.md#release-behaviour-for-the-11-recordings-2026-12-09) |
| Accuracy | Cite the machine, test or photograph, visible exceptions and timing convention for a comparison. The included hardware test running in Ferrite exercises the emulator. A new physical run requires a named board and a photographed result. | [Suite results and photo comparisons](../README.md#how-accurate-it-is), [hardware test](../games/hwtest/README.md) |
| Compiler speed | Comparisons use the named program or corpus, option settings and T-state count. The blitter benchmark and the Glimmerwood 2 game step have different gains. | [Compiler measurements](compilers/MEASUREMENTS.md) |
| Time travel and Studio | Describe Ferrite's rewind, history and asset editors directly. Fuse supports RZX rollback, Klive supports reverse debugging and detachable panels, and DeZog supports reverse debugging with appropriate backends. Vortex Tracker II and Multipaint also cover tracker and graphics authoring. | [Ferrite history](studio/S4.md), [earlier tool and workflow research](studio/UX.md), [CRT comparisons and sources](studio/CRT.md) |
| Platform support | A Linux build, a Windows cross-build, a Windows desktop run and a signed macOS bundle are different qualifications. A rendered WebAssembly page is a separate target. | [Packaging and native checks](../tools/package/README.md) |

The existing tool survey covers several established emulators and IDEs. A versioned source comparison for Spectral, RetroArch cores and Zero is still open. Current release wording makes no priority or exclusivity claim.

## Candidate documentation and bonus game

The 200-page A4 Studio manual is built from the [workshops](manual/workshops.md), Studio and Kit documentation, and assembly routine contracts. This edition has 61 bookmarks and 443 index entries. It includes **File → Close project**, the Cinder Convoy exercise and the Library's first-run screen. The [Programmer’s Guide](PROGRAMMERS-GUIDE.md) opens as a single offline HTML file. All 433 links to headings resolved in the candidate. Use the [packaging instructions](../tools/package/README.md) to generate `dist/docs/Ferrite-Studio-Manual.pdf` and `dist/docs/Programmers-Guide.html` from a source checkout.

The [Cinder Convoy playthrough](../games/cinder-convoy/playthrough.py) exercises the supplied tape on the standard emulated 48K and 128K. It replays normal input through all three gates, scores 380 on delivery, restarts, exercises the three relay colours and reaches the loss screen. Both winning drives took 390 two-frame intervals between the first and last of 391 game updates. At a nominal 50 Hz that is 25 updates per second during these drives. The measurement excludes loading and the results screen.

| Emulated machine | First update (video frame) | Final update (video frame) | Intervals over two frames |
|---|---:|---:|---:|
| 48K | 200 | 980 | 0 |
| 128K | 197 | 977 | 0 |

The [standalone editable games ZIP builder](../tools/package/games.py) uses the same [project staging](../tools/package/anthology.py) as the desktop packages. Both model replays passed from a freshly staged copy in a path containing spaces. The tape's SHA-256 was `7873dfa61915e9f8672312960609dfa6772b4bd0de84b26aae4f99854ada0b1c`. Cinder is a bonus alongside the twenty anthology games. The Bell Below's BASIC dispatcher is an alternate edition. Together they make 22 tapes.

Two independent builds of the frozen games collection produced identical ZIPs. A fresh extraction in a path with spaces reproduced all 22 TAP files and their 22 debug maps byte for byte. Both the PDF and the HTML guide also reproduced byte for byte in a directory containing just their source inputs.

Run `python3 tools/qualification/anthology.py /path/to/extracted/games --mcp /path/to/ferrite-mcp` to replay the [recorded keyboard inputs](../tools/qualification/anthology). Candle Census, The Lost Postmark, Night Liaison and Rookery Weather reach loss, restart, victory and restart on the 48K. Shingle Treaty wins its four-route treaty and loses after twelve tides on the 128K. Hatch Number Nine completes all three watches, loses a crew member on a new watch and restarts on the 128K. Together these six replays check 28 milestones using matching debug symbols. The separate [Bell Below test](../crates/ferrite-games/tests/anthology_rescue.rs) covers the seventh C game and its BASIC dispatcher.

The headless Project Close walkthrough rebuilt Candle Census from source, closed it from the File menu, reopened it from Recent projects, and closed it again using the Project panel. With unsaved source changes, a separate run exercised Cancel, Discard and Save. The command-palette run checked that closing the game preserved an unrelated scratch document. The [close-project regressions](../crates/ferrite/src/ui/project/close_tests.rs) also exercise save failure and retry.

## Earlier candidate checks on 9 December

Both compiler configurations passed 505 tests. The 10,000-program fuzz test, 193 emulator/format tests and all 289 game tests passed. The music edit/save/reopen test and the sprite edit/export test passed. Both headless creative-workspace scripts completed, and the debugger tests stopped at the intended source statements in all three demo languages.

The final Studio application run passed 503 tests and failed three. The Studio libraries passed 360 and failed 39. All 42 failures involved a loopback server or socket that this sandbox prevented from opening. Native AI, HTTP and netplay qualification therefore remains open. The physical hardware and platform acceptance steps below require their respective environments.

## Creator release checks on 9 December

Both compiler configurations passed 505 tests. The 10,000-program fuzz run, 193 emulator/format tests and 305 game tests passed. Glimmerwood's release tapes matched byte for byte. The Studio libraries passed 360 tests. The final Studio suite passed 515, including the first-click regression, and ignored seven. All 42 remaining failures (39 library, three Studio) occurred while opening sockets denied by the sandbox. Real stdio MCP passed, and the build with both optional network features disabled compiled successfully.

The [games collection](../games/anthology/README.md) contains twenty distinct source projects, split across seven C, seven compiled BASIC and six assembly entries. All twenty booted from their tapes in Ferrite and accepted keyboard input through a complete win, a loss and a restart. The Bell Below's alternate build replaces its C dispatcher with a compiled BASIC function. A 48K replay compared 129 state checkpoints across three shifts and an unattended flood. The [integration test](../crates/ferrite-games/tests/anthology_rescue.rs) reproduces it.

On the 48K emulator, The Carbon Exchange and Pinwheel Foundry each made 1,500 simulation updates in 1,500 display refreshes in the entry and final editions. Both traces exercised input. The fetch check recorded zero split playfield cells and zero late playfields. The Carbon Exchange's final workload included four moving strips, two drums, a shear, drying and braking. The [assembly integration test](../crates/ferrite-games/tests/anthology_asm.rs) contains the inputs, deadlines and both machine timings. These claims apply to these games and workloads.

The Music Studio walkthrough entered nine melody, bass and kick events, saved and reopened an identical PT3, exported a WAV and booted the exported TAP on the 128K emulator. The Graphics walkthrough imported editable Aseprite and Tiled assets. After saving, reopening and rebuilding the edited sprite, one specified in-game pixel changed. Room traversal reached the imported exit after 186 input ticks. The native UI was rendered headlessly and paths were supplied at the file-dialog boundary.

An independent extraction put the game collection in a path with spaces, deleted Candle Census’s packaged build and used **Build & Run** in the Studio. This exposed an egui layout retry swallowing the first run command. After the fix, a single click rebuilt the same tape, entered the game and accepted the A key. The control-rule exercise failed after the deliberate edit and passed after restoration. Assembly and BASIC tapes from the same extraction also booted.

The print manual has 200 A4 pages. Studio Help includes searchable offline tasks, active-panel help, tips and the manual link. The [operator guide](studio/AI-REFERENCE.md) is available from repository and packaged AGENTS files, Studio Help and the standalone MCP server. A real stdio session retrieved all 94 lines, built a disposable 48K project and entered its running guest code. These checks used local fixtures and processes. Live external providers require separate authorization.

## Games collection check on 10 December

All 42 game, demo and hardware-test manifests built with `zxc build` from a source copy without build directories. Each manifest supplies instructions to Studio’s Controls panel. Rooms, Low Orbit, Tricks Gallery and the C edition of Glimmerwood include the inputs previously supplied by their Rust generators. A [regression test](../crates/ferrite-games/tests/playable_examples.rs) compares their standalone TAPs with the generator builds.

The games ZIP now includes the [twenty anthology games](../games/anthology/README.md), The Bell Below’s alternate edition, Cinder Convoy and [two short demos](../games/examples/README.md). Two independent local builds yielded identical ZIPs. Rebuilding all 24 projects after extraction reproduced their TAPs and debug maps byte for byte. These projects compiled without warnings. Six additional source-checkout projects emitted diagnostics about C pointer qualifiers. The C edition of Glimmerwood also emitted the compiler’s warning about calls from banked code into assembly.

The keyboard replays covered wins, losses and restarts across the anthology. All twenty games were also inspected at their opening and during play in Ferrite. The demo checks changed a lantern tile and inspected the resulting pixel in the emulated display, answered all five signals, edited the kick and tick rows and measured beeper output during play and silence after stopping.

## Native acceptance

Use a disposable project and record OS, Ferrite binary, display arrangement and observed result.

1. In Music Studio, click a note cell, choose a pitch, then enter another pitch on a different row and channel. Save the PT3 through the native picker. Open a fresh document, reopen the saved song and verify both notes and playback position. Compare a second PT3 export to the first.
2. In Graphics Studio, open an editable sprite with a configured assembler export. Change one visible pixel, save, reopen and inspect the same frame. Confirm that the emitted assembler bytes changed and that the project still builds.
3. While the game runs, choose **Workspace → Spectrum in separate window**. Drag the monitor to display two. Edit the song or sprite on display one, exercise the game input, then choose **Dock Spectrum** and check the editor state. A headless render cannot qualify native window movement or focus.
4. For a live AI check, use an explicitly approved provider with a synthetic musical brief and a disposable project. Record provider, success or failure and the ability to audition, discard and apply a new phrase. Keep credentials and session handles out of test records.
5. On Windows, extract the ZIP and run `.\windows-smoke.ps1 -Desktop` in PowerShell. Inspect the two images and the desktop log. On a Mac, run the SDK check and the packaging script, then open the resulting app on the target architecture. Record OS, graphics driver and version alongside the results.
6. On a physical Spectrum, load the hardware tape. Photograph the final screen and record machine model, attached hardware, tape interface, CODE and HW. A subsequent sprite test must run the actual demo tape on that machine.

Desktop packages include the 200-page Studio manual and searchable HTML Programmer’s Guide. Studio Help also has a first-game tutorial and context help for the active view.
