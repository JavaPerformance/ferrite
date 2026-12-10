//! Kit (games/kit scene, ui, hiscore, replay, save, front, input2)
//! test support: a flat program with Kit's files and K5's modules, the
//! K5 blocks placed in the free memory of Kit's test map.

use crate::kit_support;

/// Kit's module files, in games/kit, in include order.
pub const FRONT_END_MODULES: [&str; 7] = ["input2.asm", "replay.asm", "hiscore.asm", "scene.asm", "ui.asm", "save.asm", "front.asm"];

/// Where Kit's blocks are in [`front_end_program`] (Kit's free test
/// memory, $B800-$BBFF, and the mirror region above $DB00).
pub const SCN_FADE: u16 = 0xB800;
pub const SCN_VARS: u16 = 0xB900;
pub const UI_VARS: u16 = 0xB910;
pub const FE_VARS: u16 = 0xB930;
pub const REC_VARS: u16 = 0xB950;
pub const HS_VARS: u16 = 0xB960;
pub const HS_TAB: u16 = 0xB970;
pub const IN2_VARS: u16 = 0xB9A0;
pub const SAV_VARS: u16 = 0xB9B0;
pub const SAV_BUF: u16 = 0xBA00;
pub const SAV_SEC: u16 = 0xBB00;
/// The ROM's system variables while the game runs (sav_init's copy).
pub const SAV_SYS: u16 = 0xDB00;
/// A recording buffer for tests (4 KB, below the glyphs).
pub const REC_BUF: u16 = 0xE000;
pub const REC_SIZE: u16 = 0x1000;

/// The configuration a Kit program starts with (before the Kit's
/// files: input.asm tests IN_EXT); `defs` may set any of them first.
fn defaults(defs: &str) -> String {
    let mut s = String::new();
    let all = [
        ("IN_EXT", "1"),
        ("IN_MOUSE_STEP", "4"),
        ("HS_N", "5"),
        ("HS_BYTES", "3"),
        ("HS_NAME", "3"),
        ("HS_GAP", "2"),
        ("FE_CAP", "3"),
        ("FE_IDLE", "500"),
        ("FE_SHOW", "300"),
        ("SAV_MAX", "248"),
        ("SAV_VERSION", "1"),
    ];
    for (name, value) in all {
        if !defs.lines().any(|l| l.split_whitespace().next() == Some(name)) {
            s += &format!("{name} equ {value}\n");
        }
    }
    s
}

/// A Kit test program: [`kit_support::sprite_actors_program`] (the base Kit, frame, Kit
/// with Sprites) plus K5's modules, `code` (which defines `start`) at
/// $6800, K5's blocks at $B800-$BBFF and $DB00.
pub fn front_end_program(defs: &str, code: &str) -> String {
    let defs = format!(
        "{}{defs}\nSCN_FADE equ ${SCN_FADE:04X}\nSCN_VARS equ ${SCN_VARS:04X}\nUI_VARS equ ${UI_VARS:04X}\n\
         FE_VARS equ ${FE_VARS:04X}\nREC_VARS equ ${REC_VARS:04X}\nHS_VARS equ ${HS_VARS:04X}\nHS_TAB equ ${HS_TAB:04X}\n\
         IN2_VARS equ ${IN2_VARS:04X}\nSAV_VARS equ ${SAV_VARS:04X}\nSAV_BUF equ ${SAV_BUF:04X}\nSAV_SEC equ ${SAV_SEC:04X}\nSAV_SYS equ ${SAV_SYS:04X}\n",
        defaults(defs)
    );
    let s = kit_support::sprite_actors_program(&defs, code);
    let tail = "code_end:\n";
    let at = s.rfind(tail).expect("sprite_actors_program's end");
    let mut out = s[..at].to_string();
    for m in FRONT_END_MODULES {
        out += &format!(" include \"{m}\"\n");
    }
    out += &s[at..];
    out
}

/// The flat Z80 on an assembled Kit program.
pub fn cpu(defs: &str, code: &str) -> kit_support::Cpu {
    kit_support::Cpu::new(&kit_support::assemble(&front_end_program(defs, code)))
}

// ------------------------------------------------------------ the demos

/// front.asm's scenes (scn_now).
pub const FE_TITLE: u8 = 0;
pub const FE_SCORES: u8 = 1;
pub const FE_PLAY: u8 = 2;
pub const FE_ATTRACT: u8 = 3;
pub const FE_NAME: u8 = 4;
/// replay.asm's states (rec_state).
pub const REC_OFF: u8 = 0;
pub const REC_RECORD: u8 = 1;
pub const REC_PLAY: u8 = 2;
pub const REC_ENDED: u8 = 3;
pub const REC_FULL: u8 = 4;

/// Run a demo on the front end until scene `scene` has had `ticks`
/// updates (scn_ticks), at most `max` frames; false if it did not.
pub fn until_scene(g: &mut crate::harness::Game, scene: u8, ticks: u16, max: usize) -> bool {
    for _ in 0..max {
        if g.peek("scn_now") == scene && g.peek("scn_next") == 0xFF && g.word("scn_ticks") >= ticks {
            return true;
        }
        g.m.run_frame();
    }
    false
}

/// Type a key on a demo's front end: down 4 frames, up 4 (the menus read
/// a key once an update, a new press only).
pub fn tap(g: &mut crate::harness::Game, k: zx::Key) {
    g.press(&[k], 4);
    g.run(4);
}

/// Run to the top of scn_run's loop (an update finished) with
/// scn_ticks = `ticks` in scene `scene`; at most `max` frames.
pub fn until_update(g: &mut crate::harness::Game, scene: u8, ticks: u16, max: usize) -> bool {
    let top = g.sym("scn_run.loop");
    g.m.set_breakpoints(&[top]);
    let mut ok = false;
    for _ in 0..max {
        if g.m.run_frame().breakpoint && g.m.cpu().pc == top && g.peek("scn_now") == scene && g.word("scn_ticks") == ticks {
            ok = true;
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    ok
}

/// The text a front-end page shows on row `row` (the demos' fonts: the
/// cells' bitmaps matched against the glyph planes at GLYPHS, ASCII
/// 32-127), '?' for a cell that is no character.
pub fn row_text(g: &crate::harness::Game, row: usize) -> String {
    let glyphs = g.sym("GLYPHS") as usize;
    let font = |c: usize, line: usize| -> u8 { g.m.peek((glyphs + line * 256 + c) as u16) };
    let s = g.m.save_screen();
    (0..32)
        .map(|col| {
            let cell: Vec<u8> = (0..8).map(|line| s[((row & 0x18) << 8) | (line << 8) | ((row & 7) << 5) | col]).collect();
            if cell.iter().all(|&b| b == 0) {
                return ' ';
            }
            (33..128usize).find(|&c| (0..8).all(|l| font(c, l) == cell[l])).map_or('?', |c| c as u8 as char)
        })
        .collect()
}
