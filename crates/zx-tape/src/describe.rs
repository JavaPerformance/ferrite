//! Human-readable block descriptions.

use crate::BlockInfo;

pub(crate) fn info(kind: &str, description: impl Into<String>, has_data: bool) -> BlockInfo {
    BlockInfo {
        kind: kind.to_string(),
        description: description.into(),
        has_data,
    }
}

/// Text of a TZX/PZX string: bytes as Latin-1, CR (and CR LF) as a line
/// break, other control characters as spaces, trailing NULs dropped.
pub(crate) fn text(bytes: &[u8]) -> String {
    let bytes = match bytes.iter().rposition(|&b| b != 0) {
        Some(end) => &bytes[..=end],
        None => &[],
    };
    let mut s = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\r' => {
                s.push('\n');
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => s.push('\n'),
            0..=0x1F | 0x7F => s.push(' '),
            _ => s.push(b as char),
        }
        i += 1;
    }
    s
}

/// A file name in the Spectrum character set, trailing spaces removed.
fn spectrum_name(bytes: &[u8]) -> String {
    let s: String = bytes
        .iter()
        .map(|&b| match b {
            0x60 => '£',
            0x7F => '©',
            0x20..=0x7E => b as char,
            _ => '?',
        })
        .collect();
    s.trim_end_matches(' ').to_string()
}

/// `Program: "NAME" LINE 10`, `Bytes: "name" 32768,6912`, ... for a ROM
/// header block (flag 0, 17 bytes + checksum), otherwise `Data N bytes`.
pub(crate) fn data_description(data: &[u8]) -> String {
    header_description(data).unwrap_or_else(|| format!("Data {} bytes", data.len()))
}

fn header_description(d: &[u8]) -> Option<String> {
    if d.len() != 19 || d[0] != 0 || d[1] > 3 {
        return None;
    }
    let name = spectrum_name(&d[2..12]);
    let len = u16::from_le_bytes([d[12], d[13]]);
    let p1 = u16::from_le_bytes([d[14], d[15]]);
    Some(match d[1] {
        0 if p1 < 32768 => format!("Program: \"{name}\" LINE {p1}"),
        0 => format!("Program: \"{name}\""),
        1 => format!("Number array: \"{name}\""),
        2 => format!("Character array: \"{name}\""),
        _ => format!("Bytes: \"{name}\" {p1},{len}"),
    })
}

/// [`data_description`] plus a note when the XOR checksum is wrong.
pub(crate) fn rom_block_description(data: &[u8]) -> String {
    let mut s = data_description(data);
    if data.len() >= 2 && data.iter().fold(0u8, |a, &b| a ^ b) != 0 {
        s.push_str(" (bad checksum)");
    }
    s
}

pub(crate) fn seconds(units: u64, rate: u32) -> String {
    format!("{:.1} s", units as f64 / rate.max(1) as f64)
}

const COMPUTERS: &[&str] = &[
    "ZX Spectrum 16K",
    "ZX Spectrum 48K/Plus",
    "ZX Spectrum 48K Issue 1",
    "ZX Spectrum 128K",
    "ZX Spectrum +2",
    "ZX Spectrum +2A/+3",
    "Timex TC 2048",
    "Timex TS 2068",
    "Pentagon 128",
    "SAM Coupe",
    "Didaktik M",
    "Didaktik Gama",
    "ZX80",
    "ZX81",
    "ZX Spectrum 128K (Spanish)",
    "ZX Spectrum (Arabic)",
    "Microdigital TK 90-X",
    "Microdigital TK 95",
    "Byte",
    "Elwro 800-3",
    "ZS Scorpion 256",
    "Amstrad CPC 464",
    "Amstrad CPC 664",
    "Amstrad CPC 6128",
    "Amstrad CPC 464+",
    "Amstrad CPC 6128+",
    "Jupiter ACE",
    "Enterprise",
    "Commodore 64",
    "Commodore 128",
    "Inves Spectrum+",
    "Profi",
    "GrandRomMax",
    "Kay 1024",
    "Ice Felix HC 91",
    "Ice Felix HC 2000",
    "Amaterske RADIO Mistrum",
    "Quorum 128",
    "MicroART ATM",
    "MicroART ATM Turbo 2",
    "Chrome",
    "ZX Badaloc",
    "TS-1500",
    "Lambda",
    "TK-65",
    "ZX-97",
];

const HW_TYPES: &[&str] = &[
    "Computer",
    "External storage",
    "ROM/RAM add-on",
    "Sound device",
    "Joystick",
    "Mouse",
    "Controller",
    "Serial port",
    "Parallel port",
    "Printer",
    "Modem",
    "Digitizer",
    "Network adapter",
    "Keyboard",
    "AD/DA converter",
    "EPROM programmer",
    "Graphics",
];

pub(crate) fn hardware_entry(hw_type: u8, hw_id: u8, info: u8) -> String {
    let name = match (hw_type, COMPUTERS.get(hw_id as usize)) {
        (0, Some(n)) => n.to_string(),
        _ => match HW_TYPES.get(hw_type as usize) {
            Some(t) => format!("{t} #{hw_id}"),
            None => format!("Hardware {hw_type}/{hw_id}"),
        },
    };
    let what = match info {
        0 => "runs",
        1 => "uses it",
        2 => "runs, does not use it",
        3 => "does not run",
        _ => "?",
    };
    format!("{name}: {what}")
}
