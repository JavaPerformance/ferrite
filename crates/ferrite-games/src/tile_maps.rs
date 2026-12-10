//! Kit (games/kit map, plat, bankres) test support: a flat
//! program with Kit's files and K4's modules, the test data a map needs
//! (meta-tiles, tile flags, packed rooms, the resource table) and the
//! Rust model of the room format the Kit unpacks.

use crate::kit_support;

/// Kit's module files, in games/kit (bank.asm is Kit's; bankres.asm
/// is K4's bk_table and bk_load on it).
pub const TILE_MAPS_MODULES: [&str; 4] = ["bank.asm", "bankres.asm", "map.asm", "plat.asm"];

/// Where Kit's blocks are in [`tile_maps_program`] (free memory of Kit's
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

/// A Kit test program: [`kit_support::sprite_actors_program`] (the base Kit, frame, Kit with
/// Sprites) plus bank, map and plat, `code` (which defines `start`) at
/// $6800, K4's blocks at $B600-$B7FF.
pub fn tile_maps_program(defs: &str, code: &str) -> String {
    let defs = format!(
        "{defs}\nMAP_VARS equ ${MAP_VARS:04X}\nROOM_BUF equ ${ROOM_BUF:04X}\nMAP_GOT equ ${MAP_GOT:04X}\n\
         MAP_ACELL equ ${MAP_ACELL:04X}\nMAP_ASTATE equ ${MAP_ASTATE:04X}\nPF_VARS equ ${PF_VARS:04X}\nPF_PLAT equ ${PF_PLAT:04X}\n"
    );
    let s = kit_support::sprite_actors_program(&defs, code);
    let tail = "code_end:\n";
    let at = s.rfind(tail).expect("sprite_actors_program's end");
    let mut out = s[..at].to_string();
    for m in TILE_MAPS_MODULES {
        out += &format!(" include \"{m}\"\n");
    }
    out += &s[at..];
    out
}

/// The flat Z80 on an assembled Kit program.
pub fn cpu(defs: &str, code: &str) -> kit_support::Cpu {
    kit_support::Cpu::new(&kit_support::assemble(&tile_maps_program(defs, code)))
}

/// Where [`program_with_data`] puts its data (free in the flat test map:
/// the mirror region below GLYPHS at $F800).
pub const DATA_ORG: u16 = 0xDB00;

/// [`tile_maps_program`] with `data` (assembler, e.g. a map export) at
/// [`DATA_ORG`], after everything else.
pub fn program_with_data(defs: &str, code: &str, data: &str) -> String {
    format!("{}\n org ${DATA_ORG:04X}\n{data}\ndata_end:\n assert data_end <= GLYPHS\n", tile_maps_program(defs, code))
}

/// The flat Z80 on [`program_with_data`], with scr_hi = $40 (screen 0)
/// and the map's resource table given to bk_table.
pub fn cpu_with_map(defs: &str, data: &str) -> kit_support::Cpu {
    let mut c = kit_support::Cpu::new(&kit_support::assemble(&program_with_data(defs, "start: ret\n", data)));
    let kv = c.sym("KIT_VARS");
    c.poke(kv + 13, 0x40);
    c
}
