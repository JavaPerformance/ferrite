//! Finite orthogonal TMJ rooms backed by a single TSJ/PNG. Convert 8×8
//! characters or 16×16 metatiles into native Kit glyphs and room links.
use super::{Imported, Names, read_image, read_json, related};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use zx_assets::map::{self, EntClass, EntType, Entity, Exit, MapItem, Meta, Room};
use zx_assets::model::{Document, Item, Tile, TilesItem};
use zx_gfx::{Image, PixelRules, Sprite};

#[derive(Deserialize, Default)]
struct Prop {
    name: String,
    value: Value,
}
fn properties<'a>(props: &'a [Prop], allowed: &[&str], where_: &str) -> Result<HashMap<&'a str, &'a Value>, String> {
    let mut out = HashMap::new();
    for p in props {
        if !allowed.contains(&p.name.as_str()) {
            return Err(format!("{where_}: unsupported property '{}'", p.name));
        }
        if out.insert(p.name.as_str(), &p.value).is_some() {
            return Err(format!("{where_}: repeated property '{}'", p.name));
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct Tmj {
    orientation: String,
    #[serde(default)]
    infinite: bool,
    width: usize,
    height: usize,
    tilewidth: usize,
    tileheight: usize,
    tilesets: Vec<Link>,
    layers: Vec<Layer>,
    #[serde(default)]
    properties: Vec<Prop>,
}
#[derive(Deserialize)]
struct Link {
    firstgid: u32,
    source: String,
}
#[derive(Deserialize)]
struct Layer {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    #[serde(default)]
    width: usize,
    #[serde(default)]
    height: usize,
    #[serde(default)]
    data: Vec<u32>,
    #[serde(default)]
    objects: Vec<Object>,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default)]
    offsetx: f64,
    #[serde(default)]
    offsety: f64,
    visible: Option<bool>,
    opacity: Option<f64>,
    tintcolor: Option<String>,
    #[serde(default)]
    properties: Vec<Prop>,
}

#[derive(Deserialize)]
struct Object {
    name: String,
    #[serde(default)]
    class: String,
    #[serde(default, rename = "type")]
    legacy: String,
    #[serde(default)]
    point: bool,
    x: f64,
    y: f64,
    #[serde(default)]
    rotation: f64,
    #[serde(default)]
    properties: Vec<Prop>,
    template: Option<String>,
    visible: Option<bool>,
}
#[derive(Deserialize)]
struct Tsj {
    image: String,
    tilewidth: usize,
    tileheight: usize,
    columns: usize,
    tilecount: u32,
    #[serde(default)]
    spacing: usize,
    #[serde(default)]
    margin: usize,
    #[serde(default)]
    tiles: Vec<TileSpec>,
    #[serde(default)]
    properties: Vec<Prop>,
    tileoffset: Option<Offset>,
    transparentcolor: Option<String>,
}
#[derive(Deserialize)]
struct Offset {
    x: i32,
    y: i32,
}
#[derive(Deserialize)]
struct TileSpec {
    id: u32,
    #[serde(default)]
    properties: Vec<Prop>,
    animation: Option<Value>,
    objectgroup: Option<Value>,
    image: Option<String>,
    #[serde(default)]
    class: String,
    #[serde(default, rename = "type")]
    legacy: String,
}

pub(super) fn read(file: &Path, bytes: &[u8], doc: &Document, base: &str) -> Result<Imported, String> {
    let tmj: Tmj = serde_json::from_slice(bytes).map_err(|e| format!("Tiled map: {e}"))?;
    if tmj.tilesets.len() != 1 {
        return Err("Choose a map with one external JSON tileset (.tsj)".into());
    }
    let path = related(file, &tmj.tilesets[0].source)?;
    let tsj: Tsj = read_json(&path)?;
    let image = read_image(&related(&path, &tsj.image)?)?;
    build(tmj, tsj, &image, doc, base)
}

fn tile_flags(t: &Tsj) -> Result<HashMap<u32, u8>, String> {
    let mut out = HashMap::new();
    let flags: Vec<_> = map::FLAGS.iter().map(|f| f.0).filter(|n| *n != "anim").collect();
    for tile in &t.tiles {
        if tile.id >= t.tilecount
            || tile.animation.is_some()
            || tile.objectgroup.is_some()
            || tile.image.is_some()
            || !tile.class.is_empty()
            || !tile.legacy.is_empty()
        {
            return Err(format!("Tile {}: expected a static atlas tile with boolean Kit flag properties", tile.id));
        }
        let mut bits = 0;
        for (key, v) in properties(&tile.properties, &flags, &format!("Tile {}", tile.id))? {
            let set = v.as_bool().ok_or(format!("Tile {}: {key} needs a boolean", tile.id))?;
            if set {
                bits |= map::FLAGS.iter().find(|f| f.0 == key).unwrap().1;
            }
        }
        out.insert(tile.id, bits);
    }
    Ok(out)
}

struct Palette<'a> {
    first: u32,
    tsj: &'a Tsj,
    png: &'a Image,
    flags: HashMap<u32, u8>,
    tiles: TilesItem,
    // The GID is part of this key so different Tiled IDs retain their own
    // flag-editable glyphs even when the artwork happens to be identical.
    lookup: HashMap<(u32, usize, usize), (u16, u8)>,
    glyphs: HashMap<(u32, [u8; 8], u8), u16>,
}

impl Palette<'_> {
    fn quadrant(&mut self, gid: u32, qx: usize, qy: usize) -> Result<(u16, u8), String> {
        if gid == 0 {
            return Ok((0, 7));
        }
        if let Some(&pair) = self.lookup.get(&(gid, qx, qy)) {
            return Ok(pair);
        }
        let id = (gid & 0x0fff_ffff)
            .checked_sub(self.first)
            .filter(|n| *n < self.tsj.tilecount)
            .ok_or(format!("Tile GID {gid} is outside this tileset"))?;
        if gid & 0x3000_0000 != 0 {
            return Err(format!("Tile GID {gid} has an unsupported diagonal or hex rotation flag"));
        }
        let (h, v) = (gid & 0x8000_0000 != 0, gid & 0x4000_0000 != 0);
        let mut flags = *self.flags.get(&id).unwrap_or(&0);
        if v && flags & (map::PLATFORM | map::SLOPE_L | map::SLOPE_R) != 0 {
            return Err(format!("Tile {id}: vertically flipped one-way collision has no Kit equivalent"));
        }
        if h {
            let slopes = flags & (map::SLOPE_L | map::SLOPE_R);
            flags = (flags & !(map::SLOPE_L | map::SLOPE_R))
                | ((slopes & map::SLOPE_L) >> 1)
                | ((slopes & map::SLOPE_R) << 1);
        }
        let s = self.tsj.tilewidth;
        let stride = s.checked_add(self.tsj.spacing).ok_or("Tileset spacing is too large")?;
        let origin = |n: usize| {
            n.checked_mul(stride).and_then(|v| v.checked_add(self.tsj.margin)).ok_or("Tileset rectangle is too large")
        };
        let (ox, oy) = (origin(id as usize % self.tsj.columns)?, origin(id as usize / self.tsj.columns)?);
        if self.png.width.saturating_sub(ox) < s || self.png.height.saturating_sub(oy) < s {
            return Err(format!("Tile {id} falls outside the tileset PNG"));
        }
        let mut pic = Image::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                let (u, vv) = (qx + x, qy + y);
                let mut p = self.png.get(ox + if h { s - 1 - u } else { u }, oy + if v { s - 1 - vv } else { vv });
                if p[3] < 128 {
                    p = [0, 0, 0, 255];
                }
                pic.set(x, y, p);
            }
        }
        let mut sprite = Sprite::from_image(&pic, 0, 0, 8, 8, &PixelRules::default().with_attributes());
        let attr = sprite.attrs.take().unwrap()[0];
        let key = (id, map::export::tile_lines(&sprite), flags);
        let index = if let Some(&i) = self.glyphs.get(&key) {
            i
        } else {
            if self.tiles.tiles.len() >= 128 {
                return Err("This map needs more than 128 editable 8×8 Kit glyphs".into());
            }
            let i = self.tiles.tiles.len() as u16;
            self.tiles.tiles.push(Tile { sprite, flags: map::flag_words(flags) });
            self.glyphs.insert(key, i);
            i
        };
        self.lookup.insert((gid, qx, qy), (index, attr));
        Ok((index, attr))
    }
}

fn build(m: Tmj, t: Tsj, png: &Image, doc: &Document, base: &str) -> Result<Imported, String> {
    let s = m.tilewidth;
    if m.infinite
        || m.orientation != "orthogonal"
        || ![8, 16].contains(&s)
        || m.tileheight != s
        || t.tilewidth != s
        || t.tileheight != s
        || t.columns == 0
        || t.tilecount == 0
        || m.tilesets[0].firstgid == 0
    {
        return Err("Use a finite orthogonal map with one square 8×8 or 16×16 atlas tileset".into());
    }
    if t.transparentcolor.is_some() || t.tileoffset.as_ref().is_some_and(|p| p.x != 0 || p.y != 0) {
        return Err("Tileset offsets and colour-key transparency are unsupported. Use PNG alpha.".into());
    }
    properties(&t.properties, &[], "Tileset")?;
    let mp = properties(&m.properties, &["title", "border", "tag"], "Map")?;
    let cells_per_room = 256 / s;
    if m.width == 0 || m.width > cells_per_room * 255 || m.height == 0 || m.height > 192 / s {
        return Err("A map must fit in 1–255 horizontal Spectrum rooms and be at most 192 pixels high".into());
    }
    let mut data = None;
    let mut objects = vec![];
    for l in &m.layers {
        properties(&l.properties, &[], &format!("Layer {}", l.name))?;
        if l.x != 0
            || l.y != 0
            || l.offsetx != 0.0
            || l.offsety != 0.0
            || l.visible == Some(false)
            || l.tintcolor.is_some()
            || l.opacity.is_some_and(|v| v != 1.0)
        {
            return Err(format!("Layer {} has an unsupported offset, visibility or tint", l.name));
        }
        match l.kind.as_str() {
            "tilelayer"
                if data.is_none() && (l.width, l.height, l.data.len()) == (m.width, m.height, m.width * m.height) =>
            {
                data = Some(&l.data);
            }
            "objectgroup" => objects.extend(&l.objects),
            _ => {
                return Err(format!(
                    "Layer {}: expected one complete tile layer and optional point-object layers",
                    l.name
                ));
            }
        }
    }
    let data = data.ok_or("Missing tile layer")?;
    let mut names = Names::new(doc);
    let map_name = names.take(base);
    let tile_name = names.take(&format!("{base}_tiles"));
    let mut map = MapItem::new(&map_name, &tile_name);
    let rows = (m.height * s).div_ceil(16);
    map.size = (16, rows);
    map.rooms.clear();
    let mut pal = Palette {
        first: m.tilesets[0].firstgid,
        tsj: &t,
        png,
        flags: tile_flags(&t)?,
        tiles: TilesItem {
            name: tile_name,
            w: 8,
            h: 8,
            tiles: vec![Tile { sprite: Sprite::new(8, 8), flags: vec![] }],
        },
        lookup: HashMap::new(),
        glyphs: HashMap::new(),
    };
    let room_count = m.width.div_ceil(cells_per_room);
    for i in 0..room_count {
        let mut r = Room::new(&format!("r{i}"), 16, rows, '.');
        r.at = (i as i32, 0);
        r.on48 = true;
        if let Some(v) = mp.get("title") {
            r.title = v
                .as_str()
                .filter(|v| !v.contains(['\n', '\r']))
                .ok_or("Map title must be a single line of text")?
                .to_string();
        }
        for (key, slot, max) in [("border", &mut r.border, 7), ("tag", &mut r.tag, 255)] {
            if let Some(v) = mp.get(key) {
                *slot =
                    v.as_u64().filter(|n| *n <= max).ok_or(format!("Map {key} must be an integer from 0 to {max}"))?
                        as u8;
            }
        }
        for my in 0..rows {
            for mx in 0..16 {
                let mut meta = Meta { key: '.', tiles: [0; 4], attrs: [7; 4] };
                for k in 0..4 {
                    let (px, py) = (i * 256 + mx * 16 + k % 2 * 8, my * 16 + k / 2 * 8);
                    if px / s < m.width && py / s < m.height {
                        (meta.tiles[k], meta.attrs[k]) =
                            pal.quadrant(data[py / s * m.width + px / s], px % s, py % s)?;
                    }
                }
                let key = if let Some(mt) = map.metas.iter().find(|mt| mt.tiles == meta.tiles && mt.attrs == meta.attrs)
                {
                    mt.key
                } else {
                    if map.metas.len() == map::MAX_METAS {
                        return Err("This map exceeds the Kit limit of 64 distinct 16×16 metatiles".into());
                    }
                    meta.key = map.free_key().ok_or("No metatile keys left")?;
                    let key = meta.key;
                    map.metas.push(meta);
                    key
                };
                r.cells[my * 16 + mx] = key;
            }
        }
        map.rooms.push(r);
    }
    map.start = ("r0".into(), 0, (map.top_row() * 8) as u8);
    let mut spawn = false;
    let mut exits = HashSet::new();
    for o in objects {
        let label = &o.name;
        if !o.point
            || o.rotation != 0.0
            || o.template.is_some()
            || o.visible == Some(false)
            || o.x.fract() != 0.0
            || o.y.fract() != 0.0
            || !(0.0..(m.width * s) as f64).contains(&o.x)
            || !(0.0..(m.height * s) as f64).contains(&o.y)
        {
            return Err(format!(
                "Object '{label}': expected a visible, unrotated point on a whole pixel within the map"
            ));
        }
        let class = [o.class.as_str(), o.legacy.as_str(), label].into_iter().find(|v| !v.is_empty()).unwrap_or("");
        let ri = o.x as usize / 256;
        let x = (o.x as usize % 256) as u8;
        let y = (o.y as usize + map.top_row() * 8) as u8;
        match class.to_ascii_lowercase().as_str() {
            "spawn" | "start" => {
                properties(&o.properties, &[], "Spawn")?;
                if spawn {
                    return Err("The Kit map has one player start. Choose a single spawn point.".into());
                }
                spawn = true;
                map.start = (map.rooms[ri].name.clone(), x, y);
                map.rooms[ri].ents.push(Entity { kind: "start".into(), x, y, param: 0 });
            }
            "exit" => {
                let p = properties(&o.properties, &["direction", "target"], "Exit")?;
                let dir = p
                    .get("direction")
                    .and_then(|v| v.as_str())
                    .and_then(|v| map::DIRS.iter().position(|&d| v == d))
                    .ok_or("An exit needs a direction string (left, right, up or down)")?;
                let target =
                    p.get("target").and_then(|v| v.as_str()).ok_or("An exit needs a target room name (r0, r1, …)")?;
                let dest = map.room_index(target).ok_or(format!("Exit '{label}' references unknown room {target}"))?;
                if !exits.insert((ri, dir)) {
                    return Err(format!("Room r{ri} has multiple exits in that direction"));
                }
                if map.etype("exit").is_none() {
                    map.types.push(EntType { name: "exit".into(), class: EntClass::Exit, id: 1 });
                }
                map.rooms[ri].exits[dir] = Exit::Room(target.into());
                map.rooms[ri].ents.push(Entity { kind: "exit".into(), x, y, param: dest as u8 });
            }
            _ => return Err(format!("Object '{label}': unsupported class '{class}'. Use spawn or exit.")),
        }
    }
    let issues = map.check(None);
    if !issues.is_empty() {
        return Err(issues.join(" · "));
    }
    Ok(Imported {
        summary: format!(
            "{} horizontal room(s) · {} metatiles · {} editable glyphs · {} explicit exit(s). Transparent pixels become black.",
            map.rooms.len(),
            map.metas.len(),
            pal.tiles.tiles.len(),
            exits.len()
        ),
        selection: map_name,
        items: vec![Item::Tiles(pal.tiles), map.to_item()],
    })
}
