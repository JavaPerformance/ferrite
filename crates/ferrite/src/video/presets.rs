//! Display presets (CRT.md 10): complete looks with generic names. A
//! preset sets the connection and the tube; the machine model is chosen
//! separately and keeps deciding the clock behaviour.
//!
//! `video.preset` records the last preset chosen. The look "is" that
//! preset while applying it again would change nothing; any edit makes it
//! "Custom (based on ...)". A config file from before presets has an empty
//! name and keeps its own look.
//!
//! Settings that belong to the user's display rather than the period look
//! (the panel's stripe order, the SDR mask policy) are left alone, and so are settings a path does not use (the PAL
//! settings under an RGB preset).

use crate::config::{Aspect, Border, CrtCfg, CrtMask, Filter, VideoCfg};

use super::settings::{CurvatureShape, Decoder, FlickerBlend, GlowMode, SignalCfg};

pub struct Preset {
    /// The config value (`video.preset`).
    pub id: &'static str,
    /// The gallery's name.
    pub name: &'static str,
    /// What it looks like.
    pub about: &'static str,
    /// When you'd want it.
    pub when: &'static str,
    apply: fn(&mut VideoCfg),
}

impl Preset {
    /// Set the preset's look (and its name) on `v`.
    pub fn apply(&self, v: &mut VideoCfg) {
        (self.apply)(v);
        v.preset = self.id.to_string();
    }

    /// Whether `v` already has this preset's look.
    pub fn matches(&self, v: &VideoCfg) -> bool {
        let mut c = v.clone();
        (self.apply)(&mut c);
        c == *v
    }
}

/// The presets' ids, in gallery order (for the command line).
pub const IDS: [&str; 9] = [
    "portable-rf",
    "family-rf",
    "composite-monitor",
    "rgb-scart-tv",
    "aperture-tv",
    "grille-monitor",
    "pro-monitor",
    "clean",
    "upscaler",
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// What the menus show as the current look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Preset(&'static Preset),
    /// Edited after choosing a preset.
    Custom(&'static Preset),
    /// Settings from before presets (or an unknown name).
    Own,
}

impl std::fmt::Debug for Preset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id)
    }
}

impl PartialEq for Preset {
    fn eq(&self, o: &Preset) -> bool {
        self.id == o.id
    }
}

impl Look {
    pub fn of(v: &VideoCfg) -> Look {
        match find(&v.preset) {
            Some(p) if p.matches(v) => Look::Preset(p),
            Some(p) => Look::Custom(p),
            None => Look::Own,
        }
    }

    pub fn label(self) -> String {
        match self {
            Look::Preset(p) => p.name.to_string(),
            Look::Custom(p) => format!("Custom (based on {})", p.name),
            Look::Own => "Your own settings".to_string(),
        }
    }
}

/// A tube preset: the CRT settings from today's defaults with `f` applied,
/// keeping the settings that belong to the user's display.
fn tube(v: &mut VideoCfg, filter: Filter, f: impl FnOnce(&mut CrtCfg)) {
    v.filter = filter;
    v.border = Border::Full;
    v.aspect = Aspect::Pal;
    v.integer_scaling = false;
    let mut c = CrtCfg {
        mask_layout: v.crt.mask_layout,
        mask_policy: v.crt.mask_policy,
        // The newer beam and glow, which the older defaults leave off.
        even_scanlines: true,
        glow_mode: GlowMode::Spread,
        ..CrtCfg::default()
    };
    f(&mut c);
    v.crt = c;
    v.motion.flicker_blend = FlickerBlend::Auto;
}

/// The signal settings from their defaults with `f` applied.
fn signal(v: &mut VideoCfg, f: impl FnOnce(&mut SignalCfg)) {
    let mut s = SignalCfg::default();
    f(&mut s);
    v.signal = s;
}

/// A composite or aerial preset.
fn composite(v: &mut VideoCfg, bleed: f32, rf: f32, f: impl FnOnce(&mut SignalCfg)) {
    v.pal.colour_bleed = bleed;
    v.pal.rf = rf;
    signal(v, |s| {
        s.subcarrier = true;
        s.decoder = Decoder::Notch;
        s.delay_line = true;
        f(s)
    });
}

pub static PRESETS: [Preset; 9] = [
    Preset {
        id: "portable-rf",
        name: "Portable TV through the aerial (1982)",
        about: "A small colour portable on the Spectrum's aerial lead: soft, a little noisy, colours bleed into \
                each other, and strongly curved glass.",
        when: "For the picture many people first saw in 1982, on the family's second TV.",
        apply: |v| {
            tube(v, Filter::Pal, |c| {
                c.scanlines = 0.40;
                c.mask = CrtMask::ShadowMask;
                c.mask_strength = 0.35;
                c.glow = 0.12;
                c.curvature = 0.8;
                c.vignette = 0.6;
                c.beam_min = 0.22;
                c.beam_max = 0.36;
                c.mask_tvl = 300.0;
                c.halation = 0.15;
                c.raster_bloom = 0.015;
                c.corner_radius = 0.06;
                c.overscan = 7.0;
                c.convergence = 0.3;
                c.misconvergence = 0.6;
                c.ambient = 0.035;
                c.persistence = 0.3;
                c.persistence_ms = 8.0;
            });
            composite(v, 1.4, 0.5, |s| {
                s.luma_mhz = 2.5;
                s.normal_level = 0.84;
                s.crt_gamma = 2.5;
                s.saturation = 1.15;
                (s.noise, s.ghost, s.ghost_px, s.hum) = (0.25, 0.12, 6.0, 0.08);
                s.jail_bars = 0.15;
                s.audio_crosstalk = 0.3;
            });
        },
    },
    Preset {
        id: "family-rf",
        name: "Family TV through the aerial",
        about: "A living-room TV on the aerial lead, as most people saw it: slightly soft, colours bleed, \
                faint interference.",
        when: "For the everyday 1980s look, with the colour clash softened the way a TV softened it.",
        apply: |v| {
            tube(v, Filter::Pal, |c| {
                c.scanlines = 0.60;
                c.mask = CrtMask::SlotMask;
                c.mask_strength = 0.30;
                c.glow = 0.10;
                c.curvature = 0.5;
                c.vignette = 0.35;
                c.beam_min = 0.18;
                c.beam_max = 0.32;
                c.mask_tvl = 350.0;
                c.halation = 0.12;
                c.corner_radius = 0.04;
                c.overscan = 6.0;
                c.convergence = 0.2;
                c.misconvergence = 0.4;
                c.ambient = 0.03;
                c.persistence = 0.25;
                c.persistence_ms = 8.0;
            });
            composite(v, 1.1, 0.25, |s| {
                s.luma_mhz = 3.0;
                s.normal_level = 0.84;
                s.crt_gamma = 2.5;
                s.saturation = 1.05;
                s.sharpness = 0.1;
                (s.noise, s.ghost, s.ghost_px, s.hum) = (0.12, 0.06, 5.0, 0.0);
                s.jail_bars = 0.10;
                s.audio_crosstalk = 0.2;
            });
        },
    },
    Preset {
        id: "composite-monitor",
        name: "Composite colour monitor",
        about: "A home-computer monitor on a modified composite output: sharp and free of interference, but \
                fine coloured detail still blends.",
        when: "For a clean period picture that keeps the composite colour blending artists relied on.",
        apply: |v| {
            tube(v, Filter::Pal, |c| {
                c.scanlines = 0.70;
                c.mask = CrtMask::SlotMask;
                c.mask_strength = 0.30;
                c.glow = 0.08;
                c.curvature = 0.35;
                c.vignette = 0.2;
                c.beam_min = 0.15;
                c.beam_max = 0.28;
                c.mask_tvl = 400.0;
                c.halation = 0.08;
                c.corner_radius = 0.03;
                c.overscan = 3.0;
                c.convergence = 0.1;
                c.misconvergence = 0.2;
                c.ambient = 0.025;
                c.persistence = 0.2;
                c.persistence_ms = 8.0;
            });
            composite(v, 1.0, 0.0, |s| {
                s.luma_mhz = 4.0;
                s.normal_level = 0.84;
                s.crt_gamma = 2.4;
                s.sharpness = 0.2;
                s.jail_bars = 0.10;
                s.audio_crosstalk = 0.2;
            });
        },
    },
    Preset {
        id: "rgb-scart-tv",
        name: "TV through RGB SCART (128K, +2)",
        about: "The cleanest picture a home TV gave: RGB straight into the set, crisp colour with the TV's \
                mask, curve and overscan.",
        when: "For a 128K or +2 owner's picture on a European TV, sharp colours on a real tube.",
        apply: |v| {
            tube(v, Filter::Crt, |c| {
                c.scanlines = 0.60;
                c.mask = CrtMask::SlotMask;
                c.mask_strength = 0.30;
                c.glow = 0.10;
                c.curvature = 0.5;
                c.vignette = 0.3;
                c.beam_min = 0.18;
                c.beam_max = 0.32;
                c.mask_tvl = 350.0;
                c.halation = 0.12;
                c.corner_radius = 0.04;
                c.overscan = 6.0;
                c.convergence = 0.2;
                c.misconvergence = 0.4;
                c.ambient = 0.035;
                c.persistence = 0.25;
                c.persistence_ms = 8.0;
            });
            signal(v, |s| {
                s.luma_mhz = 5.0;
                s.normal_level = 0.80;
                s.jail_bars = 0.10;
            });
        },
    },
    Preset {
        id: "aperture-tv",
        name: "Aperture-grille TV (Trinitron style)",
        about: "A flat-faced 1990s home TV with vertical phosphor stripes and the two faint support wires \
                across the picture.",
        when: "For a bright, punchy late-tube picture: dark glass, vivid colour, curved only left to right.",
        apply: |v| {
            tube(v, Filter::Crt, |c| {
                c.scanlines = 0.65;
                c.mask = CrtMask::ApertureGrille;
                c.mask_strength = 0.35;
                c.glow = 0.10;
                c.curvature = 0.4;
                c.curvature_shape = CurvatureShape::Cylindrical;
                c.vignette = 0.2;
                c.beam_min = 0.16;
                c.beam_max = 0.30;
                c.mask_tvl = 400.0;
                c.halation = 0.10;
                c.corner_radius = 0.03;
                c.overscan = 5.0;
                c.convergence = 0.15;
                c.misconvergence = 0.3;
                c.damper_wires = 2;
                // The tinted glass of these tubes: less room light.
                c.ambient = 0.012;
                c.persistence = 0.2;
                c.persistence_ms = 7.0;
            });
            signal(v, |s| {
                s.luma_mhz = 5.5;
                s.normal_level = 0.80;
                s.brightness = 0.01;
                s.contrast = 1.08;
                s.saturation = 1.05;
                s.jail_bars = 0.10;
            });
        },
    },
    Preset {
        id: "grille-monitor",
        name: "Aperture-grille RGB monitor",
        about: "A quality RGB monitor: fine vertical stripes, a tube curved only left to right with one faint \
                support wire, very sharp.",
        when: "For the sharpest period picture at 1440p or 4K.",
        apply: |v| {
            tube(v, Filter::Crt, |c| {
                c.scanlines = 0.85;
                c.mask = CrtMask::ApertureGrille;
                c.mask_strength = 0.40;
                c.glow = 0.06;
                c.curvature = 0.3;
                c.curvature_shape = CurvatureShape::Cylindrical;
                c.vignette = 0.1;
                c.beam_min = 0.14;
                c.beam_max = 0.27;
                c.mask_tvl = 600.0;
                c.halation = 0.06;
                c.corner_radius = 0.02;
                c.overscan = 2.0;
                c.convergence = 0.05;
                c.misconvergence = 0.15;
                c.damper_wires = 1;
                c.ambient = 0.012;
                c.persistence = 0.15;
                c.persistence_ms = 6.0;
            });
            signal(v, |s| {
                s.luma_mhz = 8.0;
                s.normal_level = 0.84;
            });
        },
    },
    Preset {
        id: "pro-monitor",
        name: "Professional video monitor",
        about: "A broadcast studio monitor: thin, strong scanlines from a tight beam, nearly flat glass, the \
                whole picture visible.",
        when: "For crisp scanlines on a 4K or HDR display.",
        apply: |v| {
            tube(v, Filter::Crt, |c| {
                c.scanlines = 1.0;
                c.mask = CrtMask::ApertureGrille;
                c.mask_strength = 0.45;
                c.glow = 0.03;
                c.curvature = 0.15;
                c.curvature_shape = CurvatureShape::Cylindrical;
                c.vignette = 0.0;
                c.beam_min = 0.11;
                c.beam_max = 0.24;
                c.mask_tvl = 800.0;
                c.halation = 0.03;
                c.corner_radius = 0.01;
                c.overscan = 0.0;
                c.convergence = 0.0;
                c.misconvergence = 0.05;
                c.ambient = 0.0;
                c.persistence = 0.1;
                c.persistence_ms = 5.0;
            });
            signal(v, |s| {
                s.luma_mhz = 10.0;
                s.normal_level = 0.84;
            });
        },
    },
    Preset {
        id: "clean",
        name: "Clean modern",
        about: "No tube: crisp pixels, smoothly scaled, and the full border.",
        when: "For playing on any display, and for seeing every pixel exactly. Ferrite's starting look.",
        apply: |v| {
            v.filter = Filter::Smooth;
            v.border = Border::Full;
            v.aspect = Aspect::Pal;
            v.crt.overscan = 0.0;
            v.crt.persistence = 0.0;
            v.motion.flicker_blend = FlickerBlend::Auto;
        },
    },
    Preset {
        id: "upscaler",
        name: "Upscaler scanlines",
        about: "The look of modern HDMI upscalers and re-creations: whole-number scaling with flat dark lines \
                between rows, no mask or curve.",
        when: "For the picture a Spectrum Next or an upscaler gives on a flat screen.",
        apply: |v| {
            tube(v, Filter::Crt, |c| {
                c.scanlines = 0.50;
                c.mask = CrtMask::None;
                c.mask_strength = 0.0;
                c.glow = 0.0;
                c.beam_min = 0.5;
                c.beam_max = 0.5;
                c.corner_radius = 0.0;
            });
            v.border = Border::Normal;
            v.integer_scaling = true;
            signal(v, |s| {
                s.luma_mhz = 10.0;
                s.normal_level = 0.84;
            });
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn ids_are_unique_and_the_new_user_preset_is_the_default_look() {
        for (i, p) in PRESETS.iter().enumerate() {
            assert_eq!(IDS[i], p.id);
            assert!(PRESETS[..i].iter().all(|q| q.id != p.id), "{}", p.id);
            assert_eq!(find(p.id), Some(p));
        }
        let v = Config::default().video;
        assert_eq!(v.preset, crate::video::settings::NEW_USER_PRESET);
        assert_eq!(Look::of(&v), Look::Preset(find("clean").unwrap()), "a new user's look is Clean modern");
    }

    #[test]
    fn choosing_then_editing_shows_custom() {
        let mut v = Config::default().video;
        for p in &PRESETS {
            p.apply(&mut v);
            assert_eq!(Look::of(&v), Look::Preset(p), "{}", p.id);
            assert_eq!(v.preset, p.id);
        }
        let p = find("aperture-tv").unwrap();
        p.apply(&mut v);
        v.crt.glow += 0.05;
        assert_eq!(Look::of(&v), Look::Custom(p));
        assert_eq!(Look::of(&v).label(), "Custom (based on Aperture-grille TV (Trinitron style))");
        // The user's panel layout is not part of a look.
        p.apply(&mut v);
        v.crt.mask_layout = super::super::settings::MaskLayout::Bgr;
        assert_eq!(Look::of(&v), Look::Preset(p));
        p.apply(&mut v);
        assert_eq!(v.crt.mask_layout, super::super::settings::MaskLayout::Bgr, "kept by the preset");
        v.preset = String::new();
        assert_eq!(Look::of(&v), Look::Own);
        v.preset = "no-such-tv".into();
        assert_eq!(Look::of(&v), Look::Own);
    }

    #[test]
    fn the_trinitron_style_tv_has_its_traits() {
        let mut v = Config::default().video;
        let tv = find("aperture-tv").unwrap();
        tv.apply(&mut v);
        let c = v.crt.clone();
        assert_eq!(v.filter, Filter::Crt, "RGB SCART");
        assert_eq!(c.mask, CrtMask::ApertureGrille);
        assert!((350.0..=450.0).contains(&c.mask_tvl), "coarser than the monitor");
        assert_eq!(c.curvature_shape, CurvatureShape::Cylindrical);
        assert!(c.curvature > 0.0);
        assert_eq!(c.damper_wires, 2);
        find("grille-monitor").unwrap().apply(&mut v);
        assert_eq!(v.crt.damper_wires, 1);
        assert!(v.crt.mask_tvl > c.mask_tvl);
        find("family-rf").unwrap().apply(&mut v);
        let family = v.clone();
        tv.apply(&mut v);
        assert!(v.signal.brightness > family.signal.brightness);
        assert!(v.signal.contrast > family.signal.contrast);
        assert!(v.crt.ambient < family.crt.ambient, "darker glass");
    }

    /// A `[video]` section as Ferrite wrote it before presets.
    const OLD_FILE: &str = r#"
[video]
filter = "crt"
integer_scaling = false
aspect = "pal"
border = "full"
fullscreen = false
present_mode = "fifo"
sync_to_display = "auto"
gpu = ""
window_scale = 2
show_stats = false
budget_overlay = false

[video.crt]
scanlines = 0.75
mask = "slot-mask"
mask_strength = 0.3
glow = 0.1
curvature = true
vignette = true

[video.pal]
colour_bleed = 1.0
rf = 0.0
"#;

    #[test]
    fn old_config_files_keep_their_look() {
        let cfg: Config = toml::from_str(OLD_FILE).unwrap();
        let v = &cfg.video;
        assert_eq!(v.filter, Filter::Crt);
        assert_eq!(v.crt.curvature, 1.0, "curvature = true was 1");
        assert_eq!(v.crt.vignette, 0.6, "vignette = true was 0.6");
        assert_eq!(v.crt.mask, CrtMask::SlotMask);
        assert_eq!(v.motion.flicker_blend, FlickerBlend::Off, "no blending in an old file");
        assert_eq!(v.signal, SignalCfg::default());
        assert_eq!(v.preset, "");
        assert_eq!(Look::of(v), Look::Own);
        // Every newer tube setting keeps the older picture.
        let older = CrtCfg {
            scanlines: 0.75,
            mask: CrtMask::SlotMask,
            mask_strength: 0.3,
            glow: 0.1,
            curvature: 1.0,
            vignette: 0.6,
            ..CrtCfg::default()
        };
        assert_eq!(v.crt, older);
        let off: Config = toml::from_str(&OLD_FILE.replace("= true", "= false")).unwrap();
        assert_eq!((off.video.crt.curvature, off.video.crt.vignette), (0.0, 0.0));
        // A partial file, and none at all.
        let partial: Config = toml::from_str("[video.crt]\ncurvature = true\n").unwrap();
        assert_eq!(partial.video.crt.curvature, 1.0);
        assert_eq!(partial.video.motion.flicker_blend, FlickerBlend::Off);
        assert_eq!(partial.video.preset, "");
        assert_eq!(Config::default().video.motion.flicker_blend, FlickerBlend::Auto, "new users");
    }

    #[test]
    fn configs_round_trip() {
        let mut configs = vec![Config::default(), toml::from_str(OLD_FILE).unwrap()];
        for p in &PRESETS {
            let mut cfg = Config::default();
            p.apply(&mut cfg.video);
            configs.push(cfg);
        }
        let mut custom = configs[2].clone();
        custom.video.crt.curvature = 0.42;
        custom.video.crt.vignette = 0.17;
        custom.video.motion.flicker_blend = FlickerBlend::Always;
        configs.push(custom);
        for cfg in configs {
            let text = toml::to_string_pretty(&cfg).unwrap();
            let back: Config = toml::from_str(&text).unwrap();
            assert_eq!(back.video, cfg.video, "{text}");
            assert_eq!(Look::of(&back.video), Look::of(&cfg.video));
        }
    }
}
