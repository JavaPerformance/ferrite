# zx-beta

The Beta 128 disk interface (TR-DOS): the disk system of the Pentagon 128 and
most Russian / Eastern European Spectrum clones, and the Beta 128 add-on for
the 48K and 128K. A WD1793 (КР1818ВГ93) controller with four drives, the
TR-DOS ROM paging, and TRD / SCL / UDI / FDI disk images. No dependencies, no
`unsafe`.

**The TR-DOS ROM is not included.** It is © Technology Research Ltd and not
ours to distribute; the user supplies a 16 KB image (TR-DOS 5.03, 5.04T, 5.05,
...). Nothing in this crate or its tests embeds or copies one.

```rust
use zx_beta::{Beta128, Disk};

let mut beta = Beta128::new(std::fs::read("trdos.rom")?, 3_500_000);
let (disk, _format) = Disk::open(&std::fs::read("demo.scl")?)?; // TRD/SCL/UDI/FDI
beta.insert(0, disk);
// each M1:   if beta.m1(pc, rom48_selected) { opcode from beta.rom() } else { as usual }
// memory:    while beta.active(), 0x0000-0x3FFF reads beta.rom()
// I/O read:  if let Some(v) = beta.port_read(port, t) { v } else { other devices }
// I/O write: beta.port_write(port, v, t);
// saving:    if beta.disk(0).is_some_and(|d| d.modified()) { write beta.disk(0).unwrap().to_trd() }
```

## API

| Item | Purpose |
|---|---|
| `Beta128::new(rom, cpu_hz)` | 16 KB ROM (padded with FF / cut if not), CPU clock that `t` counts. Starts as after `reset`. |
| `reset()` | Machine reset: TR-DOS paged out (in with auto-boot), system register cleared, so the WD1793 is held in master reset until TR-DOS writes port FF. Disks and head positions stay. |
| `m1(pc, basic_rom_selected) -> bool` | Paging hook for every M1 cycle; returns whether TR-DOS is mapped for this fetch. |
| `active()`, `set_active(on)` | TR-DOS ROM paged in (set: snapshots, "reset to TR-DOS"). |
| `rom()` | The 16 KB ROM to map at 0x0000-0x3FFF while active. |
| `port_read(port, t) -> Option<u8>` | `Some` only while active and for one of its ports. |
| `port_write(port, v, t) -> bool` | `true` when it was one of its ports (only while active). |
| `advance(t)` | Run the controller to `t` without a port access (call before `insert` / `eject`, which otherwise act at the time of the last access). |
| `insert(drive, disk)`, `eject(drive)`, `disk(drive)`, `disk_mut(drive)` | Drives 0-3 = A-D. |
| `activity() -> Option<usize>` | Drive light: the selected drive while its motor runs (HLD). |
| `drive_cylinder(drive)` | Head position, for a track display. |
| `set_drive_connected(drive, on)` | All four drives are on the cable by default; an absent one gives no TRACK 00, index or WP. |
| `set_autoboot(on)` | The Beta 128's auto-boot switch: `reset` pages TR-DOS in, so the machine boots the disk. |
| `magic()` | Magic button: pages TR-DOS in; the machine then raises an NMI (TR-DOS's handler at 0x0066). |
| `set_port_decoding(PortDecoding::{Partial, Full})` | See "Ports". |
| `intrq()`, `drq()`, `peek_status(t)` | Lines and status for a debugger (no side effects). |
| `registers()`, `set_registers(&r, t)` | System/status/track/sector/data/command registers (SZX `B128` block, save states). |
| `Disk::open(bytes) -> (Disk, ImageFormat)` | Detects SCL (`SINCLAIR`), UDI (`UDI!`), FDI (`FDI`), else TRD. |
| `Disk::from_trd`, `from_scl`, `from_udi`, `from_fdi` | `Result<Disk, String>`. |
| `Disk::blank(tracks, sides)` | Unformatted disk for FORMAT. Note the order: tracks first (unlike `zx_fdc::Disk::blank(sides, tracks)`). |
| `Disk::new_trdos(tracks, sides, label)` | Empty formatted TR-DOS disk (as FORMAT leaves it). |
| `to_trd()`, `to_udi()` | Save. TRD is what users expect; UDI keeps every raw byte (non-standard formats, deleted marks, CRC errors). |
| `modified()`, `clear_modified()`, `write_protected()`, `set_write_protected()` | |
| `cylinders()`, `sides()`, `read_sector(cyl, side, r)` | Geometry, raw sector access. |
| `catalogue() -> Vec<FileEntry>`, `info() -> Option<DiskInfo>`, `file_data(&entry)`, `add_file(...)` | TR-DOS file system, for a file browser / drag-and-drop. `FileEntry::display_name()` gives `NAME    <B>`. |
| `trdos::build_scl(files)` | Build an SCL archive (tests, export). |

`Beta128` and `Disk` are `Clone + Debug` (save states can clone them).

## Integration contract

Everything the machine (`crates/zx`) has to do, exactly:

1. **Construction.** `Beta128::new(rom, cpu_hz)` with the clock the
   machine's T-states count: 3 500 000 on the Pentagon and 48K, 3 546 900
   on the 128K/+2. All disk timing (rotation, DRQ rate, step rates) is
   derived from it. Typical models: Pentagon 128 (built in), 48K/128K/+2
   with the Beta 128 add-on. (The +2A/+3 cannot take a Beta 128; if wanted
   anyway, "48 BASIC selected" there means ROM 3.)
2. **M1 cycles.** In `Bus::fetch` (every opcode byte the Z80 fetches with
   M1: prefixes and the opcode after CB/DD/ED/FD, HALT NOP cycles, the NMI
   acknowledge), *before* reading the byte:
   `let dos = beta.m1(addr, basic_rom_selected);` where
   `basic_rom_selected` is `true` on a 48K and `7FFD & 0x10 != 0` on the
   128K/+2/Pentagon. If `dos` differs from the current mapping of slot 0,
   remap slot 0 to `beta.rom()` (read-only) or back to the 7FFD ROM, then
   read the opcode from the new mapping. Comparing a cached bool is enough:
   `m1` only changes the state at a 3Dxx fetch (48 ROM selected) or a fetch
   at 0x4000 and above. The interrupt acknowledge cycle (`int_ack`) does not
   go through `m1`. The DD CB d op displacement/opcode reads are plain reads
   and must not call `m1` either.
3. **Memory.** While `beta.active()`, slot 0 is TR-DOS whatever 7FFD bit 4
   says (writing 7FFD from TR-DOS does not page it out; the Pentagon and
   Fuse/Unreal behave so). Writes to slot 0 are ignored. The TR-DOS ROM is
   uncontended like any ROM. Data reads of 0x3D00-0x3DFF do not page.
4. **I/O.** On every `Bus::input`, call `beta.port_read(port, now)` where
   `now` is the absolute T-state of the I/O cycle (`frame_base + t`, the
   same time the machine uses for its other peripherals) and, if it
   returns `Some(v)`, put `v` on the bus (ANDed with anything else that
   also drives it, e.g. the AY on a mirrored port, if bus conflicts are
   modelled). On every `Bus::output`, call `beta.port_write(port, v, now)`.
   Both return quickly when TR-DOS is not paged in, so they can be called
   unconditionally; the Kempston joystick at 0x1F stays the machine's
   whenever they return `None`. The Pentagon's floating bus (none) and
   7FFD decoding are untouched: no Beta port has A1 = 0.
5. **Time** must be monotonic and absolute (`u64`). The controller is
   evaluated lazily at each access, so there is nothing to call per frame;
   call `beta.advance(now)` before `insert` / `eject` if the change should
   happen at a precise time. When a save state is loaded, restore the
   cloned `Beta128` together with the machine clock.
6. **Reset** (power-on and reset button): `beta.reset()`. With
   `set_autoboot(true)` this pages TR-DOS in, so the CPU starts at TR-DOS's
   0x0000, which initialises and runs `boot` from drive A (the Beta 128
   auto-boot switch; the Pentagon's "reset to TR-DOS" / the 128K's "boot
   from disk" option). Without it, the user enters TR-DOS with
   `RANDOMIZE USR 15616` (from 48 BASIC or 128 BASIC) or the program does.
7. **Magic button (optional):** `beta.magic()` then `cpu.nmi()`.
8. **Snapshots.** SZX `B128`: flags bit 2 "paged" = `active()`, bit 3 =
   `autoboot()`; registers via `registers()` / `set_registers()`; the
   TR-DOS ROM itself is user-supplied. Save states can simply clone the
   `Beta128` (disks included).
9. **Saving disks.** `beta.disk(n)` → `modified()` → `to_trd()` (or
   `to_udi()` for images that do not fit TRD, e.g. after a copy-protection
   loader formatted odd tracks); `clear_modified()` afterwards.
10. **Fast/JIT engines** that do not call `Bus::fetch` per opcode must
    either run the interpreter while `active()` (TR-DOS code is in ROM, so
    entering it always goes through a fetch at 3Dxx) or reproduce rule 2;
    their I/O paths must call `port_read`/`port_write` with the absolute
    time. A turbo mode that runs the CPU faster than `cpu_hz` must still
    pass times in base-clock T-states, or disk transfers will see a faster
    CPU (harmless) but also faster seek/rotation timeouts in software.

## Paging rule

The Beta 128 latches its ROM-select flip-flop on M1:

* An M1 cycle with A8-A15 = 0x3D (0x3D00-0x3DFF) while the 48 BASIC ROM is
  selected sets it, and **the opcode of that very fetch comes from TR-DOS**
  (TR-DOS entry points 0x3D00 command line, 0x3D03 command from BASIC,
  0x3D13 function call, 0x3D2F the `RET` programs use to reach TR-DOS
  routines such as `OUT (C),A : RET`).
* An M1 cycle at 0x4000-0xFFFF clears it (that opcode comes from RAM as
  always). Anything else leaves it alone: TR-DOS stays paged while it runs
  anywhere in 0x0000-0x3FFF, including RST 0x38 and its own calls back into
  the 48 ROM, which go out through a `RET` in RAM (0x5CC2) and come back in
  through 0x3D2F.
* With the 128 editor ROM selected (7FFD bit 4 = 0), a fetch from 3Dxx does
  nothing.

## Ports

Only while TR-DOS is paged in. The Beta 128 decodes A0 = A1 = 1, then A7:
0 selects WD1793 register A6 A5, 1 the system register. `PortDecoding::Full`
(Fuse, MAME's Pentagon) accepts only the exact low bytes.

| Port | Read | Write |
|---|---|---|
| 0x1F | status (clears INTRQ) | command |
| 0x3F | track | track |
| 0x5F | sector | sector |
| 0x7F | data (clears DRQ) | data (clears DRQ) |
| 0xFF | bit 7 INTRQ, bit 6 DRQ, bits 0-5 = 1 (open bus) | system register |

System register (write-only, cleared at reset): bits 0-1 drive A-D; bit 2
/MR, 0 holds the WD1793 in master reset (command register 03, sector
register 1, NOT READY reset; going to 1 runs RESTORE 03); bit 3 HLT (head
engaged; 0 also forces the controller's index input active, which TR-DOS
uses to bit-bang index pulses so that the head unloads after 15 of them
when there is no disk); bit 4 side, 0 = side 1 (TR-DOS writes 0x3C | drive
for side 0, clears bit 4 for side 1); bit 6 /DDEN, 0 = MFM, 1 = FM; bits 5
and 7 unused.

Wiring of the controller's other pins, as on the Beta 128: **HLD** (head
load output) switches the selected drive's motor *and* is the **READY**
input, so READY means "head loaded", not "disk present"; INTRQ and DRQ only
reach the CPU through port FF (no interrupts); the 1 MHz clock (8 MHz / 8)
sets the step rates and delays; TRACK 00, index and write protect come
from the selected drive.

## WD1793

All commands of the 1793 (side compare variant: the 1795/1797 side output
is not used by the Beta 128):

| Command | Notes |
|---|---|
| Restore `0000hVrr` | TR = FF, DR = 0, then the seek loop: steps out until TRACK 00, TR = 0. 255 steps without TRACK 00: seek error. |
| Seek `0001hVrr` | Steps until TR = DR, updating TR; stepping out with TRACK 00 active stops at TR = 0. |
| Step / Step In / Step Out `001uhVrr`, `010u...`, `011u...` | One pulse (previous direction / in / out); `u` updates TR before the step. The head stops at cylinder 0 and 85. |
| Read Sector `100mSEC0` | C = 1 compares the ID's side LSB with S. Data mark within 43 bytes (30 FM) of the ID or RNF. Record type (status bit 5) for F8/F9 marks. Data CRC error: data transferred, then CRC, command ends (also with `m`). `m`: sector register incremented, next sector searched, ends with RNF past the last one. |
| Write Sector `101mSECa` | WP checked first. DRQ when the ID passes; the first byte must be in DR before the end of gap 2 (22 bytes, 11 FM) or lost data and nothing is written. Then 12 x 00 (6 FM), A1 A1 A1 + FB/F8 (`a`), the data (a missing byte is written as 00 with lost data), CRC, one FF. |
| Read Address `11000E00` | Next ID field passing the head: 6 bytes C H R N CRC CRC via DRQ, CRC checked, C copied into the sector register. |
| Read Track `11100E00` | Every byte from index pulse to index pulse (6250 MFM / 3125 FM). |
| Write Track `11110E00` | WP checked; DRQ at once; DR must be loaded before the index pulse or lost data, nothing written. Writes index to index. MFM: F5 = A1 sync (CRC preset), F6 = C2 sync, F7 = two CRC bytes; FM: F7 CRC, F8-FB and FE address marks with CRC preset, FC index mark. Missing bytes: 00 and lost data. |
| Force Interrupt `1101iiii` | Terminates any command (busy off, status bits kept; idle: Type I status). i0/i1: INTRQ on READY (= HLD) rising/falling, i2: INTRQ at every index pulse, i3: immediate INTRQ that status reads do not clear (the next command load does); D0 no interrupt. |

Status: Type I layout (not ready, write protect, head loaded = HLD AND HLT,
seek error, CRC, track 0, index, busy) after Type I commands and Force
Interrupt when idle; Type II/III layout (not ready, write protect, record
type, RNF, CRC, lost data, DRQ, busy) after the others. NOT READY, WP, head
loaded, track 0 and index are live; the rest are latched. INTRQ is set at
the end of every command and cleared by a status read or a command load.

### Timing model

* Clock: absolute CPU T-states at `cpu_hz`. Positions on the disk are
  kept as absolute 32 µs units (one MFM byte cell; 112 T at 3.5 MHz,
  113.5 T at 3.5469 MHz) and converted exactly, so there is no drift.
* Rotation: 300 rpm, 6250 MFM byte cells per revolution, index pulse 4 ms
  wide at the start of every revolution, every drive in the same phase. The
  disk is only seen turning while its motor runs: HLD active, drive
  selected, a disk in it. No disk: no index pulses (TR-DOS detects "No disk"
  by that).
* Sector positions are those of the stored raw track, so interleave and
  rotational latency are real: TR-DOS-formatted tracks have a sector every
  368 bytes (11.8 ms) in the order 1, 9, 2, 10, ... 8, 16.
* Command execution starts 12 µs (FM 24 µs) after the command write; BUSY
  is set at once.
* Step rates 6, 12, 20, 30 ms (r1 r0 at 1 MHz); head settling for V and the
  E delay 30 ms; then HLT is sampled (waits while it is 0).
* ID search: every ID passing the head is examined; 5 index pulses without
  the wanted one give RNF (Type I verify: seek error).
* DRQ is raised as each byte has been read off the disk; reading DR clears
  it; a byte arriving with DRQ still set is lost data (the byte is
  overwritten). Writes ask for byte *n+1* as byte *n* goes to the shift
  register, one byte cell before it is needed.
* A read command whose final byte is still unread when it ends keeps BUSY
  and INTRQ off until the CPU reads it (real chips do this; MAME found it):
  TR-DOS's loops test INTRQ before DRQ and would otherwise drop the byte.
* HLD drops (motor off, not ready) after 15 index pulses with the
  controller idle (3 s), or when a Type I command has h = 0.
* Not timed: motor spin-up (the disk turns at full speed at once), the 4 µs
  register-write latency, the bit-level data separator.

### Judgement calls

* **Commands while busy.** The datasheet says only Force Interrupt may be
  loaded while busy; the chip accepts any command, which replaces the
  running one (MAME does the same). TR-DOS 5.03 depends on it: with no disk
  a read never ends (no index pulses), TR-DOS times out and issues RESTORE,
  and only after its retries reports "No disk".
* READY = HLD (Beta wiring, as in MAME) means Type II/III commands are
  refused as not ready when no Type I command with h = 1 preceded them
  within 3 s. TR-DOS always seeks with h = 1 first.
* An empty drive reports write protect; an absent drive (see
  `set_drive_connected`) reports nothing.
* Unformatted tracks read as zeros (real drives return noise); bytes are
  always aligned (no loss of sync in Read Track).
* Verify takes the first ID with a good CRC; a CRC error on an ID is
  reported and the search goes on (the CRC bit is cleared again when a good
  ID is then found).

## Disk images

Internally every track is the raw byte stream of one revolution as the
controller sees it (6250 bytes MFM / 3125 FM) with a bitmap of the bytes
written with missing clocks (A1/C2 syncs, FM address marks); up to 86
cylinders x 2 sides. So everything the WD1793 can write (Write Track with
any layout, deleted marks, bad CRCs) is kept and read back exactly, and
`to_udi` saves it losslessly.

* **TRD**: a dump of logical tracks of 16 x 256-byte sectors, logical
  track = cylinder x 2 + side (cylinder on one-sided disks). Geometry from
  the disk-type byte at 0x8E3: 0x16 80 DS, 0x17 40 DS, 0x18 80 SS, 0x19 40
  SS (anything else: 80 DS); shorter files (unused tracks omitted) are
  padded with zero sectors, longer ones add cylinders (up to 86). Each track
  is laid out exactly as TR-DOS 5.03's FORMAT writes it: 10 x 4E, then per
  sector 12 x 00, A1 A1 A1 FE, C, H = 0 (TR-DOS writes side 0 in the ID on
  both sides), R, N = 1, CRC, 22 x 4E, 12 x 00, A1 A1 A1 FB, 256 bytes, CRC,
  50 x 4E, with sectors in the order 1, 9, 2, 10, ... and 4E to the end
  (verified: a disk formatted through the controller with TR-DOS's byte
  sequence is byte-identical). `to_trd` finds sectors 1-16 by their IDs
  (wherever they are), missing ones as zeros, so it works for disks
  written by any formatter that keeps 16 x 256.
* **SCL**: `SINCLAIR`, file count, 14-byte headers, the files' sectors,
  32-bit sum. Converted to an 80-track double-sided TR-DOS disk as TR-DOS
  would copy the files: one after the other from track 1 sector 0,
  catalogue entries with start sector/track, disk information (free
  sectors, first free position, file and deleted counts, id 0x10). A wrong
  checksum is accepted; truncation and more than 2544 sectors are errors.
* **UDI** 1.0 (read and write): raw tracks + sync bitmap, its CRC-32
  variant (signed shift) checked. Types 0 (MFM), 1 (FM), 2 (mixed, read as
  MFM); weak-sector and compressed UDI are rejected.
* **FDI** (read): per-track sector lists with C H R N, flags (no size bit
  = ID CRC error without data, bit 7 deleted mark) and data; laid out with
  TR-DOS gaps, gap 3 shrunk when the sectors do not fit.
* Writes (Write Sector, Write Track, `add_file`) set `modified()`. FORMAT
  past the last cylinder or onto side 1 of a one-sided image grows it.
* The TR-DOS catalogue: 128 entries of 16 bytes in track 0 sectors 1-8
  (name 8, type 1, start 2, length 2, sectors 1, first sector 1, first
  track 1; first byte 0 ends the list, 1 = erased), disk information in
  sector 9 (0xE1 first free sector, 0xE2 first free track, 0xE3 type, 0xE4
  files, 0xE5 free sectors, 0xE7 0x10, 0xF4 erased files, 0xF5 label).

## Tests

`cargo test -p zx-beta` (45 tests, plus 2 ignored real-ROM tests):

* `tests/controller.rs` (25): the commands driven through the ports with
  TR-DOS's own polling loops and their T-state timings: master reset and
  its RESTORE; restore/seek at the four step rates (timed); step / in / out
  with and without update; seek with verify (pass, seek error, unformatted
  disk); read sector with DRQ polling on both sides and several tracks;
  rotational timing (sector 1 then 2 two slots apart, a revolution
  minus a slot back to 1); DRQ every 112 T; multi-sector read ending in
  RNF; write sector and read back; write protect; deleted data mark and
  record type; read address (rotational order, 368-byte spacing, sector
  register); RNF after 5 revolutions, wrong track, side compare; lost data
  reading and writing with a slow loop, and when the first write byte is
  late; FORMAT of a whole blank disk with TR-DOS's Write Track byte
  sequence (byte-identical to the TRD conversion) and the info sector;
  Write Track special bytes, data and ID CRC errors, Read Track; Write
  Track without data; Force Interrupt D0/D8/D4; index pulse width and
  period, HLD unload after 15 revolutions, not ready; bit-3 bit-banged
  index pulses; no disk; FM vs MFM; two drives; ports only while paged;
  a command loaded while busy.
* `tests/images.rs` (13): TRD round trips (80/40 tracks, 1/2 sides),
  truncated and oversized TRD, bad images, SCL → TRD (catalogue, data,
  disk info, image layout, bad checksum, truncation, too big), new disks
  and `add_file`, deleted files, blank disks, UDI round trip and its CRC
  against an independent implementation, FDI, format detection.
* `tests/paging.rs` (7): the M1 rule, reset/auto-boot, port decoding, and
  on the workspace Z80 core with fake ROMs: `OUT`/`IN` through the 3D2F
  trick, data reads that must not page, no paging with the 128 ROM, TR-DOS
  staying paged while it writes 7FFD.

### Real TR-DOS ROM

`tests/rom.rs` (ignored by default; needs a ROM image outside the
repository, `ZX_BETA_TRDOS_ROM=/path/trdos.rom`, default
`/root/thingy/third_party/trdos/trdos503.rom`):

```sh
cargo test -p zx-beta --release --test rom -- --ignored --nocapture
```

A small Pentagon-like harness (the workspace Z80 core, `roms/128-0.rom` and
`128-1.rom` with 7FFD paging, keyboard, 50 Hz interrupts; screen read back
as text by matching the 48 ROM font) boots the 128K menu, selects 128
BASIC, types `RANDOMIZE USR 15616` and then, at TR-DOS's `A>` prompt,
using real keystrokes:

* `CAT` of a disk built in the test: title, file list with sizes and
  "2510 Free" appear on screen;
* `LOAD "hello" CODE`: 1500 bytes at 32768 checked;
* `SAVE "new" CODE 32768,1500`: catalogue entry, data, free count checked,
  disk marked modified, TRD round trip;
* `FORMAT "fresh"` on a blank disk (160 Write Track + verify passes, 101 s
  of emulated time): "2544/2544", disk info and sectors checked;
* `CAT` with the disk ejected: "No disk" after TR-DOS's retries (42 s).

A second test does the same `RANDOMIZE USR 15616` + `CAT` on a 48K with the
Beta 128, and the auto-boot switch: reset straight into TR-DOS, which loads
and runs `boot` from the disk.

Results: all pass with TR-DOS 5.03 (two dumps) and 5.05. 5.04T was not
available for testing.
