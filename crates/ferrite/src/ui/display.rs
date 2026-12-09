//! The Video menu's picture look (CRT.md 10, unit D3): the gallery of TV
//! and monitor presets, and the picture settings, grouped by what they
//! model. Every control says what it is for; its tooltip says when you'd
//! want it.

use egui::{RichText, Ui};

use crate::config::{CrtCfg, CrtMask, Filter, PalCfg, VideoCfg};
use crate::ui::theme;
use crate::video::presets::{Look, PRESETS, Preset};
use crate::video::settings::{
    CurvatureShape, Decoder, FlickerBlend, GlowMode, MaskLayout, MaskPolicy, SignalCfg, mask_note,
};

/// Thumbnail size in the gallery (points); the images are 2x this.
const THUMB: egui::Vec2 = egui::vec2(96.0, 54.0);

/// The headless renders of each preset (`video::golden`, regenerated with
/// `FERRITE_UPDATE_GOLDENS=1`).
const THUMBNAILS: [(&str, &[u8]); 9] = [
    ("portable-rf", include_bytes!("../../assets/looks/portable-rf.png")),
    ("family-rf", include_bytes!("../../assets/looks/family-rf.png")),
    ("composite-monitor", include_bytes!("../../assets/looks/composite-monitor.png")),
    ("rgb-scart-tv", include_bytes!("../../assets/looks/rgb-scart-tv.png")),
    ("aperture-tv", include_bytes!("../../assets/looks/aperture-tv.png")),
    ("grille-monitor", include_bytes!("../../assets/looks/grille-monitor.png")),
    ("pro-monitor", include_bytes!("../../assets/looks/pro-monitor.png")),
    ("clean", include_bytes!("../../assets/looks/clean.png")),
    ("upscaler", include_bytes!("../../assets/looks/upscaler.png")),
];

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let size = [info.width as usize, info.height as usize];
    let px = &buf[..info.buffer_size()];
    Some(match info.color_type {
        png::ColorType::Rgb => egui::ColorImage::from_rgb(size, px),
        png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied(size, px),
        _ => return None,
    })
}

/// The preset's thumbnail, loaded once per run.
fn thumbnail(ctx: &egui::Context, id: &str) -> Option<egui::TextureId> {
    let key = egui::Id::unique(("ferrite-look-thumbnail", id));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
        return t.map(|t| t.id());
    }
    let tex = THUMBNAILS
        .iter()
        .find(|(n, _)| *n == id)
        .and_then(|(_, bytes)| decode_png(bytes))
        .map(|img| ctx.load_texture(format!("look-{id}"), img, egui::TextureOptions::LINEAR));
    let id = tex.as_ref().map(|t| t.id());
    ctx.data_mut(|d| d.insert_temp(key, tex));
    id
}

fn preset_tooltip(ui: &mut Ui, p: &Preset) {
    ui.set_max_width(320.0);
    ui.label(p.about);
    ui.label(p.when);
}

/// "Presets": the gallery of TVs and monitors, in the Video menu under
/// the filter and its picture settings (user, 2026-12-07: was "Look", at
/// the top).
pub fn look_menu(ui: &mut Ui, v: &mut VideoCfg) {
    let look = Look::of(v);
    ui.menu_button(format!("Presets: {}", look.label()), |ui| {
        ui.label(RichText::new("TVs and monitors").strong());
        ui.label(
            "Each preset sets the connection and the screen together. Change any setting afterwards to make it your own.",
        );
        ui.add_space(4.0);
        for p in &PRESETS {
            let selected = look == Look::Preset(p);
            let button = match thumbnail(ui.ctx(), p.id) {
                Some(t) => egui::Button::image_and_text(egui::Image::new((t, THUMB)), p.name),
                None => egui::Button::new(p.name),
            };
            let r = ui.add(button.selected(selected)).on_hover_ui(|ui| preset_tooltip(ui, p));
            if r.clicked() {
                p.apply(v);
                ui.close();
            }
        }
        match look {
            Look::Custom(p) => {
                ui.separator();
                let r = ui.button(format!("Back to {}", p.name));
                if r.on_hover_text("Undo your changes to this preset.").clicked() {
                    p.apply(v);
                    ui.close();
                }
            }
            Look::Own => {
                ui.separator();
                ui.label(
                    RichText::new(
                        "You have your own settings from an earlier Ferrite; they stay until you pick a preset.",
                    )
                    .weak(),
                );
            }
            Look::Preset(_) => {}
        }
    });
}

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    all: &[T],
    name: fn(T) -> &'static str,
    tip: &str,
) {
    egui::ComboBox::from_label(label)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for &v in all {
                ui.selectable_value(value, v, name(v));
            }
        })
        .response
        .on_hover_text(tip);
}

fn slider(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, label: &str, tip: &str) {
    ui.add(egui::Slider::new(value, range).text(label)).on_hover_text(tip);
}

/// Shown instead of settings that don't apply, with a one-click fix.
fn needs_filter(ui: &mut Ui, v: &mut VideoCfg, why: &str, fix: Filter) {
    ui.label(RichText::new(why).weak());
    if ui.button(format!("Use {}", fix.label())).clicked() {
        v.filter = fix;
    }
}

/// "Picture settings": the connection, the screen and motion, grouped.
pub fn settings_menu(ui: &mut Ui, v: &mut VideoCfg) {
    // A settings panel: a click inside must not close it (see
    // `settings_menu_button`).
    let _ = super::settings_menu_button(ui, "Picture settings", |ui| {
        ui.set_min_width(300.0);
        let pal = v.filter == Filter::Pal;
        let tube = matches!(v.filter, Filter::Crt | Filter::Pal);

        ui.label(RichText::new("Connection").strong());
        ui.add_enabled_ui(pal, |ui| {
            let p = &mut v.pal;
            slider(
                ui,
                &mut p.colour_bleed,
                0.0..=2.0,
                "Colour bleed",
                "How far colour spreads sideways, as through a TV's composite or aerial input. 1 is a \
                 typical PAL TV, 0 keeps colours sharp. Artists used it to blend dithered colours.",
            );
            let r = ui.add(egui::Slider::new(&mut p.rf, 0.0..=1.0).text("Aerial interference"));
            let r = r.on_hover_text(
                "Snow, a faint ghost image and (with the colour carrier) a slowly rolling hum bar, as \
                 through the aerial socket. 0 is a clean composite cable.",
            );
            if r.changed() {
                // The slider sets snow, ghost and hum together (CRT.md 10.3).
                let s = &mut v.signal;
                (s.noise, s.ghost, s.ghost_px, s.hum) = (0.0, 0.0, 0.0, 0.0);
            }
        });
        if !pal {
            needs_filter(ui, v, "Only the PAL TV filter models a composite connection.", Filter::Pal);
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Screen").strong());
        ui.add_enabled_ui(tube, |ui| {
            let c = &mut v.crt;
            slider(
                ui,
                &mut c.scanlines,
                0.0..=1.0,
                "Scanlines",
                "Dark gaps between the lines the beam draws. Stronger looks more like a monitor, weaker \
                 like a TV seen from the sofa.",
            );
            egui::ComboBox::from_label("Phosphor mask").selected_text(c.mask.label()).show_ui(ui, |ui| {
                for m in CrtMask::ALL {
                    ui.selectable_value(&mut c.mask, m, m.label());
                }
            });
            slider(
                ui,
                &mut c.mask_strength,
                0.0..=1.0,
                "Mask strength",
                "How visible the coloured phosphor dots or stripes are. Best at 1440p and above; at \
                 1080p keep it low.",
            );
            let r = ui.add(egui::Slider::new(&mut c.mask_tvl, 0.0..=1000.0).step_by(10.0).text("Mask pitch (TVL)"));
            r.on_hover_text(
                "How fine the phosphor pattern is, in triads per picture height: about 300 for a 1980s \
                 portable, 600-800 for a quality monitor. 0 keeps Ferrite's older 3-pixel mask.",
            );
            let height = crate::video::last_picture_height().unwrap_or(0);
            if let Some((note, coarser)) = mask_note(c.mask_tvl, height) {
                if coarser {
                    ui.label(theme::status_text(theme::Status::Warn, note));
                } else {
                    ui.label(RichText::new(note).weak());
                }
            }
            choice(
                ui,
                "Panel stripe order",
                &mut c.mask_layout,
                MaskLayout::ALL,
                MaskLayout::label,
                "The order of your own display's red, green and blue subpixels, so the mask lines up \
                 with them. Most LCDs are RGB; choose Mono for an OLED TV or a rotated screen.",
            );
            choice(
                ui,
                "Bright colours",
                &mut c.mask_policy,
                MaskPolicy::ALL,
                MaskPolicy::label,
                "A strong mask darkens the picture, so Ferrite brightens it again and the brightest \
                 colours can clip. Keeping the brightness lets the mask fade only where that would happen.",
            );
            ui.add_enabled_ui(c.mask == CrtMask::ApertureGrille, |ui| {
                let r = ui.add(egui::Slider::new(&mut c.damper_wires, 0..=2).text("Support wires"));
                r.on_hover_text(
                    "The one or two faint lines across an aperture-grille tube: the wires that hold its \
                     stripes. Only aperture grilles have them.",
                );
            });
            slider(
                ui,
                &mut c.glow,
                0.0..=0.5,
                "Glow",
                "Light around bright areas, as in the glass of a tube. A little makes text softer and \
                 colours warmer.",
            );
            slider(
                ui,
                &mut c.curvature,
                0.0..=1.0,
                "Curved glass",
                "Bends the picture like a tube's face. 1 is a strongly curved 1980s TV, 0 is flat.",
            );
            slider(
                ui,
                &mut c.vignette,
                0.0..=1.0,
                "Darker corners",
                "The edges of a tube's picture were dimmer than its centre.",
            );
        });
        if !tube {
            needs_filter(ui, v, "Only the CRT and PAL TV filters draw a screen.", Filter::Crt);
        }

        ui.add_space(8.0);
        let beam = egui::CollapsingHeader::new(RichText::new("Beam and light").strong()).id_salt("ferrite-look-beam");
        beam.show(ui, |ui| {
            ui.add_enabled_ui(tube, |ui| beam_and_light(ui, &mut v.crt));
        });
        let shape = egui::CollapsingHeader::new(RichText::new("Shape and room").strong()).id_salt("ferrite-look-shape");
        shape.show(ui, |ui| {
            ui.add_enabled_ui(tube, |ui| shape_and_room(ui, &mut v.crt));
        });
        let signal = egui::CollapsingHeader::new(RichText::new("Signal and TV controls").strong())
            .id_salt("ferrite-look-signal");
        signal.show(ui, |ui| {
            ui.add_enabled_ui(tube, |ui| signal_and_tv(ui, &mut v.signal, pal));
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Motion").strong());
        let blend = &mut v.motion.flicker_blend;
        ui.label("Blend flickering pixels");
        for b in FlickerBlend::ALL {
            ui.radio_value(blend, b, b.label()).on_hover_text(b.help());
        }
        motion_modes(ui, &mut v.motion);
        bezel_settings(ui, &mut v.bezel);

        ui.separator();
        match Look::of(v) {
            Look::Custom(p) => {
                if ui.button(format!("Back to {}", p.name)).on_hover_text("Undo your changes to this preset.").clicked() {
                    p.apply(v);
                }
            }
            Look::Own => {
                let r = ui.button("Reset the screen and connection");
                if r.on_hover_text("Back to the settings Ferrite started with.").clicked() {
                    v.crt = CrtCfg::default();
                    v.pal = PalCfg::default();
                    v.signal = Default::default();
                }
            }
            Look::Preset(_) => {}
        }
    });
}

/// "Beam and light": the electron beam, glow, halation, raster bloom.
fn beam_and_light(ui: &mut Ui, c: &mut CrtCfg) {
    ui.checkbox(&mut c.even_scanlines, "Even scanlines").on_hover_text(
        "Every scanline gets the same light at any window size, so thin lines stay even when \
         the picture is not a whole multiple of the Spectrum's. Turn off for Ferrite's older beam.",
    );
    slider(
        ui,
        &mut c.beam_min,
        0.05..=0.5,
        "Beam width, dark colours",
        "How wide the electron beam draws dark colours (in lines). Narrow beams leave deep gaps \
         between lines, as on a sharp monitor.",
    );
    slider(
        ui,
        &mut c.beam_max,
        0.05..=0.6,
        "Beam width, bright colours",
        "Bright colours drew a wider beam on a real tube, so bright areas fill the gaps between \
         lines. Make it wider than the dark width for that period look.",
    );
    choice(
        ui,
        "Glow works by",
        &mut c.glow_mode,
        GlowMode::ALL,
        GlowMode::label,
        "Spreading moves light from bright areas into their surroundings, as the glass does, and \
         keeps the overall brightness; adding puts extra light on top (Ferrite's older glow).",
    );
    slider(
        ui,
        &mut c.halation,
        0.0..=0.5,
        "Halation",
        "A soft haze around bright areas: light scattered inside the tube's thick glass. A \
         little makes dark surroundings of bright text look like a real tube.",
    );
    slider(ui, &mut c.halation_radius, 1.0..=8.0, "Halation reach", "How far the haze spreads, in Spectrum pixels.");
    slider(
        ui,
        &mut c.raster_bloom,
        0.0..=0.05,
        "Picture breathing",
        "On cheap TVs the picture grew slightly when it got brighter (raster bloom). Very \
         small amounts look right.",
    );
    slider(
        ui,
        &mut c.persistence,
        0.0..=1.0,
        "Afterglow",
        "The phosphor keeps glowing briefly after the beam passes, so moving things leave a short \
         fading trail. Shows best on 100 Hz and faster displays.",
    );
    ui.add_enabled_ui(c.persistence > 0.0, |ui| {
        slider(
            ui,
            &mut c.persistence_ms,
            1.0..=40.0,
            "Afterglow time (ms)",
            "How long the glow takes to fade to a tenth (green; red lasts longer, blue shorter). Real \
             tubes: a few milliseconds.",
        );
    });
}

/// "Shape and room": curvature's shape, corners, overscan, convergence,
/// room light.
fn shape_and_room(ui: &mut Ui, c: &mut CrtCfg) {
    ui.add_enabled_ui(c.curvature > 0.0, |ui| {
        choice(
            ui,
            "Glass shape",
            &mut c.curvature_shape,
            CurvatureShape::ALL,
            CurvatureShape::label,
            "Most TVs curved both ways. Aperture-grille tubes (Trinitron style) curved only left to \
             right and were flat top to bottom. Needs some curved glass.",
        );
        slider(
            ui,
            &mut c.corner_radius,
            0.0..=0.15,
            "Rounded corners",
            "How round the tube's corners are, as a share of the picture's height. Needs some curved glass.",
        );
    });
    slider(
        ui,
        &mut c.overscan,
        0.0..=10.0,
        "Overscan (%)",
        "How much of the picture's edge hides behind the TV's frame, per side. TVs hid 5-8 %, \
         monitors little. 0 shows the whole border.",
    );
    slider(
        ui,
        &mut c.convergence,
        0.0..=1.0,
        "Colour fringes",
        "Red and blue land slightly beside green, in Spectrum pixels: a cheap or ageing tube. \
         0 costs nothing.",
    );
    slider(
        ui,
        &mut c.misconvergence,
        0.0..=1.0,
        "Fringes at the edges",
        "Extra colour fringing that grows towards the edges of the screen, as on most real tubes.",
    );
    slider(
        ui,
        &mut c.ambient,
        0.0..=0.15,
        "Room light",
        "Light from the room on the glass: black shows this share of white, as on a TV in a lit room \
         (0.04 is a living room by day). Aperture-grille tubes had darker glass. More for glare.",
    );
}

/// The PAL signal's details, the machines' faults and the TV's controls.
fn signal_and_tv(ui: &mut Ui, s: &mut SignalCfg, pal: bool) {
    ui.add_enabled_ui(pal, |ui| {
        ui.checkbox(&mut s.subcarrier, "Colour carrier").on_hover_text(
            "Models the PAL colour signal itself: fine dither shows rainbow colours and, on a 48K, faint \
             crawling dots, as a real TV through the aerial or composite socket did. Off: the simpler \
             colour bleed.",
        );
        ui.add_enabled_ui(s.subcarrier, |ui| {
            choice(
                ui,
                "Colour decoder",
                &mut s.decoder,
                Decoder::ALL,
                Decoder::label,
                "How the TV separates colour from brightness. A notch filter (most TVs) blurs fine \
                 detail a little; a comb filter keeps it but leaves dots on colour edges. On a 128K or \
                 +2/+3 the TV falls back to the notch, as real comb-filter sets did.",
            );
            slider(
                ui,
                &mut s.sharpness,
                0.0..=1.0,
                "Sharpness",
                "The TV's sharpness control: a slight edge boost on brightness. 0.1-0.2 is a typical \
                 setting.",
            );
        });
        if !s.subcarrier {
            ui.label(RichText::new("The decoder and sharpness need the colour carrier.").weak());
        }
        ui.checkbox(&mut s.delay_line, "PAL delay line").on_hover_text(
            "Averages each line's colour with the line above, as nearly all PAL TVs did. Off \
             (\"PAL-S\"): colour errors show as alternate lines tinted in opposite directions.",
        );
        slider(
            ui,
            &mut s.uv_bias,
            -1.0..=1.0,
            "Colour bias (Issue 1-2)",
            "The early 48K boards' colour trimmers set wrong: a yellow (or blue) tint, and Hanover bars \
             without the delay line. Only on the 16K and 48K.",
        );
        slider(
            ui,
            &mut s.luma_mhz,
            0.0..=8.0,
            "Picture detail (MHz)",
            "How much fine detail the TV keeps: 5.5 is a broadcast picture, 2.5-3 a cheap set through \
             the aerial. 0 keeps Ferrite's older fixed value.",
        );
    });
    if !pal {
        ui.label(RichText::new("The connection's details need the PAL TV filter (see Connection above).").weak());
    }
    slider(
        ui,
        &mut s.jail_bars,
        0.0..=0.5,
        "Jail bars",
        "Faint vertical bands on light colours, from noise on the board's power supply: the 48K through \
         composite or the aerial, the 128K and grey +2 through RGB. Other machines ignore it.",
    );
    ui.add_space(4.0);
    ui.label(RichText::new("The TV's controls").weak());
    slider(
        ui,
        &mut s.brightness,
        -0.2..=0.2,
        "Brightness",
        "Lifts or lowers black. 0 leaves it as the signal sets it.",
    );
    slider(ui, &mut s.contrast, 0.5..=1.5, "Contrast", "Makes the picture punchier or flatter. 1 leaves it unchanged.");
    slider(ui, &mut s.saturation, 0.0..=2.0, "Colour", "How strong the colours are. 1 leaves them unchanged.");
    slider(
        ui,
        &mut s.crt_gamma,
        1.8..=2.8,
        "Tube gamma",
        "How the tube turns signal into light: higher darkens the mid-tones. Real tubes were about \
         2.2-2.5; 2.4 is Ferrite's usual.",
    );
    slider(
        ui,
        &mut s.normal_level,
        0.0..=1.0,
        "Non-bright level",
        "How bright the Spectrum's ordinary (non-BRIGHT) colours are against BRIGHT ones: 0.75-0.85 on \
         real machines. 0 keeps Ferrite's palette (0.84).",
    );
}

/// Black frame insertion and the rolling scan (CRT.md 11.8, unit D9):
/// off by default; the flicker warning first; why it is off, if it is.
fn motion_modes(ui: &mut egui::Ui, m: &mut crate::video::settings::MotionCfg) {
    use crate::video::motion::{self, MotionMode};
    ui.add_space(4.0);
    ui.label("Motion clarity (100 Hz and faster displays)");
    for mode in MotionMode::ALL {
        ui.radio_value(&mut m.mode, mode, mode.label()).on_hover_text(mode.help());
    }
    if m.mode == MotionMode::Rolling {
        ui.add(egui::Slider::new(&mut m.gain, motion::GAIN_RANGE).text("Brightness (gain)"))
            .on_hover_text("The share of the picture's light the beam gives: higher is brighter, with longer glow and a little more blur.");
    }
    if m.mode != MotionMode::Off && !m.warned {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("⚠ Flicker warning").strong().color(ui.visuals().warn_fg_color));
            ui.add(egui::Label::new(motion::WARNING).wrap());
            ui.horizontal(|ui| {
                if ui.button("I understand: turn it on").clicked() {
                    m.warned = true;
                }
                if ui.button("Keep it off").clicked() {
                    m.mode = MotionMode::Off;
                }
            });
        });
    } else if m.mode != MotionMode::Off
        && let Some(s) = motion::status()
    {
        ui.add(egui::Label::new(RichText::new(s).weak()).wrap());
    }
}

/// The bezel (CRT.md 11.10, unit D12): a TV or monitor front around the
/// picture in play mode and full screen; none by default.
fn bezel_settings(ui: &mut egui::Ui, b: &mut crate::video::bezel::BezelCfg) {
    use crate::video::bezel::BezelStyle;
    ui.add_space(8.0);
    ui.label(RichText::new("Bezel").strong());
    ui.label(RichText::new("A TV or monitor front around the picture, in play mode and full screen.").weak());
    ui.horizontal_wrapped(|ui| {
        for s in BezelStyle::ALL {
            ui.radio_value(&mut b.style, s, s.label());
        }
    });
    if b.style != BezelStyle::None {
        slider(ui, &mut b.reflection, 0.0..=1.0, "Reflection", "How strongly the sloping edge around the glass mirrors the picture.");
        slider(ui, &mut b.glare, 0.0..=1.0, "Glare", "A soft highlight on the glass, as from a window or a lamp.");
        slider(ui, &mut b.ambient_light, 0.0..=1.0, "Ambient light", "The cabinet takes a dim tint of the picture's colours.");
    }
}
