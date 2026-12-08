//! Ferrite's keyboard shortcuts (UX.md §12.11): one table. The app acts on
//! keys through it, the Keys tab lists it, menus and tooltips name keys from
//! it ([`hint`]), and UI scripts press keys by the names it parses.
//!
//! Layers:
//! * **F-keys** and **Left Alt** combinations are global: they act whoever
//!   has the keyboard (the Spectrum or a tool).
//! * **Ctrl** combinations (⌘ on macOS) act only while a tool has the keys;
//!   while the Spectrum has them, Ctrl is SYMBOL SHIFT. Ctrl+L (the game
//!   library) is the one global exception.
//! * **While the debugger has stopped the machine**, F5 continues, F10 steps
//!   over, F11 steps into, Shift+F11 steps out and Alt+F10 / Alt+F11 step
//!   back (as Klive, VS Code and DeZog). Reset is then Ctrl+F10 or the menu,
//!   so an IDE habit never resets the machine. Shift+F5 breaks while the
//!   machine runs with the Debugger or Source tab on screen.
//!
//! A new binding must not take a reserved key (§12.11); `no_conflicts`
//! below checks that no two bindings can fire for the same key at once.

use winit::keyboard::KeyCode;

const MAC: bool = cfg!(target_os = "macos");

/// Modifier keys held with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// ⌘ on macOS, the Windows/Super key elsewhere.
    pub logo: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };
    pub const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };
    pub const ALT: Mods = Mods { ctrl: false, shift: false, alt: true, logo: false };
    pub const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    pub const LOGO: Mods = Mods { ctrl: false, shift: false, alt: false, logo: true };
    /// Ctrl, or ⌘ on macOS: the "command" modifier of tool shortcuts.
    pub const PRIMARY: Mods = if MAC { Mods::LOGO } else { Mods::CTRL };

    pub fn from_winit(m: winit::keyboard::ModifiersState) -> Mods {
        Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key(), logo: m.super_key() }
    }

    pub fn to_egui(self) -> egui::Modifiers {
        egui::Modifiers {
            alt: self.alt,
            ctrl: self.ctrl,
            shift: self.shift,
            mac_cmd: MAC && self.logo,
            command: if MAC { self.logo } else { self.ctrl },
        }
    }

}

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: KeyCode,
    pub mods: Mods,
}

impl Chord {
    pub const fn new(key: KeyCode, mods: Mods) -> Chord {
        Chord { key, mods }
    }
}

/// When a binding acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// Always, whoever has the keyboard.
    Global,
    /// Always, except while the debugger has stopped the machine (a
    /// debugger key takes the key then).
    NotStopped,
    /// While the debugger has stopped the machine.
    Stopped,
    /// While the machine runs with the Debugger or Source tab on screen.
    DebugRunning,
    /// Only while a tool (a tab) has the keyboard.
    Tool,
    /// Only while the Editor's text has the keyboard (U7.3b: F12, F2 as
    /// in VS Code; elsewhere they keep their studio meaning).
    Editor,
    /// Always, unless Left Alt is the keyboard joystick's fire (Left Alt
    /// combinations then reach the Spectrum).
    NotAltFire,
    /// The key pressed and released alone (no other key between): a
    /// modifier key used on its own. Acts on the release.
    Tap,
}

impl When {
    /// When it acts, for the Keys tab ("" for always).
    pub fn label(self) -> &'static str {
        match self {
            When::Global | When::NotStopped | When::NotAltFire => "",
            When::Stopped => "stopped in the debugger",
            When::DebugRunning => "running, debugger shown",
            When::Tool => "a tool has the keys",
            When::Editor => "the Editor's text has the keys",
            When::Tap => "pressed and released alone",
        }
    }
}

/// What a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    ToggleMode,
    Controls,
    QuickSave,
    NextSlot,
    QuickLoad,
    TapeTab,
    TapePlay,
    DebuggerTab,
    Nmi,
    /// Held: fast-forward until released.
    FastForward,
    FastForwardToggle,
    /// Held: rewind until released.
    Rewind,
    /// S7: mark this moment ("I just died") on the session's timeline.
    MarkMoment,
    /// Back one frame (mouse and pad buttons; no key).
    RewindFrame,
    Pause,
    Turbo,
    Reset,
    HardReset,
    Fullscreen,
    Screenshot,
    Statistics,
    Library,
    /// The menus: in play mode the menu bar with its first menu open (for
    /// the arrow keys).
    Menus,
    // The debugger, while stopped (or running, for Break).
    Continue,
    Break,
    StepOver,
    StepInto,
    StepOut,
    StepBack,
    StepBackOver,
    /// Back to the previous breakpoint or watchpoint hit (the session
    /// history, S4).
    ReverseContinue,
    // A tool has the keys.
    Save,
    /// The Editor's find bar.
    Find,
    /// The Editor's go-to-line field.
    GoToLine,
    /// The Editor's find bar with the replace field (Ctrl+H, U7.1).
    Replace,
    /// The Editor (U7.0): go to a file of the project (Ctrl+P).
    QuickOpen,
    /// The next / previous tab, most recently used first (Ctrl+Tab).
    NextTab,
    PrevTab,
    /// Close the Editor's tab in front (Ctrl+W).
    CloseTab,
    /// A new untitled tab (Ctrl+N).
    NewTab,
    /// Find in the project's files (Ctrl+Shift+F).
    FindInFiles,
    /// Go to a symbol in the file (Ctrl+Shift+O).
    GoToSymbol,
    /// Back / forward through the cursor history (Alt+Left / Alt+Right).
    NavBack,
    NavForward,
    /// The language service (U7.3b), while the Editor's text has the keys:
    /// go to the definition (F12), list the references (Shift+F12),
    /// rename (F2), complete (Ctrl+Space).
    GoToDefinition,
    FindReferences,
    RenameSymbol,
    Complete,
    /// U7.4: signature help (Ctrl+Shift+Space) and quick fixes (Ctrl+.).
    SignatureHelp,
    QuickFix,
    /// U7.4: word wrap in the Editor's tab in front (Alt+Z).
    WordWrap,
    /// U7.4: the keys to view 1..4 of the split Editor (Ctrl+1..4).
    FocusView1,
    FocusView2,
    FocusView3,
    FocusView4,
    /// Split the Editor in two views (Ctrl+\, U7.2); again: one view.
    SplitEditor,
    /// The command palette (every menu item, tab and command by name).
    Palette,
    /// U1.3: the Editor in the centre and the screen in the left dock, or
    /// back (Ctrl+`, the key left of 1 on any layout).
    SwapEditor,
    Build,
    BuildRun,
    // macOS menu keys.
    Open,
    SaveSnapshot,
    Quit,
}

/// The Keys tab's sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Machine,
    Debugger,
    Tools,
}

impl Section {
    pub const ALL: [Section; 4] = [Section::General, Section::Machine, Section::Debugger, Section::Tools];

    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Machine => "Machine",
            Section::Debugger => "Debugger",
            Section::Tools => "Tools (while a tool has the keys)",
        }
    }
}

pub struct Binding {
    pub chord: Chord,
    pub when: When,
    pub command: Command,
    /// What it does, for the Keys tab.
    pub what: &'static str,
    pub section: Section,
    /// Only on macOS (true) / only elsewhere (false) / everywhere (None).
    pub mac: Option<bool>,
}

const fn b(key: KeyCode, mods: Mods, when: When, command: Command, what: &'static str, section: Section) -> Binding {
    Binding { chord: Chord::new(key, mods), when, command, what, section, mac: None }
}

const fn mac_only(mut x: Binding) -> Binding {
    x.mac = Some(true);
    x
}

const fn not_mac(mut x: Binding) -> Binding {
    x.mac = Some(false);
    x
}

use Command as C;
use KeyCode as K;
use Section as S;
use When as W;

/// Every binding. Order matters only for display; [`lookup`] checks that
/// at most one can match (the `no_conflicts` test).
pub const BINDINGS: &[Binding] = &[
    // The debugger first: they take F5, F10, F11 while stopped.
    b(K::F5, Mods::NONE, W::Stopped, C::Continue, "Continue", S::Debugger),
    b(K::F5, Mods::SHIFT, W::DebugRunning, C::Break, "Break (stop the machine)", S::Debugger),
    b(K::F10, Mods::NONE, W::Stopped, C::StepOver, "Step over (a line in Source, else an instruction)", S::Debugger),
    b(K::F11, Mods::NONE, W::Stopped, C::StepInto, "Step into", S::Debugger),
    b(K::F11, Mods::SHIFT, W::Stopped, C::StepOut, "Step out (run until the routine returns)", S::Debugger),
    b(K::F10, Mods::ALT, W::Stopped, C::StepBackOver, "Step back over (back a line in Source)", S::Debugger),
    b(K::F11, Mods::ALT, W::Stopped, C::StepBack, "Step back (one instruction, or a line in Source)", S::Debugger),
    b(K::F5, Mods::ALT, W::Stopped, C::ReverseContinue, "Reverse continue (back to the previous breakpoint hit)", S::Debugger),
    b(K::F10, Mods::CTRL, W::Global, C::Reset, "Reset (also while stopped)", S::Debugger),
    // General.
    b(K::F1, Mods::NONE, W::Global, C::ToggleMode, "Play mode (just the picture) / studio mode", S::General),
    b(K::AltLeft, Mods::NONE, W::Tap, C::Menus, "The menus from the keyboard: arrows move, Enter picks, Esc closes (not while Left Alt is the joystick's fire)", S::General),
    b(K::ContextMenu, Mods::NONE, W::Global, C::Menus, "The menus from the keyboard", S::General),
    b(K::F1, Mods::SHIFT, W::Global, C::Controls, "Controls: this game's keys, what it reads, your keyboard", S::General),
    b(K::KeyP, Mods::ALT, W::NotAltFire, C::Palette, "Command palette: every menu item, tab and command by name (not while Left Alt is the joystick's fire)", S::General),
    not_mac(b(K::KeyL, Mods::CTRL, W::Global, C::Library, "Game library", S::General)),
    mac_only(b(K::KeyL, Mods::LOGO, W::Global, C::Library, "Game library", S::General)),
    // U1.3: a physical key (the one left of 1), so it is there on every
    // layout; not a Spectrum key, so it acts whoever has the keys.
    b(K::Backquote, Mods::PRIMARY, W::Global, C::SwapEditor, "Swap screen and Editor (the Editor in the centre, the screen at the top of the left dock; again: back)", S::General),
    b(K::F4, Mods::NONE, W::Global, C::TapeTab, "Tape tab (again: close it)", S::General),
    b(K::F6, Mods::NONE, W::Global, C::DebuggerTab, "Debugger tab (again: close it)", S::General),
    b(K::F11, Mods::NONE, W::NotStopped, C::Fullscreen, "Fullscreen", S::General),
    b(K::Enter, Mods::ALT, W::Global, C::Fullscreen, "Fullscreen", S::General),
    b(K::F12, Mods::NONE, W::Global, C::Screenshot, "Screenshot (PNG in the Pictures folder)", S::General),
    b(K::F12, Mods::SHIFT, W::Global, C::Statistics, "Statistics (over the picture in play mode)", S::General),
    mac_only(b(K::KeyO, Mods::LOGO, W::Global, C::Open, "Open a file", S::General)),
    mac_only(b(K::KeyS, Mods::LOGO, W::NotStopped, C::SaveSnapshot, "Save a snapshot", S::General)),
    mac_only(b(K::KeyQ, Mods::LOGO, W::Global, C::Quit, "Quit", S::General)),
    mac_only(b(
        K::KeyF,
        Mods { ctrl: true, shift: false, alt: false, logo: true },
        W::Global,
        C::Fullscreen,
        "Fullscreen",
        S::General,
    )),
    // Machine.
    b(K::F2, Mods::NONE, W::Global, C::QuickSave, "Quick save", S::Machine),
    b(K::F2, Mods::SHIFT, W::Global, C::NextSlot, "Next quick-save slot", S::Machine),
    b(K::F3, Mods::NONE, W::Global, C::QuickLoad, "Quick load", S::Machine),
    b(K::F5, Mods::NONE, W::NotStopped, C::TapePlay, "Tape play / stop", S::Machine),
    b(K::F6, Mods::SHIFT, W::Global, C::Nmi, "NMI: DivMMC or Beta 128 magic button", S::Machine),
    b(K::F7, Mods::NONE, W::Global, C::FastForward, "Fast-forward while held", S::Machine),
    b(K::F7, Mods::SHIFT, W::Global, C::FastForwardToggle, "Fast-forward on / off", S::Machine),
    b(K::F8, Mods::NONE, W::Global, C::Rewind, "Rewind while held", S::Machine),
    b(K::KeyM, Mods::ALT, W::NotAltFire, C::MarkMoment, "Study: mark this moment (\"I just died\") on the session's timeline (not while Left Alt is the joystick's fire)", S::Machine),
    b(K::F9, Mods::NONE, W::Global, C::Pause, "Pause", S::Machine),
    b(K::F9, Mods::SHIFT, W::Global, C::Turbo, "Turbo (CPU speed) on / off", S::Machine),
    b(K::F10, Mods::NONE, W::NotStopped, C::Reset, "Reset", S::Machine),
    b(K::F10, Mods::SHIFT, W::NotStopped, C::HardReset, "Hard reset (power cycle)", S::Machine),
    mac_only(b(K::KeyP, Mods::LOGO, W::Global, C::Pause, "Pause", S::Machine)),
    mac_only(b(K::KeyT, Mods::LOGO, W::Global, C::Turbo, "Turbo on / off", S::Machine)),
    mac_only(b(K::KeyR, Mods::LOGO, W::NotStopped, C::Reset, "Reset", S::Machine)),
    // Tools: a tool has the keys (on macOS these take ⌘S and ⌘R then).
    b(K::KeyS, Mods::PRIMARY, W::Tool, C::Save, "Save the Editor's tab (the graphics editor's file in its canvas)", S::Tools),
    b(K::KeyF, Mods::PRIMARY, W::Tool, C::Find, "Find in the Editor's tab (Enter next, Shift+Enter previous, Esc closes)", S::Tools),
    b(K::KeyG, Mods::PRIMARY, W::Tool, C::GoToLine, "Go to a line in the Editor", S::Tools),
    b(K::KeyH, Mods::PRIMARY, W::Tool, C::Replace, "Find and replace in the Editor's tab", S::Tools),
    // The Editor (U7.0).
    b(K::KeyP, Mods::PRIMARY, W::Tool, C::QuickOpen, "Editor: go to a file of the project (or a recent one)", S::Tools),
    b(K::Tab, Mods::PRIMARY, W::Tool, C::NextTab, "Editor: the tab used before (hold Ctrl, Tab again for older ones)", S::Tools),
    b(
        K::Tab,
        Mods { ctrl: !MAC, shift: true, alt: false, logo: MAC },
        W::Tool,
        C::PrevTab,
        "Editor: the tab used least recently",
        S::Tools,
    ),
    b(K::KeyW, Mods::PRIMARY, W::Tool, C::CloseTab, "Editor: close the tab (asks when it has unsaved changes)", S::Tools),
    b(K::KeyN, Mods::PRIMARY, W::Tool, C::NewTab, "Editor: a new untitled tab", S::Tools),
    b(
        K::KeyF,
        Mods { ctrl: !MAC, shift: true, alt: false, logo: MAC },
        W::Tool,
        C::FindInFiles,
        "Editor: find in the project's files",
        S::Tools,
    ),
    b(
        K::KeyO,
        Mods { ctrl: !MAC, shift: true, alt: false, logo: MAC },
        W::Tool,
        C::GoToSymbol,
        "Editor: go to a label, function or procedure in the file",
        S::Tools,
    ),
    b(K::ArrowLeft, Mods::ALT, W::Tool, C::NavBack, "Editor: back to where the cursor was", S::Tools),
    b(K::ArrowRight, Mods::ALT, W::Tool, C::NavForward, "Editor: forward again", S::Tools),
    // The language service (U7.3b): only while the Editor's text has the
    // keys (F12 is the screenshot, Shift+F12 the statistics and F2 the
    // quick save everywhere else).
    b(K::F12, Mods::NONE, W::Editor, C::GoToDefinition, "Editor: go to the definition of the name at the cursor (Alt+Left comes back)", S::Tools),
    b(K::F12, Mods::SHIFT, W::Editor, C::FindReferences, "Editor: every reference to the name at the cursor, in a list", S::Tools),
    b(K::F2, Mods::NONE, W::Editor, C::RenameSymbol, "Editor: rename the name at the cursor everywhere (asm, C, BASIC), with a preview", S::Tools),
    b(K::Space, Mods::CTRL, W::Editor, C::Complete, "Editor: complete the word (also by itself after '.', '->' and two letters)", S::Tools),
    b(K::Space, Mods { ctrl: true, shift: true, alt: false, logo: false }, W::Editor, C::SignatureHelp, "Editor: the call's parameters (also by itself on '(' and ','; Esc closes)", S::Tools),
    b(K::KeyZ, Mods::ALT, W::Editor, C::WordWrap, "Editor: word wrap in this tab (on/off)", S::Tools),
    b(K::Digit1, Mods::PRIMARY, W::Editor, C::FocusView1, "Editor: the keys to view 1 of a split", S::Tools),
    b(K::Digit2, Mods::PRIMARY, W::Editor, C::FocusView2, "Editor: the keys to view 2 of a split", S::Tools),
    b(K::Digit3, Mods::PRIMARY, W::Editor, C::FocusView3, "Editor: the keys to view 3 of a split", S::Tools),
    b(K::Digit4, Mods::PRIMARY, W::Editor, C::FocusView4, "Editor: the keys to view 4 of a split", S::Tools),
    b(K::Period, Mods::PRIMARY, W::Editor, C::QuickFix, "Editor: quick fixes for the line, with a preview (also the gutter's lightbulb)", S::Tools),
    b(K::Backslash, Mods::PRIMARY, W::Tool, C::SplitEditor, "Editor: split into two views (again: one view; drag a tab onto a side to show it there)", S::Tools),
    b(
        K::KeyP,
        Mods { ctrl: !MAC, shift: true, alt: false, logo: MAC },
        W::Tool,
        C::Palette,
        "Command palette (as Alt+P)",
        S::Tools,
    ),
    b(K::KeyB, Mods::PRIMARY, W::Tool, C::Build, "Build the project", S::Tools),
    b(K::KeyR, Mods::PRIMARY, W::Tool, C::BuildRun, "Build & Run the project", S::Tools),
];

/// Bindings for this platform.
pub fn bindings() -> impl Iterator<Item = &'static Binding> {
    BINDINGS.iter().filter(|b| b.mac.is_none_or(|m| m == MAC))
}

/// The state shortcuts depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyContext {
    /// A tool has the keyboard (not the Spectrum).
    pub tool: bool,
    /// The Editor's text has it (a tool too).
    pub editor: bool,
    /// The debugger has stopped the machine (or it is paused with the
    /// Debugger or Source tab on screen).
    pub stopped: bool,
    /// The Debugger or Source tab is on screen.
    pub debugging: bool,
    /// Left Alt is the keyboard joystick's fire (no Alt tap then).
    pub alt_is_fire: bool,
}

impl When {
    fn holds(self, cx: &KeyContext) -> bool {
        match self {
            When::Global => true,
            When::NotStopped => !cx.stopped,
            When::Stopped => cx.stopped,
            When::DebugRunning => cx.debugging && !cx.stopped,
            // A tool binding takes precedence over a macOS ⌘ binding with
            // the same key only while a tool has the keys.
            When::Tool => cx.tool,
            When::Editor => cx.tool && cx.editor,
            When::NotAltFire => !cx.alt_is_fire,
            // Taps act on the release ([`tap`]).
            When::Tap => false,
        }
    }
}

/// The command for a key press, if any.
pub fn lookup(chord: Chord, cx: &KeyContext) -> Option<Command> {
    // Tool bindings first (macOS: ⌘S / ⌘R in a tool save and run).
    let mut found = None;
    for b in bindings() {
        if b.chord == chord && b.when.holds(cx) {
            if matches!(b.when, When::Tool | When::Editor) {
                return Some(b.command);
            }
            found = found.or(Some(b.command));
        }
    }
    found
}

/// The command of a key pressed and released alone (a [`When::Tap`]
/// binding), if any.
pub fn tap(key: KeyCode) -> Option<Command> {
    bindings().find(|b| b.when == When::Tap && b.chord.key == key).map(|b| b.command)
}

/// "Shift+F11", "Ctrl+L", "⌘L": a key as it is shown.
pub fn label(chord: Chord) -> String {
    let k = key_name(chord.key);
    let m = chord.mods;
    if MAC {
        let mut s = String::new();
        if m.ctrl {
            s.push('⌃');
        }
        if m.alt {
            s.push('⌥');
        }
        if m.shift {
            s.push('⇧');
        }
        if m.logo {
            s.push('⌘');
        }
        s + &k
    } else {
        let mut s = String::new();
        for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+"), (m.logo, "Super+")] {
            if on {
                s.push_str(name);
            }
        }
        s + &k
    }
}

/// The key for a command, as shown in menus and tooltips ("" if none).
/// Prefers the binding that acts whatever the debugger is doing.
pub fn hint(command: Command) -> String {
    bindings()
        .filter(|b| b.command == command)
        .min_by_key(|b| {
            let m = b.chord.mods;
            let rank = match b.when {
                When::Global | When::NotStopped | When::Tap => 0,
                _ => 1,
            };
            (rank, m.ctrl as u8 + m.shift as u8 + m.alt as u8 + m.logo as u8)
        })
        .map(|b| label(b.chord))
        .unwrap_or_default()
}

/// "Step over (F10)": a tooltip with its key.
pub fn with_key(text: &str, command: Command) -> String {
    let k = hint(command);
    if k.is_empty() { text.to_string() } else { format!("{text} ({k})") }
}

/// A key's name in labels and scripts.
pub fn key_name(k: KeyCode) -> String {
    let named = match k {
        K::Enter => "Enter",
        K::NumpadEnter => "Enter",
        K::Escape => "Esc",
        K::Tab => "Tab",
        K::Space => "Space",
        K::Backspace => "Backspace",
        K::Delete => "Delete",
        K::Insert => "Insert",
        K::ArrowLeft => "Left",
        K::ArrowRight => "Right",
        K::ArrowUp => "Up",
        K::ArrowDown => "Down",
        K::Home => "Home",
        K::End => "End",
        K::PageUp => "PageUp",
        K::PageDown => "PageDown",
        K::Equal => "=",
        K::Minus => "-",
        K::Comma => ",",
        K::Period => ".",
        K::Slash => "/",
        K::Semicolon => ";",
        K::Quote => "'",
        K::BracketLeft => "[",
        K::BracketRight => "]",
        K::Backslash => "\\",
        K::Backquote => "`",
        K::ContextMenu => "Menu",
        K::AltLeft => "Alt",
        K::AltRight => "AltGr",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    let dbg = format!("{k:?}");
    if let Some(l) = dbg.strip_prefix("Key") {
        return l.to_string();
    }
    if let Some(d) = dbg.strip_prefix("Digit") {
        return d.to_string();
    }
    dbg
}

/// A key by name ("F5", "Tab", "A", "7", "Esc", "Left"...), case-insensitive.
pub fn parse_key(name: &str) -> Option<KeyCode> {
    let n = name.trim();
    let lower = n.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => Some(K::Enter),
        "esc" | "escape" => Some(K::Escape),
        "tab" => Some(K::Tab),
        "space" => Some(K::Space),
        "backspace" => Some(K::Backspace),
        "delete" | "del" => Some(K::Delete),
        "insert" | "ins" => Some(K::Insert),
        "left" => Some(K::ArrowLeft),
        "right" => Some(K::ArrowRight),
        "up" => Some(K::ArrowUp),
        "down" => Some(K::ArrowDown),
        "home" => Some(K::Home),
        "end" => Some(K::End),
        "pageup" => Some(K::PageUp),
        "pagedown" => Some(K::PageDown),
        "lshift" | "shift" => Some(K::ShiftLeft),
        "rshift" => Some(K::ShiftRight),
        "ctrl" | "lctrl" => Some(K::ControlLeft),
        "alt" | "lalt" => Some(K::AltLeft),
        "menu" => Some(K::ContextMenu),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(f) = lower.strip_prefix('f')
        && let Ok(n) = f.parse::<u8>()
    {
        const F: [KeyCode; 12] =
            [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10, K::F11, K::F12];
        return F.get((n as usize).wrapping_sub(1)).copied();
    }
    let mut chars = n.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    char_key(c).map(|(k, _)| k)
}

/// "Ctrl+Shift+F11", "Alt+F10", "Tab": a chord by name.
pub fn parse_chord(text: &str) -> Option<Chord> {
    let parts: Vec<&str> = if text.len() > 1 && text.ends_with('+') {
        // "Ctrl++"
        let (m, _) = text.split_at(text.len() - 1);
        m.trim_end_matches('+').split('+').chain(std::iter::once("+")).collect()
    } else {
        text.split('+').collect()
    };
    let (key, mods) = parts.split_last()?;
    let mut m = Mods::NONE;
    for p in mods {
        match p.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => m.ctrl = true,
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            "cmd" | "super" | "logo" | "⌘" => m.logo = true,
            "primary" => {
                m.ctrl |= Mods::PRIMARY.ctrl;
                m.logo |= Mods::PRIMARY.logo;
            }
            _ => return None,
        }
    }
    Some(Chord::new(parse_key(key)?, m))
}

/// The key that types a character on a US layout, and whether Shift is
/// needed.
pub fn char_key(c: char) -> Option<(KeyCode, bool)> {
    const LETTERS: [KeyCode; 26] = [
        K::KeyA, K::KeyB, K::KeyC, K::KeyD, K::KeyE, K::KeyF, K::KeyG, K::KeyH, K::KeyI, K::KeyJ, K::KeyK,
        K::KeyL, K::KeyM, K::KeyN, K::KeyO, K::KeyP, K::KeyQ, K::KeyR, K::KeyS, K::KeyT, K::KeyU, K::KeyV,
        K::KeyW, K::KeyX, K::KeyY, K::KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        K::Digit0, K::Digit1, K::Digit2, K::Digit3, K::Digit4, K::Digit5, K::Digit6, K::Digit7, K::Digit8,
        K::Digit9,
    ];
    Some(match c {
        'a'..='z' => (LETTERS[(c as u8 - b'a') as usize], false),
        'A'..='Z' => (LETTERS[(c as u8 - b'A') as usize], true),
        '0'..='9' => (DIGITS[(c as u8 - b'0') as usize], false),
        ' ' => (K::Space, false),
        '\n' => (K::Enter, false),
        '\t' => (K::Tab, false),
        '-' => (K::Minus, false),
        '_' => (K::Minus, true),
        '=' => (K::Equal, false),
        '+' => (K::Equal, true),
        ',' => (K::Comma, false),
        '<' => (K::Comma, true),
        '.' => (K::Period, false),
        '>' => (K::Period, true),
        '/' => (K::Slash, false),
        '?' => (K::Slash, true),
        ';' => (K::Semicolon, false),
        ':' => (K::Semicolon, true),
        '\'' => (K::Quote, false),
        '"' => (K::Quote, true),
        '[' => (K::BracketLeft, false),
        '{' => (K::BracketLeft, true),
        ']' => (K::BracketRight, false),
        '}' => (K::BracketRight, true),
        '\\' => (K::Backslash, false),
        '|' => (K::Backslash, true),
        '`' => (K::Backquote, false),
        '~' => (K::Backquote, true),
        '!' => (K::Digit1, true),
        '@' => (K::Digit2, true),
        '#' => (K::Digit3, true),
        '$' => (K::Digit4, true),
        '%' => (K::Digit5, true),
        '^' => (K::Digit6, true),
        '&' => (K::Digit7, true),
        '*' => (K::Digit8, true),
        '(' => (K::Digit9, true),
        ')' => (K::Digit0, true),
        _ => return None,
    })
}

/// egui's name for a physical key (what egui-winit sends).
pub fn egui_key(k: KeyCode) -> Option<egui::Key> {
    use egui::Key as E;
    let name = key_name(k);
    Some(match k {
        K::Enter | K::NumpadEnter => E::Enter,
        K::Escape => E::Escape,
        K::Tab => E::Tab,
        K::Space => E::Space,
        K::Backspace => E::Backspace,
        K::Delete => E::Delete,
        K::Insert => E::Insert,
        K::ArrowLeft => E::ArrowLeft,
        K::ArrowRight => E::ArrowRight,
        K::ArrowUp => E::ArrowUp,
        K::ArrowDown => E::ArrowDown,
        K::Home => E::Home,
        K::End => E::End,
        K::PageUp => E::PageUp,
        K::PageDown => E::PageDown,
        K::Equal => E::Equals,
        K::Minus => E::Minus,
        K::Comma => E::Comma,
        K::Period => E::Period,
        K::Slash => E::Slash,
        K::Semicolon => E::Semicolon,
        K::Quote => E::Quote,
        K::BracketLeft => E::OpenBracket,
        K::BracketRight => E::CloseBracket,
        K::Backslash => E::Backslash,
        K::Backquote => E::Backtick,
        _ => return E::from_name(&name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No key can fire two bindings at once, in any state.
    #[test]
    fn no_conflicts() {
        for (tool, editor) in [(false, false), (true, false), (true, true)] {
            for stopped in [false, true] {
                for debugging in [false, true] {
                    let cx = KeyContext { tool, editor, stopped, debugging, ..KeyContext::default() };
                    let list: Vec<&Binding> = bindings().filter(|b| b.when.holds(&cx)).collect();
                    for (i, a) in list.iter().enumerate() {
                        for b in &list[i + 1..] {
                            let same = a.chord == b.chord && a.command != b.command;
                            // A tool binding may shadow a macOS ⌘ key in a tool.
                            // An Editor binding shadows a global F-key in its text.
                            let shadow = a.when == When::Tool || b.when == When::Tool || a.when == When::Editor || b.when == When::Editor;
                            assert!(!same || shadow, "{:?} and {:?} both on {}", a.command, b.command, label(a.chord));
                        }
                    }
                }
            }
        }
    }

    /// The reserved keys of §12.11: IDE keys while stopped, the usual ones
    /// otherwise; Ctrl shortcuts only for tools.
    #[test]
    fn debugger_keys_while_stopped() {
        let run = KeyContext::default();
        let stopped = KeyContext { stopped: true, debugging: true, ..KeyContext::default() };
        let f = |k, m| Chord::new(k, m);
        assert_eq!(lookup(f(K::F10, Mods::NONE), &run), Some(Command::Reset));
        assert_eq!(lookup(f(K::F10, Mods::NONE), &stopped), Some(Command::StepOver));
        assert_eq!(lookup(f(K::F5, Mods::NONE), &run), Some(Command::TapePlay));
        assert_eq!(lookup(f(K::F5, Mods::NONE), &stopped), Some(Command::Continue));
        assert_eq!(lookup(f(K::F11, Mods::NONE), &run), Some(Command::Fullscreen));
        assert_eq!(lookup(f(K::F11, Mods::NONE), &stopped), Some(Command::StepInto));
        assert_eq!(lookup(f(K::F11, Mods::SHIFT), &stopped), Some(Command::StepOut));
        assert_eq!(lookup(f(K::F11, Mods::ALT), &stopped), Some(Command::StepBack));
        assert_eq!(lookup(f(K::F10, Mods::ALT), &stopped), Some(Command::StepBackOver));
        assert_eq!(lookup(f(K::F10, Mods::SHIFT), &stopped), None, "no hard reset by accident");
        assert_eq!(lookup(f(K::F10, Mods::CTRL), &stopped), Some(Command::Reset));
        let watching = KeyContext { debugging: true, ..KeyContext::default() };
        assert_eq!(lookup(f(K::F5, Mods::SHIFT), &watching), Some(Command::Break));
        assert_eq!(lookup(f(K::F5, Mods::SHIFT), &run), None);
        // Ctrl is SYMBOL SHIFT for the Spectrum; a tool gets Ctrl+B.
        let p = Mods::PRIMARY;
        assert_eq!(lookup(f(K::KeyB, p), &run), None);
        assert_eq!(lookup(f(K::KeyB, p), &KeyContext { tool: true, ..run }), Some(Command::Build));
        assert_eq!(lookup(f(K::KeyR, p), &KeyContext { tool: true, ..run }), Some(Command::BuildRun));
        if !MAC {
            assert_eq!(lookup(f(K::KeyL, Mods::CTRL), &run), Some(Command::Library));
            assert_eq!(hint(Command::Reset), "F10");
            assert_eq!(hint(Command::StepOut), "Shift+F11");
            assert_eq!(hint(Command::Build), "Ctrl+B");
        }
    }

    /// The Editor's keys (U7.0) act only while a tool has the keys (Ctrl
    /// is SYMBOL SHIFT for the Spectrum), also while the debugger has
    /// stopped the machine, and take no debugger key.
    #[test]
    fn editor_keys() {
        let p = Mods::PRIMARY;
        let ps = Mods { shift: true, ..p };
        let tool = KeyContext { tool: true, ..KeyContext::default() };
        let stopped = KeyContext { tool: true, stopped: true, debugging: true, ..KeyContext::default() };
        let spectrum = KeyContext::default();
        for (chord, c) in [
            (Chord::new(K::KeyP, p), Command::QuickOpen),
            (Chord::new(K::Tab, p), Command::NextTab),
            (Chord::new(K::Tab, ps), Command::PrevTab),
            (Chord::new(K::KeyW, p), Command::CloseTab),
            (Chord::new(K::KeyN, p), Command::NewTab),
            (Chord::new(K::KeyF, ps), Command::FindInFiles),
            (Chord::new(K::KeyO, ps), Command::GoToSymbol),
            (Chord::new(K::ArrowLeft, Mods::ALT), Command::NavBack),
            (Chord::new(K::ArrowRight, Mods::ALT), Command::NavForward),
            (Chord::new(K::Backslash, p), Command::SplitEditor),
        ] {
            assert_eq!(lookup(chord, &tool), Some(c), "{}", label(chord));
            assert_eq!(lookup(chord, &stopped), Some(c), "{} while stopped", label(chord));
            assert_eq!(lookup(chord, &spectrum), None, "{} reaches the Spectrum", label(chord));
            assert!(!matches!(chord.key, K::F5 | K::F10 | K::F11), "a debugger key");
        }
        // The palette keeps Ctrl+Shift+P; Ctrl+F stays the file's find.
        assert_eq!(lookup(Chord::new(K::KeyP, ps), &tool), Some(Command::Palette));
        assert_eq!(lookup(Chord::new(K::KeyF, p), &tool), Some(Command::Find));
    }

    /// The language service's keys (U7.3b) act only while the Editor's
    /// text has the keys; elsewhere F12, Shift+F12 and F2 keep their studio
    /// meaning and Ctrl+Space reaches the Spectrum (SYMBOL SHIFT + SPACE).
    #[test]
    fn language_keys() {
        let editor = KeyContext { tool: true, editor: true, ..KeyContext::default() };
        let tool = KeyContext { tool: true, ..KeyContext::default() };
        let spectrum = KeyContext { editor: true, ..KeyContext::default() };
        for (chord, c, elsewhere) in [
            (Chord::new(K::F12, Mods::NONE), Command::GoToDefinition, Some(Command::Screenshot)),
            (Chord::new(K::F12, Mods::SHIFT), Command::FindReferences, Some(Command::Statistics)),
            (Chord::new(K::F2, Mods::NONE), Command::RenameSymbol, Some(Command::QuickSave)),
            (Chord::new(K::Space, Mods::CTRL), Command::Complete, None),
            (Chord::new(K::Period, Mods::PRIMARY), Command::QuickFix, None),
        ] {
            assert_eq!(lookup(chord, &editor), Some(c), "{}", label(chord));
            assert_eq!(lookup(chord, &tool), elsewhere, "{} in another tool", label(chord));
            assert_eq!(lookup(chord, &spectrum), elsewhere, "{} with the Spectrum", label(chord));
        }
        let stopped = KeyContext { stopped: true, debugging: true, ..editor };
        assert_eq!(lookup(Chord::new(K::F12, Mods::NONE), &stopped), Some(Command::GoToDefinition));
        assert_eq!(lookup(Chord::new(K::F10, Mods::NONE), &stopped), Some(Command::StepOver), "the debugger's keys stay");
    }

    /// U1.3: Ctrl+` swaps the screen and the Editor whoever has the keys
    /// (it is no Spectrum key), also while the debugger has stopped the
    /// machine, and takes no other binding's key.
    #[test]
    fn swap_key() {
        let chord = Chord::new(K::Backquote, Mods::PRIMARY);
        for cx in [
            KeyContext::default(),
            KeyContext { tool: true, ..KeyContext::default() },
            KeyContext { tool: true, editor: true, ..KeyContext::default() },
            KeyContext { tool: true, editor: true, stopped: true, debugging: true, ..KeyContext::default() },
        ] {
            assert_eq!(lookup(chord, &cx), Some(Command::SwapEditor), "{cx:?}");
        }
        assert_eq!(bindings().filter(|b| b.chord.key == K::Backquote).count(), 1);
        assert_eq!(egui_key(K::Backquote), Some(egui::Key::Backtick));
        if !MAC {
            assert_eq!(hint(Command::SwapEditor), "Ctrl+`");
            assert_eq!(parse_chord("Ctrl+`"), Some(chord));
        }
    }

    #[test]
    fn names_round_trip() {
        for b in bindings() {
            let text = label(b.chord);
            if !MAC {
                assert_eq!(parse_chord(&text), Some(b.chord), "{text}");
            }
            // egui has no key for Alt alone or the Menu key.
            let egui_less = b.when == When::Tap || b.chord.key == K::ContextMenu;
            assert!(egui_less || egui_key(b.chord.key).is_some(), "{text}");
        }
        assert_eq!(parse_chord("Tab"), Some(Chord::new(K::Tab, Mods::NONE)));
        assert_eq!(parse_chord("ctrl+shift+p"), Some(Chord::new(K::KeyP, Mods { ctrl: true, shift: true, ..Mods::NONE })));
        assert_eq!(parse_chord("Ctrl+Nope"), None);
        assert_eq!(char_key('"'), Some((K::Quote, true)));
        assert_eq!(egui_key(K::KeyQ), Some(egui::Key::Q));
        assert_eq!(egui_key(K::Digit7), Some(egui::Key::Num7));
    }
}
