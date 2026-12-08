//! A session when there is no human player: S5's robot player plays the
//! game from its loaded state with the history recording, and the
//! history is saved as a replay (`.fzr`), as the studio's "Save replay"
//! would. The same seed plays the same session.

use zx::Model;
use zx_history::{History, Origin};
use zx_playtest::policy::{Player, Policy, View};
use zx_playtest::run::{Base, load, machine_for};
use zx_playtest::target::Target;
use zx_sweep::recorder::Recorder;
use zx_sweep::run::{Media, Settings};

/// What to play.
#[derive(Clone, Debug)]
pub struct Play {
    pub model: Model,
    pub policy: Policy,
    pub seed: u64,
    pub seconds: f64,
}

/// Load `t` and play it: the replay's bytes.
pub fn record(t: &Target, p: &Play) -> Result<Vec<u8>, String> {
    let base = load(t, p.model)?;
    record_from(t, &base, p)
}

/// Play from a loaded base.
pub fn record_from(t: &Target, base: &Base, p: &Play) -> Result<Vec<u8>, String> {
    let mut m = machine_for(p.model);
    let _ = m.load_file(&t.file_name, &t.data);
    m.load_state(&base.state)?;
    m.load_extras(&base.extras)?;
    let media = zx_history::Media { name: t.file_name.clone(), data: t.data.clone() };
    let mut h = History::new(zx_history::Settings { budget_bytes: 128 << 20, ..Default::default() });
    h.begin(&m, Origin::load(t.name.clone(), Some(media)));
    let s = Settings { play_s: p.seconds, shots_at: Vec::new(), host_cap_s: 1e9, ..Settings::default() };
    let mut rec = Recorder::new(&mut m, Media::Snapshot, &s);
    let mut player = Player::new(p.policy, p.seed, p.model, base.kit, t.world.as_ref());
    let mut playing = false;
    let mut audio = Vec::new();
    loop {
        let turn = rec.before_frame(&mut m);
        if turn.play {
            playing = true;
            if player.step(&mut m, turn, &View { new_screen: false, room: None }) {
                rec.pressed(turn);
            }
        } else if playing {
            player.release(&mut m);
            playing = false;
        }
        h.before_frame(&mut m);
        m.run_frame();
        h.after_run(&m);
        audio.clear();
        m.take_audio(&mut audio);
        if rec.after_frame(&mut m, &mut None) {
            break;
        }
    }
    player.release(&mut m);
    h.save_replay(&m, &format!("Ferrite study session ({}, seed {})", p.policy.id(), p.seed))
}
