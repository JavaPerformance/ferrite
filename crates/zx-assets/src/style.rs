//! The per-project style sheet: sizes, outline style, light direction,
//! palette and budgets that editors and AIs read so assets match.
//!
//! A text file, `gfx/style.txt` (or `style.txt`) in the project:
//!
//! ```text
//! # Style sheet: read by the graphics editors and the AI designer.
//! format 1
//! target 48k
//! sprite 16x16                 the usual sprite size
//! tile 8x8
//! outline mask                 mask (a paper border from the mask), ink, none
//! light top-left               where the light comes from (shading)
//! paper 0                      the background colour
//! ink 7                        the default ink
//! palette 2 5 6 7              the inks the game uses
//! sprites animated             animated (the default) or fixed (16×16)
//! budget bytes 8192            graphics memory for the project
//! budget draw 25%              the most of a frame one asset may take
//! bank 3
//! note Chunky, readable silhouettes; no single-pixel details.
//! ```
//!
//! Unknown lines are kept as written.

use std::fmt::Write as _;

use crate::target::Target;

/// Where a project's style sheet is looked for, in order.
pub const PATHS: [&str; 2] = ["gfx/style.txt", "style.txt"];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StyleSheet {
    pub target: Option<Target>,
    pub sprite: Option<(usize, usize)>,
    pub tile: Option<(usize, usize)>,
    pub outline: Option<String>,
    pub light: Option<String>,
    pub paper: Option<u8>,
    pub ink: Option<u8>,
    pub palette: Vec<u8>,
    /// Sprite format: "animated" (default) or "fixed".
    pub sprites: Option<String>,
    pub budget_bytes: Option<usize>,
    /// Percent of a frame.
    pub budget_draw: Option<f32>,
    pub bank: Option<u8>,
    pub notes: Vec<String>,
    /// Lines this version does not know, kept.
    pub other: Vec<String>,
}

fn size(w: Option<&str>) -> Option<(usize, usize)> {
    let (a, b) = w?.split_once(['x', '×'])?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn sprite_format(name: &str) -> &str {
    match name {
        "kit1" => "fixed",
        "kit2" => "animated",
        other => other,
    }
}

impl StyleSheet {
    pub fn parse(text: &str) -> Result<StyleSheet, String> {
        let mut s = StyleSheet::default();
        for (n, raw) in text.lines().enumerate() {
            let line = n + 1;
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let mut w = t.split_whitespace();
            let key = w.next().unwrap_or("");
            let bad = |what: &str| format!("style sheet line {line}: {what}");
            match key {
                "format" => {
                    let v: u32 = w.next().and_then(|v| v.parse().ok()).ok_or_else(|| bad("format: a number"))?;
                    if v != 1 {
                        return Err(bad(&format!("format {v}: this studio reads format 1")));
                    }
                }
                "target" => {
                    let v = w.next().unwrap_or("");
                    s.target = Some(Target::from_word(v).ok_or_else(|| bad(&format!("target '{v}': {}", Target::words())))?);
                }
                "sprite" => s.sprite = Some(size(w.next()).ok_or_else(|| bad("sprite: WxH"))?),
                "tile" => s.tile = Some(size(w.next()).ok_or_else(|| bad("tile: WxH"))?),
                "outline" => s.outline = Some(w.collect::<Vec<_>>().join(" ")),
                "light" => s.light = Some(w.collect::<Vec<_>>().join(" ")),
                "paper" => s.paper = Some(w.next().and_then(|v| v.parse().ok()).filter(|v| *v < 8).ok_or_else(|| bad("paper: 0-7"))?),
                "ink" => s.ink = Some(w.next().and_then(|v| v.parse().ok()).filter(|v| *v < 16).ok_or_else(|| bad("ink: 0-15"))?),
                "palette" => {
                    s.palette = w.map(|v| v.parse::<u8>().ok().filter(|v| *v < 16)).collect::<Option<Vec<_>>>().ok_or_else(|| bad("palette: colours 0-15"))?;
                }
                "sprites" => s.sprites = w.next().map(sprite_format).map(str::to_owned),
                "budget" => match w.next() {
                    Some("bytes") => s.budget_bytes = Some(w.next().and_then(|v| v.parse().ok()).ok_or_else(|| bad("budget bytes: a number"))?),
                    Some("draw") => {
                        let v = w.next().unwrap_or("").trim_end_matches('%');
                        s.budget_draw = Some(v.parse().map_err(|_| bad("budget draw: a percentage"))?);
                    }
                    _ => return Err(bad("budget: bytes N or draw N%")),
                },
                "bank" => s.bank = Some(w.next().and_then(|v| v.parse().ok()).filter(|v| *v < 8).ok_or_else(|| bad("bank: 0-7"))?),
                "note" => s.notes.push(t[4..].trim().to_string()),
                _ => s.other.push(t.to_string()),
            }
        }
        Ok(s)
    }

    pub fn to_text(&self) -> String {
        let mut o = String::from("# Style sheet: read by the graphics editors and the AI designer.\nformat 1\n");
        if let Some(t) = self.target {
            let _ = writeln!(o, "target {}", t.word());
        }
        if let Some((w, h)) = self.sprite {
            let _ = writeln!(o, "sprite {w}x{h}");
        }
        if let Some((w, h)) = self.tile {
            let _ = writeln!(o, "tile {w}x{h}");
        }
        if let Some(v) = &self.outline {
            let _ = writeln!(o, "outline {v}");
        }
        if let Some(v) = &self.light {
            let _ = writeln!(o, "light {v}");
        }
        if let Some(v) = self.paper {
            let _ = writeln!(o, "paper {v}");
        }
        if let Some(v) = self.ink {
            let _ = writeln!(o, "ink {v}");
        }
        if !self.palette.is_empty() {
            let _ = writeln!(o, "palette {}", self.palette.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "));
        }
        if let Some(v) = &self.sprites {
            let _ = writeln!(o, "sprites {}", sprite_format(v));
        }
        if let Some(v) = self.budget_bytes {
            let _ = writeln!(o, "budget bytes {v}");
        }
        if let Some(v) = self.budget_draw {
            let _ = writeln!(o, "budget draw {v}%");
        }
        if let Some(v) = self.bank {
            let _ = writeln!(o, "bank {v}");
        }
        for n in &self.notes {
            let _ = writeln!(o, "note {n}");
        }
        for l in &self.other {
            let _ = writeln!(o, "{l}");
        }
        o
    }

    /// The default ink (white) and paper (black) when the sheet says none.
    pub fn ink_or_default(&self) -> u8 {
        self.ink.unwrap_or(7)
    }

    pub fn paper_or_default(&self) -> u8 {
        self.paper.unwrap_or(0)
    }

    /// Whether the project uses the fixed 16×16 sprite format.
    pub fn fixed_sprites(&self) -> bool {
        self.sprites.as_deref().map(sprite_format) == Some("fixed")
    }

    /// The sheet in sentences, for the AI.
    pub fn describe(&self) -> String {
        let mut v = Vec::new();
        if let Some(t) = self.target {
            v.push(format!("target {} ({})", t.word(), t.name()));
        }
        if let Some((w, h)) = self.sprite {
            v.push(format!("sprites {w}x{h}"));
        }
        if let Some((w, h)) = self.tile {
            v.push(format!("tiles {w}x{h}"));
        }
        if let Some(o) = &self.outline {
            v.push(format!("outline: {o}"));
        }
        if let Some(l) = &self.light {
            v.push(format!("light from the {l}"));
        }
        v.push(format!("paper {} ink {}", self.paper_or_default(), self.ink_or_default()));
        if !self.palette.is_empty() {
            v.push(format!("palette {:?}", self.palette));
        }
        if let Some(b) = self.budget_bytes {
            v.push(format!("graphics budget {b} bytes"));
        }
        if let Some(d) = self.budget_draw {
            v.push(format!("at most {d}% of a frame to draw one asset"));
        }
        for n in &self.notes {
            v.push(n.clone());
        }
        v.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_sprite_styles_keep_their_cost_model_when_saved() {
        for (old, canonical) in [("kit1", "fixed"), ("kit2", "animated"), ("custom", "custom")] {
            let sheet = StyleSheet::parse(&format!("sprites {old}")).unwrap();
            assert_eq!(sheet.fixed_sprites(), canonical == "fixed");
            assert!(sheet.to_text().lines().any(|line| line == format!("sprites {canonical}")));
        }
    }

    #[test]
    fn reads_back_what_it_writes() {
        let text = "# x\nformat 1\ntarget 128k\nsprite 16x16\ntile 8x8\noutline mask\nlight top-left\npaper 1\nink 15\npalette 2 5 6 7\nsprites animated\nbudget bytes 8192\nbudget draw 25%\nbank 3\nnote chunky\nfuture thing 1\n";
        let s = StyleSheet::parse(text).unwrap();
        assert_eq!(s.target, Some(Target::Zx128));
        assert_eq!(s.sprite, Some((16, 16)));
        assert_eq!(s.budget_draw, Some(25.0));
        assert_eq!(s.other, vec!["future thing 1".to_string()]);
        let again = StyleSheet::parse(&s.to_text()).unwrap();
        assert_eq!(again, s);
        assert_eq!(again.to_text(), s.to_text());
        assert!(s.describe().contains("light from the top-left"));
        for bad in ["paper 9", "format 2", "budget lots", "sprite big"] {
            assert!(StyleSheet::parse(bad).is_err(), "{bad}");
        }
    }
}
