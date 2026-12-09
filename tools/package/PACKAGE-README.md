# Getting started with Ferrite

On Linux, extract the whole archive and run `./ferrite`. On Windows, extract the ZIP and open `ferrite.exe`. On macOS, open Ferrite.app. The Studio uses Vulkan for display. Keep the package directories alongside the executables.

Choose Project → New, pick a Game Kit template and save it in a folder you own. Choose Build & Run. Click the Spectrum picture to steer the ship with O, P, Q and A. The Game Kit demo draws two balls and the ship on 48K, or five balls and the ship on 128K.

The [Studio Manual](Ferrite-Studio-Manual.pdf) is a 200-page A4 book with illustrated workshops, programming references and a clickable index. The [Programmer’s Guide](Programmers-Guide.html) opens locally in a browser. It includes all three demo sources, the Kit register contracts and chapters on graphics, sound, debugging and release. In the app, Help includes the first-game tutorial. Tools opens Music Studio and Graphics Studio. Back to Studio returns to your project.

AI assistants can start with the [Ferrite operator guide](AI-REFERENCE.md). It includes the 48K hardware map, permission boundaries and a working project exercise. The same guide is available in Studio Help and through the bundled MCP server.

From a terminal, use `zxc build path/to/project` with the packaged compiler. In a copy of the included `games` directory, the three examples live under `kit/demo`, `kit/demo-c` and `kit/demo-bas`. Each builds a tape in its own `build` directory. Open that tape in Ferrite.

The [games collection](games/anthology/README.md) includes twenty original games and their editable C, BASIC or Z80 sources. Open a game’s `.tap` from its `build` folder to play, or open `ferrite-game.toml` in the Studio to explore and rebuild it. Copy the whole `games` directory to keep the shared source and Kit includes together.

The Windows ZIP includes `windows-smoke.ps1`. In PowerShell, run `.\windows-smoke.ps1 -Desktop` from the extracted folder to build all three Kit demos, rebuild and compare all twenty games and the extra BASIC edition, render the 48K C example and test opening and resizing a native window. The script prints the path to its logs and screenshots.

[ROM distribution permission](ROMS-COPYRIGHT.txt) · [Dependency licence inventory](THIRD-PARTY-LICENSES.txt)
