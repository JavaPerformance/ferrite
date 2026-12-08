//! Hardware options for a tape: which of the Machine menu's options
//! (TurboSound, the AY on a 16K/48K, Specdrum, Covox, ULAplus, the
//! Kempston mouse, a light gun, the joysticks, the Issue 2 keyboard, the
//! storage interfaces and the printer) a tape uses, how sure, and why.
//!
//! The same layers as the machine choice (machine_hint.rs), all in
//! [`crate::Assessment::options`]:
//!
//! 1. **The TZX hardware block (0x33)**, every entry, not only the
//!    computers: a device the tape "uses" is certain (1.0, firm); "runs
//!    with it", "runs but does not use it" and "does not run with it" are
//!    notes.
//! 2. **A tag in the file name**, 98 %: `[lightgun]`, `[gunstick]`,
//!    `[kempston]`, `[AY]`, `[ULAplus version]` and the like.
//! 3. **The ports the program uses in the two trial runs** (the 128K trial
//!    and the 48K probe; only the program's accesses, never the ROM's,
//!    as for the machine): strong signals are firm, weak ones are offers.
//! 4. **The code on the tape**: ULAplus's ports, an offer when no trial
//!    ran; TurboSound's select and the mouse's ports are notes (the
//!    trials rarely confirm them).
//!
//! A tape that belongs to a game project gets notes only (confidence 0):
//! the project decides its own hardware (hwtest probes for every device on
//! purpose). Frontends only ever turn options on, never off. The rates
//! behind the thresholds: MACHINE_CHOICE.md, "Option calibration".

use crate::{Model, Options};

pub(crate) const DEVICE_AY: usize = 0;
pub(crate) const DEVICE_TURBOSOUND: usize = 1;
pub(crate) const DEVICE_SPECDRUM: usize = 2;
pub(crate) const DEVICE_COVOX: usize = 3;
pub(crate) const DEVICE_ULAPLUS: usize = 4;
pub(crate) const DEVICE_ULAPLUS_PROBE: usize = 5;
pub(crate) const DEVICE_MOUSE: usize = 6;
pub(crate) const DEVICE_FULLER: usize = 7;
pub(crate) const DEVICE_TURBOSOUND_VOICE: usize = 8;
pub(crate) const DEVICES: usize = 9;

/// One device's port use in a trial run (the program's accesses only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceUse {
    /// Accesses (writes or reads, as the device is used).
    pub count: u32,
    /// Frames with at least one.
    pub frames: u32,
    /// Distinct values written (the DACs: 0 to 256).
    pub values: u16,
}

/// The hardware options' ports a trial run saw the program use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortSignals {
    /// Deliberate AY access: register selects (OUT $FFFD of 0-15), and the
    /// data writes and reads after one.
    pub ay: DeviceUse,
    /// OUT $FFFD of $FE: TurboSound's second AY selected.
    pub turbosound: DeviceUse,
    /// The second AY given a volume: a data write of a non-zero volume
    /// to register 8, 9 or 10 while it is selected. (Many players select
    /// it every frame to be TurboSound-safe and leave it silent.)
    pub turbosound_voice: DeviceUse,
    /// OUT $DF (low byte): the Specdrum's DAC.
    pub specdrum: DeviceUse,
    /// OUT $FB (low byte): the Covox's DAC (also the ZX Printer's port).
    pub covox: DeviceUse,
    /// ULAplus palette writes ($FF3B with a palette register selected;
    /// `values`: the distinct entries).
    pub ulaplus: DeviceUse,
    /// The ULAplus palette mode switched on (register $40, bit 0).
    pub ulaplus_mode: bool,
    /// ULAplus register selects ($BF3B) and data reads ($FF3B): looking
    /// for it.
    pub ulaplus_probe: DeviceUse,
    /// IN $FBDF, $FFDF, $FADF: the Kempston mouse's X, Y and buttons.
    pub mouse: DeviceUse,
    /// Both X and Y were read.
    pub mouse_xy: bool,
    /// IN $7F (low byte): the Fuller joystick.
    pub fuller: DeviceUse,
}

impl PortSignals {
    pub(crate) fn device_mut(&mut self, n: usize) -> &mut DeviceUse {
        match n {
            DEVICE_AY => &mut self.ay,
            DEVICE_TURBOSOUND => &mut self.turbosound,
            DEVICE_SPECDRUM => &mut self.specdrum,
            DEVICE_COVOX => &mut self.covox,
            DEVICE_ULAPLUS => &mut self.ulaplus,
            DEVICE_ULAPLUS_PROBE => &mut self.ulaplus_probe,
            DEVICE_MOUSE => &mut self.mouse,
            DEVICE_TURBOSOUND_VOICE => &mut self.turbosound_voice,
            _ => &mut self.fuller,
        }
    }
}

/// A hardware option of the Machine menu (or a joystick interface, a
/// light gun, an interface to attach).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Peripheral {
    /// An AY at the 128K's ports on a 16K/48K (Melodik and the like).
    AyOn48k,
    /// A second AY (TurboSound).
    TurboSound,
    /// The Specdrum's 8-bit DAC (port $DF).
    Specdrum,
    /// The Covox 8-bit DAC (port $FB).
    Covox,
    /// The ULAplus 64-colour palette.
    Ulaplus,
    KempstonMouse,
    LightGun,
    /// Joystick interfaces.
    Kempston,
    Cursor,
    Sinclair1,
    Sinclair2,
    Fuller,
    /// The Issue 2 keyboard (EAR read-back on port $FE).
    Issue2,
    /// Storage interfaces and the printer.
    DivMmc,
    Beta128,
    Interface1,
    Printer,
}

impl Peripheral {
    pub const ALL: [Peripheral; 17] = [
        Peripheral::AyOn48k,
        Peripheral::TurboSound,
        Peripheral::Specdrum,
        Peripheral::Covox,
        Peripheral::Ulaplus,
        Peripheral::KempstonMouse,
        Peripheral::LightGun,
        Peripheral::Kempston,
        Peripheral::Cursor,
        Peripheral::Sinclair1,
        Peripheral::Sinclair2,
        Peripheral::Fuller,
        Peripheral::Issue2,
        Peripheral::DivMmc,
        Peripheral::Beta128,
        Peripheral::Interface1,
        Peripheral::Printer,
    ];

    /// A stable id (JSON, tests).
    pub fn id(self) -> &'static str {
        match self {
            Peripheral::AyOn48k => "ay48",
            Peripheral::TurboSound => "turbosound",
            Peripheral::Specdrum => "specdrum",
            Peripheral::Covox => "covox",
            Peripheral::Ulaplus => "ulaplus",
            Peripheral::KempstonMouse => "kempston_mouse",
            Peripheral::LightGun => "light_gun",
            Peripheral::Kempston => "kempston",
            Peripheral::Cursor => "cursor",
            Peripheral::Sinclair1 => "sinclair1",
            Peripheral::Sinclair2 => "sinclair2",
            Peripheral::Fuller => "fuller",
            Peripheral::Issue2 => "issue2",
            Peripheral::DivMmc => "divmmc",
            Peripheral::Beta128 => "beta128",
            Peripheral::Interface1 => "interface1",
            Peripheral::Printer => "printer",
        }
    }

    /// For people: "Turn on the {name}?"
    pub fn name(self) -> &'static str {
        match self {
            Peripheral::AyOn48k => "AY for the 48K",
            Peripheral::TurboSound => "TurboSound",
            Peripheral::Specdrum => "Specdrum",
            Peripheral::Covox => "Covox",
            Peripheral::Ulaplus => "ULAplus",
            Peripheral::KempstonMouse => "Kempston mouse",
            Peripheral::LightGun => "light gun",
            Peripheral::Kempston => "Kempston joystick",
            Peripheral::Cursor => "cursor joystick",
            Peripheral::Sinclair1 => "Sinclair 1 joystick",
            Peripheral::Sinclair2 => "Sinclair 2 joystick",
            Peripheral::Fuller => "Fuller joystick",
            Peripheral::Issue2 => "Issue 2 keyboard",
            Peripheral::DivMmc => "DivMMC",
            Peripheral::Beta128 => "Beta 128",
            Peripheral::Interface1 => "Interface 1",
            Peripheral::Printer => "ZX Printer",
        }
    }

    pub fn from_id(id: &str) -> Option<Peripheral> {
        Peripheral::ALL.into_iter().find(|p| p.id() == id)
    }

    /// A joystick interface (one at a time: a frontend sets it only when
    /// none is chosen).
    pub fn is_joystick(self) -> bool {
        matches!(self, Peripheral::Kempston | Peripheral::Cursor | Peripheral::Sinclair1 | Peripheral::Sinclair2 | Peripheral::Fuller)
    }

    /// Turn it on in the machine's own [`Options`]; false for what a
    /// frontend attaches or chooses itself (interfaces, joysticks, the
    /// light gun).
    pub fn set(self, o: &mut Options) -> bool {
        match self {
            Peripheral::AyOn48k => o.ay_on_48k = true,
            Peripheral::TurboSound => o.turbosound = true,
            Peripheral::Specdrum => o.specdrum = true,
            Peripheral::Covox => o.covox = true,
            Peripheral::Ulaplus => o.ulaplus = true,
            Peripheral::KempstonMouse => o.kempston_mouse = true,
            Peripheral::Issue2 => o.issue2 = true,
            _ => return false,
        }
        true
    }

    /// It is on in `o` (None: not one of the machine's options).
    pub fn is_on(self, o: &Options) -> Option<bool> {
        Some(match self {
            Peripheral::AyOn48k => o.ay_on_48k,
            Peripheral::TurboSound => o.turbosound,
            Peripheral::Specdrum => o.specdrum,
            Peripheral::Covox => o.covox,
            Peripheral::Ulaplus => o.ulaplus,
            Peripheral::KempstonMouse => o.kempston_mouse,
            Peripheral::Issue2 => o.issue2,
            _ => return None,
        })
    }

    /// It does something on `model`: the AY on the 48K only on a 16K/48K
    /// (the others have an AY), the Issue 2 keyboard only on a 16K/48K.
    pub fn applies_to(self, model: Model) -> bool {
        match self {
            Peripheral::AyOn48k | Peripheral::Issue2 => matches!(model, Model::Spectrum16k | Model::Spectrum48k),
            _ => true,
        }
    }
}

/// Where a piece of option evidence comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionReason {
    /// The file's metadata says it uses it: the TZX hardware block
    /// (certain), or a `.z80` header (the AY flag certain, the joystick
    /// it was saved with an offer).
    HardwareUses,
    /// The TZX hardware block: runs with it, runs without using it, or
    /// does not run with it; a `.z80` header's default joystick (a note).
    HardwareNote,
    /// A tag in the file name.
    Name,
    /// The program's port use in a trial run: strong (firm) or weak (an
    /// offer).
    PortsStrong,
    PortsWeak,
    /// The code on the tape (an offer).
    Code,
    /// The tape belongs to a game project, which decides (a veto).
    Project,
}

impl OptionReason {
    pub fn id(self) -> &'static str {
        match self {
            OptionReason::HardwareUses => "hardware_uses",
            OptionReason::HardwareNote => "hardware_note",
            OptionReason::Name => "name",
            OptionReason::PortsStrong => "ports_strong",
            OptionReason::PortsWeak => "ports_weak",
            OptionReason::Code => "code",
            OptionReason::Project => "project",
        }
    }
}

/// One piece of evidence for an option: its weight is the probability it
/// gives on its own (0: a note).
#[derive(Clone, Debug, PartialEq)]
pub struct OptionEvidence {
    pub kind: OptionReason,
    pub detail: String,
    pub weight: f32,
}

/// What the assessment says about one option.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionHint {
    pub option: Peripheral,
    /// The probability the tape uses it (the strongest evidence; 0 with
    /// notes only, or vetoed).
    pub confidence: f32,
    /// Certain metadata, a tag or a strong port signal: a frontend may turn
    /// it on by itself (at its threshold). Else only an offer.
    pub firm: bool,
    pub evidence: Vec<OptionEvidence>,
}

impl OptionHint {
    /// "Specdrum, 95 %".
    pub fn headline(&self) -> String {
        format!("{}, {} %", self.option.name(), (self.confidence * 100.0).floor() as u32)
    }

    /// The evidence that counts, joined ("the game wrote the Specdrum's
    /// port $DF 4,096 times in a test run; ...").
    pub fn why(&self) -> String {
        let v: Vec<&str> = self.evidence.iter().filter(|e| e.weight > 0.0).map(|e| e.detail.as_str()).collect();
        if v.is_empty() { self.evidence.first().map_or(String::new(), |e| e.detail.clone()) } else { v.join("; ") }
    }

    /// The offer: "This game drives a Specdrum: turn it on?" with the
    /// first piece of evidence.
    pub fn offer(&self) -> String {
        let what = match self.option {
            Peripheral::AyOn48k => "This game plays the AY on a 48K",
            Peripheral::TurboSound => "This game drives a second AY (TurboSound)",
            Peripheral::Specdrum => "This game drives a Specdrum",
            Peripheral::Covox => "This game drives a Covox",
            Peripheral::Ulaplus => "This game sets a ULAplus palette",
            Peripheral::KempstonMouse => "This game reads a Kempston mouse",
            Peripheral::LightGun => "This game is played with a light gun",
            Peripheral::Kempston | Peripheral::Cursor | Peripheral::Sinclair1 | Peripheral::Sinclair2 | Peripheral::Fuller => {
                return format!("This game uses a {}: choose it?", self.option.name());
            }
            Peripheral::Issue2 => "This game needs an Issue 2 keyboard",
            Peripheral::DivMmc => "This game uses a DivMMC",
            Peripheral::Beta128 => "This game uses a Beta 128 disk interface",
            Peripheral::Interface1 => "This game uses the Interface 1 (microdrives)",
            Peripheral::Printer => "This game prints on the ZX Printer",
        };
        format!("{what}: turn it on?")
    }
}

// ------------------------------------------------------------ the layers

/// The probabilities (MACHINE_CHOICE.md, "Hardware options"): a strong
/// port signal, a weak one, ULAplus's code pattern (the trials confirmed
/// 627 of the 727 tapes it fires on; it counts only when no trial ran).
/// Tags count as [`NAME_TAG`].
pub const OPTION_STRONG: f32 = 0.95;
pub const OPTION_WEAK: f32 = 0.70;
pub const OPTION_CODE: f32 = 0.85;
use crate::machine_hint::NAME_TAG;

/// Frames of use that count as "every frame" (a player or a poll).
const EVERY_FRAME: u32 = 25;
/// A DAC playing samples: this many writes of this many distinct values
/// (strong); fewer of fewer (weak). A ZX Printer driver writes $FB with a
/// handful of control values, never 32.
const DAC_STRONG: (u32, u16) = (256, 32);
const DAC_WEAK: (u32, u16) = (16, 4);
/// Distinct ULAplus palette entries that count as setting a palette.
const ULAPLUS_PALETTE: u16 = 8;

/// The option a TZX hardware entry names (type, id: TZX 1.20's table),
/// or None (a computer, or a device Ferrite does not emulate).
pub(crate) fn hardware_option(hw_type: u8, hw_id: u8) -> Option<(Peripheral, &'static str)> {
    Some(match (hw_type, hw_id) {
        (3, 0) => (Peripheral::AyOn48k, "the classic AY (as on the 128K)"),
        (3, 3) => (Peripheral::Specdrum, "the SpecDrum"),
        (3, 4) => (Peripheral::AyOn48k, "an AY in ACB stereo (Melodik)"),
        (3, 5) => (Peripheral::AyOn48k, "an AY in ABC stereo"),
        (3, 7) => (Peripheral::Covox, "the Covox"),
        (4, 0) => (Peripheral::Kempston, "the Kempston joystick"),
        (4, 1) => (Peripheral::Cursor, "the cursor joystick (Protek, AGF)"),
        (4, 2) => (Peripheral::Sinclair2, "the Sinclair 2 joystick (keys 1-5)"),
        (4, 3) => (Peripheral::Sinclair1, "the Sinclair 1 joystick (keys 6-0)"),
        (4, 4) => (Peripheral::Fuller, "the Fuller joystick"),
        (5, 1) => (Peripheral::KempstonMouse, "the Kempston mouse"),
        (6, 1) => (Peripheral::LightGun, "the ZX light gun"),
        (6, 3) => (Peripheral::LightGun, "the Defender light gun"),
        (1, 0) => (Peripheral::Interface1, "the ZX Microdrive (Interface 1)"),
        (7, 0) => (Peripheral::Interface1, "the Interface 1's serial port"),
        (12, 0) => (Peripheral::Interface1, "the Interface 1's network"),
        (1, 5) => (Peripheral::Beta128, "TR-DOS (Beta 128)"),
        (1, 0x16) => (Peripheral::DivMmc, "the DivIDE (the DivMMC runs the same esxDOS)"),
        (9, 0) => (Peripheral::Printer, "the ZX Printer"),
        _ => return None,
    })
}

/// The options a TZX hardware block names, with the TZX info (0 runs, 1
/// uses, 2 runs but does not use, 3 does not run) and what it named. The
/// Issue 2 keyboard: a 48K Issue 1 board (whose keyboard reads like an
/// Issue 2) runs it and the 48K does not.
pub(crate) fn hardware_options(hw: &[zx_tape::HardwareInfo]) -> Vec<(Peripheral, u8, &'static str)> {
    let mut out: Vec<(Peripheral, u8, &'static str)> = Vec::new();
    for h in hw {
        if let Some((p, what)) = hardware_option(h.hw_type, h.hw_id) {
            // The strongest word for an option named twice ("uses" first).
            match out.iter_mut().find(|o| o.0 == p) {
                Some(o) if h.info == 1 => *o = (p, 1, what),
                Some(_) => {}
                None => out.push((p, h.info, what)),
            }
        }
    }
    let computer = |id: u8| hw.iter().find(|h| h.hw_type == 0 && h.hw_id == id).map(|h| h.info);
    // An AY on a tape that runs on a 128K (or a +2, +2A/+3, Pentagon,
    // Scorpion) is that machine's AY, not an interface for the 48K
    // (Batman - The Movie: "uses the AY", beeper only on a 48K).
    let on_128k = hw.iter().any(|h| h.hw_type == 0 && matches!(h.hw_id, 3 | 4 | 5 | 8 | 14 | 15) && h.info <= 1);
    if on_128k {
        for o in out.iter_mut().filter(|o| o.0 == Peripheral::AyOn48k) {
            *o = (Peripheral::AyOn48k, 0, "the AY, as on the 128K it runs on (not the 48K's AY interface)");
        }
    }
    if computer(2).is_some_and(|i| i <= 1) && computer(1) == Some(3) {
        out.push((Peripheral::Issue2, 1, "the 48K Issue 1 runs it and the 48K does not (an Issue 2 keyboard)"));
    }
    out
}

/// Layer 1 for a `.z80` snapshot: its header's flag "AY in use, even on a
/// 48K" (version 2 and 3: byte 37, bit 2) and the joystick it was saved
/// with (byte 29, bits 6-7: 0 cursor, 1 Kempston, 2 Sinclair 2 (keys
/// 1-5; "user defined" in version 3), 3 Sinclair 1 (keys 6-0)). The AY
/// flag is certain, as the TZX hardware block's "uses". The joystick is
/// what the saving emulator was set to: an offer, and cursor (0, the
/// format's default, in 82 % of the collection's 11,313 snapshots) or a
/// version 3 "2" only a note.
pub(crate) fn z80_option_hints(d: &[u8], model: Model) -> Vec<OptionHint> {
    let mut out = Vec::new();
    if d.len() < 30 {
        return out;
    }
    let hint = |option, uses: bool, weight: f32, detail: String| OptionHint {
        option,
        confidence: weight,
        firm: uses && weight >= 1.0,
        evidence: vec![OptionEvidence { kind: if uses { OptionReason::HardwareUses } else { OptionReason::HardwareNote }, detail, weight }],
    };
    let extended = d[6] == 0 && d[7] == 0 && d.len() >= 38;
    let version = if !extended { 1 } else if (d[30] as u16 | (d[31] as u16) << 8) == 23 { 2 } else { 3 };
    if extended && d[37] & 0x04 != 0 && Peripheral::AyOn48k.applies_to(model) {
        out.push(hint(Peripheral::AyOn48k, true, 1.0, "the snapshot's header says the AY is in use on the 48K (.z80 byte 37, bit 2)".into()));
    }
    let saved = |what: &str| format!("the snapshot was saved with {what} set (.z80 byte 29)");
    out.push(match (d[29] >> 6, version) {
        (0, _) => hint(Peripheral::Cursor, false, 0.0, format!("{}; the format's default, so it says little", saved("the cursor joystick"))),
        (1, _) => hint(Peripheral::Kempston, true, OPTION_WEAK, saved("the Kempston joystick")),
        (2, 3) => hint(Peripheral::Sinclair2, false, 0.0, saved("the Sinclair 2 joystick or user-defined keys")),
        (2, _) => hint(Peripheral::Sinclair2, true, OPTION_WEAK, saved("the Sinclair 2 joystick (keys 1-5)")),
        _ => hint(Peripheral::Sinclair1, true, OPTION_WEAK, saved("the Sinclair 1 joystick (keys 6-0)")),
    });
    out.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    out
}

/// The options tags in a file name name: `[lightgun]`, `[gunstick]`,
/// `[kempston]`, `[AY]`, `[AY Music]`, `[ULAplus version]`, `(Specdrum)`...
/// A tag must be the keyword, alone or with "version", "support",
/// "music", "joystick", "req" (TOSEC's "(Mouse)" is a publisher);
/// "Sinclair" only as "[Sinclair Joystick]".
pub(crate) fn name_options(name: &str) -> Vec<(Peripheral, String)> {
    const KEYWORDS: &[(&str, Peripheral)] = &[
        ("lightgun", Peripheral::LightGun),
        ("light gun", Peripheral::LightGun),
        ("gunstick", Peripheral::LightGun),
        ("kempston mouse", Peripheral::KempstonMouse),
        ("kempston", Peripheral::Kempston),
        ("cursor", Peripheral::Cursor),
        ("protek", Peripheral::Cursor),
        ("fuller", Peripheral::Fuller),
        ("ay", Peripheral::AyOn48k),
        ("melodik", Peripheral::AyOn48k),
        ("turbosound", Peripheral::TurboSound),
        ("turbo sound", Peripheral::TurboSound),
        ("specdrum", Peripheral::Specdrum),
        ("spec drum", Peripheral::Specdrum),
        ("covox", Peripheral::Covox),
        ("ulaplus", Peripheral::Ulaplus),
        ("ula+", Peripheral::Ulaplus),
        ("issue 2", Peripheral::Issue2),
        ("divmmc", Peripheral::DivMmc),
        ("esxdos", Peripheral::DivMmc),
        ("tr-dos", Peripheral::Beta128),
        ("trdos", Peripheral::Beta128),
        ("beta 128", Peripheral::Beta128),
        ("microdrive", Peripheral::Interface1),
        ("interface 1", Peripheral::Interface1),
        ("zx printer", Peripheral::Printer),
        ("printer", Peripheral::Printer),
        ("alphacom", Peripheral::Printer),
    ];
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut out: Vec<(Peripheral, String)> = Vec::new();
    let mut rest = base;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[start] == b'(' { ')' } else { ']' };
        let Some(len) = rest[start + 1..].find(close) else { break };
        let raw = &rest[start + 1..start + 1 + len];
        rest = &rest[start + 1 + len..];
        let tag = raw.trim().to_ascii_lowercase();
        let words: Vec<&str> = tag.split_whitespace().filter(|w| !matches!(*w, "version" | "support" | "music" | "joystick" | "req")).collect();
        let key = words.join(" ");
        let found = if tag == "sinclair joystick" { Some(Peripheral::Sinclair1) } else { KEYWORDS.iter().find(|(k, _)| *k == key).map(|k| k.1) };
        if let Some(p) = found
            && !out.iter().any(|o| o.0 == p)
        {
            out.push((p, format!("its file name says [{raw}]")));
        }
    }
    // A ULAplus edition names it in the title ("All Hallows - ULA+").
    let title = base.split(['(', '[']).next().unwrap_or("").to_ascii_lowercase();
    let named = ["ula+", "ulaplus", "ula plus"].iter().any(|k| title.contains(k));
    let not = ["no ula", "without ula", "non ula", "non-ula"].iter().any(|k| title.contains(k));
    if named && !not && !out.iter().any(|o| o.0 == Peripheral::Ulaplus) {
        out.push((Peripheral::Ulaplus, "its title names ULAplus".into()));
    }
    out
}

/// TurboSound: `LD A,$FE` and `LD BC,$FFFD` (either order, within 6
/// bytes) then `OUT (C),A` within 4 bytes.
fn turbosound_code(d: &[u8]) -> bool {
    let at = |i: usize, p: &[u8]| d.get(i..i + p.len()) == Some(p);
    (0..d.len()).any(|i| {
        let (first, second): (&[u8], &[u8]) = if at(i, &[0x3E, 0xFE]) {
            (&[0x3E, 0xFE], &[0x01, 0xFD, 0xFF])
        } else if at(i, &[0x01, 0xFD, 0xFF]) {
            (&[0x01, 0xFD, 0xFF], &[0x3E, 0xFE])
        } else {
            return false;
        };
        let j0 = i + first.len();
        (j0..j0 + 6).find(|&j| at(j, second)).is_some_and(|j| {
            let k0 = j + second.len();
            (k0..k0 + 4).any(|k| at(k, &[0xED, 0x79]))
        })
    })
}

/// The option patterns of the code scan (`CodeScan`): TurboSound's chip
/// select, ULAplus's two ports (register, then data), the Kempston
/// mouse's X and Y ports. No pattern for the DACs ($DF, $FB) or the
/// Fuller joystick ($7F): `OUT (n),A` and `IN A,(n)` of those bytes are
/// too common in data.
pub(crate) fn scan_options(blocks: &[&[u8]], near_out: impl Fn(&[u8], [u8; 3]) -> bool) -> (bool, bool, bool) {
    let any = |f: &dyn Fn(&[u8]) -> bool| blocks.iter().any(|d| f(d));
    let has = |d: &[u8], p: &[u8]| d.windows(p.len()).any(|w| w == p);
    let turbosound = any(&|d| turbosound_code(d));
    // The register port, then the data port: LD BC,$FF3B anywhere, or
    // LD B,$FF within 16 bytes of the register port.
    let data_near = |d: &[u8]| {
        (0..d.len()).any(|i| d[i..].starts_with(&[0x01, 0x3B, 0xBF]) && d[i + 3..(i + 19).min(d.len())].windows(2).any(|w| w == [0x06, 0xFF]))
    };
    let ulaplus = any(&|d| near_out(d, [0x01, 0x3B, 0xBF]))
        && (any(&|d| near_out(d, [0x01, 0x3B, 0xFF])) || any(&|d| data_near(d) && near_out(d, [0x01, 0x3B, 0xBF])));
    let mouse_x = any(&|d| has(d, &[0x01, 0xDF, 0xFB]) || has(d, &[0x3E, 0xFB, 0xDB, 0xDF]));
    let mouse_y = any(&|d| has(d, &[0x01, 0xDF, 0xFF]) || has(d, &[0x3E, 0xFF, 0xDB, 0xDF]));
    (turbosound, ulaplus, mouse_x && mouse_y)
}

/// How strong a run's port use of one option is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    None,
    Weak,
    Strong,
}

/// The port signal for `option` in one run, and what it saw.
fn port_signal(option: Peripheral, s: &PortSignals, on_48k: bool) -> (Strength, String) {
    use Strength::*;
    let dac = |d: &DeviceUse| {
        if d.count >= DAC_STRONG.0 && d.values >= DAC_STRONG.1 {
            Strong
        } else if d.count >= DAC_WEAK.0 && d.values >= DAC_WEAK.1 {
            Weak
        } else {
            None
        }
    };
    let poll = |d: &DeviceUse| if d.frames >= EVERY_FRAME { Strong } else if d.count > 0 { Weak } else { None };
    let n = |x: u32| group(x);
    match option {
        Peripheral::AyOn48k if on_48k => {
            (poll(&s.ay), format!("the game wrote the AY's registers in {} frames on a 48K ({} accesses)", s.ay.frames, n(s.ay.count)))
        }
        Peripheral::TurboSound => {
            // Selected but silent: a TurboSound-safe player, no evidence.
            let st = if s.turbosound_voice.frames >= EVERY_FRAME { Strong } else if s.turbosound_voice.count > 0 { Weak } else { None };
            (
                st,
                format!(
                    "the game played the second AY of a TurboSound (OUT $FFFD of $FE, then volumes) in {} frames",
                    s.turbosound_voice.frames
                ),
            )
        }
        Peripheral::Specdrum => (
            dac(&s.specdrum),
            format!("the game wrote the Specdrum's port $DF {} times, {} different values", n(s.specdrum.count), s.specdrum.values),
        ),
        Peripheral::Covox => (
            dac(&s.covox),
            format!("the game wrote the Covox's port $FB {} times, {} different values", n(s.covox.count), s.covox.values),
        ),
        Peripheral::Ulaplus => {
            // A palette and the palette mode on: strong; either alone: an
            // offer. Some 1980s games hit $BF3B/$FF3B by accident (the same
            // few entries, never the mode).
            let palette = s.ulaplus.values >= ULAPLUS_PALETTE;
            let entries = format!("{} ULAplus palette entries", s.ulaplus.values);
            match (palette, s.ulaplus_mode) {
                (true, true) => (Strong, format!("the game set {entries} and switched the palette on")),
                (true, false) => (Weak, format!("the game set {entries} (the palette mode stayed off)")),
                (false, true) => (Weak, "the game switched the ULAplus palette mode on".into()),
                (false, false) => (None, String::new()),
            }
        }
        Peripheral::KempstonMouse => {
            // Both X and Y: one of the ports alone is often a Kempston
            // joystick read at $xxDF.
            let st = if !s.mouse_xy { None } else if s.mouse.frames >= EVERY_FRAME { Strong } else { Weak };
            (st, format!("the game read the Kempston mouse's ports in {} frames ({} reads)", s.mouse.frames, n(s.mouse.count)))
        }
        Peripheral::Fuller => {
            // Every frame only: loaders (Alkatraz) read $7F a few times.
            let st = if s.fuller.frames >= EVERY_FRAME { Strong } else { None };
            (st, format!("the game read the Fuller joystick's port $7F in {} frames ({} reads)", s.fuller.frames, n(s.fuller.count)))
        }
        _ => (None, String::new()),
    }
}

/// 1234567 -> "1,234,567".
fn group(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What a TZX info byte says about a device.
fn info_text(info: u8) -> &'static str {
    match info {
        0 => "runs with",
        1 => "uses",
        2 => "runs but does not use",
        _ => "does not run with",
    }
}

/// The options' hints for a tape (module documentation): `hardware` and
/// `names` from the tape's metadata, `code` from its code scan, the two
/// runs' port use (a run that went wild counts for nothing), `project`:
/// it belongs to a game project (every hint becomes a note). Sorted by
/// confidence, strongest first; only options with some evidence.
pub(crate) fn option_hints(
    hardware: &[(Peripheral, u8, &'static str)],
    names: &[(Peripheral, String)],
    code: (bool, bool, bool),
    trial: Option<&PortSignals>,
    probe: Option<&PortSignals>,
    project: bool,
) -> Vec<OptionHint> {
    let mut out = Vec::new();
    for option in Peripheral::ALL {
        let mut ev: Vec<OptionEvidence> = Vec::new();
        let mut firm = false;
        for &(p, info, what) in hardware.iter().filter(|h| h.0 == option) {
            let uses = info == 1;
            let detail = format!("the tape {} {what} (TZX hardware info)", info_text(info));
            ev.push(OptionEvidence { kind: if uses { OptionReason::HardwareUses } else { OptionReason::HardwareNote }, detail, weight: if uses { 1.0 } else { 0.0 } });
            firm |= uses && p == option;
        }
        for (_, detail) in names.iter().filter(|n| n.0 == option) {
            ev.push(OptionEvidence { kind: OptionReason::Name, detail: detail.clone(), weight: NAME_TAG });
            firm = true;
        }
        // The strongest of the two runs (the 48K probe alone for the AY on
        // the 48K: the 128K has one).
        let runs = [(trial, false, "a test run on a 128K"), (probe, true, "a test run on a 48K")];
        let best = runs
            .iter()
            .filter_map(|&(s, on_48k, which)| s.map(|s| (port_signal(option, s, on_48k), which)))
            .max_by_key(|((st, _), _)| *st);
        if let Some(((st, detail), which)) = best
            && st != Strength::None
        {
            let detail = if option == Peripheral::AyOn48k { detail } else { format!("{detail} ({which})") };
            let (kind, weight) = if st == Strength::Strong { (OptionReason::PortsStrong, OPTION_STRONG) } else { (OptionReason::PortsWeak, OPTION_WEAK) };
            firm |= st == Strength::Strong;
            ev.push(OptionEvidence { kind, detail, weight });
        }
        let code_says = match option {
            Peripheral::TurboSound if code.0 => Some("the tape's code selects TurboSound's second AY (LD A,$FE ... OUT (C),A to $FFFD)"),
            Peripheral::Ulaplus if code.1 => Some("the tape's code writes ULAplus's ports $BF3B and $FF3B"),
            Peripheral::KempstonMouse if code.2 => Some("the tape's code reads the Kempston mouse's ports $FBDF and $FFDF"),
            _ => None,
        };
        if let Some(d) = code_says {
            // Only ULAplus's pattern counts (an offer), and only when no
            // test run looked; else a note. The trials confirmed none of
            // the 63 tapes with TurboSound's select (players select the
            // second AY every frame to be safe on one AY and leave it
            // silent) and 11 of the 178 with the mouse's ports.
            let ran = trial.is_some() || probe.is_some();
            let seen = ev.iter().any(|e| matches!(e.kind, OptionReason::PortsStrong | OptionReason::PortsWeak));
            let counts = option == Peripheral::Ulaplus && !ran;
            let detail = if seen || counts {
                d.to_string()
            } else if ran {
                format!("{d}, not seen in the test runs")
            } else {
                format!("{d} (alone, such code rarely runs)")
            };
            ev.push(OptionEvidence { kind: OptionReason::Code, detail, weight: if counts { OPTION_CODE } else { 0.0 } });
        }
        if ev.is_empty() {
            continue;
        }
        ev.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        let mut confidence = ev[0].weight;
        if project {
            ev.push(OptionEvidence {
                kind: OptionReason::Project,
                detail: "the tape belongs to a game project, which decides its own hardware".into(),
                weight: 0.0,
            });
            for e in &mut ev {
                e.weight = 0.0;
            }
            confidence = 0.0;
            firm = false;
        }
        out.push(OptionHint { option, confidence, firm, evidence: ev });
    }
    out.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_ids() {
        for p in Peripheral::ALL {
            assert_eq!(Peripheral::from_id(p.id()), Some(p));
        }
        let tags = |n: &str| name_options(n).into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(tags("Billy the Kid (1989)(Virgin)(48K-128K)[lightgun][re-release].tap"), vec![Peripheral::LightGun]);
        assert_eq!(tags("Shooting Range (1989)(New Frontier)(128K)(ES)[Gunstick Version].tzx"), vec![Peripheral::LightGun]);
        assert_eq!(tags("Repulsar (1983)(Softek)(16K)[kempston].tap"), vec![Peripheral::Kempston]);
        assert_eq!(tags("Jet Pac (1983)(Ultimate Play The Game)(16K)[AY Music].tap"), vec![Peripheral::AyOn48k]);
        assert_eq!(tags("Robot 1 (2017-09-24)(Psytronik)(48K-128K)[ULAPlus version].tap"), vec![Peripheral::Ulaplus]);
        assert_eq!(tags("Air Apparent v1.1 (2016)(Nichol, Stephen)[Sinclair Joystick].tap"), vec![Peripheral::Sinclair1]);
        assert_eq!(tags("All Hallows - ULA+ (2018)(Rucksack Games)(48K-128K).tap"), vec![Peripheral::Ulaplus]);
        assert!(tags("Legacy of the White Crane, The - No ULA+ (2020)(Fanzix)(48K-128K).tzx").is_empty());
        // A publisher, a magazine, an alternate: nothing.
        assert!(tags("Snail Race (19xx)(Mouse)(16K).tap").is_empty());
        assert!(tags("Smash Tape (1987)(Smash Tape 2 - Your Sinclair issue 17).tap").is_empty());
        assert!(tags("Game (1985)(Pub)[a2][aka Fox Fights Back].tzx").is_empty());
        assert_eq!(group(1234567), "1,234,567");
        assert_eq!(group(12), "12");
    }

    #[test]
    fn tzx_entries() {
        let h = |hw_type, hw_id, info| zx_tape::HardwareInfo { hw_type, hw_id, info };
        let v = hardware_options(&[h(0, 1, 0), h(4, 0, 0), h(4, 3, 1), h(3, 3, 1), h(5, 0, 1), h(6, 1, 1), h(1, 5, 3)]);
        let got: Vec<(Peripheral, u8)> = v.iter().map(|o| (o.0, o.1)).collect();
        assert_eq!(
            got,
            vec![(Peripheral::Kempston, 0), (Peripheral::Sinclair1, 1), (Peripheral::Specdrum, 1), (Peripheral::LightGun, 1), (Peripheral::Beta128, 3)],
            "the AMX mouse is not emulated"
        );
        // The AY on a tape for the 128K too: the 128K's AY, a note.
        let v = hardware_options(&[h(0, 1, 0), h(0, 3, 0), h(3, 0, 1)]);
        assert_eq!(v.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), vec![(Peripheral::AyOn48k, 0)]);
        let v = hardware_options(&[h(0, 1, 0), h(3, 4, 1)]);
        assert_eq!(v.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), vec![(Peripheral::AyOn48k, 1)], "a 48K tape: the AY interface");
        // Issue 2: the Issue 1 runs it, the 48K does not.
        let v = hardware_options(&[h(0, 2, 0), h(0, 1, 3)]);
        assert_eq!(v.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), vec![(Peripheral::Issue2, 1)]);
        let hints = option_hints(&hardware_options(&[h(3, 7, 1), h(4, 0, 0)]), &[], (false, false, false), None, None, false);
        assert_eq!(hints.len(), 2);
        assert_eq!((hints[0].option, hints[0].confidence, hints[0].firm), (Peripheral::Covox, 1.0, true));
        assert_eq!((hints[1].option, hints[1].confidence, hints[1].firm), (Peripheral::Kempston, 0.0, false), "runs with it: a note");
        // A project: notes only.
        let hints = option_hints(&hardware_options(&[h(3, 7, 1)]), &[], (false, false, false), None, None, true);
        assert_eq!((hints[0].confidence, hints[0].firm), (0.0, false));
    }

    #[test]
    fn port_strength() {
        let s = |f: &dyn Fn(&mut PortSignals)| {
            let mut p = PortSignals::default();
            f(&mut p);
            p
        };
        let hint = |sig: PortSignals, on: Peripheral| {
            option_hints(&[], &[], (false, false, false), Some(&sig), None, false).into_iter().find(|h| h.option == on)
        };
        let drums = s(&|p| p.specdrum = DeviceUse { count: 4000, frames: 30, values: 200 });
        assert_eq!(hint(drums, Peripheral::Specdrum).map(|h| (h.confidence, h.firm)), Some((OPTION_STRONG, true)));
        let printer = s(&|p| p.covox = DeviceUse { count: 900, frames: 20, values: 3 });
        assert_eq!(hint(printer, Peripheral::Covox), None, "a printer driver's few values");
        let looked = s(&|p| p.ulaplus_probe = DeviceUse { count: 2, frames: 1, values: 0 });
        assert_eq!(hint(looked, Peripheral::Ulaplus), None, "register selects alone");
        let palette = s(&|p| p.ulaplus = DeviceUse { count: 64, frames: 1, values: 64 });
        assert_eq!(hint(palette, Peripheral::Ulaplus).map(|h| (h.confidence, h.firm)), Some((OPTION_WEAK, false)));
        let on = s(&|p| {
            p.ulaplus = DeviceUse { count: 64, frames: 1, values: 64 };
            p.ulaplus_mode = true;
        });
        assert_eq!(hint(on, Peripheral::Ulaplus).map(|h| (h.confidence, h.firm)), Some((OPTION_STRONG, true)));
        let accident = s(&|p| p.ulaplus = DeviceUse { count: 900, frames: 30, values: 2 });
        assert_eq!(hint(accident, Peripheral::Ulaplus), None, "the same two entries over and over");
        let mouse = s(&|p| {
            p.mouse = DeviceUse { count: 200, frames: 100, values: 0 };
            p.mouse_xy = true;
        });
        assert_eq!(hint(mouse, Peripheral::KempstonMouse).map(|h| h.firm), Some(true));
        // The AY on the 48K: only from the 48K probe.
        let ay = s(&|p| p.ay = DeviceUse { count: 3000, frames: 300, values: 0 });
        assert_eq!(hint(ay, Peripheral::AyOn48k), None, "the 128K trial has an AY of its own");
        let h = option_hints(&[], &[], (false, false, false), None, Some(&ay), false);
        assert_eq!((h[0].option, h[0].firm), (Peripheral::AyOn48k, true));
        // Nothing seen: nothing.
        assert!(option_hints(&[], &[], (false, false, false), Some(&PortSignals::default()), Some(&PortSignals::default()), false).is_empty());
    }

    #[test]
    fn code_patterns() {
        let near_out = |d: &[u8], p: [u8; 3]| {
            (0..d.len().saturating_sub(2)).any(|i| d[i..i + 3] == p && d[i + 3..(i + 13).min(d.len())].windows(2).any(|w| w[0] == 0xED && w[1] == 0x79))
        };
        let ts = [0x01, 0xFD, 0xFF, 0x3E, 0xFE, 0xED, 0x79];
        assert_eq!(scan_options(&[&ts], near_out), (true, false, false));
        let ts2 = [0x3E, 0xFE, 0x01, 0xFD, 0xFF, 0xED, 0x79];
        assert_eq!(scan_options(&[&ts2], near_out).0, true);
        assert_eq!(scan_options(&[&[0x3E, 0xFE, 0x00, 0x00]], near_out).0, false);
        let ula = [0x01, 0x3B, 0xBF, 0x3E, 0x40, 0xED, 0x79, 0x01, 0x3B, 0xFF, 0x3E, 0x01, 0xED, 0x79];
        assert_eq!(scan_options(&[&ula], near_out), (false, true, false));
        // LD BC,$BF3B: OUT (C),A: LD B,$FF: OUT (C),A.
        let ula2 = [0x01, 0x3B, 0xBF, 0xED, 0x79, 0x06, 0xFF, 0xED, 0x79];
        assert_eq!(scan_options(&[&ula2], near_out), (false, true, false));
        assert_eq!(scan_options(&[&[0x01, 0x3B, 0xBF, 0xED, 0x79]], near_out), (false, false, false), "the register port alone");
        let mouse = [0x01, 0xDF, 0xFB, 0xED, 0x78, 0x01, 0xDF, 0xFF, 0xED, 0x78];
        assert_eq!(scan_options(&[&mouse], near_out), (false, false, true));
    }

    /// A `.z80` header's AY flag (byte 37 bit 2) and joystick (byte 29
    /// bits 6-7) as layer-1 hints. (The wiring through `assess`:
    /// snapshot.rs, `z80_header_options_in_the_assessment`.)
    #[test]
    fn z80_header_options() {
        // Version 1: 30 bytes, PC non-zero; versions 2 (23) and 3 (54).
        let header = |version: u8, joystick: u8, ay: bool| {
            let mut d = vec![0u8; 32 + 54];
            d[6] = if version == 1 { 0x34 } else { 0 };
            d[29] = 1 | joystick << 6;
            if version > 1 {
                d[30] = if version == 2 { 23 } else { 54 };
                d[37] = if ay { 0x04 } else { 0 };
            }
            d
        };
        let one = |d: &[u8], model| z80_option_hints(d, model).into_iter().map(|h| (h.option, h.confidence, h.firm)).collect::<Vec<_>>();
        let m48 = Model::Spectrum48k;
        assert_eq!(one(&header(3, 1, true), m48), vec![(Peripheral::AyOn48k, 1.0, true), (Peripheral::Kempston, OPTION_WEAK, false)]);
        // The AY flag only for the 16K/48K (the 128K has its own AY), and
        // not in version 1 (no byte 37).
        assert_eq!(one(&header(3, 1, true), Model::Spectrum128k), vec![(Peripheral::Kempston, OPTION_WEAK, false)]);
        assert_eq!(one(&header(1, 1, true), m48), vec![(Peripheral::Kempston, OPTION_WEAK, false)]);
        assert_eq!(one(&header(2, 2, false), m48), vec![(Peripheral::Sinclair2, OPTION_WEAK, false)]);
        assert_eq!(one(&header(2, 3, false), m48), vec![(Peripheral::Sinclair1, OPTION_WEAK, false)]);
        // Notes: cursor (the default) and version 3's "user defined".
        assert_eq!(one(&header(3, 0, false), m48), vec![(Peripheral::Cursor, 0.0, false)]);
        assert_eq!(one(&header(3, 2, false), m48), vec![(Peripheral::Sinclair2, 0.0, false)]);
        let h = &z80_option_hints(&header(3, 1, true), m48)[0];
        assert_eq!(h.evidence[0].kind, OptionReason::HardwareUses);
        assert!(h.why().contains(".z80 byte 37"), "{}", h.why());
        assert!(z80_option_hints(&[0; 10], m48).is_empty());
    }
}
