# Ferrite on the LilyGO T-Display-S3 AMOLED

The Ferrite ZX Spectrum core (`crates/zx`, cycle-exact: contention, floating bus, the
ULA picture drawn as the beam reaches each 8-pixel column) running on the ESP32-S3 board
of `/root/thingy`: ESP-IDF v6.1, Rust std, the shared C components for the display, the
USB link to `tools/keybridge` and the app switch. It is meant for `ota_1`, the C Spectrum
app's slot (CHIP-8 stays in `ota_0`).

**Status (2026-11-03):** builds, links and runs in Espressif's QEMU (Xtensa, both
cores, PSRAM), including the core self-test, both views, tape and snapshot loading, 48K
and 128K. **Not yet run on the board**: it was not connected to the PC during this work,
so nothing was flashed and there are no board timings yet; see "Performance" for
the instruction counts and the estimate.

## Layout

| Path | What |
|---|---|
| `CMakeLists.txt`, `sdkconfig.defaults` | ESP-IDF project (`ferrite`), shared `../../../partitions.csv` |
| `main/main.c` | C glue: starts amoled / hostlink / appswitch, buttons, the two tasks, FreeRTOS helpers |
| `main/CMakeLists.txt` | builds `rust/` with `cargo +esp`, links it, runs `rust/place_hot.py` |
| `main/ferrite.lf` | linker fragment: hot Rust functions in IRAM |
| `rust/src/app.rs` | core 1: input (keys, buttons, files, commands), emulation, pacing, statistics |
| `rust/src/display.rs` | core 0: framebuffer -> RGB565 -> QSPI DMA, changed lines only, both views |
| `rust/src/keymap.rs` | PC keys -> Spectrum keys / Kempston (same mapping as the C app) |
| `rust/src/alloc.rs` | global allocator: internal RAM or PSRAM by block size (`alloc` command) |
| `rust/src/selftest.rs` | core self-test against hashes from a known-good compiler |
| `rust/hot_functions.txt`, `rust/place_hot.py` | which functions go to IRAM, and the section renaming |
| `rust/examples/` | host tools: `hostbench`, `selftest`, `statehash`, `mk128` |
| `qemu/run.sh`, `main/qemu_stubs.c` | QEMU test build (display and USB stubbed, scripted input) |
| `qemu/profile.sh`, `qemu/tbprof.c`, `qemu/symbolize.py` | instruction profile per function / source line in QEMU |
| `qemu/test128.z80` | 128K snapshot: a 128 BASIC `PLAY` loop (AY), made by `examples/mk128.rs` |
| `proposals/` | core-crate change proposals (patch) and the toolchain miscompile reproduction |
| `flash.sh` | backup ota_1, write the app to ota_1, restore the C app |

## Toolchain

```sh
cargo install espup --locked          # espup 0.19.0
espup install -t esp32s3 -s -f ~/export-esp.sh   # Xtensa Rust 1.97.0.0 ("esp"), LLVM esp-21.1.3, rust-src
. ~/esp/esp-idf/export.sh             # ESP-IDF v6.1 (already installed)
python $IDF_PATH/tools/idf_tools.py install qemu-xtensa   # optional, for qemu/
```

The Rust part is a `staticlib` for `xtensa-esp32s3-espidf` (std, `-Zbuild-std`,
`--cfg espidf_time64`, see `rust/.cargo/config.toml`), linked into this ordinary
ESP-IDF CMake project; no `esp-idf-sys`/`esp-idf-svc` (their releases target IDF 5.x, and
this way the existing C components and IDF linker fragments are used directly). Rust std
runs on IDF's newlib (`CONFIG_LIBC_NEWLIB=y`; IDF 6 defaults to picolibc, which the Rust
target's `libc` bindings do not describe). `println!`, `Vec`/`Box`, `HashMap` and
`OnceLock` work.

**Toolchain bug:** the espup toolchain (rustc 1.97.0-nightly 8ea53bcd7, "1.97.0.0")
miscompiles the core *for x86_64*: `Timing::contention_table()` comes out with about a
third of the entries uninitialised (random, different on every run), so the host
emulation is wrong and nondeterministic from the first contended access.
`proposals/esp-toolchain-miscompile.rs` is a 30-line reproduction (`rustc +esp -O
--edition 2024 ...`: 8064 wrong entries; system rustc 1.99: 0). The Xtensa build is
not affected as far as tested: the firmware's self-test (below) matches the hashes of a
correct x86_64 build bit for bit. **Run the host examples with the system toolchain**
(`cargo +stable run --target x86_64-unknown-linux-gnu ...`), not with the `esp` one that
`rust/rust-toolchain.toml` selects.

## Build, flash, restore

```sh
. ~/esp/esp-idf/export.sh
cd /root/thingy/ferrite/ports/esp32
idf.py build                       # also runs cargo +esp build --release
./flash.sh /dev/ttyACM0 --boot     # backup ota_1 (first time), write ota_1, boot it
./flash.sh --restore               # put the C Spectrum back into ota_1
```

`flash.sh` writes only `ota_1` (0x420000) and, with `--boot`, `otadata`. Before the first
write it saves the current `ota_1` to `/root/thingy/backup/ota1-c-spectrum.bin` (read,
verified against the chip, sha256 next to it) and stops if that fails. Bootloader,
partition table and CHIP-8 (`ota_0`) are not touched. Hold both buttons 2 s (or
`keybridge --no-window --cmd switch`) to switch apps.

## Use

Same as the C app: `tools/keybridge` keys and files (`.tap .tzx .sna .z80 .szx`, and
whatever else Ferrite reads: `.pzx .csw .wav .scr .rom .rzx .zip`, `.dsk` (switches to the
+3); files up to the host link's 1 MB), BOOT tap = view (5:4 fill / pixel-perfect),
BOOT 1 s = reset, other button = Kempston fire, both 2 s = other app. Keyboard mapping as
in `spectrum/machine/zx_keymap.h`.

Commands (`keybridge --no-window --cmd ...`): `reset`, `fill`, `pixel`, `switch`, `48k`,
`128k`, `model ID` (16k 48k 128k plus2 plus2a plus3 pentagon tc2048), `stats`, `redraw`,
`selftest`, `selftest full`, `alloc` (see Memory). `contention on|off` of the C app does
not exist (Ferrite is always exact). Every 10 s the board logs:

```
ferrite: 48k 50.0 fps | emulation 8.84 ms/frame (max ..) | display 1.66 ms/frame (max ..: scan .., convert .., dma wait ..; N lines/frame) | idle wait .. | late .. | free int ..K psram ..K | stack ..
```

`emulation` = `run_frame` on core 1; `display` = core 0 per frame: `scan` (hashing the
framebuffer lines), `convert` (ARGB -> RGB565 for changed lines), `dma wait` (waiting for
the QSPI); `idle wait` = core 1 waiting for core 0; `late` = frames over the 20 ms budget.

## Architecture

```
core 1 (emu task, prio 5)                       core 0 (display task, prio 4)
tick (esp_timer, 1/frame_hz) -> keys, buttons
run_frame()  ............................ converts + sends the previous frame
wait "display idle"
files, commands (may reallocate the machine)
post framebuffer pointer, view  ----------------> hash 240 lines, send changed ones
```

* `zx::Machine` publishes a 352x296 ARGB frame and swaps two buffers per frame: during
  frame N+1 the beam draws into frame N-1's buffer, so the display reads frame N while
  core 1 already runs N+1. Core 1 waits for the display before starting N+2 and does
  anything that can write or free the published buffer (file load -> redraw, model
  change) only while the display is idle.
* Display: each output line keeps a 64-bit hash (FNV-1a + sum) of the framebuffer line
  it shows; changed lines are converted into the amoled component's DMA strips
  (536x16) and sent in runs (one CASET/RASET window per run, gaps of up to 3 clean lines
  are sent along). Fill view: framebuffer lines 48..240 scaled 5:4 to 240 lines, 352
  columns scaled to 440 + 48 columns each side repeating the outermost border pixel
  (border effects are visible, unlike the C app's solid side bars). Pixel view: lines
  24..264, 1:1, centred, 92 columns of border extension each side.
* Sound: no speaker; beeper/AY/tape volume 0 and a 1001 Hz sample rate make the
  synthesis nearly free; the samples are taken and dropped every frame.
* Self-test at boot (`rust/src/selftest.rs`, ~0.6 s plus the kernel set-up): 60 frames of 48K power-on hashed against
  a known-good build; `selftest full` adds 128K boot, 128K+AY (`qemu/test128.z80`),
  `hello.tap` through the ROM loader and Horace (TZX). All pass in QEMU.

## Memory layout

| What | Where | Size |
|---|---|---|
| Hot code: `Z80::step_impl`, `exec<Bus,0>`, `exec_prefix`, `exec_cb`, `exec_xycb` x2, `accept_int`, `Video::draw_until`, `Machine::run_frame`, `Machine::end_frame`, `Bus::read_port/write_port/update_speaker`, display hash/convert | IRAM | ~117 KB of 187 KB IRAM text |
| Other code + rodata (ROMs, tables) | PSRAM (XIP: `CONFIG_SPIRAM_XIP_FROM_PSRAM`, copied from flash at boot; the shared bootloader runs the flash in DIO mode) | 1.3 MB |
| `Machine` struct (registers, bus state) | internal (heap) | 6.3 KB |
| DMA strip buffers (amoled component) | internal | 2 x 17 KB |
| Memory pages (ROM 4 + RAM 8 + 4 extra) | PSRAM | 256 KB |
| Framebuffers (work + published) | PSRAM | 2 x 416 KB |
| Contention table, ULA column times and keys | PSRAM | 140 KB + 3 x 52 KB |
| Caches | I 32 KB, D 64 KB (32-byte lines) | |
| Free after start (QEMU) | internal 85-93 KB, PSRAM ~5.5 MB | |

Hot functions are chosen by demangled name in `rust/hot_functions.txt`; `place_hot.py`
renames their sections to `.ferrite_hot` (literal pools to `.iram1.*`, below the code,
for `l32r`) in a copy of the library named `libzz_ferrite_rust.a`; `main/ferrite.lf`
maps `.ferrite_hot` of that archive to IRAM. The name sorts after `libxtensa.a` in the
generated script, which keeps libxtensa's exception handlers within `j` range of the
vectors (with `.iram1.*` the link fails) and keeps the memory protection's aligned
IRAM/DRAM split.

`alloc` shows where the framebuffer is and the free RAM; `alloc LO-HI,...` puts heap
blocks of those sizes (bytes) in internal RAM while 40 KB stay free, and rebuilds the
machine (power cycle) so the next allocations follow it, e.g. `alloc 52096-52096` for the
ULA's per-column tables, `alloc none` / `alloc default` to go back. Meant for measuring
on the board which PSRAM data costs most.

## Performance

QEMU with `-icount shift=2` counts instructions: "ms" below = executed instructions at
250 M/s (IPC 1). The C emulator was built the same way (its own sources, the same
stubs) to calibrate: it needs 3.6 ms here and 5.8-6.5 ms on the board.

| Workload (emulation, core 1) | Ferrite | Ferrite + HALT patch | C emulator |
|---|---|---|---|
| 48K BASIC, idle | 8.84 ms (2.2 M instr.) | 9.01 | 3.61 |
| 48K `hello.tap` running (mostly `PAUSE` = HALT) | 10.99 | **1.89** | 3.68-3.81 |
| 48K Horace Goes to the Tower (game) | 9.81 | 10.08 | 4.35 |
| 128K menu, idle | 7.98 | - | (48K only) |
| 128K BASIC `PLAY` loop (AY) | 9.08 | - | - |
| Display (core 0): hash 240 lines | 1.66 | | |
| Display: full redraw (all lines converted) | ~9.4 | | |

Ferrite executes 2.2-2.9x the C emulator's instructions per frame. At the C app's
effective rate on the board (~150 M instructions/s) that is ~15 ms (idle BASIC), ~16 ms
(128K PLAY), ~17 ms (Horace) and ~19 ms (HALT-heavy) per 20 ms frame: probably 50 fps,
with little margin, and only if the PSRAM-resident data (Z80 memory, ULA tables) and
the display streaming the frame from PSRAM on the other core do not slow core 1 more
than the C app's internal-RAM data. **To be measured on the board.** The display: the
QSPI at 40 MHz needs ~12.9 ms for a full 536x240 frame, overlapped with the conversion;
typical frames send a few lines.

Profile (`qemu/profile.sh`, 48K idle BASIC, 2.34 M instructions per frame): 29%
`step_impl` (opcode fetch through `Bus::fetch`), 23% `exec<Bus,0>`, 18%
`Video::draw_until` (~31 instructions per 8-pixel column even when nothing changed, 13 K
columns per frame), 13% `run_frame`'s per-instruction checks, 5.5% `exec_xycb<IY>`. In
`hello.tap` (HALT) each 4-T-state HALT cycle costs ~165 instructions through the full
`run_frame` -> `step_impl` -> `fetch` path, 17.5 K of them per frame.

## Known gaps

* Not verified on the board (display, buttons, keybridge, timings): see Status.
* No fast-forward while a non-standard tape plays in real time (standard blocks load
  instantly through the ROM trap, as in the C app).
* Start-up takes ~3 s longer than the C app: the band-limited-step kernel of zx-sound is
  computed in f64 at the first `Machine::new` (no double-precision FPU on the S3), plus
  the 60-frame self-test.
* Loading a tape costs one long frame (the ROM trap pokes the block; ~0.3 s of
  instructions in QEMU).
* Timex hi-res (512 px) is shown at 256 px.

## Core-crate proposals

See the report / `proposals/`. `proposals/zx-halt-fast-forward.patch` (zx: `Bus::halt_until`,
`Machine::halt_skippable`): runs a halted CPU's M1 cycles to the end of the frame in one
go when no interrupt/NMI can come and nothing observes M1. Exact: per-frame hashes of the
whole machine state and the picture are identical to the unpatched core for 7 workloads x
3000 frames (48K/128K boot, hello.tap, three games, the 128K AY snapshot); `zx` tests pass.
