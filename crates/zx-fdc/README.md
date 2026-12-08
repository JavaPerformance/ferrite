# zx-fdc

The ZX Spectrum +3's floppy disk controller: a NEC µPD765A with up to two
drives, and the DSK / EDSK disk images they read. No dependencies, no
`unsafe`.

```rust
use zx_fdc::{Disk, Upd765};

let mut fdc = Upd765::new();
fdc.insert(0, Disk::from_dsk(&std::fs::read("game.dsk")?)?);
// port 0x1FFD write: fdc.set_motor(value & 0x08 != 0, t)
// port 0x2FFD read:  fdc.read_status(t)
// port 0x3FFD read:  fdc.read_data(t)      write: fdc.write_data(v, t)
// save:              if fdc.disk(0).unwrap().modified() { fdc.disk(0).unwrap().to_dsk() }
```

`t` is the absolute CPU time in T-states of the +3's 3.5469 MHz clock
(`zx_fdc::CPU_HZ`), monotonic. Pass the time of the I/O cycle itself.

## API

The agreed interface (`DiskError`; `Disk::{from_dsk, blank, to_dsk,
modified, clear_modified, write_protected, set_write_protected}`;
`Upd765::{new, reset, insert, eject, disk, disk_mut, set_motor,
read_status, read_data, write_data, active_drive}`) plus:

| Addition | Purpose |
|---|---|
| `zx_fdc::CPU_HZ` | 3 546 900, the clock `t` counts. |
| `Disk::sides()`, `Disk::tracks()` | Geometry of the image (FORMAT past the end grows `tracks`). |
| `Upd765::advance(t)` | Run the controller up to `t` without a port access. Call it before `insert`/`eject` so the change happens at `t` (they otherwise act at the time of the last access). |
| `Upd765::interrupt(t)` | The FDC's INT output (not wired to the Z80 on the +3). |
| `Upd765::motor()` | Motor line state, for a UI. |
| `Upd765::drive_cylinder(drive)` | Cylinder under the head, for a UI track display. |
| `Upd765::set_drive_connected(drive, on)`, `drive_connected(drive)` | Whether drive B is on the cable (see "+3 wiring"). |

`Disk` and `Upd765` are `Clone + Debug`.

## Disk images

* **Standard DSK** ("MV - CPC"): fixed track block size, sector data of
  `128 << N` (track N) each; when that does not fit the block (N = 6 stored
  as 0x1800 bytes by CPCEMU) the block is shared equally. Zero-filled or
  missing track blocks are unformatted.
* **Extended DSK** ("EXTENDED"): per-track size table (0 = unformatted
  track, no block), per-sector "actual data length":
  * smaller than `128 << N` (e.g. 8K sectors stored as 0x1800): the stored
    bytes, then whatever physically follows on the track;
  * an exact multiple of `128 << N`: that many copies of a weak/random
    sector; each read returns the next copy in turn;
  * larger but not a multiple: data followed by the CRC/gap bytes that a
    read longer than N returns;
  * all lengths 0 (early writers): `128 << N` is used.
  
  Sector IDs (C, H, R, N) in any order and with any values, ST1/ST2 per
  sector, gap 3, filler byte, the data-rate and recording-mode fields, more
  than 29 sectors per track (Track-Info block extended in 256-byte steps),
  1 or 2 sides interleaved (track 0 side 0, track 0 side 1, ...), any
  number of tracks (40, 42, 80, ... up to the 204-entry table).
* Of the stored status bits the controller uses ST1 DE + ST2 DD (data CRC
  error), ST1 DE alone (ID CRC error), ST2 CM (deleted data mark) and
  ST1 MA / ST2 MD (no data field). Other bits found in dumps (EN, ND, ...)
  are kept for round trips but ignored.
* `to_dsk` always writes EDSK; parsing it back gives the same image byte
  for byte (tests check this, including weak sectors and odd lengths).
  WRITE DATA replaces a sector's data (one copy, CRC/deleted/missing-mark
  status updated) and FORMAT TRACK replaces a whole track; both set
  `modified()`.
* Not supported: the "Offset-Info" extension (sector positions are
  reconstructed, see below), mixed FM/MFM tracks.

## Controller

Main status register: RQM, DIO, EXM (whole execution phase in non-DMA
mode), CB (from the first command byte to the last result byte) and the
drive-busy bits D0B-D3B (set from SEEK/RECALIBRATE until SENSE INTERRUPT
STATUS reports its end). Command, execution and result phases as in the
datasheet; in the execution phase every byte goes through the data
register with RQM.

Commands (fixed opcodes are decoded completely, the others by their low
five bits, as the real chip):

| Command | Notes |
|---|---|
| SPECIFY | SRT, HUT, HLT, ND. ND = 0 (DMA) on the +3 means bytes are never transferred: OR. |
| SENSE DRIVE STATUS | ST3: unit/head as given, RY, T0, WP and TS (see wiring), FT never set. |
| SENSE INTERRUPT STATUS | First pending unit 0..3: seek end `0x20\|u`, failed recalibrate `0x70\|u`, not ready `0x68\|u`, ready change `0xC0\|u`, plus PCN. Nothing pending: `0x80` alone. |
| RECALIBRATE | Steps out until TRACK 0, at most 77 steps, then SE+EC. PCN = 0. |
| SEEK | Steps PCN to NCN. Parallel seeks on several units work. |
| READ ID | First ID field passing the head. |
| READ DATA / READ DELETED DATA | MT, SK, multi-sector, DTL when N = 0. |
| WRITE DATA / WRITE DELETED DATA | |
| READ TRACK | From the index, every data field in physical order, length from the command's N. |
| FORMAT TRACK | From index to index, 4 ID bytes per sector from the CPU. |
| SCAN EQUAL / LOW OR EQUAL / HIGH OR EQUAL | STP, 0xFF matches anything. |
| anything else, incl. VERSION | Invalid: result `0x80` (µPD765A), no interrupt. |

Results and errors:

* **End of track without TC.** The +3 has no TC line. A read/write that
  is not stopped by an error ends after sector EOT with ST0 = `0x40|HD|US`,
  ST1 = EN (0x80), ST2 = 0 and the ID register left on the last sector (C,
  H, R = EOT, N). The +3 ROM accepts exactly "ST0 = US/HD" or "ST1 = 0x80"
  as success. With MT, EOT on head 0 continues on head 1 (H = 1, R = 1, HD
  set in ST0); EOT on head 1 ends with EN.
* **Not found.** After two index pulses: ST1 = MA if the FDC saw no ID
  field at all (unformatted track, wrong density), ND if it saw IDs but not
  the one asked for (C, H, R and N must all match). ST2 WC if an ID had a
  different C, plus BC if that C was 0xFF. READ ID failing: MA + ND.
* **CRC.** Data CRC error: the data is transferred, then ST1 DE + ST2 DD,
  command ends. ID CRC error on the wanted sector: DE, no data. READ ID
  of an ID with a CRC error: DE + ND. READ TRACK only flags DE/DD and goes
  on (and flags them for every field read with an N other than the
  sector's own, as the CRC is checked at the wrong place).
* **Missing data mark:** ST1 MA + ST2 MD, after searching ~43 bytes.
* **Deleted mark.** READ DATA meeting a deleted sector (or READ DELETED
  DATA a normal one): with SK = 0 the sector is transferred and the command
  ends normally with ST2 CM; with SK = 1 it is skipped (not transferred, CM
  set) and the command continues.
* **Write protect:** ST1 NW at once (WRITE, WRITE DELETED, FORMAT).
* **Not ready** (no disk, motor off, drive not connected): ST0 NR, at once.
  Ready lost during a command: IC = 11 + NR.
* **Overrun:** a byte not read (or written) before the next byte cell ends
  the command with ST1 OR. As on the µPD765A, missing only the last byte of
  a sector is not an overrun (the byte is lost, the command goes on);
  SCAN and FORMAT always report it.
* **SCAN** hit: normal end, SH if every byte was equal, ID register
  advanced as for a terminal count. No hit by EOT: SN + EN.
* FORMAT result: the ID register holds the last ID written.

Ready polling: whenever the FDC is idle it polls the ready lines of units
0-3 every 2.048 ms (1.024 ms at 8 MHz); a change raises a ready-change
interrupt for that unit (once per unit until sensed). After `reset()` a
ready drive is reported again, as on the real chip. SEEK/RECALIBRATE on a
unit drop its pending status.

## Timing model

* Clock: 3 546 900 T-states/s. Drive: 300 rpm, index pulse every 200 ms =
  709 380 T-states (drive 0's index at t = 0, 200 ms, 400 ms, ...; drive 1 a third
  of a turn later). The disk keeps its phase across motor stops.
* Data rate 250 kbit/s MFM: 6250 bytes per revolution, 32 µs = 113.5 T per
  byte (FM: 3125 bytes, 64 µs). Positions are kept as absolute byte numbers
  and converted exactly to T-states, so there is no drift.
* Sector positions are reconstructed as FORMAT writes them: gap 4a (80),
  sync, index mark, gap 1 (50), then per sector sync, ID mark, ID, CRC, gap
  2 (22), sync, data mark, data, CRC, gap 3 (the track's stored gap 3).
  A +3 track (9 × 512, gap 0x52) has an ID every 656 bytes (23.3 ms). Tracks
  too long for a revolution get a smaller gap 3, then are squeezed.
* READ ID returns the next ID to pass the head (so IDs come in rotational
  order and interleave shows); every search starts where the head is and
  gives up at the second index pulse. Data bytes arrive one per byte cell:
  RQM rises when byte *i* has been read off the disk and must be serviced
  before byte *i+1* arrives (113.5 T). WRITE asks for its first byte right
  after the ID field and for byte *i* one cell before it is written. FORMAT
  asks for C at the start of each sector's sync and H, R, N one cell before
  each is written. Bytes beyond a sector's stored data come from the
  reconstructed track (CRC, gap 3, next ID ...).
* Steps every (16 − SRT) × 2 ms (4 MHz FDC clock: the +3 ROM's SRT = 0xA is
  12 ms); seek end 10 µs after the last step period, 20 µs for recalibrate.
  Head load HLT × 4 ms when the head was unloaded (HUT × 32 ms after the
  last read/write command). The head needs 15 ms to settle after a step:
  no address mark is seen before (reads are delayed, never failed).
* Motor: READY 500 ms after the motor starts (the +3 ROM waits 1 s) and
  until 250 ms after it stops (switching back on within that time keeps it
  ready). A disk inserted while the motor runs needs the 500 ms too.
* What is not timed: the few-µs RQM recovery after each command/result
  byte (RQM is valid at once), the FDC's internal command processing time,
  drive speed variation and spin-up acceleration.

## +3 wiring

* Ports 0x2FFD (MSR) and 0x3FFD (data); 0x1FFD bit 3 switches both
  motors.
* Only US0 is wired: units 2 and 3 select drives 0 and 1 again. The FDC
  still keeps four PCNs and polls four units, so a ready change of drive 0
  is reported for unit 0 and unit 2.
* No TC (see "End of track"), INT not connected (`interrupt()` exposes it).
* The drive's write-protect line is on the FDC's shared WP/TS pin, so ST3
  shows TS whenever WP is set (as noted in Fuse). An empty drive reports
  write protect. An unconnected drive (B by default) shows no status lines
  at all: that is how +3DOS (DD_ASK_1: ST3 & 0x60) decides there is no
  drive B. Inserting a disk into drive 1 connects it.
* Heads: the +3's 3" drive is single-headed. A drive holding a one-sided
  image ignores the head select, so head 1 reads side 0 and finds its H = 0
  IDs only if the command asks H = 0 (H = 1 gives ND, also for MT). A
  two-sided image makes the drive double-headed (as a 3.5" or PCW drive as
  B:): head 0 side 0, head 1 side 1. The head can reach cylinder 83; tracks
  beyond the image are unformatted.

## Verified with the +3 ROM

Besides the unit tests, the crate was run under the real +3 ROMs (Ferrite's
Z80 core, a minimal +3 memory/paging/keyboard model, ROM images from
`roms/`) choosing "Loader" from the menu: booting a disk with a boot sector;
loading a BASIC program `DISK` through the +3DOS directory; that program
`SAVE`ing a file (WRITE DATA, directory update, file checked afterwards);
`LOAD "BIG" CODE` of a 20 KB two-extent file read across six tracks (data
checked byte for byte); `FORMAT "a:"` (40 FORMAT TRACK commands, result
image checked); no disk (RECALIBRATE not ready, the ROM falls back to tape);
an unformatted disk (the ROM retries for ~30 s, then falls back to tape).
The ROM's read loop has ample margin against OR: it still worked with every
memory cycle made one T-state longer.

## Deviations and judgement calls

Where the datasheet is silent or contradicts observed behaviour:

* A SEEK/RECALIBRATE interrupt left unsensed does **not** make the next
  command invalid, and read/write commands are accepted while D*n*B is set
  (Fuse found The New Zealand Story needs the permissive behaviour).
* EN termination leaves R = EOT (Fuse and MAME agree for MT = 0; for MT on
  head 1 MAME returns H = 0, R = 1, here H = 1, R = EOT).
* Deleted mark with SK = 0 ends with a *normal* termination plus CM, also
  when more sectors were asked for (MAME; Fuse reports abnormal then).
* READ DATA on an unformatted track: MA only (MAME's notes on HX5102 and
  Speedlock); MAME's code sets MA + ND. READ ID: MA + ND.
* TS = WP and an empty drive's WP are inferred from the wiring; FT is
  never set (the 3" drive has no fault line).
* SCAN result IDs after a hit, FORMAT's result IDs and the power-on
  SPECIFY values (SRT 0, HUT 0, HLT 0, non-DMA) are guesses; the ROM never
  looks at them.
* Weak sectors cycle through their copies in order rather than at random,
  which keeps runs reproducible.
* TC itself is not modelled (no API), since the +3 cannot assert it.

## Tests

`cargo test -p zx-fdc`:

* `tests/images.rs`: EDSK byte-exact round trip of an image with every
  feature (IDs out of order, CRC/deleted/missing-mark status, weak sector,
  short and long data lengths, unformatted tracks, 32-sector track, 2 sides,
  42 tracks); standard DSK parse, conversion and side interleaving; 0x1800
  N = 6 sectors; legacy zero lengths; blank disks; truncated and broken
  images.
* `tests/controller.rs`: a session driven exactly like +3DOS (its
  send/result/transfer loops with their T-state timings): SPECIFY, ready
  interrupts, RECALIBRATE/SEEK + SENSE INTERRUPT, READ ID, whole-track READ
  DATA with EOT termination, WRITE DATA and read back, FORMAT of a blank
  disk in +3 format and read back, image growth; not ready / no disk /
  motor spin-down / drive B absent; write protect; invalid commands; MT
  across sides; head select on one- and two-sided images; deleted data with
  and without SK; CRC errors, ID CRC errors, missing data marks; ND, WC,
  BC, MA; weak sectors; SCAN; READ TRACK physical order and over-long N;
  MSR at every phase; RQM every 113.5 T-states without drift; READ ID in
  rotational order with the right spacing and index position; overrun on
  read and write, the final-byte exception, DMA mode; seek/recalibrate
  status, the 77-step limit, unit aliasing; head settling; reset; the LED.
* `tests/robustness.rs`: random port traffic, motor toggles, resets and
  disk swaps against a deliberately odd image never panic and always let
  the controller return to idle.
* Unit tests for the CRC, the reconstructed track layout and raw track
  bytes (MFM and FM), squeezing of over-long tracks, and the image model.

## Note: READ ID on an unformatted track

The datasheet says READ ID sets MA and ND when no ID address mark is found.
With ND set, +3DOS reports "No data" and refuses to FORMAT a brand-new disk,
which real +3s do format; so READ ID on a track with no address marks
reports MA alone (as Fuse does). Found by the end-to-end test in
`crates/zx/tests/machine.rs` (FORMAT, SAVE, CAT, LOAD on the +3 ROM).
