//! The command palette (U1-2, UX.md §12.11): Alt+P anywhere (unless Left
//! Alt is the joystick's fire), or Ctrl+Shift+P while a tool has the keys.
//! Every tab, every command of the key registry and the menus' items, found
//! by typing part of their names; Enter runs, the arrows choose, Esc
//! closes.

use egui::{Key, Modifiers, RichText};

use super::help::Page;
use super::keys::{self, Command};
use super::{Action, TabId};
use crate::config::UiMode;
use crate::emu::{DebugCmd, RecKind, TapeCmd};

/// What an entry does.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Tab(TabId),
    /// A command of the key registry, as its key would run it.
    Key(Command),
    Act(Action),
    Help(Page),
    TaskHelp,
    ContextHelp,
    Tips,
    Mode(UiMode),
    ResetLayout,
    StartScreen,
    PlayDemo,
    TextSize(u32),
    NewProject,
    Animation,
    Release,
    /// The Editor's Save all.
    SaveAll,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub label: String,
    /// The key, or where it lives.
    pub hint: String,
    pub run: Run,
}

/// The palette's state.
#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    selected: usize,
    /// Give the field the keyboard on the next frame.
    focus: bool,
    /// The Spectrum had the keys when it opened (they go back to it).
    pub spectrum_had_keys: bool,
}

/// How well `query` matches `label`: every query character in order
/// (case ignored), more for runs and word starts, less for a late start.
/// None when they don't all appear.
pub fn score(query: &str, label: &str) -> Option<i32> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let l: Vec<char> = label.to_lowercase().chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut last: Option<usize> = None;
    let mut first = None;
    for (i, c) in l.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            score += 1;
            if last == Some(i.wrapping_sub(1)) {
                score += 10;
            } else if i == 0 || !l[i - 1].is_alphanumeric() {
                score += 6;
            }
            first.get_or_insert(i);
            last = Some(i);
            qi += 1;
        }
    }
    (qi == q.len()).then(|| score - first.unwrap_or(0) as i32 / 4)
}

/// The entries matching `query`, best first: those containing it as typed
/// (case ignored) when there are any, else those with its letters in order.
pub fn matches<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() { return entries.iter().collect(); }
    let exact = entries.iter().any(|e| e.label.to_lowercase().contains(&q));
    let mut v: Vec<(i32, &Entry)> = entries
        .iter()
        .filter(|e| !exact || e.label.to_lowercase().contains(&q))
        .filter_map(|e| score(query, &e.label).map(|s| (s, e)))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.len().cmp(&b.1.label.len())));
    v.into_iter().map(|(_, e)| e).collect()
}

/// Every entry: the menus' items, the tabs and the key registry's
/// commands (those a key held down runs are left out).
pub fn entries(models: &[zx::Model], wav: zx_tape::WavOptions, project_open: bool) -> Vec<Entry> {
    let mut v = Vec::new();
    let mut add = |label: &str, hint: String, run: Run| v.push(Entry { label: label.to_string(), hint, run });
    let k = |c: Command| keys::hint(c);
    // File.
    add("File > Open…", k(Command::Open), Run::Act(Action::Open));
    add("File > New project…", String::new(), Run::NewProject);
    add("File > Open project…", String::new(), Run::Act(Action::ProjectOpen));
    if project_open {
        add("File > Close project", String::new(), Run::Act(Action::ProjectClose));
    }
    add("File > Save snapshot…", k(Command::SaveSnapshot), Run::Act(Action::SaveSnapshot));
    add("File > Quick save", k(Command::QuickSave), Run::Act(Action::QuickSave));
    add("File > Quick load", k(Command::QuickLoad), Run::Act(Action::QuickLoad));
    add("File > Record input (RZX)", String::new(), Run::Act(Action::RzxRecord));
    // Time travel (S4).
    use super::travel::TravelAct;
    add("File > Save replay…", String::new(), Run::Act(Action::Travel(TravelAct::SaveReplay)));
    add("File > Open replay…", String::new(), Run::Act(Action::Travel(TravelAct::OpenReplay)));
    add("File > Export session as RZX…", String::new(), Run::Act(Action::Travel(TravelAct::ExportRzx)));
    add(
        "Debugger > Reverse continue",
        k(Command::ReverseContinue),
        Run::Act(Action::Travel(TravelAct::Cmd(crate::emu::TravelCmd::ReverseContinue))),
    );
    add("File > Screenshot", k(Command::Screenshot), Run::Act(Action::Screenshot));
    add("File > Save screen as .scr…", String::new(), Run::Act(Action::SaveScreen));
    add("File > Export > Tape as audio (WAV)…", String::new(), Run::Act(Action::ExportWav { project: false, options: wav }));
    add(
        "File > Export > Project's tape as audio (WAV)…",
        String::new(),
        Run::Act(Action::ExportWav { project: true, options: wav }),
    );
    #[cfg(target_os = "linux")]
    add("File > Install desktop launcher", String::new(), Run::Act(Action::InstallDesktopLauncher));
    add("File > Quit", k(Command::Quit), Run::Act(Action::Quit));
    // View.
    add("View > Play mode (just the picture)", k(Command::ToggleMode), Run::Mode(UiMode::Play));
    add("View > Studio mode (docks)", k(Command::ToggleMode), Run::Mode(UiMode::Studio));
    add("View > Swap screen and Editor", k(Command::SwapEditor), Run::Key(Command::SwapEditor));
    add("View > Reset layout (restore default Studio layout)", String::new(), Run::ResetLayout);
    for p in super::TEXT_SIZES {
        add(&format!("View > Text size {p} %"), String::new(), Run::TextSize(p));
    }
    // Machine.
    for m in models {
        add(&format!("Machine > {}", m.name()), String::new(), Run::Act(Action::Model(*m)));
    }
    add("Machine > Reset", k(Command::Reset), Run::Act(Action::Reset { hard: false }));
    add("Machine > Hard reset (power cycle)", k(Command::HardReset), Run::Act(Action::Reset { hard: true }));
    add("Machine > NMI", k(Command::Nmi), Run::Act(Action::Nmi));
    add("Machine > Detect machine for this tape", String::new(), Run::Act(Action::DetectMachine));
    add("Machine > Hardware > Hardware settings", String::new(), Run::Tab(TabId::Hardware));
    add("Machine > Load custom ROM…", String::new(), Run::Act(Action::LoadCustomRom));
    // Tape.
    add("Tape > Play / stop", k(Command::TapePlay), Run::Key(Command::TapePlay));
    add("Tape > Rewind tape", String::new(), Run::Act(Action::Tape(TapeCmd::Rewind)));
    add("Tape > Eject", String::new(), Run::Act(Action::Tape(TapeCmd::Eject)));
    // Tools.
    add("Tools > Break into the debugger", String::new(), Run::Act(Action::Debug(DebugCmd::Break)));
    add("Tools > Symbols > Load symbol file…", String::new(), Run::Act(Action::LoadSymbols));
    add("Tools > Record > Record GIF…", String::new(), Run::Act(Action::StartRecording(RecKind::Gif)));
    add("Tools > Record > Record video (ffmpeg)…", String::new(), Run::Act(Action::StartRecording(RecKind::Video)));
    add("Tools > Record > Record audio (WAV)…", String::new(), Run::Act(Action::StartRecording(RecKind::Wav)));
    add("Tools > Animation editor", String::new(), Run::Animation);
    add("Tools > Editor (asm, C, BASIC)", String::new(), Run::Tab(TabId::Assembler));
    add("File > Save all (the Editor's tabs)", String::new(), Run::SaveAll);
    add("Project > Release (TAP, TZX, WAV, +3 and TR-DOS disks, checked)", String::new(), Run::Release);
    // Help.
    add("Help > Search Studio help", String::new(), Run::TaskHelp);
    add("Help > Help for this view", String::new(), Run::ContextHelp);
    add("Help > Hints and tips", String::new(), Run::Tips);
    add("Help > Documentation", String::new(), Run::Help(Page::Documentation));
    add("Help > Keyboard shortcuts", String::new(), Run::Tab(TabId::Keys));
    add("Help > This game's controls", k(Command::Controls), Run::Tab(TabId::Controls));
    add("Help > Hardware test tape > Run it", String::new(), Run::Act(Action::HwTest { wav: false }));
    add("Help > Hardware test tape > Write it as audio (WAV)…", String::new(), Run::Act(Action::HwTest { wav: true }));
    add("Help > What's new", String::new(), Run::Help(Page::WhatsNew));
    add("Help > Start screen", String::new(), Run::StartScreen);
    add("Help > Learn (lessons)", String::new(), Run::Tab(TabId::Learn));
    add("Help > One line, three ways", String::new(), Run::Tab(TabId::ThreeWays));
    add("File > Settings", String::new(), Run::Tab(TabId::Settings));
    add("Help > About Ferrite", String::new(), Run::Help(Page::About));
    add("Help > Play Glimmerwood (built-in demo game)", String::new(), Run::PlayDemo);
    // Every tab.
    for t in TabId::all() {
        if !t.available() || matches!(t, TabId::Export | TabId::SpriteImport | TabId::Instructions) {
            continue;
        }
        add(&format!("{} {} (tab)", t.info().icon, t.info().title), String::new(), Run::Tab(t));
    }
    // The key registry's commands not covered above.
    let held = [Command::FastForward, Command::Rewind, Command::RewindFrame, Command::Menus, Command::Palette];
    // Those the menus' items above already run.
    let mut seen: Vec<Command> = vec![
        Command::Open,
        Command::SaveSnapshot,
        Command::QuickSave,
        Command::QuickLoad,
        Command::Screenshot,
        Command::Quit,
        Command::ToggleMode,
        Command::Reset,
        Command::HardReset,
        Command::Nmi,
        Command::TapePlay,
        Command::Controls,
        Command::SwapEditor,
    ];
    for b in keys::bindings() {
        if held.contains(&b.command) || seen.contains(&b.command) {
            continue;
        }
        seen.push(b.command);
        add(b.what, keys::label(b.chord), Run::Key(b.command));
    }
    v
}

impl Palette {
    pub fn show(&mut self, spectrum_has_keys: bool) {
        self.open = true;
        self.spectrum_had_keys = spectrum_has_keys;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }

    /// Draw it while open; the entry picked, if any.
    pub fn ui(&mut self, ctx: &egui::Context, entries: &[Entry]) -> Option<Run> {
        if !self.open {
            return None;
        }
        let (up, down, page_up, page_down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::PageUp),
                i.consume_key(Modifiers::NONE, Key::PageDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let mut picked = None;
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0).clamp(1.0, 560.0);
        let height = (screen.height() - 150.0).clamp(36.0, 385.0);
        let r = egui::Area::new(egui::Id::unique("command-palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - width / 2.0, screen.top() + 60.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let id = egui::Id::unique("command-palette-field");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .id(id)
                            .desired_width(f32::INFINITY)
                            .hint_text("Type a command, a menu item or a tab"),
                    );
                    if std::mem::take(&mut self.focus) {
                        r.request_focus();
                    }
                    let found = matches(entries, &self.query);
                    let page = (height / (ui.spacing().interact_size.y + ui.spacing().item_spacing.y)).floor().max(1.0) as usize;
                    if r.changed() {
                        self.selected = 0;
                    } else {
                        if up || page_up { self.selected = self.selected.saturating_sub(if page_up { page } else { 1 }); }
                        if down || page_down { self.selected += if page_down { page } else { 1 }; }
                    }
                    self.selected = self.selected.min(found.len().saturating_sub(1));
                    if enter && let Some(e) = found.get(self.selected) {
                        picked = Some(e.run.clone());
                    }
                    ui.add_space(4.0);
                    if found.is_empty() {
                        ui.weak("No matching commands. Try a shorter name.");
                    }
                    egui::ScrollArea::vertical().id_salt("palette-results").max_height(height).show(ui, |ui| {
                        for (i, e) in found.iter().enumerate() {
                            let row = ui.horizontal(|ui| {
                                let button = ui.selectable_label(i == self.selected, &e.label);
                                if !e.hint.is_empty() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(&e.hint).weak().monospace());
                                    });
                                }
                                button
                            });
                            if i == self.selected && (up || down || page_up || page_down || r.changed()) {
                                row.response.scroll_to_me(None);
                            }
                            if row.inner.clicked() { picked = Some(e.run.clone()); }
                        }
                    });
                    ui.label(RichText::new("⏶⏷ choose · Enter runs · Esc closes").small().weak());
                });
            });
        let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !r.response.rect.contains(p));
        if picked.is_some() || esc || clicked_outside {
            self.open = false;
            ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("command-palette-field")));
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Harness;

    #[test]
    fn fuzzy_order() {
        assert!(score("hrd", "Machine > Hard reset (power cycle)").is_some());
        assert!(score("xyz", "Machine > Reset").is_none());
        let e = entries(&zx::Model::ALL, Default::default(), true);
        assert_eq!(matches(&e, "close project")[0].run, Run::Act(Action::ProjectClose));
        let m = matches(&e, "asm");
        assert_eq!(m[0].run, Run::Tab(TabId::Assembler), "{:?}", m.iter().take(3).map(|e| &e.label).collect::<Vec<_>>());
        let m = matches(&e, "editor");
        assert_eq!(m[0].run, Run::Tab(TabId::Assembler), "{:?}", m.iter().take(3).map(|e| &e.label).collect::<Vec<_>>());
        let m = matches(&e, "go to a file");
        assert_eq!(m[0].run, Run::Key(Command::QuickOpen), "{:?}", m.iter().take(3).map(|e| &e.label).collect::<Vec<_>>());
        assert!(e.iter().any(|x| x.run == Run::SaveAll));
        for c in [Command::FindInFiles, Command::GoToSymbol, Command::NextTab, Command::CloseTab, Command::NavBack] {
            assert!(e.iter().any(|x| x.run == Run::Key(c)), "{c:?} in the palette");
        }
        let m = matches(&e, "memory gr");
        assert_eq!(m[0].run, Run::Tab(TabId::Graphics), "{:?}", m.iter().take(3).map(|e| &e.label).collect::<Vec<_>>());
        let m = matches(&e, "hard reset");
        assert_eq!(m[0].run, Run::Act(Action::Reset { hard: true }));
        // Every tab and every non-held command is in.
        for t in [TabId::Hardware, TabId::Memory, TabId::Music, TabId::About] {
            assert!(e.iter().any(|x| x.run == Run::Tab(t)), "{t:?}");
        }
        assert!(e.iter().any(|x| x.run == Run::Key(Command::Pause)));
        assert!(!e.iter().any(|x| x.run == Run::Key(Command::Rewind)), "held keys are left out");
    }

    #[test]
    fn palette_can_reach_commands_below_the_first_fourteen() {
        let mut h = Harness::new(UiMode::Studio);
        let all = entries(&zx::Model::ALL, Default::default(), false);
        assert!(!all.iter().any(|e| e.run == Run::Act(Action::ProjectClose)));
        let i = all.iter().position(|e| e.run == Run::ResetLayout).unwrap();
        assert!(i > 14);
        let mut script = String::from("wait 3\nkey Alt+P\nwait 2\n");
        for _ in 0..i { script.push_str("key Down\n"); }
        script.push_str("key Enter\nwait 2");
        let failures = h.run(&script, 500);
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(h.ui.palette.selected, i);
        assert!(!h.ui.palette.open);
        assert_eq!(matches(&all, "default studio layout")[0].run, Run::ResetLayout);
    }

    /// Alt+P opens it over the Spectrum (which then gets no keys), typing
    /// filters, Enter runs the first match; Esc closes it.
    #[test]
    fn alt_p_finds_and_runs() {
        let mut h = Harness::new(UiMode::Studio);
        let failures = h.run(
            "wait 5\nkey Alt+P\nwait 3\nexpect text \"⏶⏷ choose · Enter runs · Esc closes\"\n\
             type pause\nwait 3\nkey Enter\nwait 3\nexpect action Shortcut(Pause)\n\
             expect no-text \"⏶⏷ choose · Enter runs · Esc closes\"\n\
             key Alt+P\nwait 3\nexpect text \"⏶⏷ choose · Enter runs · Esc closes\"\ntype \"memory gr\"\nwait 3\nexpect text \"🔍 Memory graphics (tab)\"\nkey Enter\nwait 5\nexpect no-text \"⏶⏷ choose · Enter runs · Esc closes\"\nexpect visible graphics\n\
             key Alt+P\nwait 3\nkey Escape\nwait 3\nexpect no-text \"⏶⏷ choose · Enter runs · Esc closes\"",
            400,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert!(h.ui.focus.spectrum_has_keys(), "the keys back with the Spectrum");
    }
}
