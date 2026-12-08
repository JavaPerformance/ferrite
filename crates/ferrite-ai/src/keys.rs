//! Keyboard and joystick input: key names, timed input scripts, and typing
//! text into 48K BASIC (keywords entered with their keys, as on the real
//! keyboard) or 128 BASIC (typed letter by letter).

use zx::{JoystickKind, Key, Machine};

/// A key name: a letter, a digit, ENTER, SPACE, CAPS (CAPS SHIFT), SYM
/// (SYMBOL SHIFT), or a cursor/editing shortcut that presses two keys
/// (UP/DOWN/LEFT/RIGHT = CAPS+7/6/5/8, DELETE = CAPS+0, BREAK = CAPS+SPACE,
/// EDIT = CAPS+1, EXTEND = CAPS+SYM).
pub fn parse_key(name: &str) -> Result<Vec<Key>, String> {
    use Key::*;
    let n = name.trim().to_ascii_uppercase().replace([' ', '-'], "_");
    let one = |k| Ok(vec![k]);
    match n.as_str() {
        "ENTER" | "RETURN" => one(Enter),
        "SPACE" | "SPC" => one(Space),
        "CAPS" | "SHIFT" | "CAPS_SHIFT" | "CAPSSHIFT" => one(Caps),
        "SYM" | "SYMBOL" | "SYMBOL_SHIFT" | "SYMSHIFT" | "SS" => one(Sym),
        "UP" => Ok(vec![Caps, N7]),
        "DOWN" => Ok(vec![Caps, N6]),
        "LEFT" => Ok(vec![Caps, N5]),
        "RIGHT" => Ok(vec![Caps, N8]),
        "DELETE" | "BACKSPACE" | "DEL" => Ok(vec![Caps, N0]),
        "BREAK" => Ok(vec![Caps, Space]),
        "EDIT" => Ok(vec![Caps, N1]),
        "EXTEND" | "EXTENDED" => Ok(vec![Caps, Sym]),
        s if s.len() == 1 => {
            let c = s.chars().next().unwrap();
            match c {
                'A'..='Z' => one(letter(c.to_ascii_lowercase())),
                '0'..='9' => one(digit(c)),
                _ => Err(format!("unknown key '{name}'")),
            }
        }
        _ => Err(format!(
            "unknown key '{name}' (use A-Z, 0-9, ENTER, SPACE, CAPS, SYM, UP, DOWN, LEFT, RIGHT, DELETE, BREAK)"
        )),
    }
}

pub fn letter(c: char) -> Key {
    use Key::*;
    [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z][(c as u8 - b'a') as usize]
}

pub fn digit(c: char) -> Key {
    use Key::*;
    [N0, N1, N2, N3, N4, N5, N6, N7, N8, N9][(c as u8 - b'0') as usize]
}

/// Joystick interface names.
pub fn parse_joystick_kind(name: &str) -> Result<JoystickKind, String> {
    match name.to_ascii_lowercase().as_str() {
        "kempston" => Ok(JoystickKind::Kempston),
        "sinclair1" | "sinclair" | "interface2" => Ok(JoystickKind::Sinclair1),
        "sinclair2" => Ok(JoystickKind::Sinclair2),
        "cursor" | "protek" | "agf" => Ok(JoystickKind::Cursor),
        "fuller" => Ok(JoystickKind::Fuller),
        _ => Err(format!("unknown joystick '{name}' (kempston, sinclair1, sinclair2, cursor, fuller)")),
    }
}

/// Joystick directions -> Kempston bits.
pub fn parse_joystick_bits(dirs: &[String]) -> Result<u8, String> {
    let mut bits = 0;
    for d in dirs {
        bits |= match d.to_ascii_lowercase().as_str() {
            "right" => zx::JOY_RIGHT,
            "left" => zx::JOY_LEFT,
            "down" => zx::JOY_DOWN,
            "up" => zx::JOY_UP,
            "fire" => zx::JOY_FIRE,
            _ => return Err(format!("unknown joystick direction '{d}' (up, down, left, right, fire)")),
        };
    }
    Ok(bits)
}

/// One timed input: keys and/or joystick directions held from frame `at`
/// (relative to the start of the run) for `frames` frames.
#[derive(Clone, Debug, Default)]
pub struct InputEvent {
    pub at: u64,
    pub frames: u64,
    pub keys: Vec<Key>,
    pub joystick: u8,
}

/// Applies an input script frame by frame, pressing and releasing keys as
/// events start and end.
pub struct InputScript {
    events: Vec<InputEvent>,
    kind: JoystickKind,
    held: Vec<Key>,
    joy: u8,
}

impl InputScript {
    pub fn new(events: Vec<InputEvent>, kind: JoystickKind) -> InputScript {
        InputScript { events, kind, held: Vec::new(), joy: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The frame after the last event ends.
    pub fn end(&self) -> u64 {
        self.events.iter().map(|e| e.at + e.frames).max().unwrap_or(0)
    }

    /// Set the inputs for frame `f` (call before running it).
    pub fn apply(&mut self, m: &mut Machine, f: u64) {
        let mut want: Vec<Key> = Vec::new();
        let mut joy = 0;
        for e in &self.events {
            if f >= e.at && f < e.at + e.frames {
                for k in &e.keys {
                    if !want.contains(k) {
                        want.push(*k);
                    }
                }
                joy |= e.joystick;
            }
        }
        for k in self.held.clone() {
            if !want.contains(&k) {
                m.key(k, false);
                self.held.retain(|h| *h != k);
            }
        }
        for k in want {
            if !self.held.contains(&k) {
                m.key(k, true);
                self.held.push(k);
            }
        }
        if joy != self.joy {
            m.joystick(self.kind, joy);
            self.joy = joy;
        }
    }

    /// Release everything this script pressed.
    pub fn release(&mut self, m: &mut Machine) {
        for k in self.held.drain(..) {
            m.key(k, false);
        }
        if self.joy != 0 {
            m.joystick(self.kind, 0);
            self.joy = 0;
        }
    }
}

/// A key combination to tap.
pub type Combo = Vec<Key>;

// 48K BASIC keywords and the keys that enter them.
// K mode (start of a statement): the keyword on the key.
const K_KEYWORDS: &[(&str, char)] = &[
    ("NEW", 'a'), ("SAVE", 's'), ("DIM", 'd'), ("FOR", 'f'), ("GO TO", 'g'), ("GOTO", 'g'),
    ("GO SUB", 'h'), ("GOSUB", 'h'), ("LOAD", 'j'), ("LIST", 'k'), ("LET", 'l'), ("PLOT", 'q'),
    ("DRAW", 'w'), ("REM", 'e'), ("RUN", 'r'), ("RANDOMIZE", 't'), ("RANDOMISE", 't'), ("RETURN", 'y'),
    ("IF", 'u'), ("INPUT", 'i'), ("POKE", 'o'), ("PRINT", 'p'), ("COPY", 'z'), ("CLEAR", 'x'),
    ("CONTINUE", 'c'), ("CLS", 'v'), ("BORDER", 'b'), ("NEXT", 'n'), ("PAUSE", 'm'),
];
// SYMBOL SHIFT + key, in any mode.
const SYM_KEYWORDS: &[(&str, char)] = &[
    ("STOP", 'a'), ("NOT", 's'), ("STEP", 'd'), ("TO", 'f'), ("THEN", 'g'), ("AND", 'y'), ("OR", 'u'),
    ("AT", 'i'),
];
// Extended mode (CAPS+SYM), then the key: (keyword, key, with SYMBOL SHIFT).
const E_KEYWORDS: &[(&str, char, bool)] = &[
    ("SIN", 'q', false), ("COS", 'w', false), ("TAN", 'e', false), ("INT", 'r', false), ("RND", 't', false),
    ("STR$", 'y', false), ("CHR$", 'u', false), ("CODE", 'i', false), ("PEEK", 'o', false), ("TAB", 'p', false),
    ("READ", 'a', false), ("RESTORE", 's', false), ("DATA", 'd', false), ("SGN", 'f', false), ("ABS", 'g', false),
    ("SQR", 'h', false), ("VAL", 'j', false), ("LEN", 'k', false), ("USR", 'l', false), ("LN", 'z', false),
    ("EXP", 'x', false), ("LPRINT", 'c', false), ("LLIST", 'v', false), ("BIN", 'b', false), ("INKEY$", 'n', false),
    ("PI", 'm', false),
    ("ASN", 'q', true), ("ACS", 'w', true), ("ATN", 'e', true), ("VERIFY", 'r', true), ("MERGE", 't', true),
    ("IN", 'i', true), ("OUT", 'o', true), ("CIRCLE", 'h', true), ("VAL$", 'j', true), ("SCREEN$", 'k', true),
    ("ATTR", 'l', true), ("BEEP", 'z', true), ("INK", 'x', true), ("PAPER", 'c', true), ("FLASH", 'v', true),
    ("BRIGHT", 'b', true), ("OVER", 'n', true), ("INVERSE", 'm', true), ("DEF FN", '1', true), ("FN", '2', true),
    ("LINE", '3', true), ("OPEN #", '4', true), ("CLOSE #", '5', true), ("MOVE", '6', true), ("ERASE", '7', true),
    ("POINT", '8', true), ("CAT", '9', true), ("FORMAT", '0', true),
];

fn key_of(c: char) -> Key {
    if c.is_ascii_digit() { digit(c) } else { letter(c) }
}

/// SYMBOL SHIFT symbols (and the two-character comparison tokens).
fn symbol_combo(s: &str) -> Option<Combo> {
    let k = match s {
        "<=" => 'q',
        "<>" => 'w',
        ">=" => 'e',
        "<" => 'r',
        ">" => 't',
        ";" => 'o',
        "\"" => 'p',
        "-" => 'j',
        "+" => 'k',
        "=" => 'l',
        ":" => 'z',
        "£" => 'x',
        "?" => 'c',
        "/" => 'v',
        "*" => 'b',
        "," => 'n',
        "." => 'm',
        "!" => '1',
        "@" => '2',
        "#" => '3',
        "$" => '4',
        "%" => '5',
        "&" => '6',
        "'" => '7',
        "(" => '8',
        ")" => '9',
        "_" => '0',
        "^" | "↑" => 'h',
        _ => return None,
    };
    Some(vec![Key::Sym, key_of(k)])
}

/// The key presses that type `text` in 48K BASIC. Statement keywords at the
/// start of a statement (after a line number, `:` or THEN) are entered with
/// their keys, as are THEN/TO/STEP/AND/OR/NOT/AT/STOP and the functions
/// (in extended mode). REM lines and strings are typed literally.
/// `\n` is ENTER.
pub fn plan_48k(text: &str) -> Result<Vec<Combo>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Combo> = Vec::new();
    let mut k_mode = true;
    let mut in_string = false;
    let mut in_rem = false;
    let mut i = 0;
    let mut last_was_keyword = false;
    let upper: Vec<char> = chars.iter().map(|c| c.to_ascii_uppercase()).collect();
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            out.push(vec![Key::Enter]);
            k_mode = true;
            in_string = false;
            in_rem = false;
            last_was_keyword = false;
            i += 1;
            continue;
        }
        if in_string || in_rem {
            if c == '"' && !in_rem {
                in_string = false;
                out.push(vec![Key::Sym, Key::P]);
            } else {
                out.push(literal_combo(c).ok_or_else(|| format!("cannot type {c:?}"))?);
            }
            i += 1;
            continue;
        }
        if c == ' ' {
            // The ROM prints keywords with their own spaces.
            let next_kw = keyword_at(&upper, i + 1, k_mode).is_some();
            if !(last_was_keyword || next_kw || k_mode) {
                out.push(vec![Key::Space]);
            }
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            if let Some((kw, len, combos)) = keyword_at(&upper, i, k_mode) {
                out.extend(combos);
                i += len;
                last_was_keyword = true;
                k_mode = kw == "THEN";
                if kw == "REM" {
                    in_rem = true;
                    // Skip the space after REM: the ROM prints one.
                    if chars.get(i) == Some(&' ') {
                        i += 1;
                    }
                }
                continue;
            }
            if k_mode {
                let word: String = chars[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '$').collect();
                return Err(format!(
                    "'{word}' is not a statement keyword: in 48K BASIC a statement starts with a keyword (use LET for assignments)"
                ));
            }
            // A variable name: letters and digits typed as they are.
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '$') {
                if chars[i] == '$' {
                    out.push(vec![Key::Sym, Key::N4]);
                } else {
                    out.push(vec![key_of(chars[i].to_ascii_lowercase())]);
                }
                i += 1;
            }
            last_was_keyword = false;
            continue;
        }
        if c.is_ascii_digit() {
            out.push(vec![digit(c)]);
            i += 1;
            last_was_keyword = false;
            continue;
        }
        // Two-character tokens first.
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if let Some(combo) = (two.len() == 2).then(|| symbol_combo(&two)).flatten() {
            out.push(combo);
            i += 2;
            last_was_keyword = false;
            continue;
        }
        let one = c.to_string();
        let combo = symbol_combo(&one).ok_or_else(|| format!("cannot type {c:?} in 48K BASIC"))?;
        out.push(combo);
        if c == '"' {
            in_string = true;
        }
        k_mode = c == ':';
        last_was_keyword = false;
        i += 1;
    }
    Ok(out)
}

/// A keyword starting at `i` (whole word), with its length and key presses.
fn keyword_at(upper: &[char], i: usize, k_mode: bool) -> Option<(&'static str, usize, Vec<Combo>)> {
    if i >= upper.len() || !upper[i].is_ascii_alphabetic() {
        return None;
    }
    let matches = |kw: &str| -> Option<usize> {
        let k: Vec<char> = kw.chars().collect();
        if upper.len() < i + k.len() || upper[i..i + k.len()] != k[..] {
            return None;
        }
        // Whole word ("TO" must not match "TOP"); keywords ending in '#' or
        // '$' end there.
        let next = upper.get(i + k.len());
        let ends = matches!(k.last(), Some('$') | Some('#'));
        (ends || !next.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '$')).then_some(k.len())
    };
    // Longest keyword wins (GO TO before GO, DEF FN before FN...).
    let mut best: Option<(&'static str, usize, Vec<Combo>)> = None;
    let mut consider = |kw: &'static str, combos: Vec<Combo>| {
        if let Some(len) = matches(kw)
            && best.as_ref().is_none_or(|b| len > b.1)
        {
            best = Some((kw, len, combos));
        }
    };
    if k_mode {
        for (kw, k) in K_KEYWORDS {
            consider(kw, vec![vec![key_of(*k)]]);
        }
    }
    for (kw, k) in SYM_KEYWORDS {
        consider(kw, vec![vec![Key::Sym, key_of(*k)]]);
    }
    for (kw, k, sym) in E_KEYWORDS {
        let second = if *sym { vec![Key::Sym, key_of(*k)] } else { vec![key_of(*k)] };
        consider(kw, vec![vec![Key::Caps, Key::Sym], second]);
    }
    best.map(|(kw, len, c)| {
        let kw: &'static str = match kw {
            "GOTO" => "GO TO",
            "GOSUB" => "GO SUB",
            k => k,
        };
        (kw, len, c)
    })
}

/// A character typed as itself (inside strings and REM, and in 128 BASIC).
pub fn literal_combo(c: char) -> Option<Combo> {
    match c {
        'a'..='z' => Some(vec![letter(c)]),
        'A'..='Z' => Some(vec![Key::Caps, letter(c.to_ascii_lowercase())]),
        '0'..='9' => Some(vec![digit(c)]),
        ' ' => Some(vec![Key::Space]),
        '\n' => Some(vec![Key::Enter]),
        _ => symbol_combo(&c.to_string()),
    }
}

/// 128 BASIC tokenises typed words, so every character is typed as itself
/// (letters outside strings in lower case).
pub fn plan_literal(text: &str) -> Result<Vec<Combo>, String> {
    let mut out = Vec::new();
    let mut in_string = false;
    for c in text.chars() {
        let c2 = if in_string { c } else { c.to_ascii_lowercase() };
        out.push(literal_combo(c2).ok_or_else(|| format!("cannot type {c:?}"))?);
        if c == '"' {
            in_string = !in_string;
        }
        if c == '\n' {
            in_string = false;
        }
    }
    Ok(out)
}

/// Press a combination for 3 frames, then release it for 6 (the ROM
/// ignores a key pressed again within 5 frames).
pub fn tap(m: &mut Machine, combo: &[Key]) {
    for &k in combo {
        m.key(k, true);
    }
    for _ in 0..3 {
        m.run_frame();
    }
    for &k in combo {
        m.key(k, false);
    }
    for _ in 0..6 {
        m.run_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Key::*;

    #[test]
    fn plans() {
        assert_eq!(plan_48k("PRINT 2+2\n").unwrap(), vec![vec![P], vec![N2], vec![Sym, K], vec![N2], vec![Enter]]);
        let p = plan_48k("10 FOR i=1 TO 3: PRINT i: NEXT i").unwrap();
        assert_eq!(p[0], vec![N1]);
        assert_eq!(p[2], vec![F]);
        assert!(p.contains(&vec![Sym, F]));
        assert!(p.contains(&vec![N]));
        let p = plan_48k("RANDOMIZE USR 32768").unwrap();
        assert_eq!(p[0], vec![T]);
        assert_eq!(p[1], vec![Caps, Sym]);
        assert_eq!(p[2], vec![L]);
        let p = plan_48k("PRINT \"Hi TO\"").unwrap();
        assert_eq!(p[2], vec![Caps, H]);
        assert_eq!(p[3], vec![I]);
        assert_eq!(p[4], vec![Space]);
        assert_eq!(p[5], vec![Caps, T]);
        assert!(plan_48k("a=1").is_err());
        let p = plan_48k("IF a<=2 THEN PRINT 1").unwrap();
        assert!(p.contains(&vec![Sym, Q]));
        assert!(p.contains(&vec![Sym, G]));
        assert!(p.contains(&vec![P]));
        let p = plan_48k("GOTO 10").unwrap();
        assert_eq!(p[0], vec![G]);
        assert_eq!(p.len(), 3);
        let p = plan_48k("LOAD \"\" CODE").unwrap();
        assert_eq!(p, vec![vec![J], vec![Sym, P], vec![Sym, P], vec![Caps, Sym], vec![I]]);
    }
}
