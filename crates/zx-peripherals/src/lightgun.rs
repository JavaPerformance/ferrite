//! Light guns: the gun's photodetector sees the spot it is aimed at on the
//! TV, and reports light when the beam lights a bright pixel there.
//!
//! # Guns and how software reads them
//!
//! (From Martin Korth's ZX Spectrum documentation, cross-checked with the
//! games lists there and with other emulators.)
//!
//! | Kind | Read through | Trigger | Light | Games |
//! |------|--------------|---------|-------|-------|
//! | [`MagnumMic`](LightGunKind::MagnumMic): Magnum Light Phaser (48K version, MIC socket) | port 0xFE bit 6 (EAR) | XORed with the light into bit 6: bit 6 = 0 when exactly one of trigger / light is active | | Code Masters titles (Billy the Kid, Bronx Street Cop, Jungle Warfare, F-16 Fighting Falcon, Super Car Trans Am), 48K versions of the Magnum bundle |
//! | [`Aux`](LightGunKind::Aux): Magnum Light Phaser (+2/+3) and Defender (128/+2/+3) on the AUX/keypad socket | AY register 14 (I/O port A) | bit 5, 0 = pressed | bit 4, 1 = light | Sinclair Action Pack (Missile Ground Zero, Solar Invasion, Operation Wolf, Bullseye, Rookie, Robot Attack), Living Daylights, Q's Armoury, Lord Bromley's Estate, the Code Masters titles |
//! | [`DefenderKempston`](LightGunKind::DefenderKempston): Cheetah Defender (48K) on a Kempston interface | port 0x1F (A5 low) | bit 3, 1 = released | bit 4, 1 = light; other bits 0 | Code Masters titles, Advanced Pinball Simulator |
//! | [`StackRifle`](LightGunKind::StackRifle): Stack Light Rifle (1983) | port 0xDF | bit 1, 0 = pressed | bit 4, 0 = light; other bits 1 | Grouse Shoot, Shooting Gallery, High Noon (Stack), Invasion Force (Micromania) |
//! | [`GunstickSinclair1`](LightGunKind::GunstickSinclair1) / [`GunstickSinclair2`](LightGunKind::GunstickSinclair2) / [`GunstickKempston`](LightGunKind::GunstickKempston): MHT Ingenieros Gunstick on a joystick interface | keys 6-0 (port 0xEFFE) / keys 1-5 (0xF7FE) / Kempston 0x1F | FIRE (key 0 / key 5 / bit 4) | DOWN (key 8 / key 3 / bit 2) | Spanish games: Bestial Warrior, Cosmic Sheriff, Mike Gunner, Target Plus (Dinamic), Solo, Trigger, Guillermo Tell (Opera Soft), El Equipo A, Sootland (Zafiro), Acid Killer, Hunting Mix, Shooting Range Mix I (New Frontier), Space Smugglers (MHT) |
//!
//! The Sinclair Gunstick bits follow the Interface 2 pinout (FIRE is key 0
//! on the 6-0 socket and key 5 on the 1-5 socket, DOWN is 8 / 3). The
//! Kempston Gunstick is also seen on port 0xDF by some games (Bestial
//! Warrior, Shooting Range): any port with A5 low answers.
//!
//! # Detection model
//!
//! The detector looks at a small spot round the aim point:
//! [`LightGunConfig::radius_x`] pixels either side and
//! [`LightGunConfig::radius_y`] lines above and below. A pixel there counts
//! when its brightness (the mean of R, G and B) reaches
//! [`LightGunConfig::threshold`].
//!
//! * Beam guns (Magnum, Defender, Stack) report light from the moment the
//!   beam draws such a pixel until [`LightGunConfig::persistence_t`]
//!   T-states later (phosphor glow and detector pulse; default one line,
//!   224 T, so a program polling in a loop of any reasonable length sees
//!   it once per line of the spot). The software measures the beam's
//!   position from when the light comes on, so the first line of the spot
//!   is what it finds.
//! * The Gunstick is read at arbitrary times by its games (they flash the
//!   targets white), so it reports light whenever a bright pixel is in the
//!   spot in the picture as it currently is on screen.

/// Which gun, i.e. where it is read and what it reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LightGunKind {
    #[default]
    MagnumMic,
    Aux,
    DefenderKempston,
    StackRifle,
    GunstickSinclair1,
    GunstickSinclair2,
    GunstickKempston,
}

impl LightGunKind {
    pub const ALL: [LightGunKind; 7] = [
        LightGunKind::MagnumMic,
        LightGunKind::Aux,
        LightGunKind::DefenderKempston,
        LightGunKind::StackRifle,
        LightGunKind::GunstickSinclair1,
        LightGunKind::GunstickSinclair2,
        LightGunKind::GunstickKempston,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LightGunKind::MagnumMic => "Magnum Light Phaser (MIC socket)",
            LightGunKind::Aux => "Magnum Light Phaser / Defender (AUX socket)",
            LightGunKind::DefenderKempston => "Defender Light Gun (Kempston)",
            LightGunKind::StackRifle => "Stack Light Rifle",
            LightGunKind::GunstickSinclair1 => "Gunstick (Sinclair 1, keys 6-0)",
            LightGunKind::GunstickSinclair2 => "Gunstick (Sinclair 2, keys 1-5)",
            LightGunKind::GunstickKempston => "Gunstick (Kempston)",
        }
    }

    /// Follows the beam (true) or sees the picture as a whole (Gunstick).
    pub fn beam_synced(self) -> bool {
        !matches!(
            self,
            LightGunKind::GunstickSinclair1 | LightGunKind::GunstickSinclair2 | LightGunKind::GunstickKempston
        )
    }
}

/// Where the beam is when: the machine's framebuffer timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeamTiming {
    /// T-state of the frame at which framebuffer pixel (0, 0) is drawn.
    pub origin_t: u32,
    /// T-states per line.
    pub line_t: u32,
    /// T-states per frame.
    pub frame_t: u32,
    /// Framebuffer size (pixels are drawn 2 per T-state).
    pub width: u32,
    pub height: u32,
}

impl BeamTiming {
    /// From the T-state of the first paper pixel, for Ferrite's 352x296
    /// framebuffer with the paper at (48, 48).
    pub const fn from_paper(first_paper_t: u32, line_t: u32, frame_t: u32) -> BeamTiming {
        BeamTiming { origin_t: first_paper_t - 48 * line_t - 24, line_t, frame_t, width: 352, height: 296 }
    }

    /// 16K/48K: first paper pixel at 14336, 224 T a line.
    pub const ZX48: BeamTiming = BeamTiming::from_paper(14336, 224, 69888);
    /// 128K/+2/+2A/+3: 14362, 228 T a line.
    pub const ZX128: BeamTiming = BeamTiming::from_paper(14362, 228, 70908);
    /// Pentagon: 17988, 224 T a line.
    pub const PENTAGON: BeamTiming = BeamTiming::from_paper(17988, 224, 71680);

    /// When pixel (x, y) is drawn.
    pub fn pixel_t(&self, x: u32, y: u32) -> u32 {
        self.origin_t + y * self.line_t + x / 2
    }

    /// Where the beam is at `t` (may be outside the framebuffer: retrace,
    /// lines above or below).
    pub fn beam(&self, t: u32) -> (i64, i64) {
        let rel = t as i64 - self.origin_t as i64;
        let y = rel.div_euclid(self.line_t as i64);
        let x = rel.rem_euclid(self.line_t as i64) * 2;
        (x, y)
    }
}

/// Detector parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightGunConfig {
    /// Pixels either side of the aim point that the detector sees.
    pub radius_x: u32,
    /// Lines above and below.
    pub radius_y: u32,
    /// How long a lit pixel keeps the detector on (beam guns), T-states.
    pub persistence_t: u32,
    /// Brightness (mean of R, G, B, 0..1) a pixel needs to count.
    pub threshold: f32,
}

impl LightGunConfig {
    /// Defaults for a kind: beam guns see any non-black colour in a spot of
    /// 5x3 pixels for one line time; the Gunstick needs white.
    pub fn for_kind(kind: LightGunKind) -> LightGunConfig {
        if kind.beam_synced() {
            LightGunConfig { radius_x: 2, radius_y: 1, persistence_t: 224, threshold: 0.25 }
        } else {
            LightGunConfig { radius_x: 2, radius_y: 1, persistence_t: 0, threshold: 0.75 }
        }
    }
}

/// Bits a device drives on a port: apply with [`PortBits::apply`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortBits {
    /// Bits the gun drives.
    pub mask: u8,
    /// Their values.
    pub value: u8,
}

impl PortBits {
    /// Merge into the value the rest of the machine put on the bus.
    pub fn apply(self, bus: u8) -> u8 {
        (bus & !self.mask) | (self.value & self.mask)
    }
}

/// A light gun.
#[derive(Clone, Debug)]
pub struct LightGun {
    kind: LightGunKind,
    config: LightGunConfig,
    timing: BeamTiming,
    x: i32,
    y: i32,
    trigger: bool,
}

impl LightGun {
    pub fn new(kind: LightGunKind, timing: BeamTiming) -> LightGun {
        LightGun { kind, config: LightGunConfig::for_kind(kind), timing, x: -1000, y: -1000, trigger: false }
    }

    pub fn kind(&self) -> LightGunKind {
        self.kind
    }

    pub fn config(&self) -> LightGunConfig {
        self.config
    }

    pub fn set_config(&mut self, config: LightGunConfig) {
        self.config = config;
    }

    pub fn set_timing(&mut self, timing: BeamTiming) {
        self.timing = timing;
    }

    /// Aim at framebuffer pixel (x, y) (off the framebuffer: aimed away from
    /// the screen) with the trigger pressed or not.
    pub fn set_aim(&mut self, x: i32, y: i32, trigger: bool) {
        self.x = x;
        self.y = y;
        self.trigger = trigger;
    }

    pub fn aim(&self) -> (i32, i32, bool) {
        (self.x, self.y, self.trigger)
    }

    /// Whether the detector sees light at video T-state `t` of the frame.
    /// `pixel_at(x, y)` returns the framebuffer pixel (0xFFRRGGBB) as it is
    /// on screen at `t`: drawn this frame up to the beam, the previous frame
    /// after it.
    pub fn light(&self, t: u32, pixel_at: &dyn Fn(usize, usize) -> u32) -> bool {
        let c = &self.config;
        let tm = &self.timing;
        let threshold = (c.threshold.clamp(0.0, 1.0) * 765.0).ceil() as u32;
        let bright = |x: u32, y: u32| {
            let p = pixel_at(x as usize, y as usize);
            ((p >> 16) & 0xFF) + ((p >> 8) & 0xFF) + (p & 0xFF) >= threshold.max(1)
        };
        let x0 = (self.x - c.radius_x as i32).max(0);
        let x1 = (self.x + c.radius_x as i32).min(tm.width as i32 - 1);
        let y0 = (self.y - c.radius_y as i32).max(0);
        let y1 = (self.y + c.radius_y as i32).min(tm.height as i32 - 1);
        if x0 > x1 || y0 > y1 {
            return false;
        }
        let beam = self.kind.beam_synced();
        for y in y0 as u32..=y1 as u32 {
            for x in x0 as u32..=x1 as u32 {
                if beam {
                    // Drawn within the last `persistence_t` T-states (this
                    // frame, or the end of the previous one).
                    let pt = tm.pixel_t(x, y);
                    let age = if pt <= t { t - pt } else { t + tm.frame_t - pt };
                    if age >= c.persistence_t.max(1) {
                        continue;
                    }
                }
                if bright(x, y) {
                    return true;
                }
            }
        }
        false
    }

    /// A port read at video T-state `t` of the frame. `Some` if the gun
    /// drives bits of this port; merge them with [`PortBits::apply`]. The
    /// machine must have drawn the picture up to `t` first. For the AUX
    /// socket use [`ay_port_a`](Self::ay_port_a) instead.
    pub fn port_read(&self, port: u16, t: u32, pixel_at: &dyn Fn(usize, usize) -> u32) -> Option<PortBits> {
        let row = |a: u16| port & 1 == 0 && port & (1 << a) == 0;
        let kempston = port & 0x20 == 0;
        match self.kind {
            LightGunKind::MagnumMic if port & 1 == 0 => {
                let active = self.trigger ^ self.light(t, pixel_at);
                Some(PortBits { mask: 0x40, value: if active { 0 } else { 0x40 } })
            }
            LightGunKind::DefenderKempston if kempston => {
                let v = if self.trigger { 0 } else { 0x08 } | if self.light(t, pixel_at) { 0x10 } else { 0 };
                Some(PortBits { mask: 0xFF, value: v })
            }
            LightGunKind::StackRifle if port as u8 == 0xDF => {
                let mut v = 0xFF;
                if self.trigger {
                    v &= !0x02;
                }
                if self.light(t, pixel_at) {
                    v &= !0x10;
                }
                Some(PortBits { mask: 0xFF, value: v })
            }
            LightGunKind::GunstickSinclair1 | LightGunKind::GunstickSinclair2 => {
                let (a, fire, down) =
                    if self.kind == LightGunKind::GunstickSinclair1 { (12, 0x01, 0x04) } else { (11, 0x10, 0x04) };
                if !row(a) {
                    return None;
                }
                let mask = if self.trigger { fire } else { 0 } | if self.light(t, pixel_at) { down } else { 0 };
                Some(PortBits { mask, value: 0 })
            }
            LightGunKind::GunstickKempston if kempston => {
                let v = if self.trigger { 0x10 } else { 0 } | if self.light(t, pixel_at) { 0x04 } else { 0 };
                Some(PortBits { mask: 0xFF, value: v })
            }
            _ => None,
        }
    }

    /// AY register 14 (I/O port A) read at `t`, for the AUX-socket guns.
    pub fn ay_port_a(&self, t: u32, pixel_at: &dyn Fn(usize, usize) -> u32) -> Option<PortBits> {
        (self.kind == LightGunKind::Aux).then(|| {
            let v = if self.light(t, pixel_at) { 0x10 } else { 0 } | if self.trigger { 0 } else { 0x20 };
            PortBits { mask: 0x30, value: v }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFD7_D7D7;
    const BLUE: u32 = 0xFF00_00D7;
    const BLACK: u32 = 0xFF00_0000;

    /// A black screen with a white 8x8 block at paper character (10, 5):
    /// framebuffer x 128..136, y 88..96.
    fn screen(x: usize, y: usize) -> u32 {
        if (128..136).contains(&x) && (88..96).contains(&y) { WHITE } else { BLACK }
    }

    /// Sweep the beam through a frame, sampling the light every 8 T (a
    /// polling loop), and return the T-states where it was seen.
    fn sweep(gun: &LightGun, port: u16) -> Vec<u32> {
        (0..69888).step_by(8).filter(|&t| gun.port_read(port, t, &screen).unwrap().value & 0x10 != 0).collect()
    }

    #[test]
    fn beam_timing() {
        let tm = BeamTiming::ZX48;
        assert_eq!(tm.origin_t, 3560);
        assert_eq!(tm.pixel_t(48, 48), 14336);
        assert_eq!(tm.beam(14336), (48, 48));
        assert_eq!(tm.beam(14336 + 224 + 5), (58, 49));
        assert_eq!(BeamTiming::ZX128.pixel_t(48, 48), 14362);
    }

    #[test]
    fn beam_gun_sees_the_target_when_the_beam_passes() {
        let mut gun = LightGun::new(LightGunKind::DefenderKempston, BeamTiming::ZX48);
        gun.set_aim(131, 91, false);
        let seen = sweep(&gun, 0x1F);
        assert!(!seen.is_empty());
        // First light: the top line of the spot (y = 90) at its left edge (x = 129).
        let first = BeamTiming::ZX48.pixel_t(129, 90);
        assert!(seen[0] >= first && seen[0] < first + 8, "{} vs {first}", seen[0]);
        // Last: one persistence after the bottom line's right edge (y 92, x 133).
        let last = BeamTiming::ZX48.pixel_t(133, 92) + 224;
        assert!(*seen.last().unwrap() < last && *seen.last().unwrap() >= last - 8);
        // Not lit outside lines 90-93.
        let (_, y0) = BeamTiming::ZX48.beam(seen[0]);
        let (_, y1) = BeamTiming::ZX48.beam(*seen.last().unwrap());
        assert!(y0 == 90 && y1 <= 93, "{y0} {y1}");
        // Released trigger reads bit 3 = 1, pressed 0; nothing else set.
        let v = gun.port_read(0x1F, 0, &screen).unwrap().value;
        assert_eq!(v, 0x08);
        gun.set_aim(131, 91, true);
        assert_eq!(gun.port_read(0x1F, 0, &screen).unwrap().value, 0x00);
        assert_eq!(gun.port_read(0xDF, 0, &screen).map(|b| b.mask), Some(0xFF), "A5 low");
        assert_eq!(gun.port_read(0xFE, 0, &screen), None);
    }

    #[test]
    fn aimed_at_black_sees_nothing() {
        let mut gun = LightGun::new(LightGunKind::DefenderKempston, BeamTiming::ZX48);
        gun.set_aim(60, 60, false);
        assert!(sweep(&gun, 0x1F).is_empty());
        gun.set_aim(-50, 2000, false);
        assert!(sweep(&gun, 0x1F).is_empty());
    }

    #[test]
    fn magnum_mic_xors_trigger_and_light() {
        let mut gun = LightGun::new(LightGunKind::MagnumMic, BeamTiming::ZX48);
        gun.set_aim(131, 91, false);
        let lit = BeamTiming::ZX48.pixel_t(131, 91) + 2;
        let dark = 30000;
        let ear = |g: &LightGun, t| g.port_read(0xFEFE, t, &screen).unwrap().apply(0xFF) & 0x40;
        assert_eq!(ear(&gun, dark), 0x40);
        assert_eq!(ear(&gun, lit), 0x00);
        gun.set_aim(131, 91, true);
        assert_eq!(ear(&gun, dark), 0x00);
        assert_eq!(ear(&gun, lit), 0x40);
        assert_eq!(gun.port_read(0x00FF, lit, &screen), None);
    }

    #[test]
    fn stack_and_aux() {
        let mut stack = LightGun::new(LightGunKind::StackRifle, BeamTiming::ZX48);
        stack.set_aim(131, 91, true);
        let lit = BeamTiming::ZX48.pixel_t(131, 91) + 2;
        assert_eq!(stack.port_read(0xFFDF, lit, &screen).unwrap().value, !0x02 & !0x10);
        assert_eq!(stack.port_read(0xFFDF, 100, &screen).unwrap().value, 0xFD);
        assert_eq!(stack.port_read(0x001F, lit, &screen), None);
        let mut aux = LightGun::new(LightGunKind::Aux, BeamTiming::ZX128);
        aux.set_aim(131, 91, false);
        let lit = BeamTiming::ZX128.pixel_t(131, 91) + 2;
        assert_eq!(aux.ay_port_a(lit, &screen), Some(PortBits { mask: 0x30, value: 0x30 }));
        assert_eq!(aux.ay_port_a(100, &screen).unwrap().apply(0xFF), 0xEF);
        assert_eq!(aux.port_read(0xFFFD, lit, &screen), None);
    }

    #[test]
    fn gunstick_sees_white_any_time() {
        let mut gun = LightGun::new(LightGunKind::GunstickSinclair1, BeamTiming::ZX48);
        gun.set_aim(131, 91, true);
        // Keys 6-0 row: fire = key 0 (bit 0), light = key 8 (bit 2), active low.
        let b = gun.port_read(0xEFFE, 100, &screen).unwrap();
        assert_eq!(b.apply(0xFF), 0xFA);
        assert_eq!(gun.port_read(0xF7FE, 100, &screen), None, "other row");
        // The 1-5 socket: fire = key 5 (bit 4), light = key 3 (bit 2).
        let mut g2 = LightGun::new(LightGunKind::GunstickSinclair2, BeamTiming::ZX48);
        g2.set_aim(131, 91, false);
        assert_eq!(g2.port_read(0xF7FE, 100, &screen).unwrap().apply(0xFF), 0xFB);
        // Blue is not bright enough for the Gunstick; it is for a beam gun.
        let blue = |_: usize, _: usize| BLUE;
        assert_eq!(g2.port_read(0xF7FE, 100, &blue).unwrap().apply(0xFF), 0xFF);
        let mut k = LightGun::new(LightGunKind::GunstickKempston, BeamTiming::ZX48);
        k.set_aim(131, 91, true);
        assert_eq!(k.port_read(0x001F, 0, &screen).unwrap().value, 0x14);
        let mut beam = LightGun::new(LightGunKind::DefenderKempston, BeamTiming::ZX48);
        beam.set_aim(131, 91, false);
        let t = BeamTiming::ZX48.pixel_t(131, 91) + 1;
        assert!(beam.light(t, &blue));
    }

    #[test]
    fn persistence_wraps_into_next_frame() {
        let mut gun = LightGun::new(LightGunKind::DefenderKempston, BeamTiming::ZX48);
        let white = |_: usize, _: usize| WHITE;
        // Bottom-right corner, drawn at the very end of the frame.
        gun.set_aim(351, 295, false);
        gun.set_config(LightGunConfig { radius_x: 0, radius_y: 0, persistence_t: 600, threshold: 0.5 });
        let pt = BeamTiming::ZX48.pixel_t(351, 295);
        assert!(pt + 600 > 69888);
        assert!(gun.light(pt + 10, &white));
        assert!(gun.light((pt + 500) - 69888, &white));
        assert!(!gun.light((pt + 700) - 69888, &white));
    }
}
