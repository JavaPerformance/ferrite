use super::*;
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;
use zx_gfx::anim::Step;

fn frame(at: usize, ms: u32) -> Value {
    json!({"frame":{"x":at,"y":0,"w":1,"h":1},"spriteSourceSize":{"x":3,"y":5,"w":1,"h":1},
           "sourceSize":{"w":8,"h":8},"duration":ms})
}

#[test]
fn atlas_preserves_indexed_tags_trim_alpha_and_pivot_through_edit_and_export() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let mut sheet = Image::new(3, 1);
    sheet.set(0, 0, [255; 4]);
    sheet.set(1, 0, [255, 0, 255, 255]);
    fs::write(dir.join("pilot.png"), sheet.encode_png()).unwrap();
    // The hash keys are deliberately not ordered alphabetically.
    let frames = format!(r#"{{"z":{},"a":{},"b":{}}}"#, frame(0, 40), frame(1, 100), frame(2, 60));
    let meta = json!({"image":"pilot.png","frameTags":[{"name":"idle","from":0,"to":0,"direction":"forward"},{"name":"walk","from":0,"to":2,"direction":"pingpong"}],
        "slices":[{"name":"feet","keys":[{"frame":0,"bounds":{"x":1,"y":2,"w":7,"h":6},"pivot":{"x":2,"y":3}}]}]});
    let bytes = format!(r#"{{"frames":{frames},"meta":{meta}}}"#).into_bytes();
    let path = dir.join("pilot.json");
    fs::write(&path, &bytes).unwrap();
    let mut s = Session::default();
    s.set_project(Some(dir));
    let mut p = Preview::load(OpenTarget::Aseprite, &path, &bytes, &s).unwrap();
    p.apply(&mut s).unwrap();
    assert_eq!(
        s.doc.anim("walk").unwrap().steps,
        [
            Step::Show("pilot_0".into(), 2),
            Step::Show("pilot_1".into(), 5),
            Step::Show("pilot_2".into(), 3),
            Step::Show("pilot_1".into(), 5),
            Step::Goto(0)
        ]
    );
    let img = s.doc.image("pilot_0").unwrap();
    assert!(img.ink_at(3, 5));
    assert_eq!((img.geom.hot_x, img.geom.hot_y), (3, 5));
    assert!(!s.doc.image("pilot_2").unwrap().base().opaque(3, 5));
    s.undo();
    assert!(s.doc.items.is_empty());
    s.redo();
    assert!(s.apply(
        "Export settings",
        Op::Meta {
            target: None,
            export: Some(zx_assets::Export { path: "gen/pilot.asm".into(), prefix: "g_".into() }),
            bank: None
        }
    ));
    s.save().unwrap();
    let before = fs::read(dir.join("gen/pilot.asm")).unwrap();
    let mut img = s.doc.image("pilot_0").unwrap().clone();
    img.layers[0].sprite.set_pixel(4, 5, true);
    img.layers[0].sprite.set_opaque(4, 5, true);
    s.apply("Edit pilot", Op::Put { item: Item::Image(img), at: None });
    s.save().unwrap();
    let asm = fs::read(dir.join("gen/pilot.asm")).unwrap();
    assert_ne!(asm, before);
    s.open(&dir.join("pilot.zxa")).unwrap();
    assert!(s.doc.image("pilot_0").unwrap().ink_at(4, 5));
    let kit = include_str!("../../../../../../games/kit/sprite_frames.asm");
    let commands =
        kit.lines().filter(|line| line.starts_with("ANIM_") && line.contains(" equ ")).collect::<Vec<_>>().join("\n");
    let assembled = format!("org $8000\n{commands}\n{}", String::from_utf8(asm).unwrap());
    assert!(!z80_asm::assemble(&assembled).unwrap().chunks.is_empty());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

fn room_json() -> Value {
    let mut data = vec![0u32; 32 * 2];
    data[32..].fill(3);
    data[0] = 3;
    data[1] = 3 | 0x8000_0000;
    json!({"orientation":"orthogonal","width":32,"height":2,"tilewidth":16,"tileheight":16,
        "tilesets":[{"firstgid":3,"source":"terrain.tsj"}],
        "layers":[{"name":"Garden","type":"tilelayer","width":32,"height":2,"data":data},
         {"name":"Doors","type":"objectgroup","objects":[
         {"name":"start","point":true,"x":48,"y":0},
         {"name":"east door","class":"exit","point":true,"x":252,"y":12,
          "properties":[{"name":"direction","value":"right"},{"name":"target","value":"r1"}]}]}]})
}
#[test]
fn tiled_room_reopens_with_spawn_exit_flips_flags_and_builds_for_the_kit() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let mut sheet = Image::filled(16, 16, [0, 0, 0, 255]);
    sheet.set(0, 0, [255; 4]);
    fs::write(dir.join("terrain.png"), sheet.encode_png()).unwrap();
    fs::write(dir.join("terrain.tsj"),json!({"tilewidth":16,"tileheight":16,"columns":1,"tilecount":1,"image":"terrain.png","tiles":[{"id":0,"properties":[{"name":"solid","value":true}]}]}).to_string()).unwrap();
    let path = dir.join("garden.tmj");
    let mut original = room_json();
    let bytes = serde_json::to_vec(&original).unwrap();
    fs::write(&path, &bytes).unwrap();
    let mut s = Session::default();
    let mut p = Preview::load(OpenTarget::Tiled, &path, &bytes, &s).unwrap();
    p.apply(&mut s).unwrap();
    s.save().unwrap();
    s.open(&dir.join("garden.zxa")).unwrap();
    let m = zx_assets::map::MapItem::find(&s.doc, "garden").unwrap();
    assert_eq!(m.rooms.len(), 2);
    assert_eq!(m.start, ("r0".into(), 48, 160));
    let sim = zx_assets::map::reach::Sim::new(&s.doc, &m, true).unwrap();
    let (r, body) = sim.settle(0, m.start.1.into(), m.start.2.into()).unwrap();
    let walk = sim.run(r, body, 220, &|_, _| Some(zx_assets::map::phys::RIGHT));
    assert!(!walk.died && walk.frames.iter().any(|(room, _)| *room == 1), "the imported spawn leads to the east exit");
    assert_eq!(m.rooms[0].ents[1].x, 252);
    assert_eq!(m.exit_target(0, 1, true), Some(1));
    assert_eq!(m.rooms[0].cells[2], '.');
    let ts = m.tiles_item(&s.doc).unwrap();
    let drawn = rooms::room_picture(&m, Some(ts), 0);
    assert_eq!(drawn.get(0, 160), drawn.get(31, 160));
    assert_ne!(drawn.get(0, 160), drawn.get(16, 160));
    let mask = zx_assets::map::export::tile_flags(&s.doc, &m).unwrap();
    assert_eq!(mask[0], 0);
    assert_eq!(mask[1], zx_assets::map::SOLID);
    let export = zx_assets::map::export::doc_asm(&s.doc, "g_", "garden.asm").unwrap().0;
    assert!(!z80_asm::assemble(&format!("org $8000\n{export}")).unwrap().chunks.is_empty());
    original["layers"][0]["data"][0] = json!(0x2000_0003);
    let failed = Preview::load(OpenTarget::Tiled, &path, &serde_json::to_vec(&original).unwrap(), &s).unwrap();
    assert!(failed.content.err().unwrap().contains("diagonal"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
