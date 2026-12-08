//! Glimmerwood, the built-in demo game (Help > Play Glimmerwood, hidden
//! `--play-glimmerwood`).
//!
//! The tape is the Game Kit showcase (`games/showcase` in the repository),
//! built into the binary. Playing it powers on a 128K (so the AY plays the
//! music) and loads the tape like an opened file, with fast loading,
//! auto-play and full speed while it loads.

use crate::config::Config;

/// The game's turbo-loading tape.
pub const TAPE: &[u8] = include_bytes!("../../../games/showcase/glimmerwood.tzx");
pub const NAME: &str = "glimmerwood.tzx";
pub const TITLE: &str = "Glimmerwood";
/// The 128K: the game plays its AY music there.
pub const MODEL: zx::Model = zx::Model::Spectrum128k;
pub const ABOUT: &str = "Glimmerwood: an original 48K/128K game made with Ferrite's Game Kit. Pip the firefly \
                         relights the lanterns of eight night gardens; AY music on the 128K.";

/// The game's own manifest: its `[controls]` are what the Controls tab
/// and the start-of-game hint show.
const MANIFEST: &str = include_str!("../../../games/showcase/ferrite-game.toml");

/// Glimmerwood for the Controls tab: its title and controls.
pub fn game() -> crate::ui::controls::Game {
    let controls = zx_pack::Manifest::parse(MANIFEST).map(|m| m.controls).unwrap_or_default();
    crate::ui::controls::Game::Manifest { title: TITLE.into(), controls }
}

/// The tape settings the demo turns on: loading traps for the standard
/// blocks, the tape starting and stopping by itself, and full speed while
/// the turbo blocks play in real time.
pub fn tape_settings(cfg: &mut Config) {
    cfg.tape.fast_load = true;
    cfg.tape.auto_play = true;
    cfg.tape.auto_fast_forward = true;
}

/// The title page is up: its tagline row (row 6, columns 3-27) is all
/// INK 5 on PAPER 0. The loading screen does not look like this.
pub fn title_up(peek: impl Fn(u16) -> u8) -> bool {
    let row = 0x5800 + 6 * 32;
    (row + 3..=row + 27).all(|a| peek(a) == 0x05)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::emu::tests::{spawn, wait_for};
    use crate::emu::{Command, DebugView, EmuSettings, Status};
    use crate::ui::{Action, Ui};

    /// Help > Play Glimmerwood on a 48K with fast loading off: the action
    /// turns the tape settings on, the machine becomes a 128K and the
    /// game's title page comes up, faster than real time (the turbo
    /// blocks play at full speed).
    #[test]
    fn play_glimmerwood_reaches_the_title_on_a_128k() {
        assert!(TAPE.starts_with(b"ZXTape!\x1a"), "{NAME} is a TZX");
        let mut cfg = Config::default();
        cfg.tape.fast_load = false;
        cfg.tape.auto_fast_forward = false;
        let h = spawn(&cfg);
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        wait_for(&h, "boot", 20.0, |s| s.frame > 60);
        assert_eq!(h.status().model, zx::Model::Spectrum48k);

        // The menu item (the same call the menu makes).
        let mut ui = Ui::new();
        let mut actions = Vec::new();
        ui.play_demo(&mut cfg, &mut actions);
        assert_eq!(actions, vec![Action::PlayDemo]);
        assert!(cfg.tape.fast_load && cfg.tape.auto_play && cfg.tape.auto_fast_forward);

        // What the app does with it: apply the changed settings, then
        // Action::PlayDemo (power on the 128K, load the tape's bytes).
        let t0 = Instant::now();
        h.send(Command::SetOptions(cfg.machine_options()));
        h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        h.send(Command::SetModel(MODEL));
        h.send(Command::LoadFile { name: NAME.into(), data: TAPE.to_vec() });

        let up = |s: &Status| s.debug.as_ref().is_some_and(|d| title_up(|a| d.mem[a as usize]));
        let st = wait_for(&h, "the Glimmerwood title", 120.0, up);
        let wall = t0.elapsed().as_secs_f64();
        let emulated = st.frame as f64 / MODEL.frame_hz();
        eprintln!("glimmerwood: title at frame {} ({emulated:.1} s emulated) after {wall:.1} s", st.frame);
        assert_eq!(st.model, zx::Model::Spectrum128k);
        assert!(st.frame > 100, "frame {}: the title came up before the tape loaded", st.frame);
        assert!(wall < emulated * 0.75, "no fast-forward while loading: {wall:.1} s for {emulated:.1} s");
    }
}
