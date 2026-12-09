# Working with an installed Ferrite Studio

Read the [Ferrite AI operator guide](AI-REFERENCE.md) first. It describes the guest Spectrum, host Studio and game project, and includes a runnable learning exercise. In an MCP session call `project_info({})` and `read_manual({"topic":"studio"})`. In the Studio use Help → Documentation → Studio and Spectrum.

Prefer a writable copy of the entire `games` directory for experiments. Its projects use neighbouring source folders. Follow the project's `ferrite-game.toml`, README and any local instructions. On macOS these resources live inside Ferrite.app/Contents/Resources and the tools are in Contents/MacOS. The AppImage keeps its resources under usr/share/ferrite and executables under usr/bin.

Keep game sources, screenshots, logs and test outputs local. Obtain the user's approval before enabling a remote model, sending project material elsewhere, publishing, writing to hardware or replacing an original. Leave API keys in the application's secure credential store. Use a private config for automation and `--no-audio` for headless runs.

The [Studio Manual](Ferrite-Studio-Manual.pdf) walks through the editors. The [Programmer's Guide](Programmers-Guide.html) documents the toolchain and Game Kit. Work on the Rust application itself requires the Ferrite source checkout and its root AGENTS.md.
