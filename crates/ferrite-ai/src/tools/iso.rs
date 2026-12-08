//! The isometric room tool (U5.5): `make_iso_room` adds a room to an
//! `iso` item of a graphics asset file (the graphics studio's isometric
//! editor; the Game Kit's iso.asm). The room comes from a description:
//! the model calling the tool writes it in the room grammar (given in
//! the tool's description, with the item's block keys from
//! `zx_assets::iso::room::prompt`); Ferrite calls no model. The room is
//! checked (keys known, nothing interpenetrating, the Z80's sort list
//! not overflowing, pictures on the play area) and, like `make_map`,
//! written only once the person approves it, seeing the room as the Kit
//! draws it; the studio takes it as one undo step "AI: …".

use serde_json::json;
use zx_assets::iso::room::{self, IsoItem};
use zx_assets::is_asset_path;
use zx_assets::model::{Document, Item};
use zx_assets::text::parse;

use super::{ApprovalRequest, Args, Effect, ProposalPicture, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "make_iso_room",
            "Add a room to an isometric room set (an `iso` item of a .zxa file: the Game Kit's iso.asm, edited in \
             the graphics studio's isometric editor) from a description. Write the room yourself in the room \
             grammar and pass it as `room`: a line `room NAME attr 0xNN doors X Y \"TITLE\"` (attr: the room's \
             colour byte; doors: the doorway cell 0-7 in the back wall along x and in the back wall along y, or -), \
             then 8 rows `|................|`, the back (y = 0) first, each 8 cells of two characters: a block key \
             and a stack height 1-9, or `..` for floor; then `obj KEY X Y Z` lines for crates and things (units: a \
             cell is 12, the room 0-95 along x and y). Read the item's block keys first (gfx_read); a call with an \
             unknown key, boxes that overlap or pictures off the play area fails and says why. The user approves \
             the change first, seeing the room as the Kit draws it; a room of the same name is replaced.",
            Effect::Writes,
            object(
                json!({
                    "file": {"type": "string", "description": "Project-relative .zxa file holding the iso item."},
                    "item": {"type": "string", "description": "The iso item's name."},
                    "description": {"type": "string", "description": "The person's words for the room (for the summary)."},
                    "room": {"type": "string", "description": "The room in the grammar above."}
                }),
                &["file", "item", "room"],
            ),
            make_iso_room,
        )
        .approval(make_iso_room_approval),
    ]
}

struct Plan {
    file: String,
    after: String,
    room: room::Room,
    item: IsoItem,
    doc: Document,
    summary: String,
}

fn plan(ws: &Workspace, a: &Args) -> Result<Plan, String> {
    let file = a.req_str("file")?.to_string();
    if !is_asset_path(&file) || !file.ends_with(".zxa") {
        return Err(format!("'{file}': isometric rooms live in .zxa files"));
    }
    ws.resolve(&file)?;
    let doc = parse(&ws.read_text(&file)?).map_err(|e| format!("{file}: {e}"))?;
    let name = a.req_str("item")?.trim().to_string();
    let it = IsoItem::from_doc(&doc, &name).ok_or_else(|| format!("{file} has no iso item {name}"))??;
    let r = room::room_from_reply(&it, a.req_str("room")?)?;
    let item = room::with_room(&it, r.clone());
    let mut after = doc.clone();
    if let Some(i) = after.items.iter().position(|i| i.name() == name) {
        after.items[i] = Item::Stub(item.to_stub());
    }
    let words = a.str("description").unwrap_or("").lines().next().unwrap_or("").chars().take(60).collect::<String>();
    let summary = format!("Room {} \"{}\" in {name}{}", r.name, r.title, if words.is_empty() { String::new() } else { format!(": {words}") });
    Ok(Plan { file, after: after.to_text(), room: r, item, doc: after, summary })
}

fn make_iso_room_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    let file = a.str("file").unwrap_or("");
    let Ok(p) = plan(ws, a) else { return Vec::new() };
    let i = p.item.rooms.iter().position(|r| r.name == p.room.name).unwrap_or(0);
    let (cost_room, cost_update) = room::costs(&p.doc, &p.item, i);
    let pic = ProposalPicture {
        label: format!("room {}", p.room.name),
        before: None,
        after: Some(room::picture(&p.doc, &p.item, i).scaled(2).encode_png()),
        note: format!("iso_room about {cost_room} T; an update moving everything about {cost_update} T"),
    };
    let mut v = super::files::write_approval_with(ws, "make_iso_room", file, Some(p.after.into_bytes()));
    for r in &mut v {
        r.summary = format!("{}: {}", r.summary, p.summary);
        if let Some(prop) = &mut r.proposal {
            prop.pictures = vec![pic.clone()];
        }
    }
    v
}

fn make_iso_room(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let p = plan(ws, a)?;
    ws.write(&p.file, p.after.as_bytes())?;
    let _ = ws.write_internal(zx_assets::proposal::LAST_CHANGE, format!("{}\n{}\n", p.file, p.summary).as_bytes());
    let i = p.item.rooms.iter().position(|r| r.name == p.room.name).unwrap_or(0);
    let (cost_room, cost_update) = room::costs(&p.doc, &p.item, i);
    let warns: Vec<String> = room::checks(&p.doc, &p.item).into_iter().filter(|c| !c.error).map(|c| c.text).collect();
    Ok(ToolOutput::text(format!(
        "Changed {}: {}\n{} rooms in the item; this one: {} blocks, {} objects; iso_room about {cost_room} T, an update about {cost_update} T.{}\n",
        p.file,
        p.summary,
        p.item.rooms.len(),
        room::blocks(&p.item, i).len(),
        p.room.objs.len(),
        if warns.is_empty() { String::new() } else { format!("\nNotes: {}", warns.join("; ")) }
    )))
}
