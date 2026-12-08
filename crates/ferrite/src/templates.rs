//! Templates for new games (U3): "Make a game" on the start page and the
//! New project form. Each template is data, in `crates/ferrite/templates/`
//! (built into the program by build.rs), so adding one, such as a genre
//! pack's (K11-K17), is adding a folder:
//!
//! ```text
//! templates/<id>/template.toml   title, summary, order, kit, [assets]
//! templates/<id>/common/...      files every language gets (gfx/, tests/)
//! templates/<id>/asm/...         the game in assembly (ferrite-game.toml, main.asm)
//! templates/<id>/c/...           ... in C (main.c)
//! templates/<id>/basic/...       ... in BASIC (main.bas)
//! ```
//!
//! A language is offered when its folder exists. `pending = "..."` keeps a
//! slot for a template that is not there yet (shown, but not offered).
//! The manifest's `name`, `title` and `model` lines are set from the form,
//! a Kit game gets the Kit in `kit/` (`[kit] path = "kit"`), and the
//! generated sources in `gen/` are made from `[assets]`:
//!
//! ```toml
//! [assets]
//! glyphs = true                  # gen/glyphs.asm: the Kit's font, plus tiles
//! notes = true                   # gen/notes.asm: the music player's tables
//! sprites = "gfx/sprites.art"    # Kit 1 sprites (16x16) into gen/sprites.asm
//! anim = "gfx/shooter.anim"      # Sprites 2 frames and animations into gen/sprites.asm
//! tiles = { 128 = "00 00 00 08 00 00 00 00" }   # glyph codes of the tiles
//! xor = { gfx_shot = "10 38 10 10" }            # XOR objects into gen/xor.asm
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::project::MANIFEST;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/template_files.rs"));
}

/// The languages a game can be written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    Asm,
    C,
    Basic,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Asm, Lang::C, Lang::Basic];

    /// The template's folder for it.
    pub fn dir(self) -> &'static str {
        match self {
            Lang::Asm => "asm",
            Lang::C => "c",
            Lang::Basic => "basic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Asm => "Assembly",
            Lang::C => "C",
            Lang::Basic => "BASIC",
        }
    }
}

/// A template and a language: what the New project form makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pick {
    pub id: &'static str,
    pub lang: Lang,
}

/// What `gen/` gets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets {
    pub glyphs: bool,
    pub notes: bool,
    /// Kit 1 sprites (an `.art` file of the template).
    pub sprites: Option<String>,
    /// Sprites 2 (an `.anim` file of the template).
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
        use ferrite_games::assets::{glyph_planes_asm, note_tables_asm, sprite_frame_asm, xor8_asm};
        let mut out = Vec::new();
        let text = |p: &str| -> Result<String, String> {
            read(p).map(|d| String::from_utf8_lossy(&d).into_owned()).ok_or_else(|| format!("the template has no {p}"))
        };
        if self.glyphs || !self.tiles.is_empty() {
            let font = ferrite_games::font::font();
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
                sprites += &sprite_frame_asm(&label, &ferrite_games::assets::sprite_from_art(&refs), shifts);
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
            let mut files: Vec<(String, Vec<u8>)> = ferrite_games::rooms::world_files(&doc).map_err(|e| format!("{p}: {e}"))?.into_iter().collect();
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

/// Kit 1 sprite art: `sprite LABEL SHIFTS` (4 or 8), then 16 rows between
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

/// A template, from its `template.toml`.
#[derive(Clone, Debug)]
pub struct Template {
    pub id: &'static str,
    pub title: String,
    pub summary: String,
    /// Where it is listed (lower first).
    pub order: i64,
    /// Built on the Game Kit (a copy goes into `kit/`).
    pub kit: bool,
    pub assets: Assets,
    /// The languages it comes in.
    pub langs: Vec<Lang>,
    /// Not there yet: why (a slot kept for it).
    pub pending: Option<String>,
    /// What each language's version shows (`[notes] c = "..."`).
    pub notes: BTreeMap<Lang, String>,
}

impl Template {
    pub fn available(&self) -> bool {
        self.pending.is_none() && !self.langs.is_empty()
    }

    /// The template's file `path` (below its folder).
    fn file(&self, path: &str) -> Option<&'static [u8]> {
        let want = format!("{}/{path}", self.id);
        embedded::TEMPLATE_FILES.iter().find(|(p, _)| *p == want).map(|(_, d)| *d)
    }

    /// The files a project in `lang` gets from the template: (path in
    /// the project, contents); the language's folder wins over `common/`.
    pub fn files(&self, lang: Lang) -> Vec<(String, &'static [u8])> {
        let mut v: BTreeMap<String, &'static [u8]> = BTreeMap::new();
        for sub in ["common", lang.dir()] {
            let prefix = format!("{}/{sub}/", self.id);
            for (p, d) in embedded::TEMPLATE_FILES {
                if let Some(rel) = p.strip_prefix(&prefix) {
                    v.insert(rel.to_string(), d);
                }
            }
        }
        v.into_iter().collect()
    }
}

/// Every template, in order.
pub fn all() -> &'static [Template] {
    static ALL: OnceLock<Vec<Template>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v: Vec<Template> = embedded::TEMPLATE_FILES
            .iter()
            .filter_map(|(p, d)| p.strip_suffix("/template.toml").filter(|id| !id.contains('/')).map(|id| (id, *d)))
            .filter_map(|(id, d)| match parse(id, d) {
                Ok(t) => Some(t),
                Err(e) => {
                    log::warn!("templates/{id}/template.toml: {e}");
                    None
                }
            })
            .collect();
        v.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.cmp(b.id)));
        v
    })
}

pub fn find(id: &str) -> Option<&'static Template> {
    all().iter().find(|t| t.id == id)
}

fn parse(id: &'static str, data: &[u8]) -> Result<Template, String> {
    let v: toml::Table = toml::from_str(&String::from_utf8_lossy(data)).map_err(|e| e.message().to_string())?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let langs: Vec<Lang> = Lang::ALL
        .into_iter()
        .filter(|l| {
            let pre = format!("{id}/{}/", l.dir());
            embedded::TEMPLATE_FILES.iter().any(|(p, _)| p.starts_with(&pre))
        })
        .collect();
    let mut notes = BTreeMap::new();
    if let Some(t) = v.get("notes").and_then(|n| n.as_table()) {
        for l in Lang::ALL {
            if let Some(n) = t.get(l.dir()).and_then(|x| x.as_str()) {
                notes.insert(l, n.to_string());
            }
        }
    }
    Ok(Template {
        id,
        title: s("title").ok_or("no title")?,
        summary: s("summary").unwrap_or_default(),
        order: v.get("order").and_then(|x| x.as_integer()).unwrap_or(100),
        kit: v.get("kit").and_then(|x| x.as_bool()).unwrap_or(false),
        assets: Assets::parse(v.get("assets"))?,
        langs,
        pending: s("pending"),
        notes,
    })
}

/// The manifest's `name`, `output`, `title` and `model` lines for this
/// project, and `[kit] path = "kit"` (the Kit copied beside it).
pub fn fix_manifest(text: &str, name: &str, title: &str, model: zx_pack::Target, kit: bool) -> String {
    let output = crate::project::folder_name(name);
    let model_id = if model == zx_pack::Target::Spectrum128k { "128k" } else { "48k" };
    let key = |l: &str, k: &str| {
        let t = l.trim_start();
        t.starts_with(k) && t[k.len()..].trim_start().starts_with('=')
    };
    let mut out = Vec::new();
    let mut section = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            section = t.trim_matches(['[', ']']).to_string();
        }
        if !section.is_empty() {
            if kit && section == "kit" && key(l, "path") {
                out.push("path    = \"kit\"".to_string());
            } else {
                out.push(l.to_string());
            }
            continue;
        }
        if key(l, "name") {
            out.push(format!("name     = \"{name}\""));
            if output != name {
                out.push(format!("output   = \"{output}\""));
            }
        } else if key(l, "output") {
        } else if key(l, "title") {
            out.push(format!("title    = \"{title}\""));
        } else if key(l, "model") {
            out.push(format!("model    = \"{model_id}\""));
        } else {
            out.push(l.to_string());
        }
    }
    out.join("\n") + "\n"
}

/// Write a file, making its folder.
pub fn write(p: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(p, data).map_err(|e| format!("{}: {e}", p.display()))
}

/// The Game Kit's sources into `dir/kit/`.
pub fn copy_kit(dir: &Path) -> Result<(), String> {
    if !crate::project::kit_available() {
        return Err("this build of Ferrite has no Game Kit".into());
    }
    for (path, data) in crate::project::kit_files() {
        if !path.contains('/') {
            write(&dir.join("kit").join(path), data)?;
        }
    }
    Ok(())
}

/// Make a project from a template in `dir` (made if needed; it must not
/// hold a project); returns the manifest path.
pub fn create(dir: &Path, name: &str, pick: Pick, model: zx_pack::Target) -> Result<PathBuf, String> {
    crate::project::check_name(name)?;
    let t = find(pick.id).ok_or_else(|| format!("no template {:?}", pick.id))?;
    if let Some(p) = &t.pending {
        return Err(format!("{} is not there yet: {p}", t.title));
    }
    if !t.langs.contains(&pick.lang) {
        return Err(format!("{} has no {} version", t.title, pick.lang.label()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let manifest = dir.join(MANIFEST);
    if manifest.exists() {
        return Err(format!("{} already has a project", dir.display()));
    }
    let title = name.to_string();
    let files = t.files(pick.lang);
    if !files.iter().any(|(p, _)| p == MANIFEST) {
        return Err(format!("the {} template has no {MANIFEST} for {}", t.title, pick.lang.label()));
    }
    if t.kit {
        copy_kit(dir)?;
    }
    for (path, data) in &files {
        let data: Vec<u8> = if path == MANIFEST {
            fix_manifest(&String::from_utf8_lossy(data), name, &title, model, t.kit).into_bytes()
        } else {
            data.to_vec()
        };
        write(&dir.join(path), &data)?;
    }
    let read = |p: &str| files.iter().find(|(f, _)| f == p).map(|(_, d)| d.to_vec()).or_else(|| t.file(p).map(<[u8]>::to_vec));
    for (path, data) in t.assets.generate(&read)? {
        write(&dir.join(path), &data)?;
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-templates-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn art_and_assets_parse() {
        let rows = (0..16).map(|_| "|       ##       |").collect::<Vec<_>>().join("\n");
        let art = parse_art(&format!("# a comment\nsprite gfx_dot 4\n{rows}\n")).unwrap();
        assert_eq!(art.len(), 1);
        assert_eq!((art[0].0.as_str(), art[0].1, art[0].2.len()), ("gfx_dot", 4, 16));
        assert!(parse_art("sprite gfx_x 3\n").is_err());
        assert!(parse_art("|##|\n").is_err());
        let v: toml::Value = toml::from_str("glyphs = true\ntiles = { 128 = \"00 00 00 08 00 00 00 00\" }\nxor = { gfx_shot = \"10 38 10 10\" }\n").unwrap();
        let a = Assets::parse(Some(&v)).unwrap();
        assert!(a.glyphs && a.tiles[&128][3] == 8 && a.xor["gfx_shot"] == [0x10, 0x38, 0x10, 0x10]);
        let v: toml::Value = toml::from_str("glyph = true\n").unwrap();
        assert!(Assets::parse(Some(&v)).unwrap_err().contains("glyph"));
        let files = a.generate(&|_| None).unwrap();
        let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["gen/glyphs.asm", "gen/xor.asm"]);
    }

    /// Build `dir`'s project and run its tape on `model` as a player
    /// would (release.rs's check: it reaches its entry point and keeps
    /// running for 3 s); then something is on the screen. The machine
    /// after a further second, for more checks.
    pub fn build_and_run(dir: &Path, model: zx::Model) -> Result<Box<zx::Machine>, String> {
        let p = crate::project::Project::open(dir)?;
        let b = p.build().map_err(|f| format!("{} {:?}", f.message, f.errors.first()))?;
        let name = format!("{}.tap", p.manifest.output_name());
        let tap = b.project.output.file(&name).ok_or("no tape")?.to_vec();
        let entry = b.image.entry.ok_or("no entry point")?;
        crate::release::boot(&name, &tap, model, entry, 50 * 60, None)?;
        // Again, to look at the screen after it started.
        let mut m = Box::new(zx::Machine::new(model));
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file(&name, &tap)?;
        m.set_breakpoints(&[entry]);
        (0..50 * 60).find(|_| m.run_frame().breakpoint && m.cpu().pc == entry).ok_or("did not start")?;
        m.set_breakpoints(&[]);
        for _ in 0..50 {
            m.run_frame();
        }
        // To look at them: FERRITE_TEMPLATES_SHOTS=DIR.
        if let Ok(shots) = std::env::var("FERRITE_TEMPLATES_SHOTS") {
            let (w, h) = m.framebuffer_size();
            let (w, h, rgba) = crate::screenshot::framebuffer_rgba(m.framebuffer(), w as u32, [0, 0, w as u32, h as u32]);
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::screenshot::write_png(&Path::new(&shots).join(format!("{name}.png")), w, h, &rgba)?;
        }
        let bitmap: usize = (0x4000u16..0x5800).filter(|a| m.peek(*a) != 0).count();
        if bitmap < 20 {
            return Err(format!("the screen is (nearly) empty: {bitmap} bytes drawn"));
        }
        Ok(m)
    }

    /// U3: every template, in every language it has, builds and runs on
    /// the 48K and the 128K.
    #[test]
    fn every_template_builds_and_runs() {
        let root = temp("all");
        let mut made = 0;
        let mut failures = Vec::new();
        for t in all() {
            if !t.available() {
                continue;
            }
            for &lang in &t.langs {
                for (target, model) in
                    [(zx_pack::Target::Spectrum48k, zx::Model::Spectrum48k), (zx_pack::Target::Spectrum128k, zx::Model::Spectrum128k)]
                {
                    let dir = root.join(format!("{}-{}-{}", t.id, lang.dir(), model.id()));
                    let r = create(&dir, "My Game", Pick { id: t.id, lang }, target)
                        .and_then(|_| build_and_run(&dir, model).map(|_| ()));
                    match r {
                        Ok(()) => made += 1,
                        Err(e) => failures.push(format!("{} {} {}: {e}", t.id, lang.label(), model.name())),
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        assert!(made >= 2 * 3, "{made} built");
    }

    use zx::Key;

    /// How a template is played for its play check, the same in every
    /// language (each version plays the same): keys held (from, to:
    /// frames after the start), a key tapped every so many frames, the
    /// seconds played, and the text the screen shows then.
    struct PlayCheck {
        id: &'static str,
        keys: &'static [(u32, u32, &'static [Key])],
        tap: Option<(Key, u32)>,
        seconds: u32,
        expect: &'static [&'static str],
    }

    const PLAYS: &[PlayCheck] = &[
        PlayCheck {
            id: "empty",
            keys: &[(0, 50, &[Key::P]), (50, 100, &[Key::Q]), (100, 150, &[Key::O, Key::A])],
            tap: Some((Key::Space, 25)),
            seconds: 5,
            expect: &["MY NEW GAME"],
        },
        PlayCheck {
            id: "shooter",
            keys: &[(0, 100, &[Key::P]), (100, 250, &[Key::O]), (250, 400, &[Key::P])],
            tap: Some((Key::Space, 8)),
            seconds: 10,
            expect: &["SCORE", "SHIPS"],
        },
        PlayCheck {
            id: "platformer",
            // ENTER: the title's START GAME; then walk, jump, walk back.
            keys: &[(10, 14, &[Key::Enter]), (60, 160, &[Key::P]), (160, 260, &[Key::O]), (260, 360, &[Key::P])],
            tap: Some((Key::Space, 40)),
            seconds: 8,
            expect: &["SPARKS", "LIVES"],
        },
        PlayCheck { id: "hud", keys: &[], tap: None, seconds: 6, expect: &["GAUGES AND HUD", "SPEED", "TIME"] },
        PlayCheck { id: "basic", keys: &[(0, 60, &[Key::P]), (60, 120, &[Key::O])], tap: None, seconds: 5, expect: &["SCORE"] },
    ];

    /// What a play check measured.
    #[derive(Debug, Default)]
    struct Played {
        /// The CPU's work in a frame (T-states, average and worst): all
        /// of it but the waits for the next frame (HALT, the frame
        /// module's spin in fr_update and fr_begin's wait for the flip).
        busy: (u32, u32),
        overruns: u16,
        /// Main loop iterations (or the frame module's updates) a second.
        rate: f32,
    }

    /// The addresses of the frame module's wait loops: fr_update's spin
    /// (inc hl; ld a,(frames); cp c; jr nz) and fr_begin's (ld a,(nn);
    /// or a; jr nz).
    fn wait_loops(m: &zx::Machine, syms: &[(String, u16)]) -> Vec<u16> {
        let mut out = Vec::new();
        if let Some(a) = sym(syms, &["fr_update"]) {
            for s in a..a.saturating_add(80) {
                let b: Vec<u8> = (0..7).map(|i| m.peek(s.wrapping_add(i))).collect();
                if b[0] == 0x23 && b[1] == 0x3A && b[4] == 0xB9 && b[5] == 0x20 && b[6] == 0xF9 {
                    out.extend([s, s + 1, s + 4, s + 5]);
                    break;
                }
            }
        }
        if let Some(a) = sym(syms, &["fr_begin"]) {
            out.extend([a, a + 3, a + 4]);
        }
        out
    }

    fn sym(syms: &[(String, u16)], names: &[&str]) -> Option<u16> {
        names.iter().find_map(|n| syms.iter().find(|(s, _)| s == n).map(|(_, a)| *a))
    }

    fn word(m: &zx::Machine, a: u16) -> u16 {
        m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
    }

    /// Play `m` (at its entry point and running, as build_and_run leaves
    /// it) as `c` says; then it must still be running: never back at 0
    /// (a reset), no HALT with interrupts off, its main loop going round
    /// in the last second, and the screen showing `c.expect`.
    fn play(m: &mut zx::Machine, syms: &[(String, u16)], c: &PlayCheck) -> Result<Played, String> {
        let counter = sym(syms, &["fr_updates", "ticks", "_ticks", "_frames"]).ok_or("no loop counter (fr_updates, ticks)")?;
        let overruns = sym(syms, &["overruns"]);
        let over0 = overruns.map(|a| word(m, a)).unwrap_or(0);
        let waits = wait_loops(m, syms);
        let frames = c.seconds * 50;
        let mut busy: Vec<u32> = Vec::new();
        let mut last = word(m, counter);
        let mut at_last_second = last;
        let start = last;
        m.set_breakpoints(&[0]);
        m.set_profiling(true);
        for f in 0..frames {
            m.release_all_keys();
            for (from, to, keys) in c.keys {
                if (*from..*to).contains(&f) {
                    keys.iter().for_each(|k| m.key(*k, true));
                }
            }
            if let Some((k, every)) = c.tap
                && f % every < 2
            {
                m.key(k, true);
            }
            let s = m.run_frame();
            if s.breakpoint && m.cpu().pc == 0 {
                return Err(format!("reset (at 0) after {:.1} s", f as f32 / 50.0));
            }
            let now = word(m, counter);
            if let Some(p) = m.profile() {
                let all: u64 = p.iter().map(|&t| t as u64).sum();
                let idle: u64 = p
                    .iter()
                    .enumerate()
                    .filter(|&(a, &t)| t > 0 && (m.peek(a as u16) == 0x76 || waits.contains(&(a as u16))))
                    .map(|(_, &t)| t as u64)
                    .sum();
                busy.push((all - idle) as u32);
            }
            m.reset_profile();
            last = now;
            if f + 50 == frames {
                at_last_second = now;
            }
        }
        m.set_profiling(false);
        m.set_breakpoints(&[]);
        m.release_all_keys();
        let cpu = m.cpu();
        if cpu.halted && !cpu.iff1 {
            return Err(format!("stopped: HALT with interrupts off at {:04X}", cpu.pc));
        }
        if last == at_last_second {
            return Err("the main loop stood still in the last second".into());
        }
        let glyphs = sym(syms, &["glyphs"]).map(|a| vec![zx_unit::ocr::glyph_planes(m, a)]).unwrap_or_default();
        let text = zx_unit::ocr::screen_text_with(m, &glyphs);
        for e in c.expect {
            if !text.iter().any(|l| l.contains(e)) {
                let shown: Vec<&str> = text.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).take(6).collect();
                return Err(format!("expected {e:?} on the screen; it shows {shown:?}"));
            }
        }
        // (the first frame's profile may hold the frame before)
        let busy = &busy[1.min(busy.len())..];
        Ok(Played {
            busy: if busy.is_empty() {
                (0, 0)
            } else {
                ((busy.iter().map(|&b| b as u64).sum::<u64>() / busy.len() as u64) as u32, *busy.iter().max().unwrap())
            },
            overruns: overruns.map(|a| word(m, a).wrapping_sub(over0)).unwrap_or(0),
            rate: last.wrapping_sub(start) as f32 / c.seconds as f32,
        })
    }

    /// Build, run and play one project; a line of the size and speed table.
    fn check_one(dir: &Path, id: &str, model: zx::Model) -> Result<String, String> {
        let c = PLAYS.iter().find(|c| c.id == id).ok_or_else(|| format!("no play check for {id}"))?;
        let p = crate::project::Project::open(dir)?;
        let b = p.build().map_err(|f| format!("{} {:?}", f.message, f.errors.first()))?;
        let name = format!("{}.tap", p.manifest.output_name());
        let tape = b.project.output.file(&name).map_or(0, |t| t.len());
        let bytes: usize = b.image.chunks.iter().map(|(_, d)| d.len()).sum();
        let mut m = build_and_run(dir, model)?;
        let r = play(&mut m, &b.image.symbols, c)?;
        if let Ok(shots) = std::env::var("FERRITE_TEMPLATES_SHOTS") {
            let (w, h) = m.framebuffer_size();
            let (w, h, rgba) = crate::screenshot::framebuffer_rgba(m.framebuffer(), w as u32, [0, 0, w as u32, h as u32]);
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::screenshot::write_png(&Path::new(&shots).join(format!("{name}-played.png")), w, h, &rgba)?;
        }
        Ok(format!("| {} | {} | {tape} | {bytes} | {} / {} | {} | {:.1} |", id, model.name(), r.busy.0, r.busy.1, r.overruns, r.rate))
    }

    /// U3: every template, in every language it has, played on the 48K
    /// and the 128K (PLAYS: the keys, and what the screen shows after);
    /// prints the size and speed table (`-- --nocapture`).
    #[test]
    fn every_template_plays() {
        let root = temp("play");
        let mut failures = Vec::new();
        let mut table = vec!["| template | language | machine | tape bytes | image bytes | frame T (avg / worst) | overruns | updates/s |".to_string()];
        for t in all().iter().filter(|t| t.available()) {
            for &lang in &t.langs {
                for (target, model) in
                    [(zx_pack::Target::Spectrum48k, zx::Model::Spectrum48k), (zx_pack::Target::Spectrum128k, zx::Model::Spectrum128k)]
                {
                    let dir = root.join(format!("{}-{}-{}", t.id, lang.dir(), model.id()));
                    let r = create(&dir, "My Game", Pick { id: t.id, lang }, target).and_then(|_| check_one(&dir, t.id, model));
                    match r {
                        Ok(line) => table.push(line.replacen(&format!("| {} |", t.id), &format!("| {} | {} |", t.id, lang.label()), 1)),
                        Err(e) => failures.push(format!("{} {} {}: {e}", t.id, lang.label(), model.name())),
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        println!("{}", table.join("\n"));
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Working on a template: build, run and play the project in
    /// `FERRITE_TEMPLATE_DIR` as template `FERRITE_TEMPLATE_ID` on both
    /// machines (`cargo test --bins play_dir -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn play_dir() {
        let (Ok(dir), Ok(id)) = (std::env::var("FERRITE_TEMPLATE_DIR"), std::env::var("FERRITE_TEMPLATE_ID")) else { return };
        for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
            match check_one(Path::new(&dir), &id, model) {
                Ok(line) => println!("{line}"),
                Err(e) => println!("{} FAILED: {e}", model.name()),
            }
        }
    }

    /// The templates in `FERRITE_TEMPLATES_OUT` (for working on them with
    /// `ferrite --release DIR`): `cargo test dump_templates -- --ignored`.
    #[test]
    #[ignore]
    fn dump_templates() {
        let Ok(out) = std::env::var("FERRITE_TEMPLATES_OUT") else { return };
        for t in all().iter().filter(|t| t.available()) {
            for &lang in &t.langs {
                let dir = Path::new(&out).join(format!("{}-{}", t.id, lang.dir()));
                let _ = std::fs::remove_dir_all(&dir);
                create(&dir, "My Game", Pick { id: t.id, lang }, zx_pack::Target::Spectrum48k).unwrap();
            }
        }
    }

    #[test]
    fn manifest_lines_are_set() {
        let m = "# comment\nname = \"x\"\ntitle = \"X\"\nmodel = \"48k\"\nsource = \"main.c\"\n\n[kit]\npath = \"../kit\"\nname = \"keep\"\n";
        let out = fix_manifest(m, "My Game", "My Game", zx_pack::Target::Spectrum128k, true);
        assert!(out.contains("name     = \"My Game\"\noutput   = \"my-game\"\ntitle    = \"My Game\"\nmodel    = \"128k\""), "{out}");
        assert!(out.contains("[kit]\npath    = \"kit\"\nname = \"keep\""), "{out}");
    }
}
