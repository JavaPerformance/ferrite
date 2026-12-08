//! The isometric room tool (make_iso_room) on a project, as a model
//! would call it, with a canned room (no model involved, no network).

use std::path::PathBuf;

use ferrite_ai::Workspace;
use ferrite_ai::tools::{Effect, Registry};
use serde_json::json;
use zx_assets::iso::room::IsoItem;

const DOC: &str = "format 2
target 48k

iso keep
~ cell 12 wall 36
~ art floor floor wall_x wall_x wall_y wall_y
~ type s stone block 12 12 12
~ type c crate crate 12 12 12
~ room hall attr 0x45 doors 4 - \"THE HALL\"
~ |................|
~ |..s1............|
~ |................|
~ |................|
~ |................|
~ |................|
~ |................|
~ |................|
";

/// What a model might answer to "a cellar with two pillars and a crate
/// by the door" (canned).
const CANNED: &str = "room cellar attr 0x46 doors 2 5 \"THE CELLAR\"
|................|
|....s2..........|
|................|
|................|
|..........s3....|
|................|
|................|
|................|
obj c 24 60 0";

fn project() -> (PathBuf, Workspace) {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-iso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    std::fs::write(d.join("gfx/rooms.zxa"), DOC).unwrap();
    let ws = Workspace::new(&d).unwrap();
    (d, ws)
}

#[test]
fn make_iso_room_adds_a_checked_room_after_approval() {
    let (dir, mut ws) = project();
    let r = Registry::new();
    let t = r.tools().iter().find(|t| t.name == "make_iso_room").expect("make_iso_room");
    assert_eq!(t.effect, Effect::Writes);
    let input = json!({"file": "gfx/rooms.zxa", "item": "keep", "description": "a cellar with two pillars and a crate by the door", "room": CANNED});
    let asks = r.approvals(&ws, "make_iso_room", &input);
    assert_eq!(asks.len(), 1, "one write to approve");
    let pics = &asks[0].proposal.as_ref().unwrap().pictures;
    assert_eq!(pics.len(), 1);
    assert!(pics[0].after.is_some() && pics[0].note.contains("iso_room about"), "{}", pics[0].note);
    let out = r.call(&mut ws, "make_iso_room", &input);
    let text = out.text_content();
    assert!(!out.is_error, "{text}");
    assert!(text.contains("Room cellar \"THE CELLAR\""), "{text}");
    let doc = zx_assets::text::parse(&std::fs::read_to_string(dir.join("gfx/rooms.zxa")).unwrap()).unwrap();
    let it = IsoItem::from_doc(&doc, "keep").unwrap().unwrap();
    assert_eq!(it.rooms.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["hall", "cellar"]);
    assert_eq!(it.rooms[1].cells[4][5], ('s', 3));
    // refused, nothing written: an unknown key, and boxes overlapping
    for bad in ["room x\n|z1..............|", "room x\n|................|\n|..s1............|\nobj c 16 14 0"] {
        let before = std::fs::read_to_string(dir.join("gfx/rooms.zxa")).unwrap();
        let out = r.call(&mut ws, "make_iso_room", &json!({"file": "gfx/rooms.zxa", "item": "keep", "room": bad}));
        assert!(out.is_error, "{}", out.text_content());
        assert_eq!(std::fs::read_to_string(dir.join("gfx/rooms.zxa")).unwrap(), before);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
