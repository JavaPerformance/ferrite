//! The text format: K3's `.anim` files (format 1) read and written back
//! byte for byte; every item kind of format 2 round trips; operations
//! undo exactly.

use zx_assets::model::*;
use zx_assets::ops::{Op, Px};
use zx_assets::text::{item_text, parse, parse_items};
use zx_assets::{Target, UndoStack};
use zx_gfx::anim::{AnimFile, Step};
use zx_gfx::{Attr, Bitmap, Font, Sprite};

fn swarm_text() -> String {
    let p = format!("{}/../../games/swarm/gfx/swarm.anim", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

#[test]
fn k3_anim_files_are_written_back_byte_for_byte() {
    let text = swarm_text();
    let doc = parse(&text).unwrap();
    assert_eq!(doc.format, 1);
    assert_eq!(doc.written_format(), 1);
    assert_eq!(doc.to_text(), text, "an unchanged format-1 file is written as it was");
    // The Kit build's view is the same as K3's own reader's.
    let k3 = AnimFile::parse(&text).unwrap();
    assert_eq!(doc.to_anim_file(), k3);
    assert_eq!(doc.to_anim_file().to_asm("swarm_"), k3.to_asm("swarm_"));
    // Mirrors are images made from their source.
    assert!(doc.images().any(|i| i.mirror_of.is_some()) || !text.contains(" mirror "));
}

#[test]
fn a_format1_file_using_format2_features_becomes_format2() {
    let mut doc = parse(&swarm_text()).unwrap();
    let first = doc.images().find(|i| i.mirror_of.is_none()).unwrap().name.clone();
    let (w, h) = {
        let i = doc.image(&first).unwrap();
        (i.width(), i.height())
    };
    let mut l = Layer::empty("eyes", w, h);
    l.ink = Some(2);
    l.sprite.set_pixel(1, 1, true);
    l.sprite.set_opaque(1, 1, true);
    let img = doc.image_mut(&first).unwrap();
    img.layers.push(l);
    // Changed by hand, not by an operation: remake the outline mask.
    img.fix_outline();
    assert_eq!(doc.written_format(), 2);
    let text = doc.to_text();
    assert!(text.contains("\nformat 2\n"));
    let again = parse(&text).unwrap();
    assert_eq!(again.items, doc.items);
    assert_eq!(again.to_text(), text);
    // The build still gets animation frames: the layers merged.
    let f = again.to_anim_file();
    assert!(f.images.iter().find(|i| i.name == first).unwrap().sprite.pixel(1, 1));
}

/// One of everything.
fn every_kind() -> Document {
    let mut doc = Document { format: 2, target: Some(Target::Zx128), bank: Some(3), ..Document::default() };
    doc.header = vec!["# Every item kind.".into()];
    doc.export = Some(Export { path: "gfx/all.asm".into(), prefix: "all_".into() });
    let mut hero = ImageItem::new("hero", 16, 12);
    for x in 3..13 {
        hero.layers[0].sprite.set_pixel(x, 5, true);
    }
    hero.fix_outline();
    hero.paper = Some(1);
    hero.layers[0].ink = Some(15);
    let mut cape = Layer::empty("cape", 16, 12);
    cape.ink = Some(2);
    cape.visible = false;
    cape.sprite.set_opaque(4, 4, true);
    cape.sprite.set_pixel(4, 4, true);
    hero.layers.push(cape);
    hero.attrs = Some(AttrPlane::new(16, 12, 2, Attr::new(6, 1, false, false).0));
    hero.refs.push(RefImage { path: "art/hero sketch.png".into(), x: -4, y: 2, opacity: 40, visible: false });
    hero.shifts = 4;
    doc.items.push(Item::Image(hero));
    let mut m = ImageItem::new("hero_l", 16, 12);
    m.mirror_of = Some("hero".into());
    doc.items.push(Item::Image(m));
    let mut walk = AnimItem::new("walk", vec![Step::Show("hero".into(), 4), Step::Event(2), Step::Show("hero_l".into(), 4), Step::Goto(0)]);
    walk.fps = 25;
    walk.tracks.push(Track {
        name: "bob".into(),
        kind: "y".into(),
        keys: vec![Key { t: 0, value: "0".into(), ease: Ease::InOut }, Key { t: 8, value: "-2".into(), ease: Ease::Hold }],
    });
    doc.items.push(Item::Anim(walk));
    let mut t0 = Sprite::from_ascii(&["########", "#......#", "#......#", "#......#", "#......#", "#......#", "#......#", "########"]);
    t0.attrs = Some(vec![Attr::new(4, 0, true, false).0]);
    let t1 = Sprite::from_ascii(&["#.#.#.#.", ".#.#.#.#", "#.#.#.#.", ".#.#.#.#", "#.#.#.#.", ".#.#.#.#", "#.#.#.#.", ".#.#.#.#"]);
    doc.items.push(Item::Tiles(TilesItem {
        name: "hive".into(),
        w: 8,
        h: 8,
        tiles: vec![Tile { sprite: t0, flags: vec!["solid".into(), "wall".into()] }, Tile { sprite: t1, flags: vec![] }],
    }));
    let mut font = Font { first: 48, glyphs: vec![[0; 8]; 10] };
    font.glyphs[0] = [0x3C, 0x42, 0x46, 0x4A, 0x52, 0x62, 0x3C, 0];
    doc.items.push(Item::Font(FontItem { name: "digits".into(), font }));
    for (name, mode) in [("title", ScreenMode::Standard), ("hc", ScreenMode::HiColour), ("hr", ScreenMode::HiRes), ("up", ScreenMode::UlaPlus)] {
        let mut s = ScreenItem::new(name, mode);
        s.bitmap.set_pixel(10, 10, true);
        if mode != ScreenMode::HiRes {
            s.bitmap.attrs[5] = Attr::new(2, 6, true, false).0;
        } else {
            s.hires_ink = 3;
        }
        if mode == ScreenMode::UlaPlus {
            s.palette.as_mut().unwrap()[7] = 0xE3;
        }
        doc.items.push(Item::Screen(s));
    }
    doc.items.push(Item::Stub(StubItem { kind: Kind::Map, name: "level1".into(), args: "32 24".into(), lines: vec!["row 0 ....".into(), "".into()] }));
    doc.items.push(Item::Stub(StubItem { kind: Kind::Iso, name: "room".into(), args: String::new(), lines: vec![] }));
    doc.items.push(Item::Stub(StubItem { kind: Kind::Vector, name: "logo".into(), args: "line 0 0 10 10".into(), lines: vec!["# not a comment".into()] }));
    doc.refresh_mirrors();
    doc
}

#[test]
fn every_kind_round_trips() {
    let doc = every_kind();
    doc.check().unwrap();
    let text = doc.to_text();
    let back = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(back.target, doc.target);
    assert_eq!(back.export, doc.export);
    assert_eq!(back.bank, doc.bank);
    assert_eq!(back.header, doc.header);
    for (a, b) in back.items.iter().zip(&doc.items) {
        assert_eq!(a, b, "{}", a.name());
    }
    assert_eq!(back.items.len(), doc.items.len());
    assert_eq!(back.to_text(), text, "stable");
    // Items alone (a proposal's text) read in the document's context.
    let hero_l = doc.items.iter().find(|i| i.name() == "hero_l").unwrap();
    let items = parse_items(&item_text(hero_l), &doc).unwrap();
    assert_eq!(&items[0], hero_l, "a mirror of an image the text does not carry");
}

#[test]
fn newer_formats_and_bad_lines_are_refused_with_line_numbers() {
    let e = parse("format 9\n").unwrap_err();
    assert!(e.contains("format 9"), "{e}");
    let e = parse("format 2\n\nimage a 8 1 hot 0 0 box 0 0 8 1 shifts 8\n|########|\nwobble\n").unwrap_err();
    assert!(e.contains("line 5"), "{e}");
    let e = parse("format 2\n\nanim a\nshow nothing 3\n").unwrap_err();
    assert!(e.contains("nothing"), "{e}");
}

/// Small deterministic PRNG.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn random_operations_undo_and_redo_exactly() {
    let mut doc = every_kind();
    let start = doc.clone();
    let mut u = UndoStack::new();
    let mut r = Rng(0x5EED);
    let mut states = vec![doc.clone()];
    for k in 0..120 {
        let op = match r.below(7) {
            0 | 1 => {
                let pixels = (0..1 + r.below(20)).map(|_| Px { x: r.below(16) as u16, y: r.below(12) as u16, ink: r.below(2) == 1, opaque: r.below(4) != 0 }).collect();
                Op::Paint { item: "hero".into(), plane: r.below(2) as usize, pixels }
            }
            2 => Op::Attrs { item: "hero".into(), plane: 0, cells: vec![(r.below(2) as u16, r.below(6) as u16, r.below(256) as u8)] },
            3 => Op::Paint { item: "hive".into(), plane: r.below(2) as usize, pixels: vec![Px { x: r.below(8) as u16, y: r.below(8) as u16, ink: true, opaque: r.below(2) == 0 }] },
            4 => Op::Paint { item: "title".into(), plane: 0, pixels: vec![Px { x: r.below(256) as u16, y: r.below(192) as u16, ink: true, opaque: true }] },
            5 => {
                let name = format!("extra{k}");
                Op::Put { item: Item::Image(ImageItem::new(&name, 8, 8)), at: Some(r.below(4) as usize) }
            }
            _ => Op::Batch(vec![
                Op::Paint { item: "digits".into(), plane: 0, pixels: vec![Px { x: r.below(8) as u16, y: r.below(8) as u16, ink: true, opaque: true }] },
                Op::Attrs { item: "hive".into(), plane: 1, cells: vec![(0, 0, 0x47)] },
                Op::Meta { target: Some(Target::ALL[r.below(7) as usize]), export: None, bank: Some(r.below(8) as u8) },
            ]),
        };
        u.apply(&mut doc, format!("op {k}"), op).unwrap();
        // The mirror follows its source.
        assert_eq!(doc.image("hero_l").unwrap().layers[0].sprite, doc.image("hero").unwrap().layers[0].sprite.flip_h());
        states.push(doc.clone());
    }
    // Errors change nothing.
    let before = doc.clone();
    assert!(u.apply(&mut doc, "bad", Op::Paint { item: "hero".into(), plane: 0, pixels: vec![Px { x: 99, y: 0, ink: true, opaque: true }] }).is_err());
    assert!(u.apply(&mut doc, "bad", Op::Paint { item: "hero_l".into(), plane: 0, pixels: vec![Px { x: 0, y: 0, ink: true, opaque: true }] }).is_err());
    assert!(u.apply(&mut doc, "bad", Op::Batch(vec![Op::Remove { name: "extra5".into() }, Op::Remove { name: "nope".into() }])).is_err());
    assert_eq!(doc, before);
    for want in states.iter().rev().skip(1) {
        let label = u.undo(&mut doc).unwrap();
        if &doc != want {
            let (a, b) = (format!("{:?}", doc.items.iter().zip(&want.items).find(|(a, b)| a != b)), (doc.target, doc.bank, want.target, want.bank));
            panic!("undo {label}: {b:?} {}", &a[..a.len().min(3000)]);
        }
    }
    assert_eq!(doc, start);
    while u.redo(&mut doc).is_some() {}
    assert_eq!(&doc, states.last().unwrap());
    // And the text of the final state reads back.
    let back = parse(&doc.to_text()).unwrap();
    for (a, b) in back.items.iter().zip(&doc.items) {
        assert_eq!(a, b, "{}", a.name());
    }
}

#[test]
fn renames_follow_through_animations_and_mirrors() {
    let mut doc = every_kind();
    let inv = doc.apply(&Op::Rename { from: "hero".into(), to: "player".into() }).unwrap();
    assert_eq!(doc.image("hero_l").unwrap().mirror_of.as_deref(), Some("player"));
    assert!(doc.anim("walk").unwrap().spans().iter().any(|s| s.1 == "player"));
    assert!(doc.apply(&Op::Remove { name: "player".into() }).is_err(), "used by walk and hero_l");
    doc.apply(&inv).unwrap();
    assert_eq!(doc, every_kind());
    // The text of a screen is one bar row per line.
    let s = item_text(doc.get("hr").unwrap());
    assert_eq!(s.lines().filter(|l| l.starts_with('|')).count(), 192);
    assert_eq!(s.lines().nth(1).unwrap().len(), 512 + 2);
    let _ = Bitmap::new(8, 8, 8, Attr(0));
}

#[test]
fn an_edit_changes_only_its_own_lines() {
    let text = swarm_text();
    let mut doc = parse(&text).unwrap();
    doc.apply(&Op::Paint { item: "mite_a".into(), plane: 0, pixels: vec![Px { x: 7, y: 7, ink: false, opaque: true }] }).unwrap();
    let out = doc.to_text();
    assert_eq!(doc.written_format(), 1, "still format 1");
    let (a, b): (Vec<&str>, Vec<&str>) = (text.lines().collect(), out.lines().collect());
    assert_eq!(a.len(), b.len());
    let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(changed.len(), 1, "one row of mite_a: {changed:?}");
    assert!(b[changed[0]].starts_with('|'));
    // K3's own reader reads it, and sees the change.
    let k3 = AnimFile::parse(&out).unwrap();
    assert!(!k3.images.iter().find(|i| i.name == "mite_a").unwrap().sprite.pixel(7, 7));
    // A new image goes after the last image, so the file stays format 1;
    // comments and the other items' lines stay as they were.
    doc.apply(&Op::Put { item: Item::Image(ImageItem::new("spark", 8, 8)), at: None }).unwrap();
    assert_eq!(doc.written_format(), 1);
    let out2 = doc.to_text();
    assert!(out2.starts_with(&out[..out.find("anim mite_flap").unwrap()]), "everything before the new image is kept");
    assert!(out2.contains("\nimage spark 8 8 hot 4 4 box -4 -4 8 8 shifts 8 outline\n|        |\n"), "{out2}");
    assert_eq!(parse(&out2).unwrap().items, doc.items);
    assert!(AnimFile::parse(&out2).is_ok());
}

/// The screenshots' demo file (crates/zx-assets/tests/fixtures/sprites/hero.zxa) reads,
/// clashes on the 48K and not with the Timex's 8x1 cells, and writes back
/// as it was.
#[test]
fn the_demo_file() {
    let path = format!("{}/tests/fixtures/sprites/hero.zxa", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let doc = zx_assets::text::parse(&text).unwrap();
    assert_eq!(doc.to_text(), text);
    let hero = doc.image("hero").unwrap();
    assert_eq!(hero.layers.len(), 3);
    let (clash48, _) = zx_assets::critique::clash(hero, zx_assets::Target::Zx48, 7, 0, 0);
    let (clash_hc, _) = zx_assets::critique::clash(hero, zx_assets::Target::TimexHiColour, 7, 0, 0);
    assert!(!clash48.is_empty() && clash_hc.is_empty(), "{} / {}", clash48.len(), clash_hc.len());
    assert_eq!(doc.anim("walk").unwrap().tracks[0].keys.len(), 3);
}
