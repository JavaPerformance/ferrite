# Release walkthroughs

Run the Studio checks against an extracted Linux desktop package. They require Python 3, Pillow and a working Vulkan driver. Every run makes its own project copies, settings, scripts, screenshots and logs under the output directory.

```sh
python3 tools/qualification/studio.py /path/to/extracted-package /path/to/results
```

The walkthrough composes and reopens a PT3 song, exports WAV and TAP, edits a sprite and checks the changed pixel inside its running game. It also exercises Help, closing and reopening a project, and launching Cinder Convoy with **Build & Run**. The UI runs headless with speaker audio disabled. On a test machine with several Vulkan drivers, select one through `VK_DRIVER_FILES`.

For the compiler, Game Kit, emulator and Studio unit suites, run `tools/verify-all.sh`. The release qualification record describes the native desktop and hardware checks. [Release qualification](../../docs/RELEASE-QUALIFICATION.md)
