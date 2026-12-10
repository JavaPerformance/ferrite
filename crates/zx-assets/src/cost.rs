//! The cost bar's numbers: bytes, ZX0 size, bank, and the draw cost in
//! T-states of the Kit routine that draws the asset, from the Kit's
//! `;@ cost` contracts, against the target's frame.
//!
//! The contracts are read from the Kit's sources (`games/kit`, built in;
//! a project with its own copy of the Kit can pass its sources). Where a
//! routine has no `;@ cost` line yet, the figure its comment documents is
//! used and the source says so.

use std::collections::HashMap;
use std::sync::OnceLock;

use zxc_contract::{Cost, parse_source};

use crate::export::item_bytes;
use crate::model::*;
use crate::style::StyleSheet;
use crate::target::Target;

/// The Kit's routine contracts (name to cost).
#[derive(Clone, Debug, Default)]
pub struct KitCosts {
    costs: HashMap<String, (Cost, String)>,
}

const KIT_SOURCES: [(&str, &str); 5] = [
    ("sprites.asm", include_str!("../../../games/kit/sprites.asm")),
    ("sprite_frames.asm", include_str!("../../../games/kit/sprite_frames.asm")),
    ("bg.asm", include_str!("../../../games/kit/bg.asm")),
    ("pixel.asm", include_str!("../../../games/kit/pixel.asm")),
    ("scroll.asm", include_str!("../../../games/kit/scroll.asm")),
];

impl KitCosts {
    /// From asm sources (file name, text).
    pub fn from_sources(sources: &[(&str, &str)]) -> KitCosts {
        let mut costs = HashMap::new();
        for (file, text) in sources {
            for c in parse_source(text).contracts {
                if let Some(k) = c.cost.clone() {
                    costs.insert(c.name.clone(), (k, file.to_string()));
                }
            }
        }
        KitCosts { costs }
    }

    /// The Kit this build of Ferrite carries.
    pub fn builtin() -> &'static KitCosts {
        static K: OnceLock<KitCosts> = OnceLock::new();
        K.get_or_init(|| KitCosts::from_sources(&KIT_SOURCES))
    }

    /// A routine's declared cost and the file it is in.
    pub fn get(&self, routine: &str) -> Option<(&Cost, &str)> {
        self.costs.get(routine).map(|(c, f)| (c, f.as_str()))
    }
}

/// What drawing an asset once costs.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawCost {
    pub routine: String,
    pub lo: u32,
    pub hi: u32,
    /// Where the number comes from ("contract spr_blit (sprites.asm)").
    pub source: String,
    /// "each frame it is shown", "once".
    pub per: &'static str,
}

/// Where a cost stands against the project's budgets.
#[derive(Clone, Debug, PartialEq)]
pub enum Budget {
    /// No budget set.
    None,
    Within,
    /// Over by this many bytes / this share of a frame (percent points).
    Over { bytes: usize, draw_pct: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CostReport {
    /// Raw bytes as exported.
    pub bytes: usize,
    /// The bytes (for ZX0, which the UI runs on a worker).
    pub data: Vec<u8>,
    /// "main" or "bank N".
    pub bank: String,
    pub draw: Option<DrawCost>,
    pub frame_t: u32,
    pub budget: Budget,
}

impl CostReport {
    /// The draw cost's share of a frame (its upper bound), percent.
    pub fn draw_pct(&self) -> Option<f32> {
        self.draw.as_ref().map(|d| 100.0 * d.hi as f32 / self.frame_t as f32)
    }
}

/// ZX0 size (zx-pack's compressor, as the build packs).
pub fn zx0_size(data: &[u8]) -> usize {
    zx_pack::zx0::compress(data).len()
}

fn contract(kit: &KitCosts, routine: &str, count: &dyn Fn(&str) -> u64, per: &'static str) -> Option<DrawCost> {
    let (c, file) = kit.get(routine)?;
    let (lo, hi) = c.bounds(count);
    Some(DrawCost { routine: routine.to_string(), lo: lo.round() as u32, hi: hi.round() as u32, source: format!("contract {routine} ({file}): cost {c}"), per })
}

/// The draw cost of one image as the Kit draws it.
pub fn image_draw(img: &ImageItem, style: &StyleSheet, kit: &KitCosts) -> Option<DrawCost> {
    let (w, h) = (img.width(), img.height());
    if style.fixed_sprites() && w <= 16 && h <= 16 {
        return contract(kit, "spr_blit", &|_| 1, "each frame it moves");
    }
    // Sprites: spr2_blit's cost line (K4, measured: ferrite-games
    // tests/tile_maps.rs), with a byte (w/8 + 1) x h: a shifted position.
    if let Some(d) = contract(kit, "spr2_blit", &|item| if item == "line" { h as u64 } else { ((w.div_ceil(8) + 1) * h) as u64 }, "each frame it is drawn") {
        return Some(d);
    }
    let bytes = ((w.div_ceil(8) + 1) * h) as u32;
    let t = 36 * bytes + 64 * h as u32 + 635;
    Some(DrawCost {
        routine: "spr2_blit".into(),
        lo: t,
        hi: t,
        source: "spr2_blit (sprite_frames.asm), its measured cost: 635 T + 36 T a byte + 64 T a line (16×16: 3,391 T)".into(),
        per: "each frame it is drawn",
    })
}

/// The cost of one item for a target.
pub fn item_cost(doc: &Document, it: &Item, target: Target, style: &StyleSheet, kit: &KitCosts) -> CostReport {
    let data = item_bytes(doc, it);
    let draw = match it {
        Item::Image(i) => image_draw(i, style, kit),
        Item::Anim(a) => {
            // One frame a frame: the largest it shows.
            a.spans().iter().filter_map(|(_, n, _, _)| doc.image(n)).filter_map(|i| image_draw(i, style, kit)).max_by_key(|d| d.hi)
        }
        Item::Tiles(t) => {
            let cells = (t.w.div_ceil(8) * t.h.div_ceil(8)) as u64;
            contract(kit, "bg_draw_cell", &|_| 1, "each time a tile is drawn").map(|d| DrawCost {
                lo: d.lo * cells as u32,
                hi: d.hi * cells as u32,
                source: format!("{} × {cells} cells", d.source),
                ..d
            })
        }
        Item::Font(_) => contract(kit, "bg_draw_cell", &|_| 1, "a character"),
        Item::Screen(_) => contract(kit, "gx_copy_view", &|_| 6144, "once (a copy to the screen)"),
        // A scroll map (K6): scl_draw for its layers, each update.
        Item::Stub(_) => crate::map::MapItem::from_item(it).and_then(|m| m.ok()).and_then(|m| crate::map::scroll::draw_cost(&m, kit)),
    };
    let bank = match doc.bank.or(style.bank) {
        Some(b) => format!("bank {b}"),
        None => "main".into(),
    };
    let frame_t = target.frame_t();
    let mut over = Budget::None;
    let pct = draw.as_ref().map(|d| 100.0 * d.hi as f32 / frame_t as f32);
    if style.budget_draw.is_some() || style.budget_bytes.is_some() {
        // A screen is drawn once (a loading or title screen), not every
        // frame: the per-frame draw budget is not for it.
        let per_frame = !matches!(it, Item::Screen(_));
        let draw_over = match (style.budget_draw, pct) {
            (Some(b), Some(p)) if per_frame && p > b => p - b,
            _ => 0.0,
        };
        // The bytes budget is for the whole document.
        let total: usize = doc.items.iter().map(|i| item_bytes(doc, i).len()).sum();
        let bytes_over = style.budget_bytes.map_or(0, |b| total.saturating_sub(b));
        over = if draw_over > 0.0 || bytes_over > 0 { Budget::Over { bytes: bytes_over, draw_pct: draw_over } } else { Budget::Within };
    }
    CostReport { bytes: data.len(), data, bank, draw, frame_t, budget: over }
}

/// The whole document: every item's bytes, the largest draw.
pub fn doc_bytes(doc: &Document) -> usize {
    doc.items.iter().map(|i| item_bytes(doc, i).len()).sum()
}

/// "+64 bytes, ZX0 +21, +180 T a frame" between two versions of an item
/// (a proposal's cost delta). ZX0 is computed here: call it off the UI
/// thread for big items.
pub fn delta_text(before: Option<&CostReport>, after: Option<&CostReport>) -> String {
    let b = |r: Option<&CostReport>| r.map_or(0i64, |r| r.bytes as i64);
    let z = |r: Option<&CostReport>| r.map_or(0i64, |r| zx0_size(&r.data) as i64);
    let t = |r: Option<&CostReport>| r.and_then(|r| r.draw.as_ref()).map_or(0i64, |d| d.hi as i64);
    let (db, dz, dt) = (b(after) - b(before), z(after) - z(before), t(after) - t(before));
    let sign = |v: i64| if v >= 0 { format!("+{}", fmt_thousands(v as u64)) } else { format!("-{}", fmt_thousands((-v) as u64)) };
    format!("{} bytes, ZX0 {}, {} T a frame", sign(db), sign(dz), sign(dt))
}

/// 70908 -> "70,908".
pub fn fmt_thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "175 B", "3.2 KB" (UX §12.13).
pub fn fmt_bytes(n: usize) -> String {
    if n < 1024 { format!("{n} B") } else if n < 1024 * 1024 { format!("{:.1} KB", n as f64 / 1024.0) } else { format!("{:.1} MB", n as f64 / 1048576.0) }
}

/// "41 %", "1.8 %" (one decimal under 10 %).
pub fn fmt_pct(p: f32) -> String {
    if p < 10.0 { format!("{p:.1} %") } else { format!("{p:.0} %") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_contracts_are_read() {
        let k = KitCosts::builtin();
        let (c, file) = k.get("spr_blit").expect("spr_blit has a cost");
        assert_eq!((c.min, c.max), (2666, 2688));
        assert_eq!(file, "sprites.asm");
        assert!(k.get("bg_draw_cell").is_some());
        assert!(k.get("gx_copy_view").is_some());
    }

    #[test]
    fn image_and_budget() {
        let mut doc = Document::default();
        let img = ImageItem::new("a", 16, 16);
        doc.items.push(Item::Image(img.clone()));
        let style = StyleSheet::default();
        let r = item_cost(&doc, &doc.items[0], Target::Zx48, &style, KitCosts::builtin());
        assert_eq!(r.bytes, zx_gfx::anim::frame_bytes(img.base(), 8));
        let d = r.draw.clone().unwrap();
        assert_eq!(d.routine, "spr2_blit");
        assert_eq!((d.lo, d.hi), (3372, 3488), "spr2_blit's cost line, 16x16 (measured 3,391 T)");
        assert_eq!(r.bank, "main");
        assert_eq!(r.budget, Budget::None);
        let base_kit = StyleSheet { sprites: Some("fixed".into()), ..StyleSheet::default() };
        let r1 = item_cost(&doc, &doc.items[0], Target::Pentagon, &base_kit, KitCosts::builtin());
        assert_eq!((r1.draw.as_ref().unwrap().lo, r1.draw.as_ref().unwrap().hi), (2666, 2688));
        assert_eq!(r1.frame_t, 71_680);
        let tight = StyleSheet { budget_bytes: Some(100), budget_draw: Some(1.0), ..StyleSheet::default() };
        let r2 = item_cost(&doc, &doc.items[0], Target::Zx48, &tight, KitCosts::builtin());
        assert!(matches!(r2.budget, Budget::Over { bytes, draw_pct } if bytes == r.bytes - 100 && draw_pct > 2.0));
        assert!(zx0_size(&r.data) < r.bytes);
        assert_eq!(fmt_thousands(70908), "70,908");
        assert_eq!(fmt_bytes(3277), "3.2 KB");
        assert_eq!(fmt_pct(1.84), "1.8 %");
        assert!(delta_text(Some(&r), Some(&r)).starts_with("+0 bytes"));
    }
}
