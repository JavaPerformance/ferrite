//! Save states: the registers, the RAM, the EEPROM and each card's
//! protocol state (not the card images, which can be gigabytes: a restored
//! state sees the cards as they are now).

use crate::sd::{Phase, Protocol};
use crate::{DivMmc, HostSlot0, PAGE_SIZE};
use std::collections::VecDeque;

const MAGIC: &[u8; 4] = b"DivM";
const VERSION: u8 = 1;

/// Why [`DivMmc::load_state`] refused a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateError {
    /// Not a DivMMC state, or a version this crate does not know.
    Format,
    /// The state ends early or has impossible values.
    Corrupt,
    /// The state was saved with a different amount of RAM.
    RamSize { state_kb: usize, ours_kb: usize },
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateError::Format => write!(f, "not a DivMMC state (or an unknown version)"),
            StateError::Corrupt => write!(f, "corrupt DivMMC state"),
            StateError::RamSize { state_kb, ours_kb } => {
                write!(
                    f,
                    "DivMMC state has {state_kb} KB of RAM, this interface {ours_kb} KB"
                )
            }
        }
    }
}

impl std::error::Error for StateError {}

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn b(&mut self, v: bool) {
        self.0.push(v as u8);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
    }
}

struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], StateError> {
        if self.0.len() < n {
            return Err(StateError::Corrupt);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, StateError> {
        Ok(self.take(1)?[0])
    }
    fn b(&mut self) -> Result<bool, StateError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(StateError::Corrupt),
        }
    }
    fn u32(&mut self) -> Result<u32, StateError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, StateError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Result<&'a [u8], StateError> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

fn save_protocol(w: &mut W, p: &Protocol) {
    w.b(p.selected);
    w.b(p.spi_mode);
    w.b(p.ready);
    w.b(p.app_cmd);
    w.b(p.crc_on);
    w.u32(p.block_len);
    w.u8(p.init_polls);
    w.0.extend_from_slice(&p.cmd);
    w.u8(p.cmd_len);
    let out: Vec<u8> = p.out.iter().copied().collect();
    w.bytes(&out);
    w.u32(p.busy);
    match p.phase {
        Phase::Command => w.u8(0),
        Phase::ReadMulti { next, ended } => {
            w.u8(1);
            w.u64(next);
            w.b(ended);
        }
        Phase::WriteToken { multi, addr } => {
            w.u8(2);
            w.b(multi);
            w.u64(addr);
        }
        Phase::WriteData { multi, addr } => {
            w.u8(3);
            w.b(multi);
            w.u64(addr);
        }
    }
    w.bytes(&p.buf);
    w.u64(p.erase_start);
    w.u64(p.erase_end);
    w.u8(p.status);
    w.u32(p.written);
}

fn load_protocol(r: &mut R) -> Result<Protocol, StateError> {
    let selected = r.b()?;
    let spi_mode = r.b()?;
    let ready = r.b()?;
    let app_cmd = r.b()?;
    let crc_on = r.b()?;
    let block_len = r.u32()?;
    let init_polls = r.u8()?;
    let cmd: [u8; 6] = r.take(6)?.try_into().unwrap();
    let cmd_len = r.u8()?;
    let out: VecDeque<u8> = r.bytes()?.iter().copied().collect();
    let busy = r.u32()?;
    let phase = match r.u8()? {
        0 => Phase::Command,
        1 => Phase::ReadMulti {
            next: r.u64()?,
            ended: r.b()?,
        },
        2 => Phase::WriteToken {
            multi: r.b()?,
            addr: r.u64()?,
        },
        3 => Phase::WriteData {
            multi: r.b()?,
            addr: r.u64()?,
        },
        _ => return Err(StateError::Corrupt),
    };
    let buf = r.bytes()?.to_vec();
    if cmd_len > 5 || buf.len() > 514 || !(1..=512).contains(&block_len) {
        return Err(StateError::Corrupt);
    }
    Ok(Protocol {
        selected,
        spi_mode,
        ready,
        app_cmd,
        crc_on,
        block_len,
        init_polls,
        cmd,
        cmd_len,
        out,
        busy,
        phase,
        buf,
        erase_start: r.u64()?,
        erase_end: r.u64()?,
        status: r.u8()?,
        written: r.u32()?,
    })
}

impl DivMmc {
    /// Everything needed to resume exactly: registers, latches, RAM,
    /// EEPROM, the host slot 0 and each inserted card's protocol state.
    /// Not saved: the configuration (rule, EEPROM jumper) and the card
    /// images.
    pub fn save_state(&self) -> Vec<u8> {
        let mut w = W(Vec::with_capacity(self.mem.len() + 256));
        w.0.extend_from_slice(MAGIC);
        w.u8(VERSION);
        w.u32(self.banks as u32 * 8);
        w.u8(self.control);
        w.b(self.automap);
        w.b(self.nmi_armed);
        w.u8(self.slot0 as u8);
        w.u8(self.card_select);
        w.u8(self.spi_latch);
        w.b(self.eeprom_modified);
        w.0.extend_from_slice(&self.mem);
        for card in &self.cards {
            match card {
                Some(card) => {
                    w.b(true);
                    save_protocol(&mut w, &card.p);
                }
                None => w.b(false),
            }
        }
        w.0
    }

    /// Restore a state from [`DivMmc::save_state`]. A card's protocol state
    /// is restored into the card now in that slot; a slot that was empty
    /// when saving powers its current card up from scratch. On error
    /// nothing is changed.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        let mut r = R(data);
        if r.take(4).ok() != Some(MAGIC.as_slice()) || r.u8()? != VERSION {
            return Err(StateError::Format);
        }
        let state_kb = r.u32()? as usize;
        if state_kb != self.banks * 8 {
            return Err(StateError::RamSize {
                state_kb,
                ours_kb: self.banks * 8,
            });
        }
        let control = r.u8()?;
        let automap = r.b()?;
        let nmi_armed = r.b()?;
        let slot0 = match r.u8()? {
            0 => HostSlot0::BasicRom,
            1 => HostSlot0::OtherRom,
            2 => HostSlot0::Ram,
            _ => return Err(StateError::Corrupt),
        };
        let card_select = r.u8()?;
        let spi_latch = r.u8()?;
        let eeprom_modified = r.b()?;
        let mem = r.take(PAGE_SIZE * (1 + self.banks))?;
        let mut protocols = [None, None];
        for p in protocols.iter_mut() {
            if r.b()? {
                *p = Some(load_protocol(&mut r)?);
            }
        }
        if !r.0.is_empty() {
            return Err(StateError::Corrupt);
        }
        self.mem.copy_from_slice(mem);
        self.control = control;
        self.automap = automap;
        self.nmi_armed = nmi_armed;
        self.slot0 = slot0;
        self.spi_latch = spi_latch;
        self.eeprom_modified = eeprom_modified;
        self.card_select = card_select;
        for (i, (card, p)) in self.cards.iter_mut().zip(protocols).enumerate() {
            if let Some(card) = card {
                match p {
                    Some(p) => card.p = p,
                    None => card.power_cycle(),
                }
                card.p.selected = card_select & (1 << i) == 0;
            }
        }
        self.refresh();
        Ok(())
    }
}
