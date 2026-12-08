//! The internal state format used for rewind and quick-save slots: compact,
//! exact (it also keeps what snapshot formats lose, such as Q, the
//! interrupt-blocking flags, the FLASH phase and the tape position).

use crate::machine::Machine;
use crate::snapshot::model_banks;
use crate::Model;

const MAGIC: &[u8; 4] = b"FeST";
/// 2: adds the instruction counter. Version 1 states still load.
const VERSION: u8 = 2;

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn b(&mut self, v: bool) {
        self.0.push(v as u8);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
}

struct R<'a>(&'a [u8], usize);

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.0.get(self.1..self.1 + n).ok_or("truncated state")?;
        self.1 += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn b(&mut self) -> Result<bool, String> {
        Ok(self.u8()? != 0)
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

pub(crate) fn save(m: &Machine) -> Vec<u8> {
    let mut w = W(Vec::with_capacity(140_000));
    w.bytes(MAGIC);
    w.u8(VERSION);
    let model = m.bus.model;
    w.u8(Model::ALL.iter().position(|x| *x == model).unwrap() as u8);
    let c = &m.cpu;
    for v in [c.af, c.bc, c.de, c.hl, c.af_alt, c.bc_alt, c.de_alt, c.hl_alt, c.ix, c.iy, c.sp, c.pc, c.wz] {
        w.u16(v);
    }
    w.u8(c.i);
    w.u8(c.r);
    w.b(c.iff1);
    w.b(c.iff2);
    w.u8(c.im);
    w.b(c.halted);
    w.u8(c.q);
    w.b(c.ei_pending);
    w.b(c.nmi_pending);
    w.b(c.ld_a_ir);

    let b = &m.bus;
    w.u32(b.t);
    w.u8(b.p7ffd);
    w.u8(b.p1ffd);
    w.u8(b.border);
    w.u8(b.port_fe);
    w.b(b.ulaplus.enabled);
    w.u8(b.ulaplus.register);
    w.bytes(&b.ulaplus.palette);
    w.u8(b.mouse_x);
    w.u8(b.mouse_y);
    w.u8(b.ay.selected());
    w.bytes(&b.ay.registers());
    w.u32(b.video.flash_counter);
    w.u64(m.frames);
    w.u64(m.instruction_count());
    match &b.tape {
        Some(p) => {
            w.b(true);
            w.u32(p.current_block() as u32);
            w.b(p.is_playing());
        }
        None => w.b(false),
    }
    for &bank in model_banks(model) {
        w.bytes(m.bus.bank(bank));
    }
    // Optional sections: tag, length, data.
    if m.bus.scld != 0 {
        w.bytes(b"SCLD");
        w.u32(1);
        w.u8(m.bus.scld);
    }
    if let Some(ay2) = &m.bus.ay2 {
        w.bytes(b"AY2 ");
        w.u32(18);
        w.u8(m.bus.ay_current);
        w.u8(ay2.selected());
        w.bytes(&ay2.registers());
    }
    if let Some(b) = &m.bus.beta {
        let r = b.registers();
        w.bytes(b"BETA");
        w.u32(7);
        w.bytes(&[b.active() as u8, r.system, r.status, r.track, r.sector, r.data, r.command]);
    }
    if let Some(d) = &m.bus.divmmc {
        let s = d.save_state();
        w.bytes(b"DMMC");
        w.u32(s.len() as u32);
        w.bytes(&s);
    }
    w.0
}

pub(crate) fn load(m: &mut Machine, data: &[u8]) -> Result<(), String> {
    let mut r = R(data, 0);
    if r.take(4)? != MAGIC {
        return Err("not a Ferrite state".into());
    }
    let version = r.u8()?;
    if version != VERSION && version != 1 {
        return Err("state from a different Ferrite version".into());
    }
    let model = *Model::ALL.get(r.u8()? as usize).ok_or("bad model in state")?;
    let mut c = z80::Z80::new();
    let mut regs = [0u16; 13];
    for v in regs.iter_mut() {
        *v = r.u16()?;
    }
    [c.af, c.bc, c.de, c.hl, c.af_alt, c.bc_alt, c.de_alt, c.hl_alt, c.ix, c.iy, c.sp, c.pc, c.wz] = regs;
    c.i = r.u8()?;
    c.r = r.u8()?;
    c.iff1 = r.b()?;
    c.iff2 = r.b()?;
    c.im = r.u8()?;
    c.halted = r.b()?;
    c.q = r.u8()?;
    c.ei_pending = r.b()?;
    c.nmi_pending = r.b()?;
    c.ld_a_ir = r.b()?;

    let t = r.u32()?;
    let p7ffd = r.u8()?;
    let p1ffd = r.u8()?;
    let border = r.u8()?;
    let port_fe = r.u8()?;
    let plus_enabled = r.b()?;
    let plus_reg = r.u8()?;
    let mut palette = [0u8; 64];
    palette.copy_from_slice(r.take(64)?);
    let mouse_x = r.u8()?;
    let mouse_y = r.u8()?;
    let ay_sel = r.u8()?;
    let mut ay_regs = [0u8; 16];
    ay_regs.copy_from_slice(r.take(16)?);
    let flash = r.u32()?;
    let frames = r.u64()?;
    let instructions = if version >= 2 { Some(r.u64()?) } else { None };
    let tape = if r.b()? { Some((r.u32()? as usize, r.b()?)) } else { None };
    let mut banks = Vec::new();
    for &bank in model_banks(model) {
        banks.push((bank, r.take(0x4000)?.to_vec()));
    }
    let mut divmmc_state = None;
    let mut beta_state = None;
    let mut scld = 0u8;
    let mut ay2_state = None;
    while r.1 + 8 <= r.0.len() {
        let tag: [u8; 4] = r.take(4)?.try_into().unwrap();
        let len = r.u32()? as usize;
        let body = r.take(len)?.to_vec();
        if &tag == b"DMMC" {
            divmmc_state = Some(body);
        } else if &tag == b"BETA" && body.len() >= 7 {
            beta_state = Some(body);
        } else if &tag == b"SCLD" && !body.is_empty() {
            scld = body[0];
        } else if &tag == b"AY2 " && body.len() >= 18 {
            ay2_state = Some(body);
        }
    }

    if model != m.bus.model {
        m.set_model(model);
    }
    let b = &mut m.bus;
    for (bank, d) in banks {
        b.bank_mut(bank).copy_from_slice(&d);
    }
    b.p7ffd = p7ffd;
    b.p1ffd = p1ffd;
    b.update_paging();
    b.border = border;
    b.port_fe = port_fe;
    b.ulaplus.enabled = plus_enabled;
    b.ulaplus.register = plus_reg;
    b.ulaplus.palette = palette;
    b.mouse_x = mouse_x;
    b.mouse_y = mouse_y;
    b.ay.set_registers(&ay_regs);
    b.ay.select(ay_sel);
    b.video.flash_counter = flash;
    b.t = t;
    b.tape_t = t;
    m.cpu = c;
    m.restore_counters(frames, instructions);
    if let (Some((block, playing)), Some(p)) = (tape, m.tape_player_mut()) {
        if p.current_block() != block {
            p.seek(block);
        }
        if playing {
            p.play();
        } else {
            p.stop();
        }
    }
    m.bus.scld = scld;
    // Peripherals without saved state: keep their clocks consistent.
    let now = m.bus.frame_base + t as u64;
    if let Some(i) = m.bus.if1.as_mut() {
        i.rebase(now);
        i.set_paged(false);
    }
    m.bus.if1_mapped = false;
    if let Some(p) = m.bus.printer.as_mut() {
        p.rebase(now);
    }
    if let (Some(s), Some(ay2)) = (&ay2_state, m.bus.ay2.as_mut()) {
        let mut regs = [0u8; 16];
        regs.copy_from_slice(&s[2..18]);
        ay2.set_registers(&regs);
        ay2.select(s[1]);
    }
    m.bus.ay_current = ay2_state.as_ref().map_or(0, |s| s[0] & 1);
    if let (Some(s), Some(b)) = (beta_state, m.bus.beta.as_mut()) {
        let r = zx_beta::Registers { system: s[1], status: s[2], track: s[3], sector: s[4], data: s[5], command: s[6] };
        b.set_registers(&r, now);
        b.set_active(s[0] != 0);
        m.bus.update_paging();
    }
    if let (Some(s), Some(d)) = (divmmc_state, m.bus.divmmc.as_mut()) {
        d.load_state(&s).map_err(|e| format!("DivMMC state: {e:?}"))?;
    }
    m.bus.restart_audio(t);
    m.bus.redraw_video();
    Ok(())
}
