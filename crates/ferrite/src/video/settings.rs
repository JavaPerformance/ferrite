//! The display's newer settings (CRT.md 11.12): the types `config.rs`
//! uses for `[video.motion]`, `[video.signal]` and the CRT additions.
//!
//! Every default reproduces the look Ferrite had before these settings
//! existed, so a config file written by an older version shows the same
//! picture. Only presets (and the user) turn the new behaviour on.

use serde::{Deserialize, Deserializer, Serialize};

/// Blending of pictures that alternate every frame (GigaScreen, 3-colour
/// tricks, 25 Hz sprite flicker).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlickerBlend {
    /// Show every frame as it is (right on 50/100 Hz displays).
    #[default]
    Off,
    /// Blend only the pixels that alternate.
    Auto,
    /// Blend every frame with the one before.
    Always,
}

impl FlickerBlend {
    pub const ALL: [FlickerBlend; 3] = [FlickerBlend::Off, FlickerBlend::Auto, FlickerBlend::Always];
    pub fn label(self) -> &'static str {
        match self {
            FlickerBlend::Off => "Off",
            FlickerBlend::Auto => "Where pixels alternate",
            FlickerBlend::Always => "Always",
        }
    }
    pub fn index(self) -> f32 {
        match self {
            FlickerBlend::Off => 0.0,
            FlickerBlend::Auto => 1.0,
            FlickerBlend::Always => 2.0,
        }
    }
    pub fn help(self) -> &'static str {
        match self {
            FlickerBlend::Off => "Every frame as the Spectrum made it. Right on 50 and 100 Hz displays.",
            FlickerBlend::Auto => {
                "Pixels that alternate every frame (GigaScreen pictures, three-colour tricks) show their \
                 mixed colour, steady. Moving things stay sharp."
            }
            FlickerBlend::Always => {
                "Every frame mixed with the one before: also smooths sprites that flicker at 25 Hz, \
                 but moving things leave a faint trail."
            }
        }
    }
}

/// The display preset a new user (no config file) starts with: Clean
/// modern, today's default picture (CRT.md 10.3).
pub const NEW_USER_PRESET: &str = "clean";

/// `[video.motion]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCfg {
    pub flicker_blend: FlickerBlend,
    /// Black frame insertion or the rolling scan on 100/150/200 Hz
    /// displays (CRT.md 11.8, `motion.rs`); off by default.
    pub mode: super::motion::MotionMode,
    /// The rolling scan's gain (0.5-0.8): the share of the frame's light it
    /// gives.
    pub gain: f32,
    /// The flicker warning has been read and accepted (it is shown the
    /// first time a motion mode is chosen).
    pub warned: bool,
}

impl Default for MotionCfg {
    fn default() -> Self {
        MotionCfg {
            flicker_blend: FlickerBlend::Off,
            mode: super::motion::MotionMode::Off,
            gain: super::motion::GAIN_DEFAULT,
            warned: false,
        }
    }
}

impl MotionCfg {
    /// What a new user gets (CRT.md 10.3, the "Clean modern" preset).
    pub fn new_user() -> MotionCfg {
        MotionCfg { flicker_blend: FlickerBlend::Auto, ..Default::default() }
    }
}

macro_rules! choice {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident => $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name {
            $($(#[$vm])* $v),+
        }
        // The tube's newer settings get their controls with their units.
        #[allow(dead_code)]
        impl $name {
            pub const ALL: &[$name] = &[$($name::$v),+];
            pub fn label(self) -> &'static str {
                match self {
                    $($name::$v => $label),+
                }
            }
            pub fn index(self) -> f32 {
                Self::ALL.iter().position(|&x| x == self).unwrap_or(0) as f32
            }
        }
    };
}

choice!(
    /// The order of the coloured stripes of the user's panel, for the
    /// phosphor mask.
    MaskLayout {
        #[default]
        Auto => "Automatic (RGB)",
        Rgb => "RGB",
        Bgr => "BGR",
        Mono => "Mono (OLED, rotated screens)",
    }
);

choice!(
    /// What a phosphor mask does to bright colours in SDR.
    MaskPolicy {
        /// Today's: the mask stays at full strength and bright colours clip.
        #[default]
        PreserveMask => "Keep the mask (bright colours clip)",
        /// The mask weakens only where it would clip.
        PreserveBrightness => "Keep the brightness (mask fades in highlights)",
    }
);

choice!(
    /// How the narrow glow works.
    GlowMode {
        /// Today's: light added around bright areas.
        #[default]
        Add => "Adds light",
        /// Light moved from bright areas into their surroundings.
        Spread => "Spreads light",
    }
);

choice!(
    /// The tube's shape.
    CurvatureShape {
        /// Curved both ways (shadow- and slot-mask tubes).
        #[default]
        Spherical => "Spherical (curved both ways)",
        /// Curved left to right only, flat top to bottom (aperture grille).
        Cylindrical => "Cylindrical (flat top to bottom)",
    }
);

choice!(
    /// How a composite decoder separates brightness from colour.
    Decoder {
        #[default]
        Notch => "Notch filter (cheap TVs)",
        Comb => "Comb filter (better sets)",
    }
);

/// `[video.signal]`: the connection between the Spectrum and the tube
/// (CRT.md 11.3). The defaults are Ferrite's older picture; `filter` picks
/// the path (`crt`: RGB, `pal`: composite, with `pal.rf` above 0: aerial).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignalCfg {
    /// A modelled colour subcarrier (cross-colour, dot crawl). Off: the
    /// simpler colour-bleed model.
    pub subcarrier: bool,
    pub decoder: Decoder,
    /// PAL delay line (PAL-D); off shows Hanover bars (PAL-S).
    pub delay_line: bool,
    /// Brightness bandwidth in MHz; 0: the older fixed sharpness.
    pub luma_mhz: f32,
    /// Level of the non-bright colours (0.75-0.85); 0: the palette's own.
    pub normal_level: f32,
    pub crt_gamma: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Luma peaking.
    pub sharpness: f32,
    /// Aerial snow, a ghost (`ghost_px` Spectrum pixels to the right) and
    /// the mains hum bar, with the modelled subcarrier. All three 0: they
    /// follow `pal.rf` (the "Aerial interference" slider sets them so).
    pub noise: f32,
    pub ghost: f32,
    pub ghost_px: f32,
    pub hum: f32,
    /// Faint vertical bands (48K composite and RF, 128K RGB).
    pub jail_bars: f32,
    /// The 128K's sound in its composite signal.
    pub audio_crosstalk: f32,
    /// Issue 1-2 colour bias (a tint; Hanover bars without the delay line).
    pub uv_bias: f32,
    /// The 48K's dot-crawl step per frame, in subcarrier cycles.
    pub crawl_step: f32,
}

impl Default for SignalCfg {
    fn default() -> Self {
        SignalCfg {
            subcarrier: false,
            decoder: Decoder::Notch,
            delay_line: true,
            luma_mhz: 0.0,
            normal_level: 0.0,
            crt_gamma: 2.4,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            sharpness: 0.0,
            noise: 0.0,
            ghost: 0.0,
            ghost_px: 0.0,
            hum: 0.0,
            jail_bars: 0.0,
            audio_crosstalk: 0.0,
            uv_bias: 0.0,
            crawl_step: 0.48,
        }
    }
}

/// Output pixels per triad for `tvl` triads per picture height: the
/// nearest whole number, at least 2 (CRT.md 11.7; `mask_period` in
/// `crt_main.glsl` is the same rule).
pub fn mask_period(picture_h: u32, tvl: f32) -> u32 {
    ((picture_h as f32 / tvl).round() as u32).max(2)
}

/// What the menus say about a mask pitch at the current picture height:
/// the pitch actually drawn, and whether it is coarser than chosen.
pub fn mask_note(tvl: f32, picture_h: u32) -> Option<(String, bool)> {
    if tvl <= 0.0 || picture_h == 0 {
        return None;
    }
    let p = mask_period(picture_h, tvl);
    let drawn = picture_h as f32 / p as f32;
    if (picture_h as f32 / tvl) < 1.5 {
        Some((
            format!(
                "The picture is {picture_h} pixels high, so the finest mask it can show is about {drawn:.0} TVL \
                 (2 pixels per triad): {tvl:.0} TVL is drawn as {drawn:.0}. A larger window or a 4K display shows it."
            ),
            true,
        ))
    } else {
        Some((format!("Drawn at about {drawn:.0} TVL ({p} pixels per triad at {picture_h} pixels high)."), false))
    }
}

/// An amount that older config files stored as a switch: `true` reads as
/// `on`, `false` as 0.
pub fn amount_or_switch<'de, D: Deserializer<'de>>(d: D, on: f32) -> Result<f32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Switch(bool),
        Amount(f64),
    }
    Ok(match Either::deserialize(d)? {
        Either::Switch(b) => {
            if b {
                on
            } else {
                0.0
            }
        }
        Either::Amount(a) => a as f32,
    })
}

/// `crt.curvature`: older files have a switch; on was today's amount, 1.
pub fn curvature_amount<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    amount_or_switch(d, 1.0)
}

/// `crt.vignette`: older files have a switch; on was 0.6.
pub fn vignette_amount<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    amount_or_switch(d, 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct T {
        #[serde(deserialize_with = "curv")]
        c: f32,
    }
    fn curv<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        amount_or_switch(d, 0.6)
    }

    #[test]
    fn mask_periods_and_notes() {
        assert_eq!(mask_period(1080, 400.0), 3);
        assert_eq!(mask_period(1080, 300.0), 4);
        assert_eq!(mask_period(1080, 600.0), 2);
        assert_eq!(mask_period(1080, 800.0), 2);
        assert_eq!(mask_period(2160, 800.0), 3);
        assert_eq!(mask_period(2160, 600.0), 4);
        let (text, coarser) = mask_note(800.0, 1080).unwrap();
        assert!(coarser && text.contains("drawn as 540"), "{text}");
        let (text, coarser) = mask_note(400.0, 1080).unwrap();
        assert!(!coarser && text.contains("360 TVL"), "{text}");
        assert!(mask_note(0.0, 1080).is_none());
    }

    #[test]
    fn amounts_accept_old_switches() {
        let t: T = toml::from_str("c = true").unwrap();
        assert_eq!(t.c, 0.6);
        let t: T = toml::from_str("c = false").unwrap();
        assert_eq!(t.c, 0.0);
        let t: T = toml::from_str("c = 0.25").unwrap();
        assert_eq!(t.c, 0.25);
        let t: T = toml::from_str("c = 1").unwrap();
        assert_eq!(t.c, 1.0);
        assert!(toml::from_str::<T>("c = \"x\"").is_err());
    }
}
