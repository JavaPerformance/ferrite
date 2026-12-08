//! The bezel (CRT.md 11.10, unit D12): our own procedural TV and monitor
//! fronts around the picture, drawn by `shaders/bezel.frag` after the
//! picture: no images.
//!
//! * **Layout.** The picture's area becomes the cabinet; the screen
//!   opening inside it is smaller by the style's margins, and the picture is
//!   letterboxed into the opening ([`screen_area`]).
//! * **Shape.** Signed-distance rounded rectangles for the opening, with an
//!   inward bevel between the opening and the flat front, matte plastic
//!   with a little noise and a top light.
//! * **Reflection** on the bevel: the picture mirrored across the nearest
//!   screen edge, blurred more the further from the edge (a few taps of the
//!   picture texture in place of a mip chain), weighted by `reflection`.
//! * **Glare:** a soft highlight on the glass, upper left (`glare`).
//! * **Ambient light:** the cabinet takes a dim tint of the picture's
//!   average colour (`ambient_light`).
//!
//! Off by default (`style = "none"`), and only in play mode or full screen:
//! in the studio the screen space goes to the docks. Screenshots keep using
//! the emulator's framebuffer; the GPU read-back includes the bezel.

use serde::{Deserialize, Serialize};

use super::PxRect;

/// `[video.bezel] style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BezelStyle {
    #[default]
    None,
    /// A small colour portable: thick, rounded, dark plastic.
    Portable,
    /// A living-room TV: a wide frame, dark brown.
    Tv,
    /// A computer monitor: a thin, light beige frame.
    Monitor,
}

impl BezelStyle {
    pub const ALL: [BezelStyle; 4] = [BezelStyle::None, BezelStyle::Portable, BezelStyle::Tv, BezelStyle::Monitor];

    pub fn label(self) -> &'static str {
        match self {
            BezelStyle::None => "None",
            BezelStyle::Portable => "Portable TV",
            BezelStyle::Tv => "Family TV",
            BezelStyle::Monitor => "Monitor",
        }
    }

    /// The front's margin around the opening, as a share of the area's
    /// height; the opening's corner radius (share of the opening's height).
    pub fn margins(self) -> (f32, f32) {
        match self {
            BezelStyle::None => (0.0, 0.0),
            BezelStyle::Portable => (0.09, 0.06),
            BezelStyle::Tv => (0.075, 0.04),
            BezelStyle::Monitor => (0.04, 0.02),
        }
    }

    fn index(self) -> f32 {
        match self {
            BezelStyle::None => 0.0,
            BezelStyle::Portable => 1.0,
            BezelStyle::Tv => 2.0,
            BezelStyle::Monitor => 3.0,
        }
    }
}

/// `[video.bezel]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BezelCfg {
    pub style: BezelStyle,
    /// The bevel's gloss: how strongly it mirrors the picture (0-1).
    pub reflection: f32,
    /// The highlight on the glass (0-1).
    pub glare: f32,
    /// The cabinet's tint from the picture (0-1).
    pub ambient_light: f32,
}

impl Default for BezelCfg {
    fn default() -> Self {
        BezelCfg { style: BezelStyle::None, reflection: 0.5, glare: 0.3, ambient_light: 0.3 }
    }
}

/// The bezel in effect: its settings when a style is chosen and the
/// window is in play mode or full screen.
pub fn active(cfg: &crate::config::Config) -> Option<BezelCfg> {
    let b = &cfg.video.bezel;
    let shown = cfg.ui.layout.mode == crate::config::UiMode::Play || cfg.video.fullscreen;
    (b.style != BezelStyle::None && shown).then(|| b.clone())
}

/// The screen opening inside the cabinet `area`: the area less the
/// style's margin on every side (the picture is letterboxed into it).
pub fn screen_area(area: PxRect, style: BezelStyle) -> PxRect {
    let (m, _) = style.margins();
    let px = (area.h as f32 * m).round() as u32;
    // (No bezel in a tiny area.)
    if px == 0 || area.h < 100 || area.w <= 4 * px {
        return area;
    }
    PxRect { x: area.x + px as i32, y: area.y + px as i32, w: area.w - 2 * px, h: area.h - 2 * px }
}

/// `bezel.frag`'s `pc.crt` (the cabinet: x, y, w, h) and `pc.crt2` (style,
/// reflection, glare, ambient light).
pub fn push(area: PxRect, b: &BezelCfg) -> ([f32; 4], [f32; 4]) {
    (
        [area.x as f32, area.y as f32, area.w as f32, area.h as f32],
        [b.style.index(), b.reflection.clamp(0.0, 1.0), b.glare.clamp(0.0, 1.0), b.ambient_light.clamp(0.0, 1.0)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off by default and in the studio; on in play mode and full screen.
    #[test]
    fn only_when_chosen_in_play_or_full_screen() {
        let mut cfg = crate::config::Config::default();
        assert_eq!(cfg.video.bezel.style, BezelStyle::None);
        assert!(active(&cfg).is_none());
        cfg.video.bezel.style = BezelStyle::Tv;
        cfg.ui.layout.mode = crate::config::UiMode::Studio;
        assert!(active(&cfg).is_none(), "the studio keeps its space");
        cfg.video.fullscreen = true;
        assert!(active(&cfg).is_some());
        cfg.video.fullscreen = false;
        cfg.ui.layout.mode = crate::config::UiMode::Play;
        assert_eq!(active(&cfg).map(|b| b.style), Some(BezelStyle::Tv));
        // An old file without [video.bezel] has none.
        let old: crate::config::Config = toml::from_str("[video]\nfilter = \"crt\"\n").unwrap();
        assert_eq!(old.video.bezel, BezelCfg::default());
    }

    /// On the GPU: with a TV bezel the cabinet is drawn around the
    /// picture (its plastic at the sides, the window's black only in the
    /// cabinet's rounded corners), the picture inside the opening, and with
    /// no glare the picture's middle is the same as the shader drew it.
    #[test]
    fn gpu_draws_the_cabinet() {
        use super::super::{FrameInput, FrameMeta, Outcome, Renderer, display_settings, letterbox_in};
        let Ok(mut r) = Renderer::new_offscreen((960, 540), "", true) else {
            eprintln!("bezel gpu test: skipped, no Vulkan");
            return;
        };
        let mut cfg = super::super::golden::legacy_cfg();
        cfg.video.filter = crate::config::Filter::Sharp;
        cfg.ui.layout.mode = crate::config::UiMode::Play;
        cfg.video.bezel = BezelCfg { style: BezelStyle::Tv, reflection: 0.5, glare: 0.0, ambient_light: 0.0 };
        let px = crate::screenshot::test_pattern();
        let mut shot = |ds: &super::super::DisplaySettings| {
            let out = r
                .render(FrameInput {
                    framebuffer: &mut |sink: &mut dyn FnMut(&[u32], u32, u32)| sink(&px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32),
                    display: ds,
                    area: None,
                    egui: None,
                    readback: true,
                    meta: FrameMeta { seq: Some(0), discontinuity: true, time: Some(0.0), ..Default::default() },
                })
                .expect("render");
            match out {
                Outcome::Presented(Some(rb)) => rb,
                _ => panic!("no readback"),
            }
        };
        let ds = display_settings(&cfg, cfg.machine.model());
        assert!(ds.bezel.is_some());
        let rb = shot(&ds);
        let at = |x: u32, y: u32| {
            let i = ((y * rb.width + x) * 4) as usize;
            [rb.rgba[i], rb.rgba[i + 1], rb.rgba[i + 2]]
        };
        let pic = letterbox_in(PxRect::full(960, 540), &ds);
        assert!(pic.h < 540 - 2 * 30, "the opening leaves the margins: {pic:?}");
        let side = at(20, 270);
        assert!((20..90).contains(&side[0]) && side[0] > side[1] && side[1] > side[2], "brown plastic at the side: {side:?}");
        assert_eq!(at(0, 0), [0, 0, 0], "the cabinet's rounded corner");
        // The picture's middle: the bars as drawn without a bezel at the
        // same size (no glare).
        let mut plain = cfg.clone();
        plain.video.bezel.style = BezelStyle::None;
        let pds = display_settings(&plain, plain.machine.model());
        let rb2 = shot(&pds);
        let pic2 = letterbox_in(PxRect::full(960, 540), &pds);
        let mid = |rb: &super::super::Readback, p: PxRect| {
            let (x, y) = (p.x as u32 + p.w / 8, p.y as u32 + p.h / 4);
            let i = ((y * rb.width + x) * 4) as usize;
            [rb.rgba[i], rb.rgba[i + 1], rb.rgba[i + 2]]
        };
        assert_eq!(mid(&rb, pic), mid(&rb2, pic2), "the picture itself is unchanged");
    }

    /// The opening: the margins on every side, thick for the portable,
    /// thin for the monitor; nothing for none or a tiny area.
    #[test]
    fn screen_opening() {
        let area = PxRect { x: 0, y: 30, w: 1920, h: 1050 };
        assert_eq!(screen_area(area, BezelStyle::None), area);
        let p = screen_area(area, BezelStyle::Portable);
        let m = screen_area(area, BezelStyle::Monitor);
        assert_eq!((p.x, p.y, p.w, p.h), (95, 125, 1730, 860));
        assert!(m.w > p.w && m.h > p.h);
        assert_eq!((m.x - area.x, m.y - area.y), (42, 42), "the same margin all round");
        let tiny = PxRect { x: 0, y: 0, w: 120, h: 90 };
        assert_eq!(screen_area(tiny, BezelStyle::Portable), tiny);
        let (cab, s) = push(area, &BezelCfg { style: BezelStyle::Monitor, reflection: 2.0, ..Default::default() });
        assert_eq!(cab, [0.0, 30.0, 1920.0, 1050.0]);
        assert_eq!(s, [3.0, 1.0, 0.3, 0.3]);
    }
}
