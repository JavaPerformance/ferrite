//! Kit 4 (games/kit map, plat, bankres) test support: a flat
//! program with Kit 3's files and K4's modules, the test data a map needs
//! (meta-tiles, tile flags, packed rooms, the resource table) and the
//! Rust model of the room format the Kit unpacks.

use crate::kit2;

/// Kit 4's module files, in games/kit (bank.asm is Kit 2's; bankres.asm
/// is K4's bk_table and bk_load on it).
pub const KIT4_MODULES: [&str; 4] = ["bank.asm", "bankres.asm", "map.asm", "plat.asm"];

/// Where Kit 4's blocks are in [`kit4_program`] (free memory of Kit 3's
/// test map), and the test data area.
pub const MAP_VARS: u16 = 0xB600;
pub const ROOM_BUF: u16 = 0xB620;
pub const MAP_GOT: u16 = 0xB720;
pub const MAP_ACELL: u16 = 0xB740;
pub const MAP_ASTATE: u16 = 0xB760;
pub const PF_VARS: u16 = 0xB780;
pub const PF_PLAT: u16 = 0xB7A0;
/// Test data: the meta table ($AE00, 3 pages), tile flags ($B100), the
/// map descriptor, rooms and the resource table ($B200-$B5FF).
pub const META: u16 = 0xAE00;
pub const TFLAGS: u16 = 0xB100;
pub const DATA: u16 = 0xB200;

/// A Kit 4 test program: [`kit2::kit3_program`] (Kit 1, frame, Kit 3 with
/// Sprites 2) plus bank, map and plat, `code` (which defines `start`) at
/// $6800, K4's blocks at $B600-$B7FF.
pub fn kit4_program(defs: &str, code: &str) -> String {
    let defs = format!(
        "{defs}\nMAP_VARS equ ${MAP_VARS:04X}\nROOM_BUF equ ${ROOM_BUF:04X}\nMAP_GOT equ ${MAP_GOT:04X}\n\
         MAP_ACELL equ ${MAP_ACELL:04X}\nMAP_ASTATE equ ${MAP_ASTATE:04X}\nPF_VARS equ ${PF_VARS:04X}\nPF_PLAT equ ${PF_PLAT:04X}\n"
    );
    let s = kit2::kit3_program(&defs, code);
    let tail = "code_end:\n";
    let at = s.rfind(tail).expect("kit3_program's end");
    let mut out = s[..at].to_string();
    for m in KIT4_MODULES {
        out += &format!(" include \"{m}\"\n");
    }
    out += &s[at..];
    out
}

/// The flat Z80 on an assembled Kit 4 program.
pub fn cpu(defs: &str, code: &str) -> kit2::Cpu {
    kit2::Cpu::new(&kit2::assemble(&kit4_program(defs, code)))
}

/// Where [`program_with_data`] puts its data (free in the flat test map:
/// the mirror region below GLYPHS at $F800).
pub const DATA_ORG: u16 = 0xDB00;

/// [`kit4_program`] with `data` (assembler, e.g. a map export) at
/// [`DATA_ORG`], after everything else.
pub fn program_with_data(defs: &str, code: &str, data: &str) -> String {
    format!("{}\n org ${DATA_ORG:04X}\n{data}\ndata_end:\n assert data_end <= GLYPHS\n", kit4_program(defs, code))
}

/// The flat Z80 on [`program_with_data`], with scr_hi = $40 (screen 0)
/// and the map's resource table given to bk_table.
pub fn cpu_with_map(defs: &str, data: &str) -> kit2::Cpu {
    let mut c = kit2::Cpu::new(&kit2::assemble(&program_with_data(defs, "start: ret\n", data)));
    let kv = c.sym("KIT_VARS");
    c.poke(kv + 13, 0x40);
    c
}
