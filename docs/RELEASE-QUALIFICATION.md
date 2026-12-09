# Ferrite release qualification

## Scope of the claims

| Subject | What the evidence supports | Evidence |
|---|---|---|
| 48K Kit sprites | On the emulated 48K, the shipped asm, C and BASIC demos sustained a nominal 50 updates per second with two balls and a steerable ship, all at or below scanline 40. The 128K demo uses five balls and the ship. | [Workload, detector and repeat command](kit2/BEAMRACE-48K.md) |
| Glimmerwood | Frame cadence and tearing are separate measurements. The autoplay frame-budget test measures updates on 48K and 128K. Validation of other games or scenes needs their own trace. | [Game](../games/showcase/README.md), [display-fetch measurements](kit2/BEAMRACE-48K.md) |
| Tape loading | Eleven particular recordings automatically use the real signal with the fast-load preference enabled. Each reached the sweep's 60-second play criterion. The full historical corpus and the targeted release retest have different denominators. | [Compatibility sweep](compat/SWEEP.md#release-behaviour-for-the-11-recordings-2026-12-09) |
| Accuracy | Cite the machine, test or photograph, visible exceptions and timing convention for a comparison. The included hardware test running in Ferrite exercises the emulator. A new physical run requires a named board and a photographed result. | [Suite results and photo comparisons](../README.md#how-accurate-it-is), [hardware test](../games/hwtest/README.md) |
| Compiler speed | Comparisons use the named program or corpus, option settings and T-state count. The blitter benchmark and the Glimmerwood 2 game step have different gains. | [Compiler measurements](compilers/PROGRESS.md) |
| Time travel and Studio | Describe Ferrite's rewind, history and asset editors directly. Fuse supports RZX rollback, Klive supports reverse debugging and detachable panels, and DeZog supports reverse debugging with appropriate backends. Vortex Tracker II and Multipaint also cover tracker and graphics authoring. | [Ferrite history](studio/S4.md), [earlier tool and workflow research](studio/UX.md), [CRT comparisons and sources](studio/CRT.md) |
| Platform support | A Linux build, a Windows cross-build, a Windows desktop run and a signed macOS bundle are different qualifications. A rendered WebAssembly page is a separate target. | [Packaging and native checks](../tools/package/README.md) |

The existing tool survey covers several established emulators and IDEs. A versioned source comparison for every competitor named in the roadmap, including Spectral, RetroArch cores and Zero, is still open. Current release wording makes no priority or exclusivity claim.

## Earlier candidate checks on 9 December

Both compiler configurations passed 505 tests. The 10,000-program fuzz test, 193 emulator/format tests and all 289 game tests passed. The music edit/save/reopen test and the sprite edit/export test passed. Both headless creative-workspace scripts completed, and the debugger tests stopped at the intended source statements in all three demo languages.

The final Studio application run passed 503 tests and failed three. The Studio libraries passed 360 and failed 39. All 42 failures involved a loopback server or socket that this sandbox prevented from opening. Native AI, HTTP and netplay qualification therefore remains open. The physical hardware and platform acceptance steps below require their respective environments.

## Creator release checks on 9 December

Both compiler configurations passed 505 tests. The 10,000-program fuzz run, 193 emulator/format tests and 305 game tests passed. Glimmerwood's release tapes matched byte for byte. The Studio libraries passed 360 tests. The final Studio suite passed 515, including the first-click regression, and ignored seven. All 42 remaining failures (39 library, three Studio) occurred while opening sockets denied by the sandbox. Real stdio MCP passed, and the build with both optional network features disabled compiled successfully.

The [games collection](../games/anthology/README.md) contains twenty distinct source projects, split across seven C, seven compiled BASIC and six assembly entries. All twenty booted from their tapes in Ferrite and accepted keyboard input through a complete win, a loss and a restart. The Bell Below's alternate build replaces its C dispatcher with a compiled BASIC function. A 48K replay compared 129 state checkpoints across three shifts and an unattended flood. The [integration test](../crates/ferrite-games/tests/anthology_rescue.rs) reproduces it.

On the 48K emulator, The Carbon Exchange and Pinwheel Foundry each made 1,500 simulation updates in 1,500 display refreshes in the entry and final editions. Both traces exercised input. The fetch check recorded zero split playfield cells and zero late playfields. The Carbon Exchange's final workload included four moving strips, two drums, a shear, drying and braking. The [assembly integration test](../crates/ferrite-games/tests/anthology_asm.rs) contains the inputs, deadlines and both machine timings. These claims apply to these games and workloads. The original five-ball-plus-ship steered 48K demo remains deferred.

The Music Studio walkthrough entered nine melody, bass and kick events, saved and reopened an identical PT3, exported a WAV and booted the exported TAP on the 128K emulator. The Graphics walkthrough imported editable Aseprite and Tiled assets. After saving, reopening and rebuilding the edited sprite, one specified in-game pixel changed. Room traversal reached the imported exit after 186 input ticks. The native UI was rendered headlessly and paths were supplied at the file-dialog boundary.

An independent extraction put the game collection in a path with spaces, deleted Candle Census’s packaged build and used **Build & Run** in the Studio. This exposed an egui layout retry swallowing the first run command. After the fix, a single click rebuilt the same tape, entered the game and accepted the A key. The control-rule exercise failed after the deliberate edit and passed after restoration. Assembly and BASIC tapes from the same extraction also booted.

The print manual has 200 A4 pages. Studio Help includes searchable offline tasks, active-panel help, tips and the manual link. The [operator guide](studio/AI-REFERENCE.md) is available from repository and packaged AGENTS files, Studio Help and the standalone MCP server. A real stdio session retrieved all 94 lines, built a disposable 48K project and entered its running guest code. These checks used local fixtures and processes. Live external providers require separate authorization.

## Native acceptance

Use a disposable project and record OS, Ferrite binary, display arrangement and observed result.

1. In Music Studio, click a note cell, choose a pitch, then enter another pitch on a different row and channel. Save the PT3 through the native picker. Open a fresh document, reopen the saved song and verify both notes and playback position. Compare a second PT3 export to the first.
2. In Graphics Studio, open an editable sprite with a configured assembler export. Change one visible pixel, save, reopen and inspect the same frame. Confirm that the emitted assembler bytes changed and that the project still builds.
3. While the game runs, choose **Workspace → Spectrum in separate window**. Drag the monitor to display two. Edit the song or sprite on display one, exercise the game input, then choose **Dock Spectrum** and check the editor state. A headless render cannot qualify native window movement or focus.
4. For a live AI check, use an explicitly approved provider with a synthetic musical brief and a disposable project. Record provider, success or failure and the ability to audition, discard and apply a new phrase. Keep credentials and session handles out of test records.
5. On Windows, extract the ZIP and run `.\windows-smoke.ps1 -Desktop` in PowerShell. Inspect the two images and the desktop log. On a Mac, run the SDK check and the packaging script, then open the resulting app on the target architecture. Record OS, graphics driver and version alongside the results.
6. On a physical Spectrum, load the hardware tape. Photograph the final screen and record machine model, attached hardware, tape interface, CODE and HW. A subsequent sprite test must run the actual demo tape on that machine.

Desktop packages include the 200-page Studio manual and searchable HTML Programmer’s Guide. Studio Help also has a first-game tutorial and context help for the active view.
