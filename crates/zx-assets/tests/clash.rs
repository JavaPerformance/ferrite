//! The clash studio's model (U5.2): clash on a constructed scene, known
//! exactly; the colour plan file read and written in place; heat maps;
//! the optimiser on constructed frames; finer colour cells; the probe on
//! a hand-made memory image; ULAplus palette blocks round-tripped.

use std::time::Duration;

use zx_assets::clash::{self, By, Frame, GAME_OWN, Heat, Lock, Obj, Own, Plan, Probe, SpritePlan};
use zx_assets::ulaplus::Palette;

fn obj(image: &str, slot: u8, x: i32, y: i32, w: u16, h: u16, cells: [u8; 4], and: u8, or: u8) -> Obj {
    Obj { slot, image: image.into(), x, y, w, h, ink: vec![true; w as usize * h as usize], cells, and, or }
}

fn plan() -> Plan {
    Plan {
        hud_top: 1,
        hud_bottom: 24,
        hud: 0x07,
        field_paper: 0,
        field_ink: GAME_OWN,
        sprites: vec![
            SpritePlan { class: "keeper".into(), ink: 0x42, own: Own::Ink },
            SpritePlan { class: "mite".into(), ink: 0x45, own: Own::Ink },
            SpritePlan { class: "warden".into(), ink: 0x46, own: Own::Never },
            SpritePlan { class: "hornet".into(), ink: 0x44, own: Own::Ink },
            SpritePlan { class: "bat".into(), ink: 0x16, own: Own::Whole },
        ],
        locks: vec![Lock { col: 25, row: 20, attr: 0x30 }],
    }
}

/// The scene: five ways to clash, two ways not to.
fn scene() -> Frame {
    let mut f = Frame { n: 7, bg: vec![0x07; 768], bg_ink: vec![false; 768], ..Default::default() };
    for (c, r) in [(5, 5), (15, 14), (10, 10)] {
        f.bg_ink[r * 32 + c] = true;
    }
    f.bg[10 * 32 + 10] = 0x04; // green background where the warden (never colours) is
    f.objs = vec![
        // keeper over a star at 5,5 and an empty cell at 6,5: the star turns red.
        obj("keeper", 0, 40, 40, 16, 8, [5, 5, 2, 1], 0xF8, 0x42),
        // a mite drawn after it in 6,5: the keeper's pixels there turn cyan.
        obj("mite_a", 1, 48, 40, 8, 8, [6, 5, 1, 1], 0xF8, 0x45),
        // the warden never colours: it shows green on the green cell, no clash.
        obj("warden_walk", 2, 80, 80, 8, 8, [10, 10, 1, 1], 0xFF, 0),
        // a hornet colours a third row its pixels do not reach, over a star.
        obj("hornet_r1", 3, 120, 96, 8, 16, [15, 12, 1, 3], 0xF8, 0x44),
        // a bat colouring the whole cell: the paper turns red.
        obj("bat", 4, 160, 24, 8, 8, [20, 3, 1, 1], 0x00, 0x16),
        // a mite over the locked cell: the lock breaks.
        obj("mite_b", 5, 200, 160, 8, 8, [25, 20, 1, 1], 0xF8, 0x45),
    ];
    f
}

#[test]
fn the_constructed_scene_clashes_in_five_known_cells() {
    let p = plan();
    let f = scene();
    let hits = p.hits(&p, &f, 8);
    let cells: Vec<(usize, usize)> = hits.iter().map(|h| (h.cell % 32, h.cell / 32)).collect();
    assert_eq!(cells, vec![(20, 3), (5, 5), (6, 5), (15, 14), (25, 20)]);
    let pairs: Vec<Vec<(String, String)>> = hits.iter().map(|h| h.pairs.clone()).collect();
    let pair = |v: &str, c: &str| vec![(v.to_string(), c.to_string())];
    assert_eq!(pairs, vec![pair("background", "bat"), pair("background", "keeper"), pair("keeper", "mite"), pair("background", "hornet"), pair("lock", "mite")]);
    // The colours the model gives: the engine's rule, (background AND mask) OR ink.
    let c = p.colour(&p, &f, 8);
    assert_eq!(c.attrs[5 * 32 + 5], 0x42);
    assert_eq!(c.attrs[5 * 32 + 6], 0x45);
    assert_eq!(c.by[5 * 32 + 6], By::Obj(1));
    assert_eq!(c.attrs[10 * 32 + 10], 0x04, "the warden never colours");
    assert_eq!(c.attrs[3 * 32 + 20], 0x16);
    assert_eq!(c.attrs[20 * 32 + 25], 0x30 | 0x45, "the lock's PAPER, the mite's INK");
    // The same frame as a machine shows it: the attributes and owner map
    // the model made give the same answer.
    let mut seen = f.clone();
    seen.attrs = c.attrs.clone();
    seen.owner = c.by.iter().map(|b| if let By::Obj(k) = b { f.objs[*k].slot * 32 + 1 } else { 0 }).collect();
    seen.bg = c.bg.clone();
    let o = clash::observed(&seen).unwrap();
    assert_eq!(clash::hits(&seen, &o, &p.locks, &|ob| p.name_of(ob)), hits);
    // Making the mites never colour: the lock holds; in 6,5 the mite now
    // shows the keeper's colour.
    let mut q = p.clone();
    q.sprites[1].own = Own::Never;
    let h = q.hits(&p, &f, 8);
    let cells: Vec<usize> = h.iter().map(|h| h.cell).collect();
    assert_eq!(cells, vec![3 * 32 + 20, 5 * 32 + 5, 5 * 32 + 6, 14 * 32 + 15]);
    assert_eq!(h[2].pairs, vec![("mite".to_string(), "keeper".to_string())]);
}

#[test]
fn finer_colour_cells_clash_less() {
    let p = plan();
    let f = scene();
    let on = |h: usize| p.hits(&p, &f, h).len();
    assert_eq!(on(8), 5);
    // 8x2: the hornet colours only the lines it covers (no spill on the
    // star below); the four other cells clash in each of their 4 rows.
    assert_eq!(on(2), 16);
    assert_eq!(on(1), 32);
    let ups = clash::upgrades(&p, &p, &f);
    let names: Vec<&str> = ups.iter().map(|u| u.name).collect();
    assert_eq!(names, ["48K", "8x2 multicolour", "Timex 8x1 hi-colour", "ULAplus", "GigaScreen"]);
    assert_eq!(ups[0].clash, 5.0);
    assert_eq!(ups[1].clash, 4.0);
    assert_eq!(ups[2].clash, 4.0);
    assert_eq!(ups[4].clash, 2.5);
    assert!(ups[2].bytes == 6144 && ups[4].warning.unwrap().contains("flicker"));
}

const PLAN_TEXT: &str = "; colours.asm: a test game's colour plan.
; Hand-written comment kept.
;@ const CP_HUD_TOP
CP_HUD_TOP       equ 1      ; rows 0..0 are the HUD
CP_HUD_BOTTOM    equ 24
CP_HUD           equ $07
CP_FIELD_PAPER   equ 0
CP_FIELD_INK     equ $FF
;@ const CP_INK_KEEPER
CP_INK_KEEPER    equ $47    ; the player
CP_OWN_KEEPER    equ $F8
CP_INK_MITE      equ $FF
CP_OWN_MITE      equ $F8
other_label:    ret         ; the game's own line
;@ var cp_locks:u8[] readonly
cp_locks:
        db 3,4,$46
        db $FF
";

#[test]
fn the_plan_file_is_read_and_written_in_place() {
    let p = Plan::parse(PLAN_TEXT).unwrap();
    assert_eq!((p.hud_top, p.hud_bottom, p.hud, p.field_paper, p.field_ink), (1, 24, 0x07, 0, GAME_OWN));
    assert_eq!(p.sprites, vec![SpritePlan { class: "keeper".into(), ink: 0x47, own: Own::Ink }, SpritePlan { class: "mite".into(), ink: GAME_OWN, own: Own::Ink }]);
    assert_eq!(p.locks, vec![Lock { col: 3, row: 4, attr: 0x46 }]);
    // Unchanged: byte for byte.
    assert_eq!(p.write(PLAN_TEXT), PLAN_TEXT);
    // Changed: only the values (and the lock table) move.
    let mut q = p.clone();
    q.sprites[0].ink = 0x46;
    q.sprites[1].own = Own::Never;
    q.field_paper = 1;
    q.locks.push(Lock { col: 0, row: 23, attr: 0x07 });
    q.sprites.push(SpritePlan { class: "bat".into(), ink: 0x43, own: Own::Whole });
    let t = q.write(PLAN_TEXT);
    assert!(t.contains("CP_INK_KEEPER    equ $46    ; the player\n"), "{t}");
    assert!(t.contains("CP_OWN_MITE      equ $FF\n"));
    assert!(t.contains("CP_FIELD_PAPER   equ 1\n"));
    assert!(t.contains("other_label:    ret         ; the game's own line\n"));
    assert!(t.contains("; Hand-written comment kept.\n"));
    assert!(t.contains("        db 3,4,$46\n        db 0,23,$07\n        db $FF\n"));
    assert!(t.contains(";@ const CP_INK_BAT\nCP_INK_BAT"));
    assert_eq!(Plan::parse(&t).unwrap(), q);
    let diff_lines = PLAN_TEXT.lines().zip(t.lines()).filter(|(a, b)| a != b).count();
    assert!(diff_lines <= 4, "{diff_lines} lines changed");
    // A class taken out goes with its lines.
    let mut r = q.clone();
    r.sprites.retain(|s| s.class != "mite");
    let t2 = r.write(&t);
    assert!(!t2.contains("CP_INK_MITE") && !t2.contains("CP_OWN_MITE"));
    assert_eq!(Plan::parse(&t2).unwrap(), r);
    // A new file has every setting and parses back.
    let n = q.new_file("test");
    assert!(n.starts_with("; colours.asm: test's colour plan"));
    assert_eq!(Plan::parse(&n).unwrap(), q);
    // Mistakes are refused with their line.
    assert!(Plan::parse("CP_FIELD_PAPER equ 9\n").unwrap_err().starts_with("line 1"));
    assert!(Plan::parse("CP_OWN_X equ $12\n").unwrap_err().contains("ownership"));
    // In words.
    let ch = q.changes_from(&p);
    assert!(ch.contains(&"re-colour the keeper: bright white → bright yellow".to_string()), "{ch:?}");
    assert!(ch.contains(&"the mite never colours a cell (takes the cell's colours)".to_string()));
    assert!(ch.contains(&"playfield PAPER black → blue".to_string()));
}

#[test]
fn heat_maps_count_cells_frames_and_pairs() {
    let p = plan();
    let mut frames = Vec::new();
    for n in 0..10u64 {
        let mut f = scene();
        f.n = n;
        if n % 2 == 1 {
            f.objs.truncate(1); // only the keeper: one clash cell
        }
        frames.push(f);
    }
    let h = Heat::of_plan(&p, &p, &frames);
    assert_eq!((h.frames, h.clash_frames, h.total), (10, 10, 5 * 5 + 5));
    assert_eq!(h.cells[5 * 32 + 5], 10);
    assert_eq!(h.cells[5 * 32 + 6], 5);
    assert_eq!(h.first[5 * 32 + 6], 0);
    assert_eq!(h.best[5 * 32 + 5], (0, 5), "its worst moment: a frame with five clash cells");
    assert_eq!(h.pairs[&("background".to_string(), "keeper".to_string())], 10);
    assert_eq!(h.hottest(1), vec![(5 * 32 + 5, 10)]);
    assert_eq!(h.worst_frame(), Some((0, 5)));
    assert_eq!(h, Heat::of_plan(&p, &p, &frames), "deterministic");
    assert!(h.report(50.0).contains("Clash in 10 of 10 frames"));
    assert_eq!(clash::score(&p, &p, &frames), h.total);
}

#[test]
fn the_optimiser_finds_plans_no_worse_and_keeps_locks() {
    let p = plan();
    let frames: Vec<Frame> = (0..20).map(|n| Frame { n, ..scene() }).collect();
    let o = clash::optimise(&p, &frames, Duration::from_secs(10));
    assert_eq!(o.current, 100);
    assert!(!o.plans.is_empty() && o.plans.len() <= 3);
    assert!(o.plans.iter().all(|c| c.score <= o.current && c.plan.locks == p.locks));
    assert!(o.plans.windows(2).all(|w| w[0].score <= w[1].score));
    let best = &o.plans[0];
    assert_eq!(best.score, clash::score(&best.plan, &p, &frames));
    assert!(best.score < o.current, "{best:?}");
    assert!(!best.changes.is_empty());
    let titles: Vec<&str> = o.plans.iter().map(|c| c.title.as_str()).collect();
    assert!(titles.contains(&"Monochrome playfield, colour HUD"), "{titles:?}");
    assert!(o.millis < 10_000);
    assert_eq!(o, clash::optimise(&p, &frames, Duration::from_secs(10)).with_millis(o.millis), "deterministic");
}

/// A memory image laid out as the Kit lays it out: the probe reads it back.
#[test]
fn the_probe_reads_the_kits_sprite_table() {
    let mut mem = vec![0u8; 65536];
    let syms: Vec<(String, u16)> = [
        ("SPR_TAB", 0xBA00u16),
        ("SPR_XTAB", 0xB900),
        ("ATTRBG", 0xB400),
        ("TILEMAP", 0xB000),
        ("GLYPHS", 0xF800),
        ("SPR_OWN0", 0x6000),
        ("spr_clip", 0x6400),
        ("SPR_SLOTS", 4),
        ("gfx_ship", 0x8000),
        ("gfx_ship_0", 0x8020),
        ("spr2_xor_on", 0x9000),
    ]
    .iter()
    .map(|(n, a)| (n.to_string(), *a))
    .collect();
    let probe = Probe::new(&syms, "gfx_").unwrap();
    assert_eq!(probe.images(), vec!["ship"]);
    assert_eq!(probe.at, Some(0x9000));
    // The view: the whole screen but the top character row.
    mem[0x6400..0x6404].copy_from_slice(&[0, 32, 8, 192]);
    // Slot 1: shown, Sprites 2, frame gfx_ship, bright cyan ink.
    let s = 0xBA00 + 32;
    mem[s] = 0x21;
    mem[s + 3..s + 5].copy_from_slice(&0x8000u16.to_le_bytes());
    mem[s + 5] = 0xF8;
    mem[s + 6] = 0x45;
    // The frame: copy 0 at $8020, W 3 | narrow (16 pixels, 2 bytes a line), H 6, hotspot 8,2.
    mem[0x8000..0x8002].copy_from_slice(&0x8020u16.to_le_bytes());
    mem[0x8010..0x8014].copy_from_slice(&[3 | 0x80, 6, 8, 2]);
    for line in 0..6 {
        mem[0x8020 + line * 4 + 1] = 0xFF; // left byte's data: 8 ink pixels
        mem[0x8020 + line * 4 + 3] = 0x00;
    }
    // Hotspot at 100, 6: the image's top-left is 92, 4 (half above the view).
    let x = 0xB900 + 32;
    mem[x..x + 2].copy_from_slice(&100u16.to_le_bytes());
    mem[x + 2..x + 4].copy_from_slice(&6u16.to_le_bytes());
    mem[x + 27..x + 31].copy_from_slice(&[11, 1, 2, 1]);
    // The background: a glyph with ink at cell 3,2.
    mem[0xB000 + 2 * 32 + 3] = 5;
    mem[0xF800 + 3 * 256 + 5] = 0x18;
    for a in 0..768 {
        mem[0xB400 + a] = 0x07;
        mem[0x5800 + a] = 0x07;
    }
    mem[0x5800 + 32 + 11] = 0x45;
    mem[0x6000 + 32 + 11] = 32 + 1;
    let f = probe.observe(&|a| mem[a as usize], 3, false);
    assert_eq!(f.objs.len(), 1);
    let o = &f.objs[0];
    assert_eq!((o.slot, o.image.as_str(), o.x, o.y, o.w, o.h, o.cells, o.and, o.or), (1, "ship", 92, 4, 16, 6, [11, 1, 2, 1], 0xF8, 0x45));
    // Lines 4-7 are above the view: cut. Pixels 92-99 of lines 8-9 remain.
    assert_eq!(o.ink.iter().filter(|p| **p).count(), 8 * 2);
    assert_eq!(o.ink_cells(8), vec![32 + 11, 32 + 12]);
    assert!(f.bg_ink[2 * 32 + 3] && !f.bg_ink[0]);
    assert_eq!(f.owner[32 + 11], 33);
    let c = clash::observed(&f).unwrap();
    assert_eq!(c.by[32 + 11], By::Obj(0));
    // Its pixels in 12,1 show white, not its cyan: one clash cell.
    let hits = clash::hits(&f, &c, &[], &|o| o.image.clone());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].cell, 32 + 12);
    assert_eq!(hits[0].pairs, vec![("ship".to_string(), "background".to_string())]);
}

#[test]
fn ulaplus_palette_blocks_round_trip() {
    let mut p = Palette::default();
    for i in 0..64 {
        p.0[i] = (i as u8).wrapping_mul(37) ^ 0x5A;
    }
    let asm = p.to_asm("up_palette");
    assert!(asm.contains("up_palette:\n        db $"));
    assert_eq!(asm.lines().filter(|l| l.trim_start().starts_with("db ")).count(), 4);
    assert_eq!(Palette::from_asm(&asm, "up_palette").unwrap(), p);
    // Other layouts of the same bytes read the same.
    let flat: Vec<String> = p.0.iter().map(|b| b.to_string()).collect();
    let other = format!("; mine\nup_palette: db {}\n        db {}\n", flat[..10].join(","), flat[10..].join(", "));
    assert_eq!(Palette::from_asm(&other, "up_palette").unwrap(), p);
    assert!(Palette::from_asm("up_palette:\n db 1,2\n", "up_palette").unwrap_err().contains("2 entries"));
    assert!(Palette::from_asm("x: db 1\n", "up_palette").is_err());
    // The fallback: entry 16 + 2 (set 1, INK 2) is bright red without ULAplus.
    assert_eq!(Palette::fallback_rgb(18), zx_gfx::palette::spectrum_rgb(2, true));
    assert_eq!(Palette::default().0[0], 0, "standard black is ULAplus black");
}
