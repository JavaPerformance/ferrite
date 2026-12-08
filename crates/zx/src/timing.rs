//! Per-model frame timing and memory contention.

use crate::Model;

/// How the CPU is held off while the ULA / gate array fetches screen data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentionKind {
    /// Pentagon: no contention at all.
    None,
    /// 16K/48K/128K/+2 ULA: delays 6,5,4,3,2,1,0,0; MREQ, no-MREQ and I/O
    /// cycles are all contended.
    Ula,
    /// +2A/+3 gate array: delays 1,0,7,6,5,4,3,2; only MREQ cycles
    /// (opcode fetch, memory read/write) are contended.
    GateArray,
}

#[derive(Clone, Debug)]
pub(crate) struct Timing {
    pub frame_len: u32,
    pub line_len: u32,
    /// /INT is held low for this many T-states from the start of the frame.
    pub int_len: u32,
    /// T-state at which the ULA displays the top-left paper pixel.
    pub first_pixel: u32,
    /// First contended T-state (top-left of the paper area).
    pub contention_start: u32,
    /// T-states after an OUT's write that a border colour change reaches
    /// the screen (calibrated against real-hardware screenshots of
    /// azesmbog's ULA 48/128/+3 tests and Woodmass's tests).
    pub border_delay: u32,
    pub kind: ContentionKind,
}

impl Timing {
    pub fn for_model(model: Model) -> Timing {
        match model {
            Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => Timing {
                frame_len: 69_888,
                line_len: 224,
                int_len: 32,
                first_pixel: 14_336,
                contention_start: 14_335,
                border_delay: 4,
                kind: ContentionKind::Ula,
            },
            Model::Spectrum128k | Model::SpectrumPlus2 => Timing {
                frame_len: 70_908,
                line_len: 228,
                int_len: 36,
                first_pixel: 14_362,
                contention_start: 14_361,
                border_delay: 4,
                kind: ContentionKind::Ula,
            },
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => Timing {
                frame_len: 70_908,
                line_len: 228,
                int_len: 32,
                first_pixel: 14_362,
                // Patrik Rak's timing test v0.3 on a real +3: 1,0,7,6,5,4,3,2 from 14361.
                contention_start: 14_361,
                border_delay: 6,
                kind: ContentionKind::GateArray,
            },
            Model::Pentagon128 => Timing {
                frame_len: 71_680,
                line_len: 224,
                int_len: 32,
                first_pixel: 17_988,
                contention_start: 0,
                border_delay: 4,
                kind: ContentionKind::None,
            },
        }
    }

    /// Wait states for a contended access starting at each T-state of the
    /// frame, up to the last contended one: every later T-state (the rest of
    /// the frame, and the next frame's top border reached by an instruction
    /// that runs past the end, or by an RZX frame that does) waits 0, which
    /// the bus reads past the end of the table (`Bus::delay_at`).
    pub fn contention_table(&self) -> Vec<u8> {
        let pattern: [u8; 8] = match self.kind {
            ContentionKind::None => return Vec::new(),
            ContentionKind::Ula => [6, 5, 4, 3, 2, 1, 0, 0],
            ContentionKind::GateArray => [1, 0, 7, 6, 5, 4, 3, 2],
        };
        // The gate array's last fetch of a line still holds the CPU off for
        // one T-state after the 128 (measured on a real +3).
        let tail = if self.kind == ContentionKind::GateArray { 1 } else { 0 };
        let end = self.contention_start + 191 * self.line_len + 128 + tail;
        let mut table = vec![0u8; end as usize];
        for line in 0..192u32 {
            let start = (self.contention_start + line * self.line_len) as usize;
            for (i, d) in table[start..start + 128].iter_mut().enumerate() {
                *d = pattern[i % 8];
            }
            if tail == 1 {
                table[start + 128] = 1;
            }
        }
        table
    }

    /// Whether internal (no-MREQ) and I/O cycles are contended.
    pub fn contends_io(&self) -> bool {
        self.kind == ContentionKind::Ula
    }
}
