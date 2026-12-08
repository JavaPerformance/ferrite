//! Wire format. All integers little-endian. Every datagram starts with
//! `"FeNP"`, the protocol version and a packet kind.

use crate::input::Input;

pub const MAGIC: [u8; 4] = *b"FeNP";
/// Bumped on any incompatible change (packets or the meaning of inputs).
pub const VERSION: u8 = 1;
/// Largest datagram we send (stays under the common 1500-byte MTU with
/// IPv6 and tunnel headers).
pub const MAX_PACKET: usize = 1280;
/// State transfer payload bytes per chunk.
pub const CHUNK: usize = 1180;
/// Most inputs carried by one packet.
pub const MAX_INPUTS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// The other side speaks a different protocol version.
    Version,
    /// The host already has a guest.
    Busy,
    Unknown(u8),
}

impl RejectReason {
    fn to_u8(self) -> u8 {
        match self {
            RejectReason::Version => 1,
            RejectReason::Busy => 2,
            RejectReason::Unknown(v) => v,
        }
    }
    fn from_u8(v: u8) -> RejectReason {
        match v {
            1 => RejectReason::Version,
            2 => RejectReason::Busy,
            v => RejectReason::Unknown(v),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InputMsg {
    pub conn: u32,
    pub epoch: u16,
    /// The sender's current frame (frames simulated so far).
    pub frame: u32,
    /// How many of the receiver's inputs the sender has (contiguous from
    /// frame 0): the first frame it still needs.
    pub ack: u32,
    /// The sender's frame advantage (how far it thinks it is ahead), in
    /// hundredths of a frame.
    pub advantage: i16,
    /// The sender's clock in ms, and the last such value it received from
    /// the receiver plus how long ago (ms) it received it: RTT measurement.
    pub ts: u32,
    pub echo_ts: u32,
    pub echo_hold: u16,
    /// The sender's own inputs for frames `start..start + inputs.len()`.
    pub start: u32,
    pub inputs: Vec<Input>,
    /// (frame, state hash) of the sender's latest confirmed checks.
    pub checks: Vec<(u32, u64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Packet {
    /// Guest -> host: let me in. `nonce` identifies this attempt.
    Hello { nonce: u32 },
    /// Host -> guest: accepted; `conn` tags the rest of the connection.
    Welcome { nonce: u32, conn: u32 },
    Reject { nonce: u32, reason: RejectReason },
    /// Host -> guest: piece `index` of `count` of the state for `epoch`.
    Chunk { conn: u32, epoch: u16, index: u16, count: u16, data: Vec<u8> },
    /// Guest -> host: which chunks of `epoch` have arrived (bit per chunk).
    ChunkAck { conn: u32, epoch: u16, count: u16, bits: Vec<u8> },
    Inputs(InputMsg),
    /// Leaving (sent a few times).
    Bye { conn: u32 },
    /// Guest -> host: please send a fresh state (e.g. after a desync).
    ResyncRequest { conn: u32, epoch: u16 },
    /// Host -> guest, every 250 ms while suspended: play is stopped until
    /// a state for a later epoch arrives (the guest answers with an empty
    /// `ChunkAck` as keepalive).
    Hold { conn: u32, epoch: u16 },
}

const K_HELLO: u8 = 1;
const K_WELCOME: u8 = 2;
const K_REJECT: u8 = 3;
const K_CHUNK: u8 = 4;
const K_CHUNK_ACK: u8 = 5;
const K_INPUTS: u8 = 6;
const K_BYE: u8 = 7;
const K_RESYNC: u8 = 8;
const K_HOLD: u8 = 9;

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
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
}

struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = W(Vec::with_capacity(64));
        w.0.extend_from_slice(&MAGIC);
        w.u8(VERSION);
        match self {
            Packet::Hello { nonce } => {
                w.u8(K_HELLO);
                w.u32(*nonce);
            }
            Packet::Welcome { nonce, conn } => {
                w.u8(K_WELCOME);
                w.u32(*nonce);
                w.u32(*conn);
            }
            Packet::Reject { nonce, reason } => {
                w.u8(K_REJECT);
                w.u32(*nonce);
                w.u8(reason.to_u8());
            }
            Packet::Chunk { conn, epoch, index, count, data } => {
                w.u8(K_CHUNK);
                w.u32(*conn);
                w.u16(*epoch);
                w.u16(*index);
                w.u16(*count);
                w.0.extend_from_slice(data);
            }
            Packet::ChunkAck { conn, epoch, count, bits } => {
                w.u8(K_CHUNK_ACK);
                w.u32(*conn);
                w.u16(*epoch);
                w.u16(*count);
                w.0.extend_from_slice(bits);
            }
            Packet::Inputs(m) => {
                w.u8(K_INPUTS);
                w.u32(m.conn);
                w.u16(m.epoch);
                w.u32(m.frame);
                w.u32(m.ack);
                w.u16(m.advantage as u16);
                w.u32(m.ts);
                w.u32(m.echo_ts);
                w.u16(m.echo_hold);
                w.u32(m.start);
                // Run-length coded: inputs rarely change every frame.
                let runs: Vec<(u8, Input)> = runs(&m.inputs[..m.inputs.len().min(MAX_INPUTS)]);
                w.u8(runs.len() as u8);
                for (n, i) in runs {
                    w.u8(n);
                    w.0.extend_from_slice(&i.to_bytes());
                }
                w.u8(m.checks.len().min(8) as u8);
                for &(f, h) in m.checks.iter().take(8) {
                    w.u32(f);
                    w.u64(h);
                }
            }
            Packet::Bye { conn } => {
                w.u8(K_BYE);
                w.u32(*conn);
            }
            Packet::ResyncRequest { conn, epoch } => {
                w.u8(K_RESYNC);
                w.u32(*conn);
                w.u16(*epoch);
            }
            Packet::Hold { conn, epoch } => {
                w.u8(K_HOLD);
                w.u32(*conn);
                w.u16(*epoch);
            }
        }
        w.0
    }

    /// `Err(Some(nonce))`: a Hello of another protocol version (so the host
    /// can say why it refuses); `Err(None)`: not ours or malformed.
    pub fn decode(data: &[u8]) -> Result<Packet, Option<u32>> {
        let mut r = R(data);
        if r.take(4) != Some(&MAGIC[..]) {
            return Err(None);
        }
        let version = r.u8().ok_or(None)?;
        let kind = r.u8().ok_or(None)?;
        if version != VERSION {
            // The Hello layout never changes, so the nonce is readable.
            return Err(if kind == K_HELLO { r.u32() } else { None });
        }
        Self::decode_body(kind, &mut r).ok_or(None)
    }

    fn decode_body(kind: u8, r: &mut R) -> Option<Packet> {
        Some(match kind {
            K_HELLO => Packet::Hello { nonce: r.u32()? },
            K_WELCOME => Packet::Welcome { nonce: r.u32()?, conn: r.u32()? },
            K_REJECT => Packet::Reject { nonce: r.u32()?, reason: RejectReason::from_u8(r.u8()?) },
            K_CHUNK => {
                let (conn, epoch, index, count) = (r.u32()?, r.u16()?, r.u16()?, r.u16()?);
                if index >= count || r.0.len() > CHUNK {
                    return None;
                }
                Packet::Chunk { conn, epoch, index, count, data: r.0.to_vec() }
            }
            K_CHUNK_ACK => {
                let (conn, epoch, count) = (r.u32()?, r.u16()?, r.u16()?);
                let bits = r.take((count as usize).div_ceil(8))?.to_vec();
                Packet::ChunkAck { conn, epoch, count, bits }
            }
            K_INPUTS => {
                let conn = r.u32()?;
                let epoch = r.u16()?;
                let frame = r.u32()?;
                let ack = r.u32()?;
                let advantage = r.u16()? as i16;
                let ts = r.u32()?;
                let echo_ts = r.u32()?;
                let echo_hold = r.u16()?;
                let start = r.u32()?;
                let nruns = r.u8()?;
                let mut inputs = Vec::new();
                for _ in 0..nruns {
                    let n = r.u8()?;
                    let i = Input::from_bytes(r.take(9)?);
                    if n == 0 || inputs.len() + n as usize > MAX_INPUTS {
                        return None;
                    }
                    inputs.extend(std::iter::repeat_n(i, n as usize));
                }
                start.checked_add(inputs.len() as u32)?;
                let nchecks = r.u8()?;
                let mut checks = Vec::new();
                for _ in 0..nchecks {
                    checks.push((r.u32()?, r.u64()?));
                }
                Packet::Inputs(InputMsg { conn, epoch, frame, ack, advantage, ts, echo_ts, echo_hold, start, inputs, checks })
            }
            K_BYE => Packet::Bye { conn: r.u32()? },
            K_RESYNC => Packet::ResyncRequest { conn: r.u32()?, epoch: r.u16()? },
            K_HOLD => Packet::Hold { conn: r.u32()?, epoch: r.u16()? },
            _ => return None,
        })
    }
}

fn runs(inputs: &[Input]) -> Vec<(u8, Input)> {
    let mut out: Vec<(u8, Input)> = Vec::new();
    for &i in inputs {
        match out.last_mut() {
            Some((n, last)) if *last == i && *n < 255 => *n += 1,
            _ => out.push((1, i)),
        }
    }
    out
}

/// What the host tells the guest about the session alongside the state.
#[derive(Clone, Debug, PartialEq)]
pub struct StateMeta {
    /// FNV-1a 64 of the raw state.
    pub hash: u64,
    pub raw_len: u32,
    pub ports: [crate::JoystickPort; 2],
    /// Frames between state checks (both sides must check the same frames).
    pub check_interval: u32,
    pub options: crate::session::NetMachineOptions,
}

impl StateMeta {
    const LEN: usize = 8 + 4 + 2 + 4 + crate::session::NetMachineOptions::LEN;

    /// Meta then the compressed state: the blob that is cut into chunks.
    pub fn encode_blob(&self, compressed: &[u8]) -> Vec<u8> {
        let mut w = W(Vec::with_capacity(Self::LEN + compressed.len()));
        w.u64(self.hash);
        w.u32(self.raw_len);
        w.u8(self.ports[0].to_u8());
        w.u8(self.ports[1].to_u8());
        w.u32(self.check_interval);
        w.0.extend_from_slice(&self.options.encode());
        w.0.extend_from_slice(compressed);
        w.0
    }

    pub fn decode_blob(blob: &[u8]) -> Option<(StateMeta, &[u8])> {
        let mut r = R(blob);
        let hash = r.u64()?;
        let raw_len = r.u32()?;
        let ports = [crate::JoystickPort::from_u8(r.u8()?)?, crate::JoystickPort::from_u8(r.u8()?)?];
        let check_interval = r.u32()?;
        let options = crate::session::NetMachineOptions::decode(r.take(crate::session::NetMachineOptions::LEN)?)?;
        Some((StateMeta { hash, raw_len, ports, check_interval, options }, r.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip() {
        let mut a = Input::NONE;
        a.keys[3] = 0x11;
        let b = Input { keys: [1, 2, 3, 4, 5, 6, 7, 8], joystick: 0x1F };
        let packets = vec![
            Packet::Hello { nonce: 7 },
            Packet::Welcome { nonce: 7, conn: 0xDEAD_BEEF },
            Packet::Reject { nonce: 1, reason: RejectReason::Busy },
            Packet::Chunk { conn: 1, epoch: 2, index: 3, count: 9, data: vec![1, 2, 3] },
            Packet::ChunkAck { conn: 1, epoch: 2, count: 9, bits: vec![0xFF, 1] },
            Packet::Inputs(InputMsg {
                conn: 5,
                epoch: 1,
                frame: 1000,
                ack: 998,
                advantage: -150,
                ts: 123_456,
                echo_ts: 99,
                echo_hold: 4,
                start: 990,
                inputs: vec![a, a, a, b, a, Input::NONE],
                checks: vec![(960, 0x1234_5678_9ABC_DEF0), (900, 1)],
            }),
            Packet::Bye { conn: 5 },
            Packet::ResyncRequest { conn: 5, epoch: 3 },
            Packet::Hold { conn: 5, epoch: 4 },
        ];
        for p in packets {
            let e = p.encode();
            assert!(e.len() <= MAX_PACKET);
            assert_eq!(Packet::decode(&e), Ok(p.clone()));
            // Truncations never panic and never decode to something else
            // (chunks excepted: their payload is the rest of the datagram).
            for n in 0..e.len() {
                if let Ok(q) = Packet::decode(&e[..n]) {
                    assert!(matches!(q, Packet::Chunk { .. } | Packet::ChunkAck { .. }), "{q:?}");
                }
            }
        }
        let mut old = Packet::Hello { nonce: 42 }.encode();
        old[4] = VERSION + 1;
        assert_eq!(Packet::decode(&old), Err(Some(42)));
        assert_eq!(Packet::decode(b"hello world"), Err(None));
    }

    #[test]
    fn full_input_packet_fits() {
        let mut inputs = Vec::new();
        for k in 0..MAX_INPUTS {
            inputs.push(Input { keys: [k as u8 & 0x1F; 8], joystick: (k as u8 + 1) & 0x1F });
        }
        let m = InputMsg {
            conn: 1,
            epoch: 1,
            frame: 1,
            ack: 1,
            advantage: 0,
            ts: 0,
            echo_ts: 0,
            echo_hold: 0,
            start: 0,
            inputs,
            checks: vec![(1, 1); 2],
        };
        assert!(Packet::Inputs(m).encode().len() <= MAX_PACKET);
    }
}
