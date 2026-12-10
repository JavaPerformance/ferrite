//! UI scripts for headless runs and tests.
//!
//! `ferrite --headless --test-ui --script FILE` runs a script of clicks,
//! keys, menu picks, waits, screenshots and checks against the real UI and
//! machine, deterministically (one emulated frame per UI frame, time in
//! frames). The unit tests run the same scripts without a GPU
//! ([`Harness`]). One step per line; `#` starts a comment; text in double
//! quotes (`\"` for a quote):
//!
//! ```text
//! click "Build & Run"          the text on screen that says it (exact, else
//! click "Step" 2               containing it; the topmost, or the Nth from
//! rclick "Project" / hover "…" the back); rclick: secondary button
//! rclick ctrl picture          (ctrl: with Ctrl held)
//! click alt "x" / drag alt+shift A B [N]   with modifiers held (U7.2:
//!                              Alt+click, Alt+Shift+drag)
//! click picture                the middle of the picture (or dock:left,
//!                              dock:right, dock:bottom, or X,Y in points)
//! menu "File > Export > Tape as audio (WAV)…"
//! drag 400,780 900,780 [N]     press, move over N frames (default 20), let go
//! tab debugger                 open and show a tab (as View > Tabs)
//! dialog save "theme.pt3"      choose a path for the next Studio byte export
//! dialog open "theme.pt3"      choose a path for the next Music or Graphics Open
//!                              (relative paths start in the script folder)
//! key F5 | key Ctrl+S | key Tab
//! type "10 PRINT 1"            keys, each held 3 frames (Enter: "\n")
//! wait 50                      frames
//! wait-until "Built in" 300    until the text is on screen (at most N frames)
//! shot NAME [picture|central|window|dock:left|...] [half]
//! expect text "…" | expect no-text "…"
//! expect focus spectrum|tool   who has the keyboard
//! expect visible TAB | expect hidden TAB | expect mode studio|play
//! expect spectrum-key P        the Spectrum got P since the last check
//! expect no-spectrum-key       ... got no key at all since the last check
//! expect action TEXT           an action (its debug text contains TEXT)
//! expect mouse-blocked|mouse-free  whether the game may get mouse input
//!                              (no while a menu is up or on the menu bar)
//!                              or shortcut ("shortcut:Reset") since the
//!                              last check
//! ```
//!
//! Widgets are found by the text they paint (every text shape of the frame
//! with its rectangle and clip), so no widget needs to cooperate. Input
//! goes through the same paths as the windowed app's: egui events through
//! [`KeyFocus::filter`](crate::ui::focus::KeyFocus::filter), keys through
//! [`Ui::route_key`](crate::ui::Ui::route_key).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use egui::{Pos2, Rect};
use winit::keyboard::{Key as Logical, KeyCode, NamedKey, PhysicalKey, SmolStr};

use crate::config::{DockSide, LayoutCfg, TabId, UiMode};
use crate::emu::Status;
use crate::input::keyboard::Keyboard;
use crate::ui::focus::{KeyRoute, Owner};
use crate::ui::keys::{self, Chord, Command, Mods};
#[cfg(test)]
use crate::ui::Action;
use crate::ui::Ui;

/// Where a pointer step acts.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Text on screen; the Nth match counted from the back (1 = the
    /// backmost), or the topmost.
    Text(String, Option<usize>),
    Picture,
    Dock(DockSide),
    At(Pos2),
}

/// What a screenshot shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Crop {
    Window,
    Picture,
    Central,
    Dock(DockSide),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    Text(String),
    NoText(String),
    Focus(Owner),
    Visible(TabId),
    Hidden(TabId),
    Mode(UiMode),
    SpectrumKey(zx::Key),
    NoSpectrumKey,
    Action(String),
    MouseBlocked(bool),
    /// The mouse joystick's bits on the Kempston port (`expect joystick
    /// right+fire`, `expect joystick none`).
    Joystick(u8),
    /// The frame counter is below the one `mark-frame` noted (rewound).
    FrameBack,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Click(Target, egui::PointerButton),
    /// A click with Ctrl held.
    CtrlClick(Target, egui::PointerButton),
    Hover(Target),
    /// Press at one place, move to another over N frames, let go (S4: the
    /// timeline).
    Drag(Target, Target, u32),
    /// A click or a drag with modifiers held (U7.2: `click alt …`,
    /// `drag alt+shift …`).
    ClickWith(Target, egui::Modifiers),
    DragWith(Target, Target, u32, egui::Modifiers),
    Menu(Vec<String>),
    Tab(TabId),
    Key(Chord),
    Type(String),
    Wait(u32),
    WaitUntil(String, u32),
    Shot { name: String, crop: Crop, half: bool },
    Expect(Expect),
    /// The raw mouse: movement, a button, the wheel (`mouse move 20 0`,
    /// `mouse down back`, `mouse up back`, `mouse wheel up`).
    Mouse(MouseIn),
    /// Note the frame counter (for `expect frame-back`).
    MarkFrame,
    Dialog { save: bool, path: PathBuf },
}

/// The mouse as the host sees it (the pointer taken or not), for the mouse
/// joystick (U1-17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseIn {
    Move(f32, f32),
    /// A button; where the pointer is (a click), if known.
    Button(crate::input::bindings::MouseButton, bool, Option<Pos2>),
    Wheel(bool),
}

/// One input for a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Egui(egui::Event),
    /// A key going down or up, with the character it types.
    Key { chord: Chord, pressed: bool, text: Option<char> },
    OpenTab(TabId),
    Mouse(MouseIn),
}

/// A screenshot to take of the frame just drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub name: String,
    /// The part of the window, in points (None: all of it).
    pub rect: Option<Rect>,
    pub half: bool,
}

/// A text the frame painted, with its visible rectangle.
#[derive(Clone, Debug)]
pub struct TextItem {
    pub text: String,
    pub rect: Rect,
}

/// Every visible text of a frame's shapes, back to front.
pub fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<TextItem> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<TextItem>) {
        match shape {
            egui::Shape::Text(t) => {
                let rect = t.galley.rect.translate(t.pos.to_vec2()).intersect(clip);
                if rect.is_positive() && t.opacity_factor > 0.05 {
                    out.push(TextItem { text: t.galley.text().to_string(), rect });
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, s.clip_rect, &mut out);
    }
    out
}

fn find<'a>(items: &'a [TextItem], text: &str, nth: Option<usize>) -> Option<&'a TextItem> {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let want = norm(text);
    let exact: Vec<&TextItem> = items.iter().filter(|i| norm(&i.text) == want).collect();
    let list = if exact.is_empty() { items.iter().filter(|i| norm(&i.text).contains(&want)).collect() } else { exact };
    match nth {
        Some(n) => list.get(n.checked_sub(1)?).copied(),
        None => list.last().copied(),
    }
}

/// The rectangles of the last frame a script can point at.
#[derive(Clone, Debug)]
pub struct Areas {
    pub picture: Option<Rect>,
    pub central: Option<Rect>,
    pub docks: Vec<(DockSide, Rect)>,
}

impl Areas {
    pub fn of(ui: &Ui, window: Rect) -> Areas {
        let clip = |r: Option<Rect>| r.map(|r| r.intersect(window));
        Areas { picture: clip(ui.picture), central: clip(ui.central), docks: ui.dock.rects().to_vec() }
    }
}

pub struct Runner {
    steps: Vec<(usize, Step)>,
    source_dir: PathBuf,
    dialog: Option<(usize, bool, PathBuf)>,
    pc: usize,
    queue: VecDeque<Vec<Input>>,
    wait: u32,
    until: Option<(usize, String, u32)>,
    shot: Option<(String, Crop, bool)>,
    text: Vec<TextItem>,
    areas: Areas,
    keys_seen: u64,
    /// The mouse joystick's bits now, and the frame counter (Harness).
    joystick: u8,
    frame: u64,
    marked: Option<u64>,
    actions: Vec<String>,
    pointer: Option<Pos2>,
    pub failures: Vec<String>,
    /// Steps done (for the summary).
    pub done_steps: usize,
}

fn tokens(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut s = String::new();
            loop {
                match chars.next() {
                    Some('\\') => match chars.next() {
                        Some('n') => s.push('\n'),
                        Some(c) => s.push(c),
                        None => return Err("unfinished quote".into()),
                    },
                    Some('"') => break,
                    Some(c) => s.push(c),
                    None => return Err("unfinished quote".into()),
                }
            }
            out.push(s);
        } else if c == '#' {
            break;
        } else {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                s.push(c);
                chars.next();
            }
            out.push(s);
        }
    }
    Ok(out)
}

fn parse_tab(name: &str) -> Result<TabId, String> {
    toml::Value::try_from(name)
        .ok()
        .and_then(|v| v.try_into::<TabId>().ok())
        .filter(|t| *t != TabId::Unknown)
        .ok_or_else(|| format!("unknown tab {name:?}"))
}

fn parse_side(s: &str) -> Option<DockSide> {
    match s {
        "left" => Some(DockSide::Left),
        "right" => Some(DockSide::Right),
        "bottom" => Some(DockSide::Bottom),
        _ => None,
    }
}

/// "alt", "alt+shift", "ctrl+alt": modifiers for `click` and `drag`.
fn parse_mods(t: &str) -> Option<egui::Modifiers> {
    let mut m = egui::Modifiers::NONE;
    for w in t.split('+') {
        match w {
            "alt" => m.alt = true,
            "shift" => m.shift = true,
            "ctrl" => {
                m.ctrl = true;
                m.command = !cfg!(target_os = "macos");
            }
            _ => return None,
        }
    }
    Some(m)
}

fn parse_target(t: &[String]) -> Result<Target, String> {
    let first = t.first().ok_or("missing target")?;
    if first == "picture" {
        return Ok(Target::Picture);
    }
    if let Some(side) = first.strip_prefix("dock:").and_then(parse_side) {
        return Ok(Target::Dock(side));
    }
    if let Some((x, y)) = first.split_once(',')
        && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
    {
        return Ok(Target::At(Pos2::new(x, y)));
    }
    let nth = t.get(1).map(|n| n.parse::<usize>().map_err(|_| format!("not a number: {n}"))).transpose()?;
    Ok(Target::Text(first.clone(), nth))
}

fn parse_spectrum_key(name: &str) -> Result<zx::Key, String> {
    use zx::Key as Z;
    let n = name.to_ascii_uppercase();
    Ok(match n.as_str() {
        "CAPS" => Z::Caps,
        "SYM" | "SYMBOL" => Z::Sym,
        "ENTER" => Z::Enter,
        "SPACE" => Z::Space,
        _ => {
            let c = n.chars().next().filter(|_| n.len() == 1).ok_or_else(|| format!("unknown key {name}"))?;
            crate::input::keyboard::ALL_KEYS
                .into_iter()
                .find(|k| {
                    let d = format!("{k:?}");
                    d == c.to_string() || d == format!("N{c}")
                })
                .ok_or_else(|| format!("unknown key {name}"))?
        }
    })
}

pub fn parse(text: &str) -> Result<Vec<(usize, Step)>, String> {
    let mut steps = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let t = tokens(line).map_err(|e| format!("line {n}: {e}"))?;
        let Some(cmd) = t.first() else { continue };
        let arg = |k: usize| t.get(k).cloned().ok_or_else(|| format!("line {n}: {cmd} needs an argument"));
        let num = |k: usize, default: u32| -> Result<u32, String> {
            t.get(k).map_or(Ok(default), |v| v.parse().map_err(|_| format!("line {n}: not a number: {v}")))
        };
        let step = match cmd.as_str() {
            "click" if t.get(1).and_then(|m| parse_mods(m)).is_some() => Step::ClickWith(
                parse_target(&t[2..]).map_err(|e| format!("line {n}: {e}"))?,
                t.get(1).and_then(|m| parse_mods(m)).unwrap_or_default(),
            ),
            "drag" if t.get(1).and_then(|m| parse_mods(m)).is_some() => Step::DragWith(
                parse_target(&t[2..t.len().min(3)]).map_err(|e| format!("line {n}: {e}"))?,
                parse_target(&t[t.len().min(3)..t.len().min(4)]).map_err(|e| format!("line {n}: {e}"))?,
                num(4, 20)?,
                t.get(1).and_then(|m| parse_mods(m)).unwrap_or_default(),
            ),
            "click" => Step::Click(parse_target(&t[1..]).map_err(|e| format!("line {n}: {e}"))?, egui::PointerButton::Primary),
            "rclick" if t.get(1).is_some_and(|w| w == "ctrl") => {
                Step::CtrlClick(parse_target(&t[2..]).map_err(|e| format!("line {n}: {e}"))?, egui::PointerButton::Secondary)
            }
            "rclick" => {
                Step::Click(parse_target(&t[1..]).map_err(|e| format!("line {n}: {e}"))?, egui::PointerButton::Secondary)
            }
            "dialog" if t.len() == 3 && matches!(t[1].as_str(), "open" | "save") && !t[2].is_empty() =>
                Step::Dialog { save: t[1] == "save", path: t[2].clone().into() },
            "dialog" => return Err(format!("line {n}: dialog needs open or save and a file path")),
            "hover" => Step::Hover(parse_target(&t[1..]).map_err(|e| format!("line {n}: {e}"))?),
            "drag" => Step::Drag(
                parse_target(&t[1..t.len().min(2)]).map_err(|e| format!("line {n}: {e}"))?,
                parse_target(&t[t.len().min(2)..t.len().min(3)]).map_err(|e| format!("line {n}: {e}"))?,
                num(3, 20)?,
            ),
            "menu" => Step::Menu(arg(1)?.split('>').map(|s| s.trim().to_string()).collect()),
            "tab" => Step::Tab(parse_tab(&arg(1)?).map_err(|e| format!("line {n}: {e}"))?),
            "key" => {
                let k = arg(1)?;
                Step::Key(keys::parse_chord(&k).ok_or_else(|| format!("line {n}: unknown key {k:?}"))?)
            }
            "type" => Step::Type(arg(1)?),
            "mouse" => {
                use crate::input::bindings::MouseButton as B;
                let button = |k: usize| -> Result<B, String> {
                    let b = arg(k)?;
                    B::parse(&b).ok_or_else(|| format!("line {n}: unknown mouse button {b:?}"))
                };
                let float = |k: usize| -> Result<f32, String> {
                    arg(k)?.parse().map_err(|_| format!("line {n}: not a number: {}", t[k]))
                };
                Step::Mouse(match arg(1)?.as_str() {
                    "move" => MouseIn::Move(float(2)?, float(3)?),
                    "down" => MouseIn::Button(button(2)?, true, None),
                    "up" => MouseIn::Button(button(2)?, false, None),
                    "wheel" => MouseIn::Wheel(arg(2)? == "up"),
                    o => return Err(format!("line {n}: mouse move, down, up or wheel, not {o:?}")),
                })
            }
            "mark-frame" => Step::MarkFrame,
            "wait" => Step::Wait(num(1, 1)?),
            "wait-until" => Step::WaitUntil(arg(1)?, num(2, 500)?),
            "shot" => {
                let name = arg(1)?;
                let mut crop = Crop::Window;
                let mut half = false;
                for o in &t[2..] {
                    match o.as_str() {
                        "half" => half = true,
                        "picture" => crop = Crop::Picture,
                        "central" => crop = Crop::Central,
                        "window" => crop = Crop::Window,
                        s => match s.strip_prefix("dock:").and_then(parse_side) {
                            Some(side) => crop = Crop::Dock(side),
                            None => return Err(format!("line {n}: unknown shot option {s:?}")),
                        },
                    }
                }
                Step::Shot { name, crop, half }
            }
            "expect" => {
                let what = arg(1)?;
                let e = match what.as_str() {
                    "text" => Expect::Text(arg(2)?),
                    "no-text" => Expect::NoText(arg(2)?),
                    "focus" => Expect::Focus(match arg(2)?.as_str() {
                        "spectrum" => Owner::Spectrum,
                        "tool" => Owner::Tool,
                        o => return Err(format!("line {n}: focus is spectrum or tool, not {o:?}")),
                    }),
                    "visible" => Expect::Visible(parse_tab(&arg(2)?).map_err(|e| format!("line {n}: {e}"))?),
                    "hidden" => Expect::Hidden(parse_tab(&arg(2)?).map_err(|e| format!("line {n}: {e}"))?),
                    "mode" => Expect::Mode(match arg(2)?.as_str() {
                        "studio" => UiMode::Studio,
                        "play" => UiMode::Play,
                        o => return Err(format!("line {n}: mode is studio or play, not {o:?}")),
                    }),
                    "spectrum-key" => {
                        Expect::SpectrumKey(parse_spectrum_key(&arg(2)?).map_err(|e| format!("line {n}: {e}"))?)
                    }
                    "no-spectrum-key" => Expect::NoSpectrumKey,
                    "action" => Expect::Action(arg(2)?),
                    "mouse-blocked" => Expect::MouseBlocked(true),
                    "joystick" => Expect::Joystick({
                        let mut bits = 0;
                        for w in arg(2)?.split('+') {
                            bits |= match w {
                                "none" => 0,
                                "right" => zx::JOY_RIGHT,
                                "left" => zx::JOY_LEFT,
                                "down" => zx::JOY_DOWN,
                                "up" => zx::JOY_UP,
                                "fire" => zx::JOY_FIRE,
                                o => return Err(format!("line {n}: joystick takes right, left, down, up, fire, none: {o:?}")),
                            };
                        }
                        bits
                    }),
                    "frame-back" => Expect::FrameBack,
                    "mouse-free" => Expect::MouseBlocked(false),
                    o => return Err(format!("line {n}: unknown check {o:?}")),
                };
                Step::Expect(e)
            }
            c => return Err(format!("line {n}: unknown step {c:?}")),
        };
        steps.push((n, step));
    }
    Ok(steps)
}

impl Runner {
    pub fn new(text: &str) -> Result<Runner, String> {
        Ok(Runner {
            steps: parse(text)?,
            source_dir: PathBuf::new(),
            dialog: None,
            pc: 0,
            queue: VecDeque::new(),
            wait: 0,
            until: None,
            shot: None,
            text: Vec::new(),
            areas: Areas { picture: None, central: None, docks: Vec::new() },
            keys_seen: 0,
            joystick: 0,
            frame: 0,
            marked: None,
            actions: Vec::new(),
            pointer: None,
            failures: Vec::new(),
            done_steps: 0,
        })
    }

    pub fn load(path: &Path) -> Result<Runner, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("Couldn't read the script {}: {e}", path.display()))?;
        let mut r = Runner::new(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        r.source_dir = path.parent().unwrap_or(Path::new("")).to_owned();
        Ok(r)
    }

    /// Every step has run and its inputs are delivered.
    pub fn done(&self) -> bool {
        self.pc >= self.steps.len() && self.queue.is_empty() && self.wait == 0 && self.until.is_none()
    }

    fn fail(&mut self, line: usize, msg: String) {
        log::error!("script line {line}: {msg}");
        self.failures.push(format!("line {line}: {msg}"));
    }

    fn point(&self, t: &Target) -> Result<Pos2, String> {
        match t {
            Target::Text(s, nth) => find(&self.text, s, *nth).map(|i| i.rect.center()).ok_or_else(|| {
                let near: Vec<&str> = self.text.iter().map(|i| i.text.as_str()).filter(|t| t.len() < 40).collect();
                format!("no text {s:?} on screen (some texts: {:?})", &near[..near.len().min(25)])
            }),
            Target::Picture => self.areas.picture.map(|r| r.center()).ok_or_else(|| "no picture".into()),
            Target::Dock(side) => self
                .areas
                .docks
                .iter()
                .find(|(s, _)| s == side)
                .map(|(_, r)| r.center())
                .ok_or_else(|| format!("the {side:?} dock is not open")),
            Target::At(p) => Ok(*p),
        }
    }

    fn click(&mut self, at: Pos2, button: egui::PointerButton) {
        self.click_with(at, button, egui::Modifiers::NONE);
    }

    fn click_with(&mut self, at: Pos2, button: egui::PointerButton, modifiers: egui::Modifiers) {
        let ev = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers };
        // The host sees the button too (the mouse joystick).
        let host = |pressed| {
            use crate::input::bindings::MouseButton as B;
            let b = if button == egui::PointerButton::Secondary { B::Right } else { B::Left };
            Input::Mouse(MouseIn::Button(b, pressed, Some(at)))
        };
        self.pointer = Some(at);
        self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(at))]);
        self.queue.push_back(vec![Input::Egui(ev(true)), host(true)]);
        self.queue.push_back(vec![Input::Egui(ev(false)), host(false)]);
        self.queue.push_back(Vec::new());
    }

    fn key(&mut self, chord: Chord, text: Option<char>, hold: usize, gap: usize) {
        self.queue.push_back(vec![Input::Key { chord, pressed: true, text }]);
        for _ in 1..hold {
            self.queue.push_back(Vec::new());
        }
        self.queue.push_back(vec![Input::Key { chord, pressed: false, text: None }]);
        for _ in 1..gap {
            self.queue.push_back(Vec::new());
        }
    }

    fn check(&mut self, line: usize, e: &Expect, ui: &Ui, layout: &LayoutCfg) {
        let r = match e {
            Expect::Text(t) => find(&self.text, t, None).map(|_| ()).ok_or_else(|| format!("no text {t:?} on screen")),
            Expect::NoText(t) => match find(&self.text, t, None) {
                Some(i) => Err(format!("text {t:?} is on screen ({:?})", i.text)),
                None => Ok(()),
            },
            Expect::Focus(o) => {
                let now = ui.focus.owner();
                if now == *o { Ok(()) } else { Err(format!("the keyboard is with {now:?}, not {o:?}")) }
            }
            Expect::Visible(t) => {
                if layout.visible(*t) { Ok(()) } else { Err(format!("tab {t:?} is not visible")) }
            }
            Expect::Hidden(t) => {
                if layout.visible(*t) { Err(format!("tab {t:?} is visible")) } else { Ok(()) }
            }
            Expect::Mode(m) => {
                if layout.mode == *m { Ok(()) } else { Err(format!("mode is {:?}, not {m:?}", layout.mode)) }
            }
            Expect::SpectrumKey(k) => {
                let seen = std::mem::take(&mut self.keys_seen);
                if seen & crate::input::keyboard::bit(*k) != 0 {
                    Ok(())
                } else {
                    Err(format!("the Spectrum did not get {k:?} (keys seen: {seen:#x})"))
                }
            }
            Expect::NoSpectrumKey => {
                let seen = std::mem::take(&mut self.keys_seen);
                if seen == 0 { Ok(()) } else { Err(format!("the Spectrum got keys {seen:#x}")) }
            }
            Expect::MouseBlocked(b) => {
                if ui.mouse_blocked == *b {
                    Ok(())
                } else if *b {
                    Err("the game would get the mouse".to_string())
                } else {
                    Err("the mouse is blocked (a menu is up?)".to_string())
                }
            }
            Expect::Joystick(b) => {
                if self.joystick == *b {
                    Ok(())
                } else {
                    Err(format!("the joystick reads {:#04x}, not {b:#04x}", self.joystick))
                }
            }
            Expect::FrameBack => match self.marked {
                Some(m) if self.frame < m => Ok(()),
                Some(m) => Err(format!("frame {} is not before {m}", self.frame)),
                None => Err("no mark-frame before".into()),
            },
            Expect::Action(t) => {
                let found = self.actions.iter().any(|a| a.contains(t.as_str()));
                let r = if found { Ok(()) } else { Err(format!("no action {t:?} (actions: {:?})", self.actions)) };
                self.actions.clear();
                r
            }
        };
        if let Err(m) = r {
            self.fail(line, m);
        }
    }

    /// This frame's inputs (call once per frame, before the UI pass).
    pub fn begin_frame(&mut self, ui: &Ui, layout: &LayoutCfg) -> Vec<Input> {
        if let Some(inputs) = self.queue.pop_front() {
            return inputs;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return Vec::new();
        }
        if let Some((line, text, left)) = self.until.take() {
            if find(&self.text, &text, None).is_some() {
                self.done_steps += 1;
            } else if left == 0 {
                self.fail(line, format!("{text:?} did not appear"));
            } else {
                self.until = Some((line, text, left - 1));
                return Vec::new();
            }
        }
        while self.pc < self.steps.len() {
            let (line, step) = self.steps[self.pc].clone();
            self.pc += 1;
            self.done_steps += 1;
            match step {
                Step::Expect(e) => self.check(line, &e, ui, layout),
                Step::Click(t, button) => match self.point(&t) {
                    Ok(p) => {
                        self.click(p, button);
                        break;
                    }
                    Err(m) => self.fail(line, m),
                },
                Step::CtrlClick(t, button) => match self.point(&t) {
                    Ok(p) => {
                        self.click_with(p, button, egui::Modifiers::CTRL);
                        break;
                    }
                    Err(m) => self.fail(line, m),
                },
                Step::ClickWith(t, mods) => match self.point(&t) {
                    Ok(p) => {
                        self.click_with(p, egui::PointerButton::Primary, mods);
                        break;
                    }
                    Err(m) => self.fail(line, m),
                },
                Step::DragWith(a, b, frames, modifiers) => match (self.point(&a), self.point(&b)) {
                    (Ok(a), Ok(b)) => {
                        let ev = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
                        self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(a))]);
                        self.queue.push_back(vec![Input::Egui(ev(a, true))]);
                        let n = frames.max(1);
                        for i in 1..=n {
                            let p = a + (b - a) * (i as f32 / n as f32);
                            self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(p))]);
                        }
                        self.queue.push_back(vec![Input::Egui(ev(b, false))]);
                        self.queue.push_back(Vec::new());
                        self.pointer = Some(b);
                        break;
                    }
                    (Err(m), _) | (_, Err(m)) => self.fail(line, m),
                },
                Step::Drag(a, b, frames) => match (self.point(&a), self.point(&b)) {
                    (Ok(a), Ok(b)) => {
                        let ev = |pos, pressed| egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        };
                        self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(a))]);
                        self.queue.push_back(vec![Input::Egui(ev(a, true))]);
                        let n = frames.max(1);
                        for i in 1..=n {
                            let p = a + (b - a) * (i as f32 / n as f32);
                            self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(p))]);
                        }
                        self.queue.push_back(vec![Input::Egui(ev(b, false))]);
                        self.queue.push_back(Vec::new());
                        self.pointer = Some(b);
                        break;
                    }
                    (Err(m), _) | (_, Err(m)) => self.fail(line, m),
                },
                Step::Hover(t) => match self.point(&t) {
                    Ok(p) => {
                        self.pointer = Some(p);
                        self.queue.push_back(vec![Input::Egui(egui::Event::PointerMoved(p))]);
                        self.queue.push_back(Vec::new());
                        break;
                    }
                    Err(m) => self.fail(line, m),
                },
                Step::Menu(path) => {
                    // The first item now; the rest as steps of their own,
                    // each found in the frame after the previous opened.
                    let mut rest: Vec<(usize, Step)> = Vec::new();
                    for (i, p) in path.iter().enumerate().skip(1) {
                        if i + 1 < path.len() {
                            rest.push((line, Step::Hover(Target::Text(p.clone(), None))));
                            rest.push((line, Step::Wait(4)));
                        }
                        rest.push((line, Step::Click(Target::Text(p.clone(), None), egui::PointerButton::Primary)));
                        rest.push((line, Step::Wait(2)));
                    }
                    let at = self.pc;
                    self.steps.splice(at..at, rest);
                    match self.point(&Target::Text(path[0].clone(), None)) {
                        Ok(p) => {
                            self.click(p, egui::PointerButton::Primary);
                            break;
                        }
                        Err(m) => self.fail(line, m),
                    }
                }
                Step::Tab(t) => {
                    self.queue.push_back(vec![Input::OpenTab(t)]);
                    self.queue.push_back(Vec::new());
                    break;
                }
                Step::Key(chord) => {
                    self.key(chord, None, 2, 2);
                    break;
                }
                Step::Type(s) => {
                    for c in s.chars() {
                        match keys::char_key(c) {
                            Some((k, shift)) => {
                                let mods = if shift { Mods::SHIFT } else { Mods::NONE };
                                let text = (!c.is_control()).then_some(c);
                                self.key(Chord::new(k, mods), text, 3, 6);
                            }
                            None => self.fail(line, format!("can't type {c:?}")),
                        }
                    }
                    break;
                }
                Step::Wait(n) => {
                    self.wait = n.saturating_sub(1);
                    return Vec::new();
                }
                Step::WaitUntil(text, max) => {
                    self.done_steps -= 1;
                    self.until = Some((line, text, max));
                    return Vec::new();
                }
                Step::Mouse(m) => {
                    self.queue.push_back(vec![Input::Mouse(m)]);
                    break;
                }
                Step::Dialog { save, path } => {
                    self.finish_dialogs();
                    self.dialog = Some((line, save, self.source_dir.join(path)));
                }
                Step::MarkFrame => self.marked = Some(self.frame),
                Step::Shot { name, crop, half } => {
                    // Of the frame about to be drawn.
                    self.shot = Some((name, crop, half));
                    return Vec::new();
                }
            }
        }
        self.queue.pop_front().unwrap_or_default()
    }

    /// After the frame: what it painted and where things are. Returns a
    /// screenshot to take of it.
    pub fn end_frame(&mut self, shapes: &[egui::epaint::ClippedShape], areas: Areas) -> Option<Shot> {
        self.text = texts(shapes);
        self.areas = areas;
        let (name, crop, half) = self.shot.take()?;
        let rect = match crop {
            Crop::Window => None,
            Crop::Picture => self.areas.picture,
            Crop::Central => self.areas.central,
            Crop::Dock(side) => self.areas.docks.iter().find(|(s, _)| *s == side).map(|(_, r)| *r),
        };
        Some(Shot { name, rect, half })
    }

    /// Only a matching, explicit script step can answer a file picker.
    pub fn apply_dialog(&mut self, action: &crate::ui::Action, ui: &mut Ui, cfg: &mut crate::config::Config) -> bool {
        use crate::ui::Action;
        let saving = match action {
            Action::SaveBytes { .. } | Action::SaveMusicAs { .. } => true,
            Action::MusicOpen | Action::ChooseGameAsset | Action::StudioOpen(_) => false,
            _ => return false,
        };
        let Some((line, requested_save, path)) = self.dialog.take() else { return false };
        if requested_save != saving {
            self.fail(line, format!("expected a {} dialog, got {}", if requested_save { "save" } else { "file-open" }, if saving { "save" } else { "file-open" }));
            return true;
        }
        let result = match action {
            Action::SaveBytes { data, .. } => std::fs::write(&path, data),
            Action::SaveMusicAs { data,.. } => std::fs::write(&path,data).map(|()| ui.music_saved(path.clone(),data.clone())),
            Action::ChooseGameAsset => ui.choose_game_asset(&path).map_err(std::io::Error::other),
            Action::MusicOpen => std::fs::read(&path).map(|bytes| ui.music_file_opened(path.clone(), bytes)),
            Action::StudioOpen(t) => std::fs::read(&path).map(|bytes| ui.graphics_file_opened(*t, path.clone(), bytes, cfg)),
            _ => unreachable!(),
        };
        if let Err(e) = result { self.fail(line, format!("{}: {e}", path.display())); }
        true
    }

    pub fn finish_dialogs(&mut self) {
        if let Some((line, _, path)) = self.dialog.take() {
            self.fail(line, format!("no matching file dialog for {}", path.display()));
        }
    }

    /// The Spectrum's key matrix was set to `keys`.
    pub fn note_keys(&mut self, keys: u64) {
        self.keys_seen |= keys;
    }

    /// The mouse joystick's bits and the frame counter now (Harness).
    #[cfg(test)]
    pub fn note_machine(&mut self, joystick: u8, frame: u64) {
        self.joystick = joystick;
        self.frame = frame;
    }

    /// Actions the frame produced, and shortcuts the host ran.
    pub fn note_action(&mut self, text: String) {
        self.actions.push(text);
    }
}

/// The winit logical key for a scripted key (what the symbolic keyboard reads).
fn logical(code: KeyCode, text: Option<char>) -> Logical {
    match (code, text) {
        (_, Some(c)) => Logical::Character(SmolStr::new(c.to_string())),
        (KeyCode::Enter, _) => Logical::Named(NamedKey::Enter),
        (KeyCode::Space, _) => Logical::Named(NamedKey::Space),
        (KeyCode::Tab, _) => Logical::Named(NamedKey::Tab),
        (KeyCode::Escape, _) => Logical::Named(NamedKey::Escape),
        (KeyCode::Backspace, _) => Logical::Named(NamedKey::Backspace),
        (KeyCode::ShiftLeft | KeyCode::ShiftRight, _) => Logical::Named(NamedKey::Shift),
        (KeyCode::ControlLeft | KeyCode::ControlRight, _) => Logical::Named(NamedKey::Control),
        (KeyCode::AltLeft | KeyCode::AltRight, _) => Logical::Named(NamedKey::Alt),
        _ => Logical::Unidentified(winit::keyboard::NativeKey::Unidentified),
    }
}

/// What a frame's scripted inputs did outside egui.
#[derive(Debug, Default)]
pub struct Routed {
    /// egui's events for the frame (before [`KeyFocus::filter`]).
    pub events: Vec<egui::Event>,
    /// The modifiers held.
    pub mods: egui::Modifiers,
    /// Shortcuts the UI did not run itself (the machine's: the host runs or
    /// records them).
    pub commands: Vec<Command>,
    /// The Spectrum's new key matrix, if it changed.
    pub keys: Option<u64>,
    /// The host mouse (the Harness's mouse joystick; the GPU runner has
    /// none).
    pub mouse: Vec<MouseIn>,
}

/// Feed a frame's inputs as the windowed app does: every key to egui
/// (filtered later by the focus model) and through [`Ui::route_key`].
pub fn route(
    inputs: Vec<Input>,
    ui: &mut Ui,
    status: &Status,
    layout: &LayoutCfg,
    keyboard: &mut Keyboard,
) -> Routed {
    let mut out = Routed::default();
    for i in inputs {
        match i {
            Input::Egui(e) => out.events.push(e),
            Input::OpenTab(t) => ui.open_tab(t),
            Input::Mouse(m) => out.mouse.push(m),
            Input::Key { chord, pressed, text } => {
                let modifiers = chord.mods.to_egui();
                out.mods = if pressed { modifiers } else { egui::Modifiers::NONE };
                if let Some(key) = keys::egui_key(chord.key) {
                    out.events.push(egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
                }
                if pressed
                    && let Some(c) = text
                    && !chord.mods.ctrl
                    && !chord.mods.alt
                    && !chord.mods.logo
                {
                    out.events.push(egui::Event::Text(c.to_string()));
                }
                // The modifier keys go down first and up last, each a key
                // event of its own (as a keyboard sends them).
                let m = chord.mods;
                let held: Vec<KeyCode> = [(m.ctrl, KeyCode::ControlLeft), (m.alt, KeyCode::AltLeft), (m.shift, KeyCode::ShiftLeft)]
                    .into_iter()
                    .filter_map(|(on, k)| on.then_some(k))
                    .collect();
                let mut seq: Vec<(Chord, Option<char>)> = Vec::new();
                if pressed {
                    seq.extend(held.iter().map(|k| (Chord::new(*k, m), None)));
                    seq.push((chord, text));
                } else {
                    seq.push((chord, None));
                    seq.extend(held.iter().rev().map(|k| (Chord::new(*k, Mods::NONE), None)));
                }
                for (c, text) in seq {
                    let cx = ui.key_context(status, layout);
                    match ui.route_key(c, pressed, false, &cx) {
                        KeyRoute::Shortcut(cmd) => {
                            if !ui.shortcut(cmd, layout) {
                                out.commands.push(cmd);
                            }
                        }
                        KeyRoute::DismissStart => ui.start = false,
                        KeyRoute::Spectrum => {
                            let change = keyboard.event(PhysicalKey::Code(c.key), &logical(c.key, text), pressed);
                            if let Some(k) = change.keys {
                                out.keys = Some(k);
                            }
                        }
                        KeyRoute::Ui | KeyRoute::Nowhere => {}
                    }
                }
            }
        }
    }
    out
}

/// Apply a key matrix to a machine (as the emulation thread does).
pub fn apply_keys(m: &mut zx::Machine, applied: &mut u64, keys: u64) {
    let changed = keys ^ *applied;
    for k in crate::input::keyboard::ALL_KEYS {
        let b = crate::input::keyboard::bit(k);
        if changed & b != 0 {
            m.key(k, keys & b != 0);
        }
    }
    *applied = keys;
}

/// A screenshot of part of the window: crop (in pixels) and halve.
pub fn crop_rgba(rgba: &[u8], w: u32, h: u32, rect: Option<Rect>, ppp: f32, half: bool) -> (u32, u32, Vec<u8>) {
    let (x0, y0, x1, y1) = match rect {
        Some(r) => (
            ((r.min.x * ppp).floor().max(0.0) as u32).min(w),
            ((r.min.y * ppp).floor().max(0.0) as u32).min(h),
            ((r.max.x * ppp).ceil().max(0.0) as u32).min(w),
            ((r.max.y * ppp).ceil().max(0.0) as u32).min(h),
        ),
        None => (0, 0, w, h),
    };
    let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y1 {
        let s = ((y * w + x0) * 4) as usize;
        out.extend_from_slice(&rgba[s..s + (cw * 4) as usize]);
    }
    if !half || cw < 2 || ch < 2 {
        return (cw, ch, out);
    }
    let (hw, hh) = (cw / 2, ch / 2);
    let mut small = Vec::with_capacity((hw * hh * 4) as usize);
    for y in 0..hh {
        for x in 0..hw {
            for c in 0..4 {
                let p = |dx: u32, dy: u32| out[(((y * 2 + dy) * cw + x * 2 + dx) * 4 + c) as usize] as u32;
                small.push(((p(0, 0) + p(1, 0) + p(0, 1) + p(1, 1) + 2) / 4) as u8);
            }
        }
    }
    (hw, hh, small)
}

/// The UI and a machine without a window or GPU, driven frame by frame
/// (the tests' way to run scripts; `--headless --script` adds the GPU).
#[cfg(test)]
pub struct Harness {
    pub ctx: egui::Context,
    pub ui: Ui,
    pub cfg: crate::config::Config,
    pub machine: zx::Machine,
    pub status: Status,
    pub keyboard: Keyboard,
    applied: u64,
    pub size: (f32, f32),
    pub frame: u64,
    pub actions: Vec<Action>,
    /// The mouse joystick as `App` runs it (U1-17).
    pub mouse: crate::input::mouse_joy::MouseControl,
    pub mouse_captured: bool,
    /// A small rewind history (the emulation thread's, cut down): states
    /// before each frame; Rewind held steps back a frame each frame.
    history: Vec<Vec<u8>>,
    rewinding: bool,
    /// The last frame's accessibility labels (role, label or value), once
    /// `ctx.enable_accesskit()` is on (U1-12).
    pub access: Vec<(egui::Role, String)>,
}

#[cfg(test)]
impl Harness {
    pub fn new(mode: UiMode) -> Harness {
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        crate::ui::style(&ctx);
        let mut ui = Ui::new();
        let mut cfg = crate::config::Config::default();
        ui.restore_layout(&mut cfg.ui.layout);
        cfg.ui.layout.mode = mode;
        let machine = zx::Machine::new(zx::Model::Spectrum48k);
        let keyboard = Keyboard::new(cfg.input.keyboard_mode, false, crate::input::keyboard::fire_key(&cfg.input.fire_key));
        Harness {
            ctx,
            ui,
            cfg,
            machine,
            status: Status::default(),
            keyboard,
            applied: 0,
            size: (1600.0, 1000.0),
            frame: 0,
            actions: Vec::new(),
            mouse: Default::default(),
            mouse_captured: false,
            history: Vec::new(),
            rewinding: false,
            access: Vec::new(),
        }
    }

    /// The host's mouse in joystick mode, as `App` handles it: a click on
    /// the picture takes the pointer, a menu lets it go, bound buttons fire
    /// or run commands. Returns the joystick bits for the Kempston port.
    fn mouse_frame(&mut self, events: &[MouseIn], ctrl: bool, runner: Option<&mut Runner>) -> u8 {
        use crate::input::mouse_joy::Press;
        let now = self.frame as f64 / 50.0;
        self.mouse.configure(&self.cfg.input);
        let picture = self.ui.picture;
        let mut notes = Vec::new();
        for m in events {
            match *m {
                MouseIn::Move(dx, dy) if self.mouse_captured && !self.ui.mouse_blocked => self.mouse.joy.motion(dx, dy),
                MouseIn::Move(..) => {}
                MouseIn::Button(b, pressed, at) => {
                    // A menu has the mouse: the click is its own.
                    if self.ui.mouse_blocked && !self.mouse_captured {
                        continue;
                    }
                    let on_picture = at.is_none_or(|p| picture.is_some_and(|r| r.contains(p)));
                    match self.mouse.button_event(self.mouse_captured, b, pressed, ctrl, on_picture) {
                        Press::Capture => self.mouse_captured = true,
                        Press::Menus => {
                            self.mouse_captured = false;
                            self.rewinding = false;
                            let _ = self.mouse.release();
                            self.ui.open_menus();
                        }
                        Press::Command(c, p) => {
                            if c == Command::Rewind {
                                self.rewinding = p;
                            }
                            notes.push(format!("command:{c:?}:{p}"));
                        }
                        Press::None => {}
                    }
                }
                MouseIn::Wheel(up) => {
                    use crate::input::bindings::MouseButton as B;
                    for (c, p) in self.mouse.wheel(if up { B::WheelUp } else { B::WheelDown }, now) {
                        notes.push(format!("command:{c:?}:{p}"));
                    }
                }
            }
        }
        // A menu opened (Alt, the top edge): the pointer is let go.
        if self.mouse_captured && self.ui.mouse_blocked {
            self.mouse_captured = false;
            for (c, _) in self.mouse.release() {
                if c == Command::Rewind {
                    self.rewinding = false;
                }
            }
        }
        if let Some(r) = runner {
            for n in notes {
                r.note_action(n);
            }
        }
        if self.cfg.input.mouse_joystick && self.mouse_captured { self.mouse.tick(now).joy } else { 0 }
    }

    /// One frame: the machine runs, the script's inputs go in, the UI draws.
    pub fn frame(&mut self, mut runner: Option<&mut Runner>) {
        let inputs = match runner.as_deref_mut() {
            Some(r) => r.begin_frame(&self.ui, &self.cfg.ui.layout),
            None => Vec::new(),
        };
        let layout = self.cfg.ui.layout.clone();
        let routed = route(inputs, &mut self.ui, &self.status, &layout, &mut self.keyboard);
        if let Some(k) = routed.keys {
            apply_keys(&mut self.machine, &mut self.applied, k);
            if let Some(r) = runner.as_deref_mut() {
                r.note_keys(k);
            }
        }
        let joy = self.mouse_frame(&routed.mouse, routed.mods.ctrl, runner.as_deref_mut());
        self.machine.joystick(zx::JoystickKind::Kempston, joy);
        if let Some(r) = runner.as_deref_mut() {
            for c in &routed.commands {
                r.note_action(format!("shortcut:{c:?}"));
                if let Some(a) = self.ui.debugger_shortcut(*c, &self.status, &layout) {
                    r.note_action(format!("{a:?}"));
                }
            }
        }
        if self.rewinding && self.history.len() >= 2 {
            // Back one frame: the state before the previous frame, run.
            self.history.pop();
            let s = self.history.last().cloned().unwrap_or_default();
            let _ = self.machine.load_state(&s);
        } else {
            self.history.push(self.machine.save_state());
            if self.history.len() > 200 {
                self.history.remove(0);
            }
        }
        self.machine.run_frame();
        self.status.model = self.machine.model();
        self.status.frame = self.machine.frame_count();
        if let Some(r) = runner.as_deref_mut() {
            r.note_machine(joy, self.status.frame);
        }
        let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(self.size.0, self.size.1));
        let mut raw = egui::RawInput {
            screen_rect: Some(window),
            time: Some(self.frame as f64 / 50.0),
            events: routed.events,
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        self.ui.focus.filter(&mut raw);
        let display = crate::video::display_settings(&self.cfg, self.status.model);
        let input = crate::ui::UiInput {
            status: &self.status,
            gpu: "test",
            present_mode: "test".into(),
            validation: false,
            audio: None,
            file_name: None,
            render_ms: 0.0,
            display_fps: 50.0,
            mouse_captured: false,
            fullscreen: false,
            refresh_hz: None,
            display: &display,
        };
        let (ui, cfg) = (&mut self.ui, &mut self.cfg);
        let (mut full, actions) = crate::ui::run_frame_with_actions(&self.ctx, raw, |root| ui.draw(root, cfg, &input));
        full.textures_delta.clear();
        if let Some(u) = full.platform_output.accesskit_update.take() {
            self.access = u
                .nodes
                .iter()
                .filter_map(|(_, n)| Some((n.role(), n.label().or(n.value())?.to_string())))
                .collect();
        }
        if let Some(r) = runner.as_deref_mut() {
            for a in &actions {
                r.note_action(format!("{a:?}"));
                r.apply_dialog(a, &mut self.ui, &mut self.cfg);
            }
            let _ = r.end_frame(&full.shapes, Areas::of(&self.ui, window));
        }
        self.actions.extend(actions);
        self.frame += 1;
    }

    /// Run a script to its end (at most `max` frames); its failures.
    pub fn run(&mut self, script: &str, max: u64) -> Vec<String> {
        let mut r = Runner::new(script).expect("script parses");
        for _ in 0..max {
            if r.done() {
                break;
            }
            self.frame(Some(&mut r));
        }
        if !r.done() {
            r.failures.push(format!("the script did not finish in {max} frames"));
        }
        r.finish_dialogs();
        r.failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_picture_menu_asks_for_the_clicked_screen_plane() {
        for (label, expected) in [
            ("Who drew this pixel?", zx_unit::call::bitmap_offset(16,100) as u16),
            ("Who coloured this cell?", 6144 + 12 * 32 + 16),
        ] {
            let mut h = Harness::new(UiMode::Studio);
            h.ui.start = false;
            h.status.debug_stopped = true;
            let mut travel = crate::script_travel::ScriptTravel::new();
            travel.h.begin(&h.machine, zx_history::Origin::load("pixel test", None));
            travel.fill(&mut h.status);
            let errors = h.run(&format!("wait 2\nrclick picture\nwait 3\nexpect text \"{label}\"\nclick \"{label}\"\nwait 1"), 60);
            assert!(errors.is_empty(), "{errors:?}");
            assert!(h.actions.contains(&Action::Travel(crate::ui::travel::TravelAct::Cmd(crate::emu::TravelCmd::ScreenWriter(expected)))), "{:?}", h.actions);
        }
    }

    #[test]
    fn parses_every_step() {
        let s = r#"
            # a comment
            click "Build & Run"
            click "Step" 2
            rclick picture
            hover dock:left
            click 10,20
            menu "File > Export > Tape as audio (WAV)…"
            tab debugger
            key Ctrl+S
            type "10 PRINT \"hi\"\n"
            wait 5
            wait-until "Built in" 30
            shot studio picture half
            expect text "Project"
            expect no-text "Nope"
            expect focus spectrum
            expect visible project
            expect hidden debugger
            expect mode studio
            expect spectrum-key P
            expect spectrum-key 1
            expect no-spectrum-key
            expect action Debug(StepOver)
        "#;
        let steps = parse(s).unwrap();
        assert_eq!(steps.len(), 22);
        assert_eq!(steps[0], (3, Step::Click(Target::Text("Build & Run".into(), None), egui::PointerButton::Primary)));
        assert_eq!(steps[1].1, Step::Click(Target::Text("Step".into(), Some(2)), egui::PointerButton::Primary));
        assert_eq!(steps[5].1, Step::Menu(vec!["File".into(), "Export".into(), "Tape as audio (WAV)…".into()]));
        assert_eq!(steps[6].1, Step::Tab(TabId::Debugger));
        assert_eq!(steps[8].1, Step::Type("10 PRINT \"hi\"\n".into()));
        assert_eq!(steps[11].1, Step::Shot { name: "studio".into(), crop: Crop::Picture, half: true });
        assert_eq!(steps[18].1, Step::Expect(Expect::SpectrumKey(zx::Key::P)));
        assert_eq!(steps[19].1, Step::Expect(Expect::SpectrumKey(zx::Key::N1)));
        for bad in ["click", "key Ctrl+Nope", "tab nonsense", "expect focus nobody", "fly away", "type \"x"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// Clicks find widgets by their text; menus open and pick; checks
    /// report what they found.
    #[test]
    fn clicks_menus_and_checks() {
        let mut h = Harness::new(UiMode::Studio);
        let fails = h.run(
            r#"
            wait 30
            expect visible project
            menu "View > Tabs > 💾  Memory"
            wait 3
            expect visible memory
            click "Project"
            wait 2
            expect visible project
            expect text "this text is nowhere"
            "#,
            400,
        );
        assert_eq!(fails.len(), 1, "{fails:?}");
        assert!(fails[0].contains("this text is nowhere"), "{fails:?}");
    }

    #[test]
    fn crop_and_halve() {
        let (w, h) = (4u32, 4u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [i as u8 * 10, 0, 0, 255]).collect();
        let (cw, ch, out) = crop_rgba(&rgba, w, h, Some(Rect::from_min_max(Pos2::new(1.0, 1.0), Pos2::new(3.0, 3.0))), 1.0, false);
        assert_eq!((cw, ch), (2, 2));
        assert_eq!(out[0], 50);
        let (hw, hh, small) = crop_rgba(&rgba, w, h, None, 1.0, true);
        assert_eq!((hw, hh), (2, 2));
        assert_eq!(small[0], ((0 + 10 + 40 + 50 + 2) / 4) as u8);
    }
}
