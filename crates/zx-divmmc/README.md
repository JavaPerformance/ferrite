# zx-divmmc: the DivMMC interface for Ferrite

DivMMC is an SD card interface for the ZX Spectrum. It is usually run with
the esxDOS firmware: the card holds TAP/TZX/SNA/Z80 files, browsed from the
NMI menu or with dot commands (`.ls`, `.tapein` ...). This crate emulates
the interface: its memory, the automatic paging, the control ports, the SPI
port and two SD/SDHC cards backed by raw disk images.

Safe Rust (`#![forbid(unsafe_code)]`), no dependencies. The `z80` crate is a
dev-dependency, used only by the test that boots real firmware.

**Firmware is not included.** esxDOS is free to download from esxdos.org,
but it is not ours to distribute. The user supplies the 8 KB EEPROM image
(`ESXMMC.BIN` of esxDOS 0.8.x).

## What is emulated

| Part | Behaviour |
|---|---|
| EEPROM | 8 KB (the firmware). Writable only under CONMEM with the write-enable jumper set (`set_eeprom_writable`); writes are instant (no flash timing). `eeprom_modified()` tells when to save it back. |
| RAM | 32, 64, 128 (the usual DivMMC), 256 or 512 KB in 8 KB banks. Cleared at power-on, kept across a reset. |
| Port 0xE3, control (write only) | Bit 7 CONMEM, bit 6 MAPRAM, bits 0-5 bank (masked to the RAM size, so it mirrors). |
| Port 0xE7, card select (write only) | Bit 0 card 0, bit 1 card 1, active low. |
| Port 0xEB, SPI data | A write sends a byte. A read returns the byte received during the *previous* transfer, then starts a new one sending 0xFF. Every access is one complete 8-bit exchange. |
| Timing | DivMMC memory is never contended and the SPI exchange completes within the I/O cycle: no wait states. |
| Cards | SD (standard capacity, byte addressed) and SDHC (block addressed), SPI mode. See [SD card](#sd-card). |

Ports are decoded on the low byte only (A0-A7). No standard Spectrum device
decodes 0xE3, 0xE7 or 0xEB: the ULA needs A0 = 0, 128K paging and the AY
need A1 = 0, Kempston needs A5 = 0.

### Memory layout

When DivMMC memory is mapped it replaces the machine's 0x0000-0x3FFF:

| Condition | 0x0000-0x1FFF | 0x2000-0x3FFF |
|---|---|---|
| CONMEM = 1 | EEPROM; writable if the jumper is set | selected bank, always writable (bank 3 too) |
| CONMEM = 0, MAPRAM = 1, mapped by an entry point | RAM bank 3, read-only | selected bank; read-only if it is bank 3 |
| CONMEM = 0, MAPRAM = 0, mapped by an entry point | EEPROM, read-only | selected bank, writable |

Mapped = CONMEM, or the automap latch is set and (MAPRAM is set or the
EEPROM is write-protected). So with the jumper set and MAPRAM clear the
entry points do not map and the Spectrum boots its own ROM, which is how
new firmware is installed. MAPRAM can only be set: writing 0 to bit 6 does
nothing, and only power-on clears it.

## Automap rules (exact)

The automap latch is set and cleared by **opcode fetches (M1 cycles)** below
0x4000. Operand reads, the maskable interrupt acknowledge (no MREQ) and the
operand bytes of `DD CB d op` are not M1 cycles; prefixes, the opcode after
a prefix, HALT's NOP cycles and the NMI acknowledge are.

| Fetch address | Effect | When it takes effect |
|---|---|---|
| 0x0000, 0x0008, 0x0038, 0x0066, 0x04C6, 0x0562 | latch set | **after** the opcode fetch. The opcode at the entry point comes from the Spectrum's memory; the operand reads of that same instruction and everything after come from DivMMC (mapping happens at the start of the refresh part of M1). |
| 0x3D00-0x3DFF | latch set | **before** the fetch: this opcode already comes from DivMMC (its 0x2000-0x3FFF bank). |
| 0x1FF8-0x1FFF | latch cleared | **after** the opcode fetch: the opcode in the off-area still comes from DivMMC, its operands and everything after from the Spectrum. |

An entry point reached while already mapped reads DivMMC memory: this
"one-instruction delay" is how esxDOS ignores nested NMIs (its 0x0066 is a
`RET`) and passes interrupts through (0x0038 runs the ROM's `PUSH AF`, then
esxDOS's `PUSH HL / LD HL,0039h / JP 1FF4h`, which returns through a `RET`
at 0x1FFA in the off-area to 0x0039 of the ROM).

The latch keeps following the fetches while CONMEM is set and while the
jumper/MAPRAM condition hides it (as in the DivIDE programming model, which
tells installers to fetch from the off-area before setting MAPRAM).

Reset clears the latch, CONMEM and the bank (MAPRAM survives); power-on
clears everything. On real hardware the first fetch after either is at
0x0000, so the firmware boots.

### Which ROM must be paged in: the rule chosen

The original DivMMC and DivIDE logic sees only the address bus, /M1 and
/MREQ, never the ROM page. Ferrite follows it by default, with two
alternatives the machine can select:

* **`AutomapRule::Original` (default)**: every entry point traps whatever
  ROM is in slot 0, and 0x0066 traps for any NMI. esxDOS works on the 48K,
  and on the 128K/+2/+2A/+3 in 48 BASIC (it pages it in at boot). As on
  real hardware, the 128 editor in ROM 0 runs into the 0x3Dxx traps and an
  NMI from the 128 editor crashes (ROM 0 has `LD HL,(5B58h)` at 0x0066).
* **`AutomapRule::BasicRomOnly`**: as the ZX Spectrum Next's default entry
  point registers (nextreg 0xB8-0xBB) and the ZX-Uno: 0x0000 and the
  off-area always; 0x0008, 0x0038, 0x04C6, 0x0562 and 0x3Dxx only while
  the 48K BASIC ROM is in slot 0; 0x0066 only after the NMI button, and the
  button is ignored while the latch is set or an NMI is already pending.
  This makes the 128 editor usable.
* **Host RAM in slot 0** (+2A/+3 special paging, `HostSlot0::Ram`): the
  DivMMC only replaces ROM, so nothing is mapped, not even under CONMEM.
  The latch still follows the fetches. (On the real +2A/+3 the interface
  would fight the RAM for the bus; this choice keeps CP/M working with a
  DivMMC attached.)

The machine reports its slot 0 with `set_host_slot0(HostSlot0::BasicRom |
OtherRom | Ram)`: BasicRom is the 16K/48K ROM, 128K/+2 ROM 1 and +2A/+3
ROM 3.

## Integration contract

All DivMMC calls are cheap; none allocates except `trap_pcs` and
`save_state`.

```rust
// Construction (firmware from the user, 128 KB RAM) and cards.
let mut div = DivMmc::new(std::fs::read("ESXMMC.BIN")?, 128);
div.insert_card(0, SdCard::from_image(std::fs::read("card.img")?));

impl z80::Bus for Bus {
    fn fetch(&mut self, addr: u16, ir: u16) -> u8 {
        // ... contention as usual (slot 0 is never contended), t += 4 ...
        if addr < 0x4000 {
            if let Some(op) = self.div.m1(addr) {
                return op; // the host memory is not read
            }
        }
        self.host_fetch(addr)
    }
    fn read(&mut self, addr: u16) -> u8 {
        if addr < 0x4000 && self.div.mapped() { self.div.read(addr) } else { self.host_read(addr) }
    }
    fn write(&mut self, addr: u16, v: u8) {
        if addr < 0x4000 && self.div.mapped() { self.div.write(addr, v) } else { self.host_write(addr, v) }
    }
    fn input(&mut self, port: u16) -> u8 {
        // I/O contention as usual for the port address, then:
        if let Some(v) = self.div.port_read(port) { return v; }
        self.host_input(port)
    }
    fn output(&mut self, port: u16, v: u8) {
        if !self.div.port_write(port, v) { self.host_output(port, v) }
    }
    fn int_ack(&mut self) -> u8 { /* no DivMMC call: not an opcode fetch */ 0xFF }
}
```

1. **Opcode fetches.** Call `m1(pc)` for every `z80::Bus::fetch` with
   `pc < 0x4000`, *before* reading memory (it returns `None` for higher
   addresses, so calling it always is also correct). `Some(op)`: the opcode
   comes from DivMMC; `None`: read the machine's own memory. After the call
   `mapped()` is the state for the following cycles.
2. **Other memory cycles.** While `mapped()`, reads and writes of
   0x0000-0x3FFF go to `read` / `write` (which apply the write protection).
   `read` also works unmapped, for debuggers.
3. **Ports.** Offer every I/O read to `port_read` and every write to
   `port_write` first. 0xE3 and 0xE7 are write-only: `port_read` returns
   `None` and the machine supplies its usual value (floating bus / 0xFF).
4. **NMI button.** `if div.nmi() { cpu.nmi() }`. The CPU's fetch at 0x0066
   then maps the firmware's handler (the NMI acknowledge's own M1 at the
   interrupted PC is passed to `m1` like any fetch, as the hardware sees it).
5. **Reset.** `div.reset(false)` with the machine's reset,
   `div.reset(true)` at power-on (also power-cycles the cards).
6. **Paging.** Call `set_host_slot0` whenever the machine's paging changes.
7. **Cached mappings.** `map_generation()` changes whenever `mapped()`, the
   page layout or writability, the host slot 0 or the trap set changes. A
   machine that caches pointers compares it after `m1`, `port_write`,
   `nmi`, `reset` and the configuration calls. The pages are available as
   8 KB slices: `page(0)` = 0x0000-0x1FFF, `page(1)` = 0x2000-0x3FFF in the
   current layout, `page_mut(half)` when writable, `page_id(half)` (0 =
   EEPROM, 1 + n = RAM bank n) as a stable identity.
8. **Fast engines** (no per-fetch hook, 16 KB slots). Run the fast engine
   only while `!mapped()`, with `trap_pcs()` as stop points (the entry
   points and 0x3D00-0x3DFF, or only 0x0000 under BasicRomOnly in another
   ROM), and execute the instruction at a stop point with the cycle-exact
   `step`, whose fetch calls `m1`. While mapped, use the cycle-exact path
   (or present the two 8 KB pages as one 16 KB slot yourself).
9. **Save states.** `save_state()` / `load_state()` cover registers,
   latches, RAM, EEPROM, the host slot 0 and each card's protocol state.
   Not the card images (they can be gigabytes) nor the configuration
   (rule, jumper).
10. **RZX playback.** Still call `port_read` for 0xEB (the card's state
    machine must advance) and then substitute the recorded value.

Card images: `SdCard::from_image(bytes)` (2 GB or less: standard capacity,
larger: SDHC, as real cards), `SdCard::with_kind`, `image()`,
`modified()`, `dirty_blocks()` (written 512-byte blocks, to write back only
those), `clear_modified()`, `set_write_protected()`. `eject_card(slot)`
returns the card with its image.

## SD card

The card works byte by byte (`SdCard::exchange`), like an SPI master sees
it. Implemented:

* Power-up in SD mode: only CMD0 with a valid CRC (0x95) and chip select low
  is answered, switching to SPI mode (idle).
* N<sub>CR</sub> = 1 (R1 comes one byte after the command), N<sub>AC</sub> = 1 (the
  data token one byte after R1).
* CMD0, CMD1 (standard capacity only), CMD6 (no function switchable), CMD8
  (R7; CRC always checked), CMD9/CMD10 (CSD v1 / v2 and CID as data blocks
  with CRC16), CMD12 (stuff byte, then R1), CMD13 (R2, sticky error bits),
  CMD16 (1-512 for standard cards, which may read partial blocks that do
  not cross a 512-byte boundary; writes are 512 only), CMD17/CMD18,
  CMD24/CMD25 (tokens 0xFE / 0xFC, stop token 0xFD, data responses 0x05 /
  0x0B CRC error / 0x0D write error), CMD32/CMD33/CMD38 (erase to 0x00),
  CMD55, CMD58 (OCR: bit 31 after initialisation, bit 30 CCS for SDHC),
  CMD59 (CRC checking of commands and written data), ACMD13, ACMD22
  (blocks written), ACMD23, ACMD41 (idle for 2 polls, then ready; an SDHC
  card never gets ready without HCS), ACMD42, ACMD51 (SCR). An undefined
  ACMD runs as the ordinary command; other commands answer "illegal".
  In the idle state only CMD0/1/8/41/55/58/59 are accepted.
* Errors: reads/writes past the end of the image: R1 parameter error (and
  out-of-range in CMD13); a multiple block read running off the end sends
  the data error token 0x08.
* Busy after writes and erases: 7 bytes of 0x00, then the release byte
  0x0F. A real card releases MISO in the middle of a byte; esxDOS's write
  routine depends on that (it waits for a non-zero byte, and on 0xFF would
  spin through a 12800-read timeout per sector).
* Raising chip select abandons a partly received command, an unsent
  response, a multiple block read or a pending write; the CMD55 flag
  survives (esxDOS deselects between CMD55 and ACMD41).
* Both cards selected: their outputs are ANDed.

Images of any size: reads past the end (inside the last partial block)
return zeros, writes there are dropped. The CSD reports the size rounded
down to what it can express (512 KB units for SDHC, so SDHC images should
be at least 512 KB). CID: manufacturer 0, OEM "FE", product "FERRT"
(esxDOS shows it as "sda: FE FERRT").

## Tests

```sh
export CARGO_TARGET_DIR=/root/thingy/ferrite/target/agent-divmmc   # optional
cargo test -p zx-divmmc                                              # 51 tests, < 1 s
cargo test -p zx-divmmc --test esxdos -- --ignored --nocapture       # real firmware
```

* `src/tests.rs` (25): every entry point (delayed), the instant area, the
  off-area (opcode from DivMMC, unmapped after), the nested-entry trick,
  the esxDOS interrupt detour, CONMEM, MAPRAM (sticky, read-only bank 3,
  CONMEM override), the jumper, the latch tracking hidden states, bank
  switching and mirroring for every RAM size, reset vs power-on, the map
  generation, pages, both rules, host RAM in slot 0, trap PCs, port
  decoding, save states. `src/crc.rs`: CRC7 / CRC16 known values.
* `tests/sd_protocol.rs` (26), all through ports 0xE7/0xEB as a driver
  does: power-up and CMD0 CRC, response timing and pipelined reads, the
  init sequence (CMD0, CMD8, CMD55 + ACMD41 loop, CMD58) for SD and SDHC,
  SDHC without HCS, illegal commands in the idle state, CMD1, CSD capacity
  (decoded per the specification) and CID, single and multiple block reads
  with CMD12, partial blocks, reads past the end, single and multiple block
  writes, CRC checking, write protection, erase, SCR / SD status / CMD6,
  chip select behaviour, two cards, power cycling, odd image sizes, and
  FAT16 and FAT32 volumes made by the test's own formatter
  (`tests/common`) read back file by file through the SPI protocol.
* `tests/esxdos.rs` (ignored): a minimal 48K Spectrum on the `z80` crate
  boots esxDOS 0.8.9 from `$ESXDOS_DIR` or
  `/root/thingy/third_party/esxdos/0.8.9` (unzipped esxdos089.zip; outside
  this repository) with a FAT16 card made from its `SYS/` and `BIN/`.
  Result: the boot screen shows "sda: FE FERRT", "hd0: FERRITE, FAT16,
  31744KB", loads ESXDOS.SYS, NMI.SYS and BETADISK.SYS (RTC.SYS is
  "[ERROR]": the distribution has none, a plain DivMMC has no clock) and
  returns to 48 BASIC. `.ls` lists the card, `.tapein ferrite.tap` +
  `LOAD ""` loads and runs a TAP through the 0x0562 trap, `.mkdir` and
  `.cp` write through esxDOS's own driver (checked by reading the image's
  FAT from outside), the NMI button opens the NMI.SYS browser, which loads a
  TAP from the root and from a subdirectory. Standard and SDHC cards, and
  the BasicRomOnly rule. Screens are saved as PNG to `$ESXDOS_SHOTS` or
  the temporary directory.

## Known gaps

* No real EEPROM/flash programming timing or command sequences: a write
  under CONMEM with the jumper set lands immediately.
* SD timing is in bytes, not time: busy lasts 8 bytes, ACMD41 needs 3
  polls, whatever the CPU speed.
* No MMC (CMD1-only) cards, no SDXC distinction (large images are SDHC with
  a CSD v2, which describes up to 2 TB), no password/lock commands (CMD42),
  no write-protect groups (CMD28-30), no CMD56.
* The ZX Spectrum Next's extensions (configurable entry points, instant
  0x0066, RETN unmapping, readable port 0xE3) and the DivIDE r_gal 16 KB
  mode are not emulated.
* +2A/+3 special paging: the choice above (DivMMC hidden) is a deliberate
  simplification of a bus conflict on real hardware.
