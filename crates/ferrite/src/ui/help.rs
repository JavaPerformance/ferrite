//! The Help tab (UX.md U1-10, F19): Documentation (the read-me, built in so
//! it works offline), What's new and About; and the simple markdown the AI
//! designer's replies use too.

use egui::{Color32, RichText};

/// The read-me, built into the program.
pub const README: &str = include_str!("../../../../README.md");

/// The hardware test tape (games/hwtest), built in for Help > Hardware
/// test tape.
pub const HWTEST_TAPE: &[u8] = include_bytes!("../../../../games/hwtest/hwtest.tap");
pub const HWTEST_NAME: &str = "hwtest.tap";

/// What changed lately, newest first (markdown).
pub const WHATS_NEW: &str = "\
## In this version

### The studio
- **Getting started**: the **start page** offers Play, Make (a game from a template) and Learn. \
  **Templates** for an empty game, an arcade shooter, a flick-screen platformer, gauges and a HUD, and plain \
  BASIC, in assembly, C or BASIC; each builds and runs on the 48K and the 128K. \
  **Help > Learn**: 11 lessons from a first PRINT to a release, each checked by the studio (\"Done!\" or what is wrong). \
  **Help > One line, three ways**: a line of BASIC run by the ROM, compiled by zxbc and by zxc, with the code \
  and the T-states. **File > Settings**: every setting in one place, searchable.
- **Hardware menu** (Machine > Hardware): sound, video, input, disks and the board in one place. \
  Options that don't apply say why; what the game uses is offered with **Turn on**.
- **Settings for this game**: what a game, the library or detection changes stays with that game. \
  The machine in the status bar shows what changed, with **Undo**; \
  **📌 Remember for this game** keeps it for next time.
- **Keyboard focus**: the Spectrum has the keys until you click a tool; **Esc** gives them back. \
  **Left Alt** opens the menus (Alt+P the command palette) wherever the keys are.
- **Assembler**: **Ctrl+F** finds (Enter next, Shift+Enter previous), **Ctrl+G** goes to a line, \
  and the tab shows ⚫ while the file has unsaved changes.
- **Editor's language help** (asm, C, BASIC): errors are underlined as you type (hover for the message; \
  the status line counts them, click to go to the next); hovering a name shows what it is (a Kit routine's \
  contract, an instruction's T-states); **Ctrl+Space** completes (also after `.`, `->` and two letters; \
  Settings turns that off). **F12** goes to the definition (**Alt+Left** comes back), **Shift+F12** lists the \
  references, **F2** renames everywhere with a preview (one undo). **⏱ T-states** shows each line's T-states \
  and bytes (C and BASIC after a build).
- **Bottom dock**: up to 70 % of the window, or the full height with the picture folded (⏫).
- **Tools > Performance**: Statistics, the frame budget and timeline, and a budget chip in the status bar.
- **Help**: this documentation, the keyboard shortcuts, and the hardware test tape (run it, write it as \
  audio for a real Spectrum, or decode a real machine's result). The tape now also reports the attached \
  hardware: AY, TurboSound, ULAplus, DivMMC, the Kempston mouse and the CPU's speed.
- **Turbo CPU warning**: at a turbo CPU speed, a game that races the beam (the Kit's `mc_` / `tg_`, or \
  `beam_racing = true` under `[hardware]`) shows \"beam racing needs 3.5 MHz\" in the status bar.
- **Animation**: a new frame is **Insert** or **Shift+N** (Left Alt stays with the menus).
- **Command palette**: **Alt+P** (Ctrl+Shift+P in a tool) finds any menu item, tab or command by name.
- **📦 Release** (Project tab): the TAP, the turbo TZX, the WAV, a +3 disk and a TR-DOS disk, each loaded \
  in the emulator to check that the game starts, in a dated folder with a README. \
  `[hardware]` in ferrite-game.toml (ay, turbosound, ulaplus, mouse, joystick) goes into the TZX \
  (beam_racing: the turbo warning).
- **AI designer**: a proposal's card shows its cost (bytes, and the T-states of the changed lines); \
  **Esc** rejects.

### Words
- One name for each thing: **Project**, **AI designer**, **Tape**, **Source**, **Memory graphics**, \
  **AY registers**, **Keyboard shortcuts**.
- Menu items that open a tab have no \"…\"; only those that ask for more (a file, a choice) do.
";

/// The tab's three pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Documentation,
    WhatsNew,
    About,
}

impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Page::Documentation => "Documentation",
            Page::WhatsNew => "What's new",
            Page::About => "About Ferrite",
        }
    }
}

#[derive(Default)]
pub struct Help {
    pub page: Page,
    /// Help > Hardware test tape > Decode: the CODE and HW lines typed
    /// off a real machine's screen.
    pub hwtest_codes: String,
}

impl Help {
    /// Help > Hardware test tape: decode the two code lines a real
    /// machine showed (`ferrite_games::hwtest::decode`).
    pub fn hwtest_decode_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("A real machine's result: type its CODE and HW lines").small());
        ui.add(
            egui::TextEdit::multiline(&mut self.hwtest_codes)
                .hint_text("CODE 48K-PPPPPPS-93C4\nHW A0U0D0M0C1-6")
                .desired_rows(2)
                .desired_width(260.0)
                .font(egui::TextStyle::Monospace),
        );
        if !self.hwtest_codes.trim().is_empty() {
            for line in ferrite_games::hwtest::decode(&self.hwtest_codes) {
                ui.label(RichText::new(line).small());
            }
        }
    }
}

impl Help {
    pub fn ui(&mut self, ui: &mut egui::Ui, input: &super::UiInput<'_>) {
        ui.horizontal_wrapped(|ui| {
            for p in [Page::Documentation, Page::WhatsNew, Page::About] {
                ui.selectable_value(&mut self.page, p, p.label());
            }
        });
        ui.separator();
        match self.page {
            Page::Documentation => {
                ui.label(
                    RichText::new(
                        "The read-me (README.md). The keys are in Help > Keyboard shortcuts; \
                         a game's own keys in Help > This game's controls.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(4.0);
                markdown(ui, README);
            }
            Page::WhatsNew => markdown(ui, WHATS_NEW),
            Page::About => about(ui, input),
        }
    }
}

/// When the program was built: its file's date.
fn build_date() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(super::fmt::date(std::fs::metadata(exe).ok()?.modified().ok()?))
}

/// A file shipped beside the program (the release archives carry the
/// licences there).
fn beside_program(name: &str) -> Option<std::path::PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join(name);
    p.exists().then_some(p)
}

/// The About page: the machines, the build, the licences and credits.
pub fn about(ui: &mut egui::Ui, input: &super::UiInput<'_>) {
    ui.heading(format!("Ferrite {}", env!("CARGO_PKG_VERSION")));
    ui.label("A ZX Spectrum emulator and game studio.");
    let models: Vec<&str> = zx::Model::ALL.iter().map(|m| m.name().trim_start_matches("ZX Spectrum ")).collect();
    ui.label(format!("Machines: {}.", models.join(", ")));
    ui.label(
        "The studio: assembler, debugger and source debugger, graphics and music studios, \
         a build pipeline with turbo loaders, live reload, the Game Kit and the AI designer.",
    );
    if let Some(d) = build_date() {
        ui.label(format!("Built {d}."));
    }
    ui.separator();
    ui.label(format!("GPU: {}", input.gpu));
    ui.label(format!("Present mode: {}", input.present_mode));
    if let Some(a) = input.audio {
        ui.label(format!("Sound: {a}"));
    }
    ui.separator();
    ui.label(RichText::new("Licences").strong());
    ui.label(
        "Spectrum ROMs © Amstrad plc, distributed with permission (you may not sell them on their own). \
         The TC2048 ROM is derived from Amstrad's; Timex's changes are in the public domain.",
    );
    match beside_program("THIRD-PARTY-LICENSES.txt") {
        Some(p) => ui.label(format!("The libraries' licences: {}", p.display())),
        None => ui.label("The libraries' licences: THIRD-PARTY-LICENSES.txt in the release archive."),
    };
    ui.label(RichText::new("Built with").strong());
    ui.label(
        RichText::new(
            "egui and winit (the interface), ash (Vulkan), cpal (sound), gilrs (gamepads), rfd (file dialogs), \
             png, gif and jpeg-decoder (images), serde and toml (settings), clap (the command line), \
             reqwest and tokio (the library and the AI designer), ZXDB via ZXInfo (the game library).",
        )
        .weak(),
    );
}

/// Simple markdown: headings, lists, code blocks, **bold**, *italic*,
/// `code`.
pub fn markdown(ui: &mut egui::Ui, text: &str) {
    let mut code: Option<String> = None;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            match code.take() {
                Some(block) => {
                    egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(6.0).corner_radius(4.0).show(
                        ui,
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(block.trim_end()).monospace());
                        },
                    );
                }
                None => code = Some(String::new()),
            }
            continue;
        }
        if let Some(block) = code.as_mut() {
            block.push_str(line);
            block.push('\n');
            continue;
        }
        let t = line.trim_start();
        let (size, rest) = if let Some(r) = t.strip_prefix("### ") {
            (Some(15.0), r)
        } else if let Some(r) = t.strip_prefix("## ") {
            (Some(17.0), r)
        } else if let Some(r) = t.strip_prefix("# ") {
            (Some(19.0), r)
        } else {
            (None, t)
        };
        let (bullet, rest) = match rest.strip_prefix("- ").or_else(|| rest.strip_prefix("* ")) {
            Some(r) => ("• ", r),
            None => ("", rest),
        };
        if line.trim().is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let indent = (line.len() - t.len()) as f32 * 4.0;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(indent);
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut job = egui::text::LayoutJob::default();
            let base = egui::TextFormat {
                font_id: egui::FontId::proportional(size.unwrap_or(14.0)),
                color: if size.is_some() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() },
                ..Default::default()
            };
            job.append(bullet, 0.0, base.clone());
            inline(&mut job, rest, &base, ui.visuals().extreme_bg_color);
            job.wrap.max_width = ui.available_width();
            ui.label(job);
        });
    }
    if let Some(block) = code {
        ui.label(RichText::new(block).monospace());
    }
}

fn inline(job: &mut egui::text::LayoutJob, s: &str, base: &egui::TextFormat, code_bg: Color32) {
    let mut rest = s;
    while !rest.is_empty() {
        let next = ["**", "`", "*"].iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min_by_key(|x| x.0);
        let Some((i, m)) = next else {
            job.append(rest, 0.0, base.clone());
            break;
        };
        job.append(&rest[..i], 0.0, base.clone());
        let after = &rest[i + m.len()..];
        let Some(end) = after.find(m) else {
            job.append(&rest[i..], 0.0, base.clone());
            break;
        };
        let inner = &after[..end];
        let mut f = base.clone();
        match m {
            "**" => f.color = base.color.gamma_multiply(1.3),
            "`" => {
                f.font_id = egui::FontId::monospace(base.font_id.size - 1.0);
                f.background = code_bg;
            }
            _ => f.italics = true,
        }
        if m == "**" {
            f.font_id = egui::FontId::proportional(base.font_id.size);
            f.underline = egui::Stroke::NONE;
            // Bold: no bold face in the default fonts; strong colour instead.
            f.color = Color32::from_rgb(
                base.color.r().saturating_add(40),
                base.color.g().saturating_add(40),
                base.color.b().saturating_add(40),
            );
        }
        job.append(inner, 0.0, f);
        rest = &after[end + m.len()..];
    }
}

#[cfg(test)]
mod tests {
    use crate::config::TabId;
    use crate::script::Harness;

    /// Help > Documentation, What's new and About open the Help tab at
    /// their page; Keyboard shortcuts opens its tab; the hardware test
    /// tape can be run or written as audio.
    #[test]
    fn help_menu() {
        let mut h = Harness::new(crate::config::UiMode::Studio);
        let failures = h.run(
            "wait 2\nclick \"Help\"\nwait 2\nclick \"Documentation\"\nwait 2\nexpect text \"Quick start\"\n\
             click \"Help\"\nwait 2\nclick \"What's new\"\nwait 2\nexpect text \"In this version\"\n\
             click \"Help\"\nwait 2\nclick \"About Ferrite\"\nwait 2\nexpect text \"Licences\"\n\
             click \"Help\"\nwait 2\nclick \"Keyboard shortcuts\"\nwait 2\n\
             click \"Help\"\nwait 2\nhover \"Hardware test tape\"\nwait 3\nclick \"Run it\"\nwait 2\n\
             expect action HwTest",
            200,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert!(h.cfg.ui.layout.visible(TabId::Keys));
        assert!(h.cfg.ui.layout.side_of(TabId::About).is_some());
        assert_eq!(h.ui.help.page, super::Page::About);
    }

    #[test]
    fn the_tape_is_built_in() {
        assert!(super::HWTEST_TAPE.len() > 1000);
        assert_eq!(super::HWTEST_TAPE[2], 0, "a TAP header block first");
        assert!(super::README.starts_with("# Ferrite"));
    }
}
