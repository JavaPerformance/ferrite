# zx-peripherals

Sinclair Interface 1 with ZX Microdrives and RS232, the ZX Printer (and
Alphacom 32), and light guns, for Ferrite. No dependencies, no `unsafe`,
no ROMs.

| Module | Device |
|---|---|
| `if1` | Interface 1: ROM paging, ports 0xE7/0xEF/0xF7, 8 drives, RS232 |
| `microdrive` | Cartridges (`.mdr`), the tape-loop model |
| `rs232` | The far end of the RS232 cable (byte queues) |
| `printer` | ZX Printer / Alphacom 32 on port 0xFB, printed bitmap, PNG/PBM |
| `lightgun` | Magnum Light Phaser, Defender, Stack Light Rifle, Gunstick |

**ROMs are not included.** The Interface 1 ROM (edition 1, CRC-32
0xE72A12AE, or edition 2, 0xBB66DD1E) is copyrighted; the user supplies it
(`Interface1::new(&rom)`, `edition()` identifies it). The tests look for it
outside the repository (`$IF1_ROM`, default
`/root/thingy/third_party/if1/if1-2.rom` and `if1-1.rom`).

## Time bases

* Interface 1 and printer: `now: u64` = **CPU T-states since power-on**
  (Ferrite: `bus.frame_base + t`, with `t` the sampling T-state of the I/O
  cycle, i.e. `self.t - 1` after the contention, as `read_port` gets it).
  Must not go backwards; after a state restore call `rebase(now)`. In turbo
  mode this is CPU time: the devices speed up with the CPU, like the tape,
  which keeps the ROMs' software timing loops consistent with the hardware.
* Light guns: `t: u32` = **video T-states since the frame start**
  (Ferrite: `bus.t / bus.turbo`), because they follow the beam.

## Interface 1

### What is emulated

* ROM paging: paged in by an opcode fetch at 0x0008 (RST 8) or 0x1708
  (CLOSE #), whose opcode is already read from the Interface 1 ROM; paged
  out by an opcode fetch at 0x0700, whose opcode (a RET) is still read from
  it. The 8 KB ROM fills 0x0000-0x3FFF (mirrored). Same rule as Fuse and
  MAME; both editions have their entry points there.
* Ports, decoded on A3/A4 only (`Interface1::decodes(port)` =
  `port & 0x18 != 0x18`): 0xE7 microdrive data, 0xEF control/status, 0xF7
  RS232/network. Bit-level details in `src/if1.rs`.
* Microdrive motor shift register (COMMS DATA/CLK: each falling CLK edge
  shifts the inverted data bit into drive 1, drive *n* into *n+1*), up to 8
  drives, motor on/off, write protect, ERASE and R/W.
* /WAIT: an access to 0xE7 holds the CPU until the next byte has come off
  the tape (read) or the previous one has gone to it (write); the ROM's
  INIR/OTIR are paced by the tape exactly as on the real interface.
* RS232: the line levels the ROM bit-bangs on 0xF7 are decoded by a UART
  model in CPU time (output), and queued bytes are played back as line
  levels while the ROM raises CTS (input). DTR (far end ready) is a setting.
* Network: **not emulated**. NET input reads 0 (idle), WAIT and BUSY do
  nothing: network commands behave as with nobody else on the cable.

### The tape-loop model (microdrive timing)

A cartridge is an endless loop of byte cells; one passes the head every
`BYTE_T` = **168 T** (48 µs at 3.5 MHz, 20.8 KB/s) while the motor runs. A
cell is erased (gap) or holds a byte. Nothing is laid out in fixed sectors
while running: the ROM decides where things go, as on the real drive.

* While R/W is low, the byte in the interface's write register goes to
  the cell arriving under the head (0x00 if the CPU has not supplied one);
  while ERASE is low and R/W high, arriving cells are erased. A
  write-protected cartridge is never changed.
* Status: GAP = the cell under the head is erased (or no cartridge); after
  a gap, the end of a preamble (0x00 bytes then 0xFF 0xFF) sets SYNC, and
  from then every passing cell is delivered to the read register (fresh at
  each sync) until the next gap.
* Drive 1..8 of the shift register: data and status come from the
  lowest-numbered running drive.
* A data access that can never complete (motor running over blank tape, or
  writing with nothing to write to) is released after `set_max_wait`
  (default 32768 T) with 0xFF; the real interface would hang (the "IN 0
  crash"). With no drive running, 0xE7 reads 0xFF at once.

Why 168 T: the real figure is not documented precisely (15-25 KB/s are
quoted). The ROM bounds it: after GAP ends it confirms for ~530 T and then
polls SYNC for at most ~2,300 T, so the 12-byte preamble must take between
about 45 and 225 T per byte. 168 T sits inside with margin on both sides.

Measured by running the real ROMs in the test harness:

| | Edition 1 | Edition 2 |
|---|---|---|
| FORMAT period per sector | 777 cells | 787 cells |
| header to record (SAVE *, FORMAT's last pass) | 93 cells | 93 cells |
| sectors after FORMAT of a blank cartridge | 251 | 248 |
| FORMAT time | 38 s | 29 s |

FORMAT always writes 254 sectors. Blank cartridges (and imported images)
use 770 cells per sector, a little less than either period, so FORMAT laps
the loop and overwrites its first sectors, as on real (shorter) tapes. That
guarantees a FORMAT leaves nothing behind; on a loop longer than its 254
sectors, an untouched stretch could keep an old header with a valid
checksum. A blank cartridge goes round in 9.4 s, so CAT, or SAVE/LOAD of
a file, take about 9.5 s (real cartridges: 7-8 s, with 170-200 sectors).

### `.mdr` images

543 bytes per sector (15 header + 15 record descriptor + 512 data + 1
checksum), up to 254 sectors, then a write-protect byte (optional).
`Cartridge::from_mdr` lays each sector out as FORMAT/SAVE would: preamble
(10 x 0x00, 2 x 0xFF), header, 2 trailing bytes, gap, the record 93 cells
after the header, gap, 770 cells per sector. Sectors whose 543 bytes are
all equal stay erased (unformatted). `to_mdr` reads the loop like the ROM
does (from the first header after a gap at or before cell 0) and writes the
sectors in tape order, padded with zero sectors to the image's original
size (254 for blank cartridges). Image -> tape -> image is exact, except
that unformatted sectors between formatted ones move to the end.
`Cartridge::blank()`, `blank_with_sectors(n)`, `sectors()` (headers,
records, file names), `block_map()` (for a tape map), `is_modified()`,
`set_write_protected()`.

### Integration contract (Ferrite's `zx::Bus`)

```rust
// Bus: if1: Option<Interface1>, if1_mapped: bool
fn now(&self, t: u32) -> u64 { self.frame_base + t as u64 }

// z80::Bus::fetch(addr), for every M1 (also the bytes after CB/DD/ED/FD):
let from_if1 = if1.m1(addr);              // BEFORE reading the opcode
let op = if from_if1 && addr < 0x4000 { if1.rom_read(addr) } else { /* as now */ };
if if1.paged() != self.if1_mapped { /* remap slot 0 */ }
// While paged, reads of 0x0000-0x3FFF come from if1.rom_read(addr)
// (uncontended, like the ROM) and writes there do nothing.

// read_port(port, t) (t = self.t - 1 after io_contention):
if Interface1::decodes(port) {
    let r = if1.read(port, self.now(t));
    value &= r.value;
    self.t += r.wait;                     // /WAIT: after the I/O cycle
}
// write_port(port, value, t):
if Interface1::decodes(port) { self.t += if1.write(port, value, self.now(t)); }

// End of frame (optional, keeps RS232 output and cartridges current):
if1.update(self.now(frame_cpu_len));
// Reset button: if1.reset(now). State restore: if1.rebase(now), set_paged().
```

* The fast engines (turbo/warp, z80-jit) cannot be used with the Interface
  1 attached: they neither call an M1 hook nor honour /WAIT. Run the
  interpreter (`cpu.step(&mut bus)`) when an Interface 1 is present (turbo
  is fine, the clock just counts CPU T-states).
* The interface pages on any machine: on the 128K models it also reacts to
  RST 8 in the 128 editor ROM, like the real one (it is meant for 48 BASIC).
* `t + wait` can run past the end of the frame (at most `max_wait`); the
  contention table must be long enough (Ferrite's is two frames).
* The interface conflicts with devices using A3/A4-low ports (DivMMC's
  0xE3/0xE7/0xEB): not both at once.
* RZX playback replaces port values; the waits still happen.

Frontend: `insert(drive, Cartridge)`, `eject(drive)`, `cartridge(drive)`
(`to_mdr()`, `is_modified()`), `drive_status(drive)` (motor, position for a
LED/tape display), `rs232_mut()`.

### RS232

```rust
let rs = if1.rs232_mut();
rs.set_config(SerialConfig { baud: 9600, cpu_hz: 3_500_000, stop_bits: 1 });
rs.send(b"text\r");          // for INPUT #, INKEY$ #, LOAD *"b"
let out = rs.take_output();  // what LPRINT/LLIST/PRINT # sent (call update first)
let text = rs.take_text();   // the same as text (CR LF -> '\n')
rs.set_ready(false);         // DTR low: the ROM waits before each byte
```

The baud rate must match the Spectrum side (FORMAT "b";n, default 9600);
the ROM times bits as `26 * (BAUD + 2)` T, ~0.2% off nominal at 9600. The
"t" channel sends text with CR LF line ends, "b" sends bytes as they are.
Bytes the far end sends start when CTS rises (the ROM raises it for ~12 ms
per character it wants) and continue while CTS is high; the ROM drops CTS
right after the first byte's last data bit and would accept one more.

## ZX Printer / Alphacom 32

Port 0xFB: read bit 0 encoder pulse, bit 6 = 0 printer present, bit 7 left
edge of the paper (bits 0 and 7 latched until the next write; bit 7 also
reads 1 while the stylus is powered); write bit 7 stylus, bit 2 motor off,
bit 1 slow. The ZX Printer decodes A2 only, the Alphacom 32 (`PrinterModel`)
the full low byte 0xFB; otherwise they behave the same.

Timing (`PrinterTiming`): the belt is counted in encoder pulses, 800 T per
pulse (1600 T slow), 320 pulses per sweep of which pixels 0-255 are on the
paper (73 ms a row, ~55 characters/s). Alphacom 32: 600 T, 300 pulses (its
real speed is not documented either). A pixel is black if the first write
after the pulse that starts it powers the stylus (else it keeps the stylus
state); the paper moves one row per sweep while the motor runs, printed on
or not.

Output: `rows()`, `bitmap()` (32 bytes a row, bit 7 = left, 1 = black),
`pixel(x, y)`, `take_paper()`, `to_png()` (1-bit PNG), `to_pbm()`,
`colours()` (paper/ink suggestion), `feed(rows)`.

```rust
// read_port: if printer.decodes(port) { value &= printer.read(self.now(t)); }
// write_port: if printer.decodes(port) { printer.write(value, self.now(t)); }
```

A Covox on port 0xFB and the printer exclude each other (the printer's
writes would be DAC samples, and both answer the same port): enable one.

## Light guns

| Kind | Read through | Trigger | Light |
|---|---|---|---|
| `MagnumMic` (Magnum, 48K, MIC socket) | 0xFE bit 6 | XOR with light: bit 6 = 0 when exactly one is active | |
| `Aux` (Magnum +2/+3, Defender 128) | AY R14 (`ay_port_a`) | bit 5, 0 = pressed | bit 4, 1 = light |
| `DefenderKempston` (Defender, 48K) | 0x1F (A5 low) | bit 3, 1 = released | bit 4, 1 = light |
| `StackRifle` | 0xDF | bit 1, 0 = pressed | bit 4, 0 = light |
| `GunstickSinclair1` / `2` / `Kempston` | 0xEFFE / 0xF7FE / 0x1F | key 0 / key 5 / bit 4 | key 8 / key 3 / bit 2 |

Games per gun are listed in `src/lightgun.rs` (Code Masters titles detect
MIC/AUX/Kempston themselves; the Gunstick is used by Spanish games from
Dinamic, Opera Soft, Zafiro, New Frontier and MHT).

Detection: the gun sees a spot of `2*radius_x+1` pixels by `2*radius_y+1`
lines round the aim point (default 5 x 3). A pixel counts if the mean of
its R, G, B reaches `threshold` (beam guns 0.25: any colour but black;
Gunstick 0.75: white). Beam guns see light from when the beam draws such a
pixel until `persistence_t` later (default 224 T, one line: phosphor and
detector pulse), including across the frame boundary; programs that time
the light from the interrupt therefore find the top line of the spot. The
Gunstick sees whatever is on screen in the spot (its games flash targets
and read it at any time). All settable with `LightGunConfig`.

```rust
let mut gun = LightGun::new(LightGunKind::DefenderKempston, BeamTiming::ZX48);
gun.set_aim(x, y, trigger);   // framebuffer pixels (352x296, paper at 48,48)
// read_port(port, t): draw the picture up to the beam first
self.catch_up_video(vt);       // vt = t / turbo
if let Some(bits) = gun.port_read(port, vt, &|x, y| self.screen_pixel_at(x, y, vt)) {
    value = bits.apply(value); // PortBits { mask, value }: bits the gun drives
}
// AY register 14 reads: gun.ay_port_a(vt, ...) the same way.
```

`pixel_at(x, y)` must return the pixel as shown at `vt`: this frame's
pixel up to the beam, the previous frame's after it (Ferrite: `work` before
the beam position, `done` after). `BeamTiming::ZX48` (pixel (0,0) at T
3560, 224 T a line), `ZX128`, `PENTAGON`, or `from_paper(...)`.

## Tests

```sh
export CARGO_TARGET_DIR=/root/thingy/ferrite/target/agent-periph
cargo test -p zx-peripherals                         # unit + CPU light-gun test
cargo test -p zx-peripherals -- --ignored --nocapture # real ROMs
```

Unit tests: `.mdr` parse/write/blank/round trip, short and write-protected
images, loop timing and sync, writing/erasing, the shift register,
status bits, port-level write and read back, RS232 both directions,
printer protocol (the 48K ROM's COPY-LINE sequence) producing the expected
bitmap for both models, latches, PNG/PBM, light-gun hit detection with a
synthetic beam for every kind. `tests/lightgun_cpu.rs` times the light with
a Z80 polling loop from the frame interrupt, as the beam-gun games do.

Real ROMs (`tests/real_rom.rs`, `#[ignore]`, a minimal 48K harness around
the workspace `z80` crate: no contention, screen read from memory, keys
typed through the matrix):

* 48K ROM + printer, both models: `COPY` prints the screen bit for bit
  (176 rows), `LPRINT "HELLO"` and `LLIST` print text that decodes back
  with the ROM font.
* Interface 1, editions 1 and 2: `FORMAT "m";1;"test"`, `SAVE *"m";1;"x"`
  (a BASIC line), `CAT 1` (shows test / x / free space), `NEW`,
  `LOAD *"m";1;"x"` (program restored), the same LOAD after exporting the
  cartridge to `.mdr` and loading that into a new machine, a 14-sector
  `SAVE`/`LOAD *... SCREEN$`, "Drive 'write' protected", "Microdrive not
  present", `ERASE`, and "File not found" afterwards. All pass.
* RS232 (edition 2): `OPEN #4;"t": PRINT #4;"HELLO"` sends `HELLO\r\n`;
  `INPUT #4;a$` receives a queued line; the same at 19200 baud, and the "b"
  channel.

## Known gaps

* Network not emulated (see above).
* Microdrive: one byte stream (no two-track interleave), instant motor
  start/stop, no tape speed variation or stretch, one fixed byte time;
  the "IN 0 crash" is not reproduced (see `set_max_wait`).
* Printer and Alphacom 32 speeds are plausible guesses, not measurements;
  motor inertia and the slanted rows of the real ZX Printer are not modelled.
* Light guns: detector parameters are a model, not measured; not verified
  against the games themselves (they are not available here). The Sinclair
  Gunstick bits follow the Interface 2 pinout (FIRE on key 5 for the 1-5
  socket; ZEsarUX uses key 1 there).
* No serialisation of device state for save states (the types are `Clone`;
  cartridges round-trip through `.mdr`, paging through `paged()`/`set_paged()`).
* Not yet wired into the `zx` machine (that crate is integrated separately,
  following the contracts above). The test harness has no contention.
