# Ferrite Studio 1.0.0-rc.2

9 December 2026 · Release candidate

## Start here

Extract the complete desktop archive to a folder you can write to. Open `ferrite.exe` on Windows, `Ferrite.app` on macOS or `ferrite` on Linux. The package includes the compiler, language server, local MCP server, Game Kit, games, web player and offline manuals.

The new GitHub Actions workflow builds on native Windows x64, Linux x86-64, Apple silicon and Intel Mac runners. Each platform trains the Studio, compiler, language server and MCP server before the final build at optimization level 2 with fat LTO and the measured profile. The workflow packages the four stripped executables, records their hashes and produces a SHA-256 checksum file for the downloads.

For a five-minute introduction, copy the entire `games` folder, choose **File → Open project…** and open `anthology/wick-and-wicker/ferrite-game.toml` inside your copy. Choose **Build & Run**, click the Spectrum and press **Space**. Use **O/P** to select a lantern, **Space** to turn it and **Q** to release the moths. The project README explains the three rounds.

## What you can make

- Use the Music Studio tracker or piano roll to place notes with the mouse. Follow playback in the roll and scopes, or use the co-composer to audition and revise a phrase.
- Edit sprites and room maps in Graphics Studio. Import Aseprite atlas data or a Tiled map, preview the result on the Spectrum, and export it for your game.
- Build projects in C, compiled BASIC and Z80 assembly. Inspect source and register state in the debugger, run a routine test or trace the instruction that wrote a screen byte.
- Explore twenty editable games, including seven C, seven compiled BASIC and six assembly projects. Ten use the Game Kit. The alternate BASIC dispatcher for The Bell Below shows how to change one component in a mixed-language project.
- Play the separate bonus **Cinder Convoy**, a one-sector scrolling rover game. Its winning replay advances every two video frames on the emulated 48K and 128K, equivalent to 25 game updates per second at nominal 50 Hz.

The **Help** menu includes task help and the illustrated 200-page Studio Manual. Open `Programmers-Guide.html` in a browser for the programming exercises. AI clients can find the machine model, project conventions and a worked session in `AI-REFERENCE.md`.

## Compatibility in this candidate

| Area | Qualification |
|---|---|
| Linux x86-64 | Requires an x86-64-v2 CPU, Vulkan, D-Bus, libudev and ALSA. The glibc requirement depends on the build host. The local Gentoo build requires glibc 2.43. |
| Windows x64 | The native release build targets x86-64-v2 and uses the static MSVC runtime. Install a Vulkan-capable graphics driver. The archive includes `windows-smoke.ps1 -Desktop` for checking a real window and driver. |
| macOS | Choose the ZIP for Apple silicon or Intel. The app bundles MoltenVK and uses an ad hoc signature. A desktop Metal run and Developer ID notarization remain outstanding. |
| 48K sprites | The shipped Kit demos use two balls and a steerable ship on 48K. The five-ball-plus-ship 48K stress case remains open. The 128K demo uses the larger load. |
| Tape loading | Eleven known recordings use real-signal loading when fast loading is selected. |
| Studio and hardware | Physical two-monitor operation, a signed-in provider session and a new physical Spectrum run remain open. |

Local archives carry the ROM notice and a dependency licence inventory. The accompanying `SHA256SUMS` identifies the exact release files.
