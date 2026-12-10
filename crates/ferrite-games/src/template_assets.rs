//! Asset generation shared by Studio and Designer project templates.
use std::collections::BTreeMap;

/// What `gen/` gets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets {
    pub glyphs: bool,
    pub notes: bool,
    /// fixed 16×16 sprites (an `.art` file of the template).
    pub sprites: Option<String>,
    /// Sprites (an `.anim` file of the template).
    pub anim: Option<String>,
    pub tiles: BTreeMap<u8, [u8; 8]>,
    pub xor: BTreeMap<String, Vec<u8>>,
    /// A map document (`.zxa`, the map editor's): its export and bank
    /// images, as the studio's save writes them.
    pub map: Option<String>,
}

impl Assets {
    /// From an `[assets]` table.
    pub fn parse(v: Option<&toml::Value>) -> Result<Assets, String> {
        let mut a = Assets::default();
        let Some(t) = v else { return Ok(a) };
        let t = t.as_table().ok_or("[assets] must be a table")?;
        for (k, v) in t {
            match k.as_str() {
                "glyphs" => a.glyphs = v.as_bool().ok_or("assets.glyphs: true or false")?,
                "notes" => a.notes = v.as_bool().ok_or("assets.notes: true or false")?,
                "sprites" => a.sprites = Some(v.as_str().ok_or("assets.sprites: a file")?.to_string()),
                "anim" => a.anim = Some(v.as_str().ok_or("assets.anim: a file")?.to_string()),
                "map" => a.map = Some(v.as_str().ok_or("assets.map: a file")?.to_string()),
                "tiles" => {
                    for (code, rows) in v.as_table().ok_or("assets.tiles: a table of code = \"8 hex bytes\"")? {
                        let c: u8 = code.parse().map_err(|_| format!("assets.tiles: {code} is not a glyph code"))?;
                        let b = hex_bytes(rows.as_str().unwrap_or_default())?;
                        let g: [u8; 8] = b.try_into().map_err(|_| format!("assets.tiles.{code}: 8 bytes"))?;
                        a.tiles.insert(c, g);
                    }
                }
                "xor" => {
                    for (label, rows) in v.as_table().ok_or("assets.xor: a table of label = \"hex bytes\"")? {
                        let b = hex_bytes(rows.as_str().unwrap_or_default())?;
                        if !(1..=32).contains(&b.len()) {
                            return Err(format!("assets.xor.{label}: 1 to 32 lines"));
                        }
                        a.xor.insert(label.clone(), b);
                    }
                }
                other => return Err(format!("[assets]: unknown key {other:?}")),
            }
        }
        Ok(a)
    }

    /// The generated files (path in the project, contents); `read` gives
    /// the template's or the project's other files (the art).
    pub fn generate(&self, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Vec<(String, Vec<u8>)>, String> {
        use crate::assets::{glyph_planes_asm, note_tables_asm, sprite_frame_asm, xor8_asm};
        let mut out = Vec::new();
        let text = |p: &str| -> Result<String, String> {
            read(p).map(|d| String::from_utf8_lossy(&d).into_owned()).ok_or_else(|| format!("the template has no {p}"))
        };
        if self.glyphs || !self.tiles.is_empty() {
            let font = crate::font::font();
            let mut glyphs = [[0u8; 8]; 256];
            for (i, g) in font.glyphs.iter().enumerate() {
                glyphs[font.first as usize + i] = *g;
            }
            for (c, g) in &self.tiles {
                glyphs[*c as usize] = *g;
            }
            out.push(("gen/glyphs.asm".to_string(), glyph_planes_asm("glyphs", &glyphs).into_bytes()));
        }
        let mut sprites = String::new();
        if let Some(p) = &self.sprites {
            for (label, shifts, rows) in parse_art(&text(p)?).map_err(|e| format!("{p}: {e}"))? {
                let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
                sprites += &sprite_frame_asm(&label, &crate::assets::sprite_from_art(&refs), shifts);
            }
        }
        if let Some(p) = &self.anim {
            let doc = zx_assets::text::parse(&text(p)?).map_err(|e| format!("{p}: {e}"))?;
            sprites += &doc.to_anim_file().to_asm("gfx_").0;
        }
        if !sprites.is_empty() {
            out.push(("gen/sprites.asm".to_string(), sprites.into_bytes()));
        }
        if !self.xor.is_empty() {
            let s: String = self.xor.iter().map(|(l, b)| xor8_asm(l, b)).collect();
            out.push(("gen/xor.asm".to_string(), s.into_bytes()));
        }
        if self.notes {
            out.push(("gen/notes.asm".to_string(), note_tables_asm().into_bytes()));
        }
        if let Some(p) = &self.map {
            let doc = zx_assets::text::parse(&text(p)?).map_err(|e| format!("{p}: {e}"))?;
            let mut files: Vec<(String, Vec<u8>)> = crate::rooms::world_files(&doc).map_err(|e| format!("{p}: {e}"))?.into_iter().collect();
            files.sort();
            out.extend(files);
        }
        Ok(out)
    }
}

/// "10 38 10" (or with `$`, commas) as bytes.
fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    s.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(|w| u8::from_str_radix(w.trim_start_matches('$'), 16).map_err(|_| format!("{w:?} is not a hex byte")))
        .collect()
}

/// fixed-size sprite art: `sprite LABEL SHIFTS` (4 or 8), then 16 rows between
/// `|` bars: `#` ink, anything else paper (the mask is the outline).
pub fn parse_art(text: &str) -> Result<Vec<(String, usize, Vec<String>)>, String> {
    let mut out: Vec<(String, usize, Vec<String>)> = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') && !t.starts_with("#|") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("sprite ") {
            let mut w = rest.split_whitespace();
            let label = w.next().ok_or(format!("line {}: sprite LABEL SHIFTS", i + 1))?;
            let shifts: usize = w.next().and_then(|s| s.parse().ok()).unwrap_or(8);
            if shifts != 4 && shifts != 8 {
                return Err(format!("line {}: {shifts} shifts: 4 or 8", i + 1));
            }
            out.push((label.to_string(), shifts, Vec::new()));
        } else if let Some(row) = t.strip_prefix('|').and_then(|r| r.strip_suffix('|')) {
            let Some(s) = out.last_mut() else { return Err(format!("line {}: a row before any sprite", i + 1)) };
            if s.2.len() == 16 || row.chars().count() > 16 {
                return Err(format!("line {}: sprites are 16x16", i + 1));
            }
            s.2.push(row.to_string());
        } else {
            return Err(format!("line {}: expected `sprite LABEL SHIFTS` or a |row|", i + 1));
        }
    }
    Ok(out)
}
