# Getting started with Ferrite

On Windows, extract the whole ZIP and open **`ferrite.exe`**. On Linux, extract the archive and run **`./install.sh`** inside the extracted folder. Open **Ferrite Studio** from your applications menu. For portable use, run **`./ferrite`** directly. On macOS, extract the ZIP and open **Ferrite.app**. Keep the package directories alongside the executables. Warp and native Sinclair BASIC are built into the Studio. You can use both without installing LLVM, Rust or a separate compiler. The Studio uses Vulkan for display.

| Platform | Requirements for this download |
| --- | --- |
| Windows x64 | Windows 10 or later, an x86-64-v2 CPU and a Vulkan-capable graphics driver. The MSVC runtime is linked into the executable. |
| macOS | Use the Apple silicon or Intel ZIP to match your Mac. The app targets macOS 11 or later and needs Metal. It includes MoltenVK. The Intel build targets x86-64-v2. |
| Linux x86-64 | An x86-64-v2 CPU, glibc, X11 or Wayland, the Vulkan loader and a driver for your GPU, plus ALSA, libudev, D-Bus and libxkbcommon. The release workflow uses Ubuntu 24.04. |

To check graphics discovery from the extracted folder, run `.\ferrite.exe --list-gpus` on Windows, `./ferrite --list-gpus` on Linux or `./Ferrite.app/Contents/MacOS/ferrite --list-gpus` on macOS. [Platform qualification](RELEASE-NOTES.md#compatibility-in-this-candidate)

**Ferrite BASIC** is our independent implementation of the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). Use the included `zxc` to compile a BASIC project to a Spectrum tape. The upstream `zxbc` compiler is optional and installed separately. [Boriel credits and licences](licenses/boriel/README.md)

Choose Project → New, pick a Game Kit template and save it in a folder you own. Choose Build & Run. Click the Spectrum picture to steer the ship with O, P, Q and A. The Game Kit demo draws five balls and the ship on both the 48K and the 128K.

![Cinder Convoy running on the 48K beside its editable C source](screenshots/cinder-convoy-studio.png)

Browse eight games in the [Library](screenshots/game-library.png), see an edited room running in [Graphics Studio](screenshots/graphics-rooms.png), or inspect all three AY voices in [Music Studio](screenshots/music-scopes.png).

The [Studio Manual](Ferrite-Studio-Manual.pdf) is a 200-page A4 book with illustrated workshops, programming references and a clickable index. The [Programmer’s Guide](Programmers-Guide.html) opens locally in a browser. It includes all three demo sources, the Kit register contracts and chapters on graphics, sound, debugging and release. In the app, Help includes the first-game tutorial. Tools opens Music Studio and Graphics Studio. Back to Studio returns to your project.

Each book pairs a complete workshop with a language or engine reference. Open the [C guide](Programming-Guides/Ferrite-C-Guide.pdf) to build Beacon Watch, the [BASIC guide](Programming-Guides/Ferrite-BASIC-Guide.pdf) for a tide gauge, or the [Game Kit guide](Programming-Guides/Ferrite-Game-Kit-Guide.pdf) for a steerable ship and the assembly register directory. All six user and reference chapters can also be read under **Help → Documentation**.

AI assistants can start with the [Ferrite operator guide](AI-REFERENCE.md). It includes the 48K hardware map, permission boundaries and a working project exercise. The same guide is available in Studio Help and through the bundled MCP server.

From a terminal, use `zxc build path/to/project` with the packaged compiler. In a copy of the included `games` directory, the three examples live under `kit/demo`, `kit/demo-c` and `kit/demo-bas`. Each builds a tape in its own `build` directory. Open that tape in Ferrite.

The [games collection](games/anthology/README.md) includes twenty original games and their editable C, BASIC or Z80 sources. Open a game’s `.tap` from its `build` folder to play, or open `ferrite-game.toml` in the Studio to explore and rebuild it. Copy the whole `games` directory to keep the shared source and Kit includes together. For a short first project, open [Lantern Signals or Pocket Rhythm](games/examples/README.md).

Two more projects are ready to play and edit. In [Cinder Convoy](games/cinder-convoy/README.md), drive a crawler through a scrolling 48K landscape. [Glimmerwood](games/showcase/README.md) is the Game Kit showcase. Load `games/showcase/build/glimmerwood.tzx` on the 128K to hear the AY soundtrack. Both games include their source and a standard TAP in their own `build` folder.

The Windows ZIP includes `windows-smoke.ps1`. In PowerShell, run `.\windows-smoke.ps1 -Desktop` from the extracted folder to build all three Kit demos, compare every game's rebuilt tapes with the packaged copies, render the 48K C example and test opening and resizing a native window. The script prints the path to its logs and screenshots.

[Release notes and platform support](RELEASE-NOTES.md) · [ROM distribution permission](ROMS-COPYRIGHT.txt) · [Dependency licence inventory](THIRD-PARTY-LICENSES.txt) · [Upstream notices](THIRD-PARTY-NOTICES.txt) · [LLVM notices](LLVM-NOTICES.txt)

## Licence

Copyright © 2026 Paul Anderson. Ferrite’s original software, documentation and example games use the [MIT licence](LICENSE). The Spectrum ROMs and third-party components carry their own notices. [ROM terms](ROMS-COPYRIGHT.txt) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
