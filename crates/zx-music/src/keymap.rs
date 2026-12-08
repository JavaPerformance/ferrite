//! The computer-keyboard piano (U6.1): keys to notes in the tracker
//! layout, fully rebindable, with presets. Keys are named as the studio's
//! keyboard reports them (`Z`, `S`, `Q`, `Num2`, `Comma`, `Backtick`, ...),
//! so this model has no UI dependency and the bindings save as text.

use std::fmt;

/// What a key does on the piano.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyAction {
    /// A note: semitones above C of the current octave (0..=35).
    Note(u8),
    /// A note off (`R--`).
    NoteOff,
    OctaveDown,
    OctaveUp,
}

impl fmt::Display for KeyAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyAction::Note(n) => write!(f, "note +{n}"),
            KeyAction::NoteOff => f.write_str("note off"),
            KeyAction::OctaveDown => f.write_str("octave down"),
            KeyAction::OctaveUp => f.write_str("octave up"),
        }
    }
}

/// The presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Pro Tracker style: the lower row (Z S X D C V G B H N J M) is an
    /// octave, continued by `, L . ; /`; the upper row (Q 2 W 3 E R 5 T 6
    /// Y 7 U, then I 9 O 0 P) the octave above. Note off on `` ` ``;
    /// octave on F1 / F2.
    ProTracker,
    /// Vortex Tracker style: the same two rows; note off on `A` (and
    /// `` ` ``); octave down / up on `-` / `=` (as the studio's tracker
    /// has always done).
    VortexTracker,
    /// A one-row piano as in music programs: A S D F G H J K L ; are the
    /// white keys from C, W E T Y U O P the black ones; Z / X octave.
    Musical,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::ProTracker, Preset::VortexTracker, Preset::Musical];

    pub fn name(self) -> &'static str {
        match self {
            Preset::ProTracker => "Pro Tracker style",
            Preset::VortexTracker => "Vortex Tracker style",
            Preset::Musical => "Musical typing (one row)",
        }
    }
}

/// Lower row of the two-row tracker layout (C..E of the next octave).
const LOWER: [&str; 17] = ["Z", "S", "X", "D", "C", "V", "G", "B", "H", "N", "J", "M", "Comma", "L", "Period", "Semicolon", "Slash"];
/// Upper row: an octave up (C..E two octaves up).
const UPPER: [&str; 17] = ["Q", "Num2", "W", "Num3", "E", "R", "Num5", "T", "Num6", "Y", "Num7", "U", "I", "Num9", "O", "Num0", "P"];

/// A key map: key name -> action. One action per key; a key bound again
/// moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMap {
    /// The preset it started from (edits keep the name, `edited` is set).
    pub preset: Preset,
    pub edited: bool,
    bindings: Vec<(String, KeyAction)>,
}

impl Default for KeyMap {
    fn default() -> Self {
        KeyMap::preset(Preset::VortexTracker)
    }
}

impl KeyMap {
    pub fn preset(p: Preset) -> KeyMap {
        let mut b: Vec<(String, KeyAction)> = Vec::new();
        let mut put = |k: &str, a: KeyAction| b.push((k.to_string(), a));
        match p {
            Preset::ProTracker | Preset::VortexTracker => {
                for (i, k) in LOWER.iter().enumerate() {
                    put(k, KeyAction::Note(i as u8));
                }
                for (i, k) in UPPER.iter().enumerate() {
                    put(k, KeyAction::Note(12 + i as u8));
                }
                if p == Preset::ProTracker {
                    put("Backtick", KeyAction::NoteOff);
                    put("F1", KeyAction::OctaveDown);
                    put("F2", KeyAction::OctaveUp);
                } else {
                    put("A", KeyAction::NoteOff);
                    put("Backtick", KeyAction::NoteOff);
                    put("Minus", KeyAction::OctaveDown);
                    put("Equals", KeyAction::OctaveUp);
                }
            }
            Preset::Musical => {
                let white = ["A", "S", "D", "F", "G", "H", "J", "K", "L", "Semicolon"];
                let steps = [0u8, 2, 4, 5, 7, 9, 11, 12, 14, 16];
                for (k, s) in white.iter().zip(steps) {
                    put(k, KeyAction::Note(s));
                }
                for (k, s) in [("W", 1u8), ("E", 3), ("T", 6), ("Y", 8), ("U", 10), ("O", 13), ("P", 15)] {
                    put(k, KeyAction::Note(s));
                }
                put("Backtick", KeyAction::NoteOff);
                put("Z", KeyAction::OctaveDown);
                put("X", KeyAction::OctaveUp);
            }
        }
        KeyMap { preset: p, edited: false, bindings: b }
    }

    /// The action of `key`, if bound.
    pub fn action(&self, key: &str) -> Option<KeyAction> {
        self.bindings.iter().find(|(k, _)| k == key).map(|&(_, a)| a)
    }

    /// The keys bound to `action`.
    pub fn keys_for(&self, action: KeyAction) -> Vec<&str> {
        self.bindings.iter().filter(|(_, a)| *a == action).map(|(k, _)| k.as_str()).collect()
    }

    /// Bind `key` to `action` (the key's old binding goes).
    pub fn bind(&mut self, key: &str, action: KeyAction) {
        self.bindings.retain(|(k, _)| k != key);
        self.bindings.push((key.to_string(), action));
        self.edited = true;
    }

    /// Bind `key` to `action` in place of every other key for it (one key
    /// per note, as a "press a key for C#" dialog does).
    pub fn rebind(&mut self, action: KeyAction, key: &str) {
        self.bindings.retain(|(k, a)| *a != action && k != key);
        self.bindings.push((key.to_string(), action));
        self.edited = true;
    }

    pub fn unbind(&mut self, key: &str) {
        self.bindings.retain(|(k, _)| k != key);
        self.edited = true;
    }

    pub fn bindings(&self) -> &[(String, KeyAction)] {
        &self.bindings
    }

    /// The note `key` plays in `octave` (1-8: C of that octave is note
    /// `(octave - 1) * 12`), if it is a note key and the note exists.
    pub fn note(&self, key: &str, octave: u8) -> Option<u8> {
        match self.action(key)? {
            KeyAction::Note(s) => {
                let n = (octave.clamp(1, 8) as u32 - 1) * 12 + s as u32;
                (n < 96).then_some(n as u8)
            }
            _ => None,
        }
    }

    /// The map as text: `preset = NAME` then one `KEY = ACTION` a line
    /// (`n7`, `off`, `oct-`, `oct+`).
    pub fn to_text(&self) -> String {
        let mut s = format!("preset = {:?}\n", self.preset);
        for (k, a) in &self.bindings {
            let a = match a {
                KeyAction::Note(n) => format!("n{n}"),
                KeyAction::NoteOff => "off".into(),
                KeyAction::OctaveDown => "oct-".into(),
                KeyAction::OctaveUp => "oct+".into(),
            };
            s.push_str(&format!("{k} = {a}\n"));
        }
        s
    }

    pub fn from_text(t: &str) -> Result<KeyMap, String> {
        let mut m = KeyMap { preset: Preset::VortexTracker, edited: false, bindings: Vec::new() };
        for (i, line) in t.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| format!("line {}: no `=`", i + 1))?;
            let (k, v) = (k.trim(), v.trim());
            if k == "preset" {
                m.preset = Preset::ALL
                    .into_iter()
                    .find(|p| format!("{p:?}") == v)
                    .ok_or_else(|| format!("line {}: unknown preset {v}", i + 1))?;
                continue;
            }
            let a = match v {
                "off" => KeyAction::NoteOff,
                "oct-" => KeyAction::OctaveDown,
                "oct+" => KeyAction::OctaveUp,
                _ => KeyAction::Note(
                    v.strip_prefix('n')
                        .and_then(|n| n.parse().ok())
                        .filter(|&n: &u8| n < 36)
                        .ok_or_else(|| format!("line {}: bad action {v}", i + 1))?,
                ),
            };
            m.bindings.retain(|(x, _)| x != k);
            m.bindings.push((k.to_string(), a));
        }
        m.edited = m != KeyMap::preset(m.preset);
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_layout() {
        let m = KeyMap::preset(Preset::VortexTracker);
        assert_eq!(m.note("Z", 4), Some(36));
        assert_eq!(m.note("S", 4), Some(37));
        assert_eq!(m.note("Q", 4), Some(48));
        assert_eq!(m.note("Comma", 4), Some(48));
        assert_eq!(m.note("P", 4), Some(64));
        assert_eq!(m.action("A"), Some(KeyAction::NoteOff));
        assert_eq!(m.note("P", 8), None, "above B-8");
        let pt = KeyMap::preset(Preset::ProTracker);
        assert_eq!(pt.action("A"), None);
        assert_eq!(pt.action("Backtick"), Some(KeyAction::NoteOff));
        assert_eq!(pt.action("F2"), Some(KeyAction::OctaveUp));
        let mu = KeyMap::preset(Preset::Musical);
        assert_eq!(mu.note("A", 4), Some(36));
        assert_eq!(mu.note("W", 4), Some(37));
        assert_eq!(mu.note("K", 4), Some(48));
    }

    #[test]
    fn rebinding_moves_keys_and_round_trips() {
        let mut m = KeyMap::default();
        // C# on F instead of S: S no longer plays, F does.
        m.rebind(KeyAction::Note(1), "F");
        assert_eq!(m.action("S"), None);
        assert_eq!(m.note("F", 4), Some(37));
        assert_eq!(m.keys_for(KeyAction::Note(1)), vec!["F"]);
        // Binding a key that had another action takes it from there.
        m.bind("Z", KeyAction::NoteOff);
        assert_eq!(m.action("Z"), Some(KeyAction::NoteOff));
        assert!(m.keys_for(KeyAction::Note(0)).is_empty());
        assert!(m.edited);
        let back = KeyMap::from_text(&m.to_text()).unwrap();
        assert_eq!(back.action("F"), Some(KeyAction::Note(1)));
        assert_eq!(back.action("Z"), Some(KeyAction::NoteOff));
        assert_eq!(back.bindings().len(), m.bindings().len());
        assert!(back.edited);
        let fresh = KeyMap::from_text(&KeyMap::preset(Preset::Musical).to_text()).unwrap();
        assert_eq!(fresh, KeyMap::preset(Preset::Musical));
    }
}
