//! What is set for the game now loaded (UX.md §10.3 rules 4 to 6, §11
//! U1-15): the library's fixes and joystick, hardware options detection
//! turned on, offers the user accepted, the machine a tape or a library
//! game needs, and what the user keeps for the game. Each change remembers
//! the user's own value and where it came from, so:
//! - the saved settings keep the user's values (`defaults`);
//! - the next game starts from them again (`next_game`);
//! - the status bar's machine chip lists each change with an undo.
//!
//! A setting the user changes themselves stops being the game's: their
//! value is theirs (`user_changed`). With "Remember for this game" on, it
//! is the game's instead, and the game's settings (add-ons, machine,
//! joysticks, the mouse and its buttons, the gamepad buttons) are kept in
//! the per-game memory (`GameMemory`, in the data directory, never the
//! settings file) and come back when the game is opened again.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Joystick};

/// A setting that may be set for one game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Setting {
    /// The machine (start-up model in the settings).
    Model,
    AyOn48k,
    TurboSound,
    Specdrum,
    Covox,
    Ulaplus,
    KempstonMouse,
    Issue2,
    LateTimings,
    /// What gamepads act as.
    GamepadJoystick,
    /// What the arrow keys act as.
    KeyboardJoystick,
    /// The mouse steers the joystick (U1-17).
    MouseJoystick,
    /// What the mouse buttons do (`input/bindings.rs`).
    MouseButtons,
    /// What the gamepad buttons do.
    PadButtons,
}

/// A setting's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Joystick(Joystick),
    Model(String),
    /// Button bindings: button name to target name.
    Map(BTreeMap<String, String>),
}

impl Setting {
    pub const ALL: [Setting; 14] = [
        Setting::Model,
        Setting::AyOn48k,
        Setting::TurboSound,
        Setting::Specdrum,
        Setting::Covox,
        Setting::Ulaplus,
        Setting::KempstonMouse,
        Setting::Issue2,
        Setting::LateTimings,
        Setting::GamepadJoystick,
        Setting::KeyboardJoystick,
        Setting::MouseJoystick,
        Setting::MouseButtons,
        Setting::PadButtons,
    ];

    pub fn get(self, c: &Config) -> Value {
        use Setting::*;
        match self {
            Model => Value::Model(c.machine.model.clone()),
            AyOn48k => Value::Bool(c.machine.ay_on_48k),
            TurboSound => Value::Bool(c.machine.turbosound),
            Specdrum => Value::Bool(c.machine.specdrum),
            Covox => Value::Bool(c.machine.covox),
            Ulaplus => Value::Bool(c.machine.ulaplus),
            KempstonMouse => Value::Bool(c.input.kempston_mouse),
            Issue2 => Value::Bool(c.machine.issue2),
            LateTimings => Value::Bool(c.machine.late_timings),
            GamepadJoystick => Value::Joystick(c.input.gamepad_default),
            KeyboardJoystick => Value::Joystick(c.input.keyboard_joystick),
            MouseJoystick => Value::Bool(c.input.mouse_joystick),
            MouseButtons => Value::Map(c.input.mouse_buttons.clone()),
            PadButtons => Value::Map(c.input.pad_buttons.clone()),
        }
    }

    /// Set the value (the Kempston mouse and the mouse joystick exclude
    /// each other, as in the Input menu).
    pub fn set(self, c: &mut Config, v: &Value) {
        use Setting::*;
        match (self, v) {
            (Model, Value::Model(m)) => c.machine.model = m.clone(),
            (AyOn48k, Value::Bool(b)) => c.machine.ay_on_48k = *b,
            (TurboSound, Value::Bool(b)) => c.machine.turbosound = *b,
            (Specdrum, Value::Bool(b)) => c.machine.specdrum = *b,
            (Covox, Value::Bool(b)) => c.machine.covox = *b,
            (Ulaplus, Value::Bool(b)) => c.machine.ulaplus = *b,
            (KempstonMouse, Value::Bool(b)) => {
                c.input.kempston_mouse = *b;
                if *b {
                    c.input.mouse_joystick = false;
                }
            }
            (MouseJoystick, Value::Bool(b)) => {
                c.input.mouse_joystick = *b;
                if *b {
                    c.input.kempston_mouse = false;
                }
            }
            (Issue2, Value::Bool(b)) => c.machine.issue2 = *b,
            (LateTimings, Value::Bool(b)) => c.machine.late_timings = *b,
            (GamepadJoystick, Value::Joystick(j)) => c.input.gamepad_default = *j,
            (KeyboardJoystick, Value::Joystick(j)) => c.input.keyboard_joystick = *j,
            (MouseButtons, Value::Map(m)) => c.input.mouse_buttons = m.clone(),
            (PadButtons, Value::Map(m)) => c.input.pad_buttons = m.clone(),
            _ => debug_assert!(false, "{self:?} = {v:?}"),
        }
    }

    pub fn label(self) -> &'static str {
        use Setting::*;
        match self {
            Model => "Machine",
            AyOn48k => "AY sound chip",
            TurboSound => "TurboSound (two AYs)",
            Specdrum => "SpecDrum (drums)",
            Covox => "Covox (samples)",
            Ulaplus => "ULAplus (64 colours)",
            KempstonMouse => "Kempston mouse",
            Issue2 => "Issue 2 keyboard",
            LateTimings => "Late ULA timings",
            GamepadJoystick => "Gamepads act as",
            KeyboardJoystick => "Arrow keys act as",
            MouseJoystick => "Mouse joystick",
            MouseButtons => "Mouse buttons",
            PadButtons => "Gamepad buttons",
        }
    }

    /// The name in the per-game memory.
    pub fn id(self) -> &'static str {
        use Setting::*;
        match self {
            Model => "model",
            AyOn48k => "ay_on_48k",
            TurboSound => "turbosound",
            Specdrum => "specdrum",
            Covox => "covox",
            Ulaplus => "ulaplus",
            KempstonMouse => "kempston_mouse",
            Issue2 => "issue2",
            LateTimings => "late_timings",
            GamepadJoystick => "gamepad_joystick",
            KeyboardJoystick => "keyboard_joystick",
            MouseJoystick => "mouse_joystick",
            MouseButtons => "mouse_buttons",
            PadButtons => "pad_buttons",
        }
    }

    pub fn from_id(id: &str) -> Option<Setting> {
        Setting::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Read a value saved by [`Value::encode`] (of this setting's kind).
    pub fn decode(self, text: &str) -> Option<Value> {
        Some(match Setting::get(self, &Config::default()) {
            Value::Bool(_) => Value::Bool(match text {
                "on" => true,
                "off" => false,
                _ => return None,
            }),
            Value::Joystick(_) => Value::Joystick(Joystick::ALL.into_iter().find(|j| format!("{j:?}") == text)?),
            Value::Model(_) => Value::Model(zx::Model::from_id(text)?.id().to_string()),
            Value::Map(_) => Value::Map(
                text.split(';')
                    .filter(|e| !e.is_empty())
                    .map(|e| e.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                    .collect::<Option<_>>()?,
            ),
        })
    }
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Bool(true) => "on".into(),
            Value::Bool(false) => "off".into(),
            Value::Joystick(j) => j.label().split(" (").next().unwrap_or("").to_string(),
            Value::Model(m) => zx::Model::from_id(m).map_or_else(|| m.clone(), |m| zx::short_name(m).to_string()),
            Value::Map(m) if m.is_empty() => "the defaults".into(),
            Value::Map(m) => {
                let label = |t: &String| crate::input::bindings::Target::parse(t).map_or(t.clone(), |t| t.label());
                m.iter().map(|(k, t)| format!("{k}: {}", label(t))).collect::<Vec<_>>().join(", ")
            }
        }
    }

    /// The saved form (per-game memory).
    pub fn encode(&self) -> String {
        match self {
            Value::Bool(b) => if *b { "on" } else { "off" }.into(),
            Value::Joystick(j) => format!("{j:?}"),
            Value::Model(m) => m.clone(),
            Value::Map(m) => m.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";"),
        }
    }
}

/// Where a change came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The library's record (ZXDB) for the game.
    Library,
    /// Detection found it (the evidence).
    Detected(String),
    /// The user accepted Ferrite's offer (what it said).
    Accepted(String),
    /// The game itself says so (a project's manifest, the demo).
    Game(String),
    /// The user set it for this game ("Remember for this game").
    Yours,
}

impl Source {
    pub fn icon(&self) -> &'static str {
        match self {
            Source::Library => "📚",
            Source::Detected(_) | Source::Accepted(_) => "✨",
            Source::Game(_) => "📁",
            Source::Yours => "📌",
        }
    }

    pub fn text(&self) -> String {
        match self {
            Source::Library => "the library's record (ZXDB)".into(),
            Source::Detected(why) if why.is_empty() => "detected".into(),
            Source::Detected(why) => format!("detected: {why}"),
            Source::Accepted(what) if what.is_empty() => "you accepted the offer".into(),
            Source::Accepted(what) => format!("you turned it on: {what}"),
            Source::Game(what) => what.clone(),
            Source::Yours => "you, for this game".into(),
        }
    }
}

/// One change made for the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub setting: Setting,
    pub source: Source,
    /// The user's value, to go back to.
    pub mine: Value,
}

/// The current game's changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameScope {
    /// The game (its file or title), if one is loaded.
    pub game: Option<String>,
    /// Its key in the per-game memory: the ZXDB id, the project path or
    /// the file's content hash (U1-16).
    pub key: Option<String>,
    /// Other keys of the same game, looked up after `key` and kept with
    /// it: the file name (the other side of a tape, a profile from before
    /// content hashes).
    pub aliases: Vec<String>,
    /// "Remember for this game": the user's changes are the game's, and
    /// the game's settings are kept in the per-game memory.
    pub remember: bool,
    pub changes: Vec<Change>,
}

impl GameScope {
    /// Set `s` to `v` in `cfg` for this game only (and whatever it
    /// switches off with it: the mouse modes exclude each other).
    pub fn set(&mut self, cfg: &mut Config, s: Setting, v: Value, source: Source) {
        let before = cfg.clone();
        s.set(cfg, &v);
        self.record(&before, cfg, &source);
    }

    /// Note the settings that differ between `before` and `now` as the
    /// game's; those back at the user's value are no change.
    fn record(&mut self, before: &Config, now: &Config, source: &Source) {
        for t in Setting::ALL {
            if t.get(before) == t.get(now) {
                continue;
            }
            match self.changes.iter_mut().find(|c| c.setting == t) {
                Some(c) => c.source = source.clone(),
                None => self.changes.push(Change { setting: t, source: source.clone(), mine: t.get(before) }),
            }
        }
        self.changes.retain(|c| c.setting.get(now) != c.mine);
    }

    /// The settings with the user's own values (what is saved).
    pub fn defaults(&self, cfg: &Config) -> Config {
        let mut c = cfg.clone();
        for ch in &self.changes {
            ch.setting.set(&mut c, &ch.mine);
        }
        c
    }

    /// Put one setting back to the user's value.
    pub fn undo(&mut self, cfg: &mut Config, s: Setting) {
        if let Some(i) = self.changes.iter().position(|c| c.setting == s) {
            let c = self.changes.remove(i);
            s.set(cfg, &c.mine);
        }
    }

    /// Everything back to the user's values ("Reset to my defaults"). The
    /// machine too (the caller switches it).
    pub fn reset(&mut self, cfg: &mut Config) {
        for c in self.changes.drain(..).rev() {
            c.setting.set(cfg, &c.mine);
        }
    }

    /// Another game is loading (`key`: its per-game memory key): its
    /// predecessor's changes are undone. The running machine is left as it
    /// is (the load sets its own, as a machine switched for a tape is);
    /// the start-up machine is the user's again. False when it is the same
    /// game (another side of the tape).
    pub fn next_game(&mut self, cfg: &mut Config, game: &str, key: Option<String>) -> bool {
        if self.is_this_game(game) {
            return false;
        }
        self.game = Some(game.to_string());
        self.key = key;
        self.aliases.clear();
        self.remember = false;
        self.reset(cfg);
        true
    }

    /// The user changed settings themselves (`old` to `new`). They are
    /// theirs, or the game's with "Remember for this game" on (the saved
    /// settings keep the old value).
    pub fn user_changed(&mut self, old: &Config, new: &Config) {
        if self.remember && self.game.is_some() {
            self.record(old, new, &Source::Yours);
        } else {
            self.changes.retain(|c| c.setting.get(old) == c.setting.get(new));
        }
    }

    /// The user set `s` themselves (outside the settings the UI edits,
    /// e.g. the machine): it is theirs.
    pub fn forget(&mut self, s: Setting) {
        self.changes.retain(|c| c.setting != s);
    }

    /// `name` (a tape, a file) is the game loaded now.
    pub fn is_this_game(&self, name: &str) -> bool {
        self.game.as_deref().is_some_and(|g| same_game(g, name))
    }

    pub fn source_of(&self, s: Setting) -> Option<&Source> {
        self.changes.iter().find(|c| c.setting == s).map(|c| &c.source)
    }

    /// What the per-game memory keeps: the game's settings now.
    pub fn profile(&self, cfg: &Config) -> Profile {
        self.changes.iter().map(|c| (c.setting.id().to_string(), c.setting.get(cfg).encode())).collect()
    }

    /// The game's remembered settings, applied (as the user's for this
    /// game); "Remember" stays on. The remembered machine, if any.
    pub fn recall(&mut self, cfg: &mut Config, p: &Profile) -> Option<zx::Model> {
        self.remember = true;
        let mut model = None;
        for (id, text) in p {
            let Some(s) = Setting::from_id(id) else { continue };
            let Some(v) = s.decode(text) else { continue };
            if let Value::Model(m) = &v {
                model = zx::Model::from_id(m);
            }
            self.set(cfg, s, v, Source::Yours);
        }
        model
    }
}

/// One game's remembered settings: setting id to value.
pub type Profile = BTreeMap<String, String>;

/// The per-game memory: `games.toml` in the data directory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameMemory {
    #[serde(default)]
    pub games: BTreeMap<String, Profile>,
}

impl GameMemory {
    pub fn path() -> Option<std::path::PathBuf> {
        crate::config::project_dirs().map(|d| d.data_dir().join("games.toml"))
    }

    /// The memory at `path` (empty if missing or unreadable).
    pub fn load(path: &Path) -> GameMemory {
        std::fs::read_to_string(path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    /// Keep `scope`'s game: true when the memory changed.
    pub fn keep(&mut self, scope: &GameScope, cfg: &Config) -> bool {
        let Some(key) = &scope.key else { return false };
        let keys = std::iter::once(key).chain(&scope.aliases);
        if scope.remember {
            let p = scope.profile(cfg);
            let mut changed = false;
            for k in keys {
                if self.games.get(k) != Some(&p) {
                    self.games.insert(k.clone(), p.clone());
                    changed = true;
                }
            }
            changed
        } else {
            keys.fold(false, |changed, k| self.games.remove(k).is_some() || changed)
        }
    }

    /// The profile under the first of `keys` that has one.
    pub fn find<'a>(&self, keys: impl IntoIterator<Item = &'a String>) -> Option<&Profile> {
        keys.into_iter().find_map(|k| self.games.get(k))
    }
}

/// The per-game memory key of a file's contents: survives a rename
/// (FNV-1a, 64 bits).
pub fn content_key(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("hash:{h:016x}")
}

/// The per-game memory key of a file: its name without the extension and
/// a side marker (both sides of a tape are one game).
pub fn file_key(name: &str) -> String {
    format!("file:{}", game_base(name))
}

/// Two names of the same game: the same name once the extension and a
/// side or part marker are gone ("Elite (Side B).tzx", "elite-a.tap").
pub fn same_game(a: &str, b: &str) -> bool {
    game_base(a) == game_base(b)
}

fn game_base(s: &str) -> String {
    let s = s.rsplit(['/', '\\']).next().unwrap_or(s);
    let s = s.rsplit_once('.').map_or(s, |(b, _)| b).to_lowercase();
    let mut t = s.trim().to_string();
    for marker in ["(side a)", "(side b)", "(side 1)", "(side 2)", "side a", "side b", "side 1", "side 2"] {
        if let Some(x) = t.strip_suffix(marker) {
            t = x.trim().to_string();
        }
    }
    for sep in ['-', '_', ' '] {
        for part in ["a", "b", "1", "2", "3", "4"] {
            if let Some(x) = t.strip_suffix(&format!("{sep}{part}")) {
                return x.trim().to_string();
            }
        }
    }
    t
}

/// The machine and its add-ons in a few words: "48K + AY + mouse".
pub fn chip_text(model: zx::Model, cfg: &Config, light_gun: bool) -> String {
    let mut parts = vec![zx::short_name(model).to_string()];
    let m = &cfg.machine;
    if m.turbosound {
        parts.push("TurboSound".into());
    } else if m.ay_on_48k && model.is_48k_class() {
        parts.push("AY".into());
    }
    for (on, name) in [(m.specdrum, "SpecDrum"), (m.covox, "Covox"), (m.ulaplus, "ULAplus")] {
        if on {
            parts.push(name.into());
        }
    }
    if cfg.input.kempston_mouse {
        parts.push("mouse".into());
    } else if cfg.input.mouse_joystick {
        parts.push("mouse joystick".into());
    }
    if light_gun {
        parts.push("light gun".into());
    }
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library's fixes stay with the game: the saved settings keep the
    /// user's values, the next game starts from them, and the per-gamepad
    /// choices are never touched (H4).
    #[test]
    fn changes_stay_with_the_game() {
        let mut cfg = Config::default();
        cfg.input.gamepads.insert("Pad".into(), Joystick::Sinclair1);
        let mine = cfg.clone();
        let mut s = GameScope::default();
        s.next_game(&mut cfg, "Elite (Side A).tzx", Some(file_key("Elite (Side A).tzx")));
        s.set(&mut cfg, Setting::AyOn48k, Value::Bool(true), Source::Library);
        s.set(&mut cfg, Setting::GamepadJoystick, Value::Joystick(Joystick::Cursor), Source::Library);
        s.set(&mut cfg, Setting::Model, Value::Model("128k".into()), Source::Library);
        assert!(cfg.machine.ay_on_48k && cfg.input.gamepad_default == Joystick::Cursor);
        assert_eq!(s.defaults(&cfg), mine, "saved: the user's values");
        assert_eq!(cfg.input.gamepads.get("Pad"), Some(&Joystick::Sinclair1));
        // Side B is the same game: nothing undone.
        assert!(!s.next_game(&mut cfg, "elite (side b).tzx", None));
        assert!(cfg.machine.ay_on_48k);
        // Another game: back to the user's values.
        s.next_game(&mut cfg, "Manic Miner.tap", None);
        assert_eq!(cfg, mine);
        assert!(s.changes.is_empty());
        // The user picks a machine while a game's is set: theirs.
        s.set(&mut cfg, Setting::Model, Value::Model("128k".into()), Source::Library);
        let old = cfg.clone();
        cfg.machine.model = "plus2a".into();
        s.user_changed(&old, &cfg);
        assert!(s.changes.is_empty());
        assert_eq!(s.defaults(&cfg).machine.model, "plus2a");
    }

    #[test]
    fn undo_and_reset() {
        let mut cfg = Config::default();
        let mut s = GameScope::default();
        s.set(&mut cfg, Setting::Ulaplus, Value::Bool(true), Source::Detected("it wrote the palette".into()));
        s.set(&mut cfg, Setting::Specdrum, Value::Bool(true), Source::Accepted(String::new()));
        assert_eq!(s.source_of(Setting::Ulaplus).unwrap().text(), "detected: it wrote the palette");
        s.undo(&mut cfg, Setting::Ulaplus);
        assert!(!cfg.machine.ulaplus && cfg.machine.specdrum);
        s.reset(&mut cfg);
        assert!(!cfg.machine.specdrum && s.changes.is_empty());
        // Setting the user's own value again is no change.
        s.set(&mut cfg, Setting::Covox, Value::Bool(false), Source::Library);
        assert!(s.changes.is_empty());
    }

    #[test]
    fn chip_and_names() {
        let mut cfg = Config::default();
        cfg.machine.ay_on_48k = true;
        cfg.input.kempston_mouse = true;
        assert_eq!(chip_text(zx::Model::Spectrum48k, &cfg, false), "48K + AY + mouse");
        assert!(!chip_text(zx::Model::Spectrum128k, &cfg, false).contains("AY"), "built in");
        assert!(same_game("games/Elite-A.tzx", "elite-b.tzx"));
        assert!(!same_game("Elite.tzx", "Exolon.tzx"));
    }

    /// "Remember for this game": the user's changes (the mouse buttons
    /// here) are the game's; the saved settings keep theirs; the memory
    /// brings them back when the game opens again, and forgets them when
    /// Remember is turned off.
    #[test]
    fn remembered_per_game() {
        let mut cfg = Config::default();
        let mine = cfg.clone();
        let mut s = GameScope::default();
        let mut mem = GameMemory::default();
        s.next_game(&mut cfg, "Exolon.tzx", Some(file_key("Exolon.tzx")));
        s.set(&mut cfg, Setting::AyOn48k, Value::Bool(true), Source::Accepted(String::new()));
        assert!(!mem.keep(&s, &cfg), "nothing kept without Remember");
        s.remember = true;
        let old = cfg.clone();
        cfg.input.mouse_buttons.insert("right".into(), "rewind_frame".into());
        cfg.input.mouse_joystick = true;
        s.user_changed(&old, &cfg);
        assert_eq!(s.source_of(Setting::MouseButtons), Some(&Source::Yours));
        assert_eq!(s.defaults(&cfg), mine, "the saved settings stay the user's");
        assert!(mem.keep(&s, &cfg) && !mem.keep(&s, &cfg), "kept once");
        // The memory's file round-trips.
        let text = toml::to_string(&mem).unwrap();
        let mem: GameMemory = toml::from_str(&text).unwrap();
        // Another game, then this one again (the other side).
        s.next_game(&mut cfg, "Manic Miner.tap", Some(file_key("Manic Miner.tap")));
        assert_eq!(cfg, mine);
        s.next_game(&mut cfg, "Exolon (Side B).tzx", Some(file_key("Exolon (Side B).tzx")));
        let p = mem.games.get(s.key.as_ref().unwrap()).expect("one key for both sides");
        assert_eq!(s.recall(&mut cfg, p), None);
        assert!(s.remember && cfg.machine.ay_on_48k && cfg.input.mouse_joystick);
        assert_eq!(cfg.input.mouse_buttons.get("right").map(String::as_str), Some("rewind_frame"));
        assert_eq!(s.defaults(&cfg), mine);
        // Remember off: forgotten.
        let mut mem = mem;
        s.remember = false;
        assert!(mem.keep(&s, &cfg) && mem.games.is_empty());
    }

    /// U1-16: a file is known by its contents (a renamed copy finds its
    /// profile), and by its name too (the other side, older profiles).
    #[test]
    fn profiles_by_content_and_name() {
        let mut cfg = Config::default();
        let mut s = GameScope::default();
        let mut mem = GameMemory::default();
        let tape = b"a tape's bytes".to_vec();
        let key = content_key(&tape);
        assert!(key.starts_with("hash:") && key != content_key(b"another tape"));
        s.next_game(&mut cfg, "Exolon.tzx", Some(key.clone()));
        s.aliases.push(file_key("Exolon.tzx"));
        s.remember = true;
        s.set(&mut cfg, Setting::AyOn48k, Value::Bool(true), Source::Yours);
        assert!(mem.keep(&s, &cfg));
        assert_eq!(mem.games.len(), 2, "under both keys");
        // Renamed: the contents find it.
        assert!(mem.find([&key, &file_key("exolon-renamed.tzx")]).is_some());
        // The other side: the name finds it.
        assert!(mem.find([&content_key(b"side b"), &file_key("Exolon (Side B).tzx")]).is_some());
        assert!(mem.find([&content_key(b"side b"), &file_key("Manic Miner.tap")]).is_none());
        s.remember = false;
        assert!(mem.keep(&s, &cfg) && mem.games.is_empty(), "forgotten under both");
    }

    #[test]
    fn values_round_trip() {
        let mut cfg = Config::default();
        cfg.machine.model = "plus3".into();
        cfg.input.gamepad_default = Joystick::Sinclair2;
        cfg.machine.ulaplus = true;
        for s in Setting::ALL {
            let v = s.get(&cfg);
            assert_eq!(s.decode(&v.encode()), Some(v), "{s:?}");
            assert_eq!(Setting::from_id(s.id()), Some(s));
        }
        assert_eq!(Setting::Model.decode("zx81"), None);
    }

    /// Turning the Kempston mouse on for a game switches the mouse
    /// joystick off: both come back on undo.
    #[test]
    fn side_effects_are_undone_too() {
        let mut cfg = Config::default();
        cfg.input.mouse_joystick = true;
        let mut s = GameScope::default();
        s.set(&mut cfg, Setting::KempstonMouse, Value::Bool(true), Source::Library);
        assert!(!cfg.input.mouse_joystick && s.changes.len() == 2);
        s.reset(&mut cfg);
        assert!(cfg.input.mouse_joystick && !cfg.input.kempston_mouse);
    }
}
