//! Who has the keyboard (UX.md §12.11, U1-1): **the Spectrum** (the
//! picture) or **a tool** (a tab). Both want the same keys, so exactly one
//! of them owns the keyboard at a time.
//!
//! * The Spectrum owns it at start, in play mode, after a click on the
//!   picture and after Esc in a tool (once no popup is open). egui then
//!   gets no key presses but Escape (it closes menus and answers
//!   questions): no Tab or arrow focus moves, no hidden Ctrl+= zoom, no
//!   shortcut of a hovered tool. The Studio status bar names the keyboard owner.
//! * A tool owns it after a click in a dock, or when one of its widgets
//!   takes keyboard focus (a text field opened with focus). The Spectrum
//!   then gets no key presses; its held keys are released.
//! * F-keys, Left Alt combinations and Ctrl+L act in both states
//!   ([`super::keys`]); Ctrl combinations act only for a tool.
//! * A modal question (unsaved changes, the machine question) takes the
//!   keyboard while it is up, without changing the owner.
//!
//! The windowed app, headless scripts and the tests all route keys through
//! [`Ui::route_key`] and filter egui's input with [`KeyFocus::filter`].

use egui::Rect;
use winit::keyboard::KeyCode;

use super::Ui;
use super::keys::{self, Chord, Command, KeyContext};
use crate::config::{LayoutCfg, TabId, UiMode};
use crate::emu::Status;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Spectrum,
    Tool,
}

#[derive(Debug)]
pub struct KeyFocus {
    owner: Owner,
    /// A popup (menu, combo box) was open at the end of the last frame:
    /// it has the keys (arrows move in a menu, Esc closes it).
    popup: bool,
    /// A modifier key went down alone (a tap if it comes up alone).
    tap: Option<KeyCode>,
    /// A modal question was up at the end of the last frame.
    modal: bool,
    /// The owner changed since the app last asked.
    changed: bool,
    /// The Editor is on screen: its shortcuts are not also egui's (set
    /// every frame).
    pub editor_keys: bool,
    /// U1.3: the Editor is in the centre and the screen in the left dock
    /// (set every frame): Esc gives the Editor the keys, never the game.
    pub swapped: bool,
}

impl Default for KeyFocus {
    fn default() -> Self {
        KeyFocus {
            owner: Owner::Spectrum,
            popup: false,
            tap: None,
            modal: false,
            changed: false,
            editor_keys: false,
            swapped: false,
        }
    }
}

/// An Editor shortcut (U7.0) as egui sees it: egui would also act on these
/// in a text field (Ctrl+W deletes a word, Ctrl+Tab types a tab, Alt+Left
/// moves by a word), so they are taken out of egui's input.
fn editor_key(key: egui::Key, m: egui::Modifiers) -> bool {
    use keys::Command as C;
    keys::bindings().any(|b| {
        matches!(
            b.command,
            C::QuickOpen
                | C::NextTab
                | C::PrevTab
                | C::CloseTab
                | C::NewTab
                | C::FindInFiles
                | C::GoToSymbol
                | C::NavBack
                | C::NavForward
                | C::SplitEditor
                | C::GoToDefinition
                | C::FindReferences
                | C::RenameSymbol
                | C::Complete
                | C::SignatureHelp
                | C::QuickFix
                | C::WordWrap
                | C::FocusView1
                | C::FocusView2
                | C::FocusView3
                | C::FocusView4
        ) && keys::egui_key(b.chord.key) == Some(key)
            && {
                let e = b.chord.mods.to_egui();
                e.ctrl == m.ctrl && e.shift == m.shift && e.alt == m.alt && e.command == m.command
            }
    })
}

/// Where a key event goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    /// A Ferrite shortcut.
    Shortcut(Command),
    /// The Spectrum's keyboard.
    Spectrum,
    /// egui only (a tool or a question has the keys).
    Ui,
    /// The start screen goes away (the key is not typed).
    DismissStart,
    /// Nobody (an F-key without a binding, a repeat, ⌘+key on macOS).
    Nowhere,
}

impl KeyFocus {
    pub fn owner(&self) -> Owner {
        self.owner
    }

    /// The Spectrum gets key presses (it owns the keyboard, and no question
    /// or menu is up).
    pub fn spectrum_has_keys(&self) -> bool {
        self.owner == Owner::Spectrum && !self.modal && !self.popup
    }

    /// A mouse button went down: an Alt held for it is no tap.
    pub fn cancel_tap(&mut self) {
        self.tap = None;
    }

    /// Give the keyboard to `owner` (a script, a click, the app).
    pub fn set(&mut self, ctx: &egui::Context, owner: Owner) {
        if owner != self.owner {
            self.owner = owner;
            self.changed = true;
            ctx.request_repaint();
        }
        if owner == Owner::Spectrum {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    /// The owner changed since the last call (the app releases the keys
    /// the Spectrum held when a tool takes the keyboard).
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Before egui sees a frame's input: while the Spectrum owns the
    /// keyboard, egui gets no key presses or text but Escape.
    pub fn filter(&self, raw: &mut egui::RawInput) {
        if !self.spectrum_has_keys() {
            if self.editor_keys {
                raw.events.retain(|e| !matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. } if editor_key(*key, *modifiers)));
            }
            return;
        }
        raw.events.retain(|e| match e {
            egui::Event::Key { key: egui::Key::Escape, .. } => true,
            // Releases keep egui's idea of the held keys right.
            egui::Event::Key { pressed, .. } => !pressed,
            egui::Event::Text(_)
            | egui::Event::Copy
            | egui::Event::Cut
            | egui::Event::Paste(_)
            | egui::Event::Ime(_)
            | egui::Event::Zoom(_) => false,
            _ => true,
        });
    }

    /// After a frame: clicks in a dock give a tool the keys, clicks on the
    /// picture give them back; Esc in a tool returns them; a widget that
    /// took keyboard focus takes them.
    pub(super) fn after_frame(
        &mut self,
        ctx: &egui::Context,
        docks: &[Rect],
        central: Rect,
        studio: bool,
        modal: bool,
    ) {
        let (presses, escape) = ctx.input(|i| {
            let presses: Vec<egui::Pos2> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
                    _ => None,
                })
                .collect();
            (presses, i.key_pressed(egui::Key::Escape))
        });
        for pos in presses {
            if docks.iter().any(|r| r.contains(pos)) {
                self.set(ctx, Owner::Tool);
            } else if central.contains(pos)
                && ctx.layer_id_at(pos).is_none_or(|l| l == egui::LayerId::background())
            {
                self.set(ctx, Owner::Spectrum);
            }
        }
        if escape && !self.popup && !self.modal && !modal {
            match (self.swapped, self.owner) {
                (false, Owner::Tool) => self.set(ctx, Owner::Spectrum),
                (true, Owner::Spectrum) => self.set(ctx, Owner::Tool),
                _ => {}
            }
        }
        // A menu or popup (open in egui's memory: also one opened by a key
        // this frame) has the keys while it is up, without changing the
        // owner; moving through a menu with the arrows is not "a tool".
        let popup = ctx.any_popup_open() || egui::Popup::is_any_open(ctx);
        let focused = ctx.memory(|m| m.focused().is_some());
        if focused && !popup && studio {
            self.set(ctx, Owner::Tool);
        } else if !studio && !popup && !modal && (focused || self.owner == Owner::Tool) {
            // Play mode has no tools on screen.
            self.set(ctx, Owner::Spectrum);
        }
        if popup && !self.popup {
            // The Spectrum's held keys are released (the app checks).
            self.changed = true;
        }
        self.popup = popup;
        self.modal = modal;
    }
}

impl Ui {
    /// The state shortcuts depend on.
    pub fn key_context(&self, status: &Status, layout: &LayoutCfg) -> KeyContext {
        let debugging = layout.mode == UiMode::Studio
            && (layout.visible(TabId::Debugger) || layout.visible(TabId::Source));
        KeyContext {
            tool: !self.focus.spectrum_has_keys(),
            editor: layout.visible(TabId::Assembler) && self.assembler.text_has_keys(),
            alt_is_fire: false,
            stopped: status.debug_stopped || (status.paused && debugging),
            debugging,
        }
    }

    /// Where a key event goes (the app, headless scripts and tests).
    /// `repeat`: the platform's auto-repeat.
    pub fn route_key(&mut self, chord: Chord, pressed: bool, repeat: bool, cx: &KeyContext) -> KeyRoute {
        // Taps (Alt alone opens the menus): any other key in between, or a
        // Ctrl / Shift with it, makes it a combination.
        if pressed {
            let alone = !(chord.mods.ctrl || chord.mods.shift || chord.mods.logo);
            if !(repeat && self.focus.tap == Some(chord.key)) {
                self.focus.tap = (alone && keys::tap(chord.key).is_some()).then_some(chord.key);
            }
        } else if self.focus.tap.take() == Some(chord.key)
            && !(cx.alt_is_fire && chord.key == KeyCode::AltLeft)
            && let Some(c) = keys::tap(chord.key)
        {
            return KeyRoute::Shortcut(c);
        }
        if pressed
            && !repeat
            && let Some(c) = keys::lookup(chord, cx)
        {
            return KeyRoute::Shortcut(c);
        }
        // F-keys never reach the Spectrum; nor do ⌘ combinations on macOS.
        if is_fkey(chord.key) || (cfg!(target_os = "macos") && chord.mods.logo) || repeat {
            return KeyRoute::Nowhere;
        }
        if !pressed {
            // Releases always reach the Spectrum (a key may have gone down
            // before a tool took the keyboard; releasing a key that is not
            // held does nothing).
            return KeyRoute::Spectrum;
        }
        // Swapped (U1.3), Esc takes the keys back for the Editor.
        if !self.focus.spectrum_has_keys() || (self.focus.swapped && chord.key == KeyCode::Escape) {
            return KeyRoute::Ui;
        }
        if self.start {
            return KeyRoute::DismissStart;
        }
        KeyRoute::Spectrum
    }

    /// The action of a debugger key: by source line when the Source tab
    /// shows where a C, BASIC or asm program stopped, else by instruction.
    pub fn debugger_shortcut(&self, c: Command, status: &Status, layout: &LayoutCfg) -> Option<super::Action> {
        use super::Action;
        use crate::emu::{DebugCmd, SourceCmd};
        use zxdb::StepKind;
        let by_line = layout.visible(TabId::Source) && status.source.as_ref().is_some_and(|s| s.stop.is_some());
        Some(match c {
            Command::Continue => Action::Debug(DebugCmd::Run),
            Command::Break => Action::Debug(DebugCmd::Break),
            Command::StepOver if by_line => Action::Source(SourceCmd::Step(StepKind::Over)),
            Command::StepInto if by_line => Action::Source(SourceCmd::Step(StepKind::Into)),
            Command::StepOut if by_line => Action::Source(SourceCmd::Step(StepKind::Out)),
            // Back over by line through the session history (S4).
            Command::StepBackOver if by_line && status.travel.as_ref().is_some_and(|t| t.on && t.history.recording) => {
                Action::Travel(super::travel::TravelAct::Cmd(crate::emu::TravelCmd::StepBackLineOver))
            }
            Command::StepBack | Command::StepBackOver if by_line => Action::Source(SourceCmd::StepBack),
            Command::StepOver => Action::Debug(DebugCmd::StepOver),
            Command::StepInto => Action::Debug(DebugCmd::Step),
            Command::StepOut => Action::Debug(DebugCmd::StepOut),
            // The session history (S4): back over calls, back to the last stop.
            Command::StepBackOver if status.travel.as_ref().is_some_and(|t| t.on && t.history.recording) => {
                Action::Travel(super::travel::TravelAct::Cmd(crate::emu::TravelCmd::StepBackOver))
            }
            Command::ReverseContinue => Action::Travel(super::travel::TravelAct::Cmd(crate::emu::TravelCmd::ReverseContinue)),
            Command::StepBack | Command::StepBackOver => Action::Debug(DebugCmd::StepBack),
            _ => return None,
        })
    }

    /// Shortcuts that only change the UI; false for those the app runs
    /// (the machine, files, the window).
    pub fn shortcut(&mut self, c: Command, layout: &LayoutCfg) -> bool {
        match c {
            Command::ToggleMode => self.toggle_mode(),
            Command::Controls => self.toggle_tab(TabId::Controls),
            Command::TapeTab => self.toggle_tab(TabId::Tape),
            Command::DebuggerTab => self.toggle_tab(TabId::Debugger),
            #[cfg(feature = "library")]
            Command::Library => self.toggle_tab(TabId::Library),
            Command::Statistics if layout.mode == UiMode::Studio => self.toggle_tab(TabId::Stats),
            Command::Menus => self.open_menus(),
            Command::SwapEditor => self.swap.request(),
            Command::Build => self.project.request_build(false),
            Command::BuildRun => self.project.request_build(true),
            Command::Save => {
                // U5.0: the graphics canvas has the keys: save its file.
                if (layout.visible(TabId::AssetEditor) || layout.visible(TabId::Studio)) && self.studio.gfx.canvas.focused {
                    self.studio.gfx.save_now();
                } else if layout.visible(TabId::Assembler) {
                    self.assembler.save_shortcut();
                } else {
                    return false;
                }
            }
            Command::MarkMoment => self.study.mark_requested = true,
            Command::Palette => {
                let spectrum = self.focus.spectrum_has_keys();
                self.palette.show(spectrum);
            }
            Command::Find | Command::GoToLine | Command::Replace if layout.visible(TabId::Assembler) => match c {
                Command::Find => self.assembler.open_find(),
                Command::Replace => self.assembler.open_replace(),
                _ => self.assembler.open_goto(),
            },
            // The Editor (U7.0): these open it.
            Command::QuickOpen => self.assembler.quick_open(),
            Command::FindInFiles => self.assembler.open_find_in_files(),
            Command::NewTab => self.assembler.new_tab(),
            // ...and these act on it while it is on screen.
            Command::GoToSymbol
            | Command::NextTab
            | Command::PrevTab
            | Command::CloseTab
            | Command::NavBack
            | Command::NavForward
            | Command::SplitEditor
                if layout.visible(TabId::Assembler) =>
            {
                match c {
                    Command::GoToSymbol => self.assembler.goto_symbol(),
                    Command::SplitEditor => self.assembler.toggle_split(),
                    Command::NextTab => self.assembler.mru_step(true),
                    Command::PrevTab => self.assembler.mru_step(false),
                    Command::CloseTab => self.assembler.close_active(),
                    Command::NavBack => self.assembler.nav_back(),
                    _ => self.assembler.nav_forward(),
                }
            }
            // The language service (U7.3b).
            Command::GoToDefinition
            | Command::FindReferences
            | Command::RenameSymbol
            | Command::Complete
            | Command::SignatureHelp
            | Command::QuickFix
            | Command::WordWrap
            | Command::FocusView1
            | Command::FocusView2
            | Command::FocusView3
            | Command::FocusView4
                if layout.visible(TabId::Assembler) =>
            {
                match c {
                    Command::GoToDefinition => self.assembler.goto_definition(),
                    Command::FindReferences => self.assembler.find_references(),
                    Command::RenameSymbol => self.assembler.rename_symbol(),
                    Command::SignatureHelp => self.assembler.signature_help(),
                    Command::QuickFix => self.assembler.quick_fix(),
                    Command::WordWrap => self.assembler.toggle_wrap(),
                    Command::FocusView1 => self.assembler.focus_view(0),
                    Command::FocusView2 => self.assembler.focus_view(1),
                    Command::FocusView3 => self.assembler.focus_view(2),
                    Command::FocusView4 => self.assembler.focus_view(3),
                    _ => self.assembler.complete_now(),
                }
            }
            _ => return false,
        }
        true
    }
}

fn is_fkey(k: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        k,
        K::F1 | K::F2 | K::F3 | K::F4 | K::F5 | K::F6 | K::F7 | K::F8 | K::F9 | K::F10 | K::F11 | K::F12
    )
}

#[cfg(test)]
mod tests {
    use crate::config::UiMode;
    use crate::script::Harness;

    fn passes(mut h: Harness, script: &str) {
        let failures = h.run(script, 2000);
        assert!(failures.is_empty(), "{failures:?}");
    }

    /// The user's report: in play mode (and full screen) a menu opened from
    /// the top edge vanished when the pointer moved down onto its items
    /// over the picture (egui's "any popup open" of this pass was read
    /// before the bar was drawn). Also: the game gets no mouse input while
    /// a menu is up, and the bar goes after its grace period.
    #[test]
    fn play_mode_menus_stay_open_under_the_pointer() {
        passes(
            Harness::new(UiMode::Play),
            "wait 30\nexpect no-text \"Machine\"\nhover 300,10\nwait 2\nclick \"Machine\"\nwait 3\n\
             expect text \"Reset\"\nexpect mouse-blocked\nhover 320,120\nwait 5\nhover 320,300\nwait 5\n\
             hover 320,500\nwait 40\nexpect text \"Reset\"\nexpect mouse-blocked\n\
             hover \"Speed\"\nwait 10\nhover \"200%\"\nwait 10\nexpect text \"Reset\"\nclick \"200%\"\nwait 3\n\
             expect action Speed(Double)\nexpect no-text \"200%\"\nwait 40\nexpect no-text \"Machine\"\nexpect mouse-free",
        );
    }

    /// Alt alone (or the Menu key) opens the bar with File open; the menu
    /// has the keys; Esc closes it and the Spectrum has them again; Left
    /// and Right move between menus, Down and Enter pick.
    #[test]
    fn play_mode_menus_from_the_keyboard() {
        passes(
            Harness::new(UiMode::Play),
            "wait 30\nkey Alt\nwait 3\nexpect text \"Open…\"\nkey P\nwait 3\nexpect no-spectrum-key\n\
             key Esc\nwait 3\nexpect no-text \"Open…\"\nwait 40\nexpect no-text \"Machine\"\ntype \"p\"\nwait 3\n\
             expect spectrum-key P\nkey Menu\nwait 3\nkey Right\nwait 3\n\
             expect text \"Keep the menu bar in play mode\"\nkey Left\nwait 2\nkey Left\nwait 3\n\
             expect text \"About Ferrite\"\nkey Down\nwait 2\nkey Down\nwait 2\nkey Enter\nwait 5\nexpect visible keys",
        );
    }

    /// Alt in a combination (Alt+Enter) or held for a click is no tap.
    #[test]
    fn alt_combinations_do_not_open_the_menus() {
        passes(Harness::new(UiMode::Play), "wait 30\nkey Alt+K\nwait 5\nexpect no-text \"Open…\"");
    }

    /// A right-click on the picture opens the menus there; with the
    /// Kempston mouse on it is the game's, and Ctrl+right-click opens them.
    #[test]
    fn play_mode_menus_on_a_right_click() {
        passes(
            Harness::new(UiMode::Play),
            "wait 30\nrclick picture\nwait 3\nexpect text \"Machine\"\nexpect mouse-blocked\nhover \"Machine\"\n\
             wait 10\nclick \"Hard reset (power cycle)\"\nwait 3\nexpect action \"hard: true\"\nexpect mouse-free",
        );
        let mut h = Harness::new(UiMode::Play);
        h.cfg.input.kempston_mouse = true;
        passes(
            h,
            "wait 30\nrclick picture\nwait 3\nexpect no-text \"Machine\"\n\
             expect text \"Ctrl+right-click opens the menus\"\nrclick ctrl picture\nwait 3\nexpect text \"Machine\"",
        );
    }

    /// UX.md F1: Tab is the Spectrum's EXTENDED MODE. It must not move
    /// egui's focus to a button, after which every Spectrum key was dropped
    /// until the user clicked the picture.
    #[test]
    fn tab_does_not_take_the_spectrums_keyboard() {
        let mut h = Harness::new(UiMode::Studio);
        let fails = h.run(
            r#"
            wait 30
            expect focus spectrum
            key Tab
            expect spectrum-key CAPS
            wait 3
            expect focus spectrum
            type "p"
            expect spectrum-key P
            key Down
            wait 3
            type "o"
            expect spectrum-key O
            expect focus spectrum
            "#,
            600,
        );
        assert!(fails.is_empty(), "{fails:?}");
    }

    /// A click in a dock gives a tool the keys (typing reaches neither the
    /// Spectrum nor, without a focused field, anything else); Esc gives
    /// them back, and so does a click on the picture.
    #[test]
    fn clicks_and_escape_move_the_keyboard() {
        let mut h = Harness::new(UiMode::Studio);
        let fails = h.run(
            r#"
            wait 30
            click dock:left
            wait 2
            expect focus tool
            type "q"
            expect no-spectrum-key
            key Esc
            wait 2
            expect focus spectrum
            type "q"
            expect spectrum-key Q
            click dock:left
            wait 2
            expect focus tool
            click picture
            wait 2
            expect focus spectrum
            type "w"
            expect spectrum-key W
            "#,
            800,
        );
        assert!(fails.is_empty(), "{fails:?}");
    }

    #[test]
    fn running_media_hands_the_next_key_to_the_spectrum() {
        let mut h = Harness::new(UiMode::Studio);
        let errors = h.run("tab assembler\nwait 5\nclick dock:right\ntype abc\nexpect focus tool", 80);
        assert!(errors.is_empty(), "{errors:?}");
        let original = h.ui.assembler.source().to_owned();
        for kind in [zx::LoadKind::Screen, zx::LoadKind::Disk, zx::LoadKind::Rom] {
            h.ui.media_loaded(&h.ctx, kind);
            assert!(!h.ui.focus.spectrum_has_keys());
        }
        let info = h.machine.load_file("test.tzx", crate::demo::TAPE).unwrap();
        h.ui.media_loaded(&h.ctx, info.kind);
        let errors = h.run("type q\nexpect spectrum-key Q\nwait 4\nexpect text \"⌨ Spectrum\"\nexpect focus spectrum", 60);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(h.ui.assembler.source(), original);
        let errors = h.run("wait 2\nclick dock:right\nwait 3\nexpect text \"⌨ Studio\"\nexpect focus tool", 50);
        assert!(errors.is_empty(), "{errors:?}");
    }

    /// Typing into a tool's text field stays there; Ctrl+B is the tool's
    /// Build, while for the Spectrum Ctrl is SYMBOL SHIFT.
    #[test]
    fn a_text_field_keeps_its_keys() {
        let mut h = Harness::new(UiMode::Studio);
        let fails = h.run(
            r#"
            wait 30
            key Ctrl+B
            expect spectrum-key SYM
            tab assembler
            wait 3
            click dock:right
            wait 3
            expect focus tool
            type "ld a,77"
            expect no-spectrum-key
            expect text "ld a,77"
            key Ctrl+B
            wait 3
            expect no-spectrum-key
            "#,
            900,
        );
        assert!(fails.is_empty(), "{fails:?}");
        assert!(h.ui.assembler.source().contains("ld a,77"));
    }

    /// In play mode the Spectrum always has the keys.
    #[test]
    fn play_mode_belongs_to_the_spectrum() {
        let mut h = Harness::new(UiMode::Play);
        let fails = h.run(
            r#"
            wait 10
            key Tab
            key Tab
            type "a"
            expect spectrum-key A
            expect focus spectrum
            key F1
            wait 30
            expect mode studio
            click dock:left
            wait 2
            expect focus tool
            key F1
            wait 5
            expect mode play
            expect focus spectrum
            "#,
            600,
        );
        assert!(fails.is_empty(), "{fails:?}");
    }

    /// While the debugger has stopped the machine, F5/F10/F11 continue and
    /// step (by line when the Source tab shows a stop); otherwise F10 is
    /// still Reset and F5 the tape.
    #[test]
    fn debugger_keys_while_stopped() {
        let mut h = Harness::new(UiMode::Studio);
        let fails = h.run("wait 20\ntab debugger\nwait 20\nexpect visible debugger\nkey F10\nexpect action shortcut:Reset", 300);
        assert!(fails.is_empty(), "{fails:?}");
        h.status.debug_stopped = true;
        let fails = h.run(
            r#"
            key F10
            expect action Debug(StepOver)
            key F11
            expect action Debug(Step)
            key Shift+F11
            expect action Debug(StepOut)
            key Alt+F11
            expect action Debug(StepBack)
            key F5
            expect action Debug(Run)
            key Ctrl+F10
            expect action shortcut:Reset
            "#,
            300,
        );
        assert!(fails.is_empty(), "{fails:?}");
        h.status.debug_stopped = false;
        let fails = h.run("key Shift+F5\nexpect action Debug(Break)\nkey F5\nexpect action shortcut:TapePlay", 100);
        assert!(fails.is_empty(), "{fails:?}");
    }
}
