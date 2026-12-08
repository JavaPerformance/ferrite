//! Colour and spacing tokens (UX.md §12.2, §12.4). Every tab and editor
//! takes its colours from here, never from literals: text on the panel
//! fill passes WCAG AA (4.5:1), status colours stay apart under
//! deuteranopia and protanopia, and they are always paired with an icon
//! or a word ([`Status::icon`], [`status_text`]).
//!
//! The Spectrum's own palette is content, not UI: never use it for UI state.
//!
//! Not every token has a user yet (the editors of later stages take theirs
//! from here too).
#![allow(dead_code)]

use egui::{Color32, RichText};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// ---- Backgrounds ----

/// Dock contents.
pub const BG_PANEL: Color32 = rgb(32, 34, 39);
/// Popups, toasts, cards.
pub const BG_WINDOW: Color32 = rgb(38, 41, 47);
/// Tab strips, rails.
pub const BG_STRIP: Color32 = rgb(25, 27, 31);
/// Text fields, code, canvases.
pub const BG_FIELD: Color32 = rgb(20, 21, 25);
/// Code blocks.
pub const BG_CODE: Color32 = rgb(26, 28, 32);
/// Faint stripes (tables).
pub const BG_FAINT: Color32 = rgb(40, 43, 49);
/// Buttons.
pub const BG_CONTROL: Color32 = rgb(48, 52, 60);
pub const BG_CONTROL_HOVER: Color32 = rgb(60, 66, 76);
/// Lines between parts.
pub const LINE: Color32 = rgb(52, 56, 64);

// ---- Text (ratios against BG_PANEL) ----

/// Body text: 7.4:1.
pub const TEXT_BODY: Color32 = rgb(170, 172, 178);
/// Secondary text only (never instructions needed to proceed): 5.6:1.
pub const TEXT_WEAK: Color32 = rgb(150, 152, 158);
/// Headings and values that matter: 15.9:1.
pub const TEXT_STRONG: Color32 = rgb(255, 255, 255);
/// Disabled controls (exempt, still legible): 3.3:1.
pub const TEXT_DISABLED: Color32 = rgb(110, 112, 118);

// ---- Accent ----

/// Selection, the primary button, the focus ring's fill.
pub const ACCENT: Color32 = rgb(46, 98, 160);
/// Links, the focus ring, accent text: 7.0:1.
pub const ACCENT_TEXT: Color32 = rgb(110, 175, 255);

// ---- Status (always with an icon or a word) ----

/// ✔ ok, passed, running: 7.6:1.
pub const OK: Color32 = rgb(64, 200, 160);
/// ⚠ warning, paused, near a limit: 10.6:1.
pub const WARN: Color32 = rgb(240, 210, 60);
/// ✖ error, failed, stopped, over a limit: 5.7:1.
pub const ERROR: Color32 = rgb(255, 110, 70);

// ---- Code (the Editor's CodeView, U7.1) ----
// Syntax colours and the editor's marks, on `BG_CODE`. Every text colour
// passes AA there (`ui::theme::tests::contrast_of_the_tokens`).

pub const SYN_TEXT: Color32 = rgb(215, 215, 215);
pub const SYN_COMMENT: Color32 = rgb(128, 150, 128);
/// Labels, C functions.
pub const SYN_LABEL: Color32 = rgb(130, 200, 255);
/// Mnemonics, C and BASIC keywords.
pub const SYN_KEYWORD: Color32 = rgb(255, 210, 120);
/// Directives, the preprocessor.
pub const SYN_DIRECTIVE: Color32 = rgb(205, 150, 255);
pub const SYN_NUMBER: Color32 = rgb(255, 160, 110);
pub const SYN_STRING: Color32 = rgb(150, 220, 130);
/// Registers, C types.
pub const SYN_REGISTER: Color32 = rgb(170, 230, 230);
/// Line numbers and the gutter's text.
pub const CODE_GUTTER: Color32 = rgb(138, 140, 146);
/// The line with the cursor.
pub const CODE_LINE: Color32 = rgb(33, 36, 42);
/// Selected text (the accent, translucent).
pub const CODE_SELECTION: Color32 = Color32::from_rgba_premultiplied(28, 59, 96, 153);
/// Find matches, and the one shown.
pub const CODE_FIND: Color32 = Color32::from_rgba_premultiplied(55, 47, 16, 70);
pub const CODE_FIND_CURRENT: Color32 = rgb(200, 150, 40);
/// The line the debugger stopped on (background, and its number).
pub const CODE_STOPPED: Color32 = Color32::from_rgba_premultiplied(50, 44, 22, 50);
pub const CODE_STOPPED_TEXT: Color32 = rgb(255, 225, 110);
/// Breakpoints (with a condition: orange).
pub const BREAKPOINT: Color32 = rgb(255, 110, 100);
pub const BREAKPOINT_COND: Color32 = rgb(255, 160, 60);
/// The caret.
pub const CODE_CARET: Color32 = rgb(230, 232, 238);
/// A folded line's "… 12 lines" (U7.2): its background (its text is
/// `CODE_GUTTER`).
pub const CODE_FOLD: Color32 = rgb(34, 37, 44);
/// The minimap (U7.2): its background and the box of the lines on screen.
pub const CODE_MINIMAP: Color32 = rgb(22, 24, 28);
pub const CODE_MINIMAP_VIEW: Color32 = Color32::from_rgba_premultiplied(22, 24, 29, 40);

/// Status levels and their icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Error,
    Info,
}

impl Status {
    pub fn color(self) -> Color32 {
        match self {
            Status::Ok => OK,
            Status::Warn => WARN,
            Status::Error => ERROR,
            Status::Info => TEXT_STRONG,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Status::Ok => "✔",
            Status::Warn => "⚠",
            Status::Error => "✖",
            Status::Info => "ℹ",
        }
    }
}

/// "✔ text" in the status colour: never colour alone.
pub fn status_text(s: Status, text: impl std::fmt::Display) -> RichText {
    RichText::new(format!("{} {text}", s.icon())).color(s.color())
}

// ---- Charts and categories (Okabe-Ito, lightened for the dark theme) ----

pub const SKY: Color32 = rgb(86, 180, 233);
pub const ORANGE: Color32 = rgb(230, 159, 0);
pub const BLUISH_GREEN: Color32 = rgb(0, 158, 115);
pub const YELLOW: Color32 = rgb(240, 228, 66);
pub const VERMILION: Color32 = rgb(213, 94, 0);
pub const PURPLE: Color32 = rgb(204, 121, 167);
pub const BLUE: Color32 = rgb(0, 114, 178);
pub const GREY: Color32 = rgb(150, 150, 150);
/// The categorical order: more than four categories also need a shape.
pub const CHART: [Color32; 8] = [SKY, ORANGE, BLUISH_GREEN, YELLOW, VERMILION, PURPLE, BLUE, GREY];

// ---- Spacing (points, the 4-pt grid) ----

pub const SPACE_XS: f32 = 2.0;
pub const SPACE_S: f32 = 4.0;
pub const SPACE_M: f32 = 8.0;
pub const SPACE_L: f32 = 12.0;
pub const SPACE_XL: f32 = 16.0;
pub const SPACE_XXL: f32 = 24.0;

/// The smallest text anywhere, painted labels included (§12.3).
pub const MIN_TEXT: f32 = 11.0;

/// WCAG 2.x contrast ratio between two colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text tokens pass AA on every background they are used on; UI parts
    /// (the focus ring) pass 3:1.
    #[test]
    fn contrast_of_the_tokens() {
        for bg in [BG_PANEL, BG_WINDOW, BG_STRIP] {
            for (name, fg) in [
                ("body", TEXT_BODY),
                ("weak", TEXT_WEAK),
                ("accent", ACCENT_TEXT),
                ("ok", OK),
                ("warn", WARN),
                ("error", ERROR),
            ] {
                let r = contrast(fg, bg);
                assert!(r >= 4.5, "{name} on {bg:?}: {r:.2}");
            }
        }
        assert!(contrast(TEXT_WEAK, BG_FIELD) >= 4.5);
        assert!(contrast(ACCENT_TEXT, BG_PANEL) >= 3.0);
        assert!(contrast(TEXT_STRONG, ACCENT) >= 4.5, "selected toggles");
        assert!(contrast(TEXT_DISABLED, BG_PANEL) >= 3.0);
        // The audit's numbers.
        assert!((contrast(TEXT_WEAK, BG_PANEL) - 5.6).abs() < 0.2);
        assert!(contrast(TEXT_BODY, BG_PANEL) >= 7.0);
        // The Editor's syntax colours and gutter on the code background.
        for (name, fg) in [
            ("text", SYN_TEXT),
            ("comment", SYN_COMMENT),
            ("label", SYN_LABEL),
            ("keyword", SYN_KEYWORD),
            ("directive", SYN_DIRECTIVE),
            ("number", SYN_NUMBER),
            ("string", SYN_STRING),
            ("register", SYN_REGISTER),
            ("gutter", CODE_GUTTER),
            ("stopped", CODE_STOPPED_TEXT),
        ] {
            for bg in [BG_CODE, CODE_LINE] {
                let r = contrast(fg, bg);
                assert!(r >= 4.5, "code {name} on {bg:?}: {r:.2}");
            }
        }
        // U7.2: a folded line's "… 12 lines".
        assert!(contrast(CODE_GUTTER, CODE_FOLD) >= 4.5, "fold text: {:.2}", contrast(CODE_GUTTER, CODE_FOLD));
    }

    /// The status colours stay apart for colour-blind users (Machado et al.
    /// 2009 at full severity, ΔE in CIELAB), as §7.2 measured: still always
    /// with an icon or a word.
    #[test]
    fn status_colours_apart_under_colour_blindness() {
        let set = [OK, WARN, ERROR];
        for (name, m) in [("deuteranopia", DEUTAN_M), ("protanopia", PROTAN_M)] {
            for i in 0..set.len() {
                for j in i + 1..set.len() {
                    let d = delta_e(simulate(set[i], &m), simulate(set[j], &m));
                    assert!(d > 20.0, "{name}: {:?} vs {:?}: ΔE {d:.1}", set[i], set[j]);
                }
            }
        }
        for s in [Status::Ok, Status::Warn, Status::Error, Status::Info] {
            assert!(!s.icon().is_empty());
        }
    }

    fn lin(v: u8) -> f32 {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }

    pub(crate) fn simulate(c: Color32, m: &[[f32; 3]; 3]) -> [f32; 3] {
        let v = [lin(c.r()), lin(c.g()), lin(c.b())];
        let mut o = [0.0; 3];
        for (i, row) in m.iter().enumerate() {
            o[i] = (row[0] * v[0] + row[1] * v[1] + row[2] * v[2]).clamp(0.0, 1.0);
        }
        o
    }

    pub(crate) fn delta_e(a: [f32; 3], b: [f32; 3]) -> f32 {
        let lab = |c: [f32; 3]| {
            let x = (0.4124 * c[0] + 0.3576 * c[1] + 0.1805 * c[2]) / 0.95047;
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let z = (0.0193 * c[0] + 0.1192 * c[1] + 0.9505 * c[2]) / 1.08883;
            let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
            [116.0 * f(y) - 16.0, 500.0 * (f(x) - f(y)), 200.0 * (f(y) - f(z))]
        };
        let (p, q) = (lab(a), lab(b));
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    }
}

#[cfg(test)]
pub(crate) const DEUTAN_M: [[f32; 3]; 3] = [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.011820, 0.042940, 0.968881],
];
#[cfg(test)]
pub(crate) const PROTAN_M: [[f32; 3]; 3] = [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
];
