//! Co-composer drafts stay outside the editable song until accepted.
use super::{MusicStudio, routes::Routes};
use crate::config::AiCfg;

pub(in crate::ui) struct ComposerEnv<'a> {
    pub ai: &'a mut AiCfg,
    pub overview: &'a str,
    pub designer_key: Option<&'a str>,
}
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use zx_music::{
    Note, Song,
    compose::{self, Events, Settings},
};

struct Draft {
    source_label: String,
    seed: u32,
    original: Song,
    position: usize,
    song: Song,
}

#[derive(Default)]
pub(super) struct Composer {
    options: Settings,
    lock_seed: bool,
    last_requested_seed: Option<u32>,
    prompt: String,
    routes: Routes,
    attach_window: bool,
    displayed_route: String,
    capture: Option<mpsc::Sender<Result<Vec<u8>, String>>>,
    preview_requested: bool,
    preview_pixels: Option<zx_gfx::Image>,
    preview_texture: Option<egui::TextureHandle>,
    pending: Option<Receiver<Result<Draft, String>>>,
    draft: Option<Draft>,
    message: String,
}

fn post(agent: &ureq::Agent, api: &str, body: Value) -> Result<Value, String> {
    let address = format!("http://127.0.0.1:11434/api/{api}");
    let mut response = agent
        .post(address)
        .header("Content-Type", "application/json")
        .send(body.to_string().as_bytes())
        .map_err(|e| format!("Local Ollama request failed ({e}). Check the server and installed model."))?;
    let text = response.body_mut().with_config().limit(256 * 1024).read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("Invalid local model response: {e}"))
}

pub(super) fn ollama(
    model: &str,
    prompt: &str,
    image: Option<&[u8]>,
    rows: usize,
    seed: u32,
) -> Result<String, String> {
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(150)))
        .build()
        .new_agent();
    let info = post(&agent, "show", json!({"model": model}))?;
    let model_info = info.get("model_info").and_then(Value::as_object);
    if info.get("remote_host").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
        || info.get("remote_model").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
        || model_info.is_none_or(|m| m.is_empty())
        || model.ends_with(":cloud")
        || model.ends_with("-cloud")
    {
        return Err("Choose a model installed locally. This composer runs offline.".into());
    }
    if image.is_some() && !info["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|c| c == "vision")) {
        return Err(
            "This Ollama model does not advertise vision. Choose a vision model or deselect Attach Studio window."
                .into(),
        );
    }
    let event = json!({"type":"array","items":{"type":"integer"},"minItems":2,"maxItems":2});
    let schema = json!({"type":"object","properties":{"voices":{"type":"array","minItems":3,"maxItems":3,
        "items":{"type":"array","maxItems":rows,"items":event}}},"required":["voices"]});
    let mut body = json!({"model":model,"prompt":prompt,"format":schema,"stream":false,
        "think":false,"options":{"seed":seed,"temperature":0.8,"num_predict":4096}});
    if let Some(bytes) = image {
        body["images"] = json!([crate::release::inlay::base64(bytes)]);
    }
    post(&agent, "generate", body)?["response"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Ollama returned no composition.".into())
}

fn parse_notes(answer: &str) -> Result<Events, String> {
    let text = answer.trim();
    let answer = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(text);
    #[derive(serde::Deserialize)]
    struct Reply {
        voices: Events,
    }
    serde_json::from_str::<Reply>(answer)
        .map(|r| r.voices)
        .map_err(|e| format!("The model returned invalid notes: {e}"))
}

impl MusicStudio {
    pub(in crate::ui) fn view_name(&self) -> &'static str {
        match self.tab {
            super::Tab::Tracker => "Tracker",
            super::Tab::Cues => "Cues",
            super::Tab::PianoRoll => "Piano roll",
            super::Tab::Piano => "Piano",
            super::Tab::Machines => "Machines",
            super::Tab::Analysis => "Analysis",
            super::Tab::Samples => "Samples",
            super::Tab::Ornaments => "Ornaments",
            super::Tab::Effects => "Beeper effects",
            super::Tab::Export => "Export",
        }
    }

    pub(in crate::ui) fn capture_pending(&self) -> bool {
        self.composer.preview_requested || self.composer.capture.is_some()
    }

    pub(in crate::ui) fn capture_ready(&mut self, result: Result<Vec<u8>, String>) {
        let c = &mut self.composer;
        if std::mem::take(&mut c.preview_requested) {
            match result
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|png| zx_gfx::Image::decode_png(png).map_err(|e| e.to_string()))
            {
                Ok(image) => c.preview_pixels = Some(image),
                Err(e) => c.message = e,
            }
        }
        if let Some(tx) = c.capture.take() {
            let _ = tx.send(result);
        }
    }

    fn composition_brief(&self, overview: &str) -> String {
        let c = &self.composer;
        let pos = self.tracker.pos;
        let Some(&pattern_id) = self.song.order.get(pos) else { return "Select a song position.".into() };
        let Some(pattern) = self.song.patterns.get(pattern_id as usize) else {
            return "Select a valid pattern.".into();
        };
        let settings = &c.options;
        let music = json!({
            "brief": c.prompt.trim(), "view": self.view_name(), "audition_machine": self.machines.heard().name(),
            "song": self.song.title, "author": self.song.author, "positions": self.song.order, "loop_position": self.song.loop_position,
            "position": pos, "pattern": pattern_id, "rows": pattern.rows.len(), "cursor_row": self.tracker.row,
            "ticks_per_row_at_cursor": super::speed_at(&self.song,pos,self.tracker.row), "sample": self.tracker.sample,
            "ornament": self.tracker.ornament, "pt3_version": self.song.version, "tone_table": self.song.tone_table,
            "key": compose::KEYS[settings.root as usize], "scale": if settings.minor { "minor" } else { "major" },
            "density_out_of_10": settings.density, "seed": settings.seed, "keep_rhythm": settings.keep_rhythm, "locked_ABC": settings.locked
        });
        let lines = pattern
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.noise.is_some() || r.envelope_period != 0 || r.cells.iter().any(|c| !c.is_empty()))
            .map(|(i, r)| super::tracker::row_text(i, r).0)
            .collect::<Vec<_>>()
            .join("\n");
        let manual = include_str!("../../../../zx-music/README.md");
        let model = manual
            .split_once("## Song model")
            .and_then(|(_, m)| m.split_once("## PT3 files"))
            .map(|(m, _)| m)
            .unwrap_or_default();
        format!(
            "{}\n\nFerrite tracker manual excerpt{}\nStudio state: {overview}\nComposition settings and user brief: {music}\n\nCurrent pattern (nonempty rows; omitted rows sustain):\nROW ENV N | A SEOV effect | B SEOV effect | C SEOV effect\n{lines}\n\nCompose an original phrase for this brief and target. Return only JSON with one key \"voices\": exactly three arrays for A, B, C. Each contains [row,pitch] pairs in strictly increasing row order, with at least one note per unlocked voice. Rows start at zero and must fit this pattern. C1=0, C4=36, B8=95. Honor locked channels and the keep-rhythm setting. Use the seed to vary your phrase.",
            crate::ui::ai_turn_reference(),
            model
        )
    }

    fn generate(&mut self, env: &ComposerEnv<'_>) {
        let pos = self.tracker.pos;
        let Some(pat) = self.song.order.get(pos).and_then(|p| self.song.patterns.get(*p as usize)) else { return };
        let rows = pat.rows.len();
        let state = &mut self.composer;
        if !state.lock_seed && state.last_requested_seed == Some(state.options.seed) {
            state.options.seed = state.options.seed.wrapping_add(1);
        }
        state.last_requested_seed = Some(state.options.seed);
        let options = state.options.clone();
        let source = self.song.clone();
        let programmed = state.prompt.trim().is_empty();
        let route = state.routes.selection(env.ai, env.designer_key);
        let source_label = if programmed { "Built-in phrase model".to_owned() } else { route.label() };
        let attach = std::mem::take(&mut state.attach_window) && !programmed && route.supports_images();
        let capture = attach.then(|| {
            let (tx, rx) = mpsc::channel();
            state.capture = Some(tx);
            rx
        });
        let (tx, rx) = mpsc::channel();
        state.pending = Some(rx);
        state.message.clear();
        state.draft = None;
        let brief = (!programmed).then(|| self.composition_brief(env.overview));
        std::thread::spawn(move || {
            let notes = || -> Result<Events, String> {
                let Some(brief) = brief else { return Ok(compose::phrase(&source, rows, &options)) };
                let image = capture
                    .map(|rx| {
                        rx.recv_timeout(Duration::from_secs(12))
                            .map_err(|_| "The Studio window capture timed out.".to_string())?
                    })
                    .transpose()?;
                let reply = route.generate(&brief, image.as_deref(), rows, options.seed)?;
                parse_notes(&reply)
            };
            let result = notes().and_then(|events| compose::draft(&source, pos, &events, &options)).map(|song| Draft {
                source_label,
                seed: options.seed,
                original: source,
                position: pos,
                song,
            });
            let _ = tx.send(result);
        });
    }

    pub(super) fn composer_ui(&mut self, ui: &mut egui::Ui, env: &mut ComposerEnv<'_>) {
        let c = &mut self.composer;
        if let Some(rx) = &c.pending {
            match rx.try_recv() {
                Ok(Ok(d)) => {
                    c.draft = Some(d);
                    c.pending = None;
                }
                Ok(Err(e)) => {
                    c.message = e;
                    c.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    c.message = "Generation stopped.".into();
                    c.pending = None;
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(80)),
            }
        }
        ui.heading("AI co-composer");
        let label = ui.strong("Describe your music");
        ui.add(
            egui::TextEdit::multiline(&mut c.prompt)
                .desired_rows(2)
                .char_limit(1800)
                .hint_text("A slow space theme with a pulsing bass")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
        if c.prompt.trim().is_empty() {
            ui.small("Leave blank for a built-in phrase, or enter a brief to choose an AI.");
        } else {
            c.routes.ui(ui, env.ai, env.designer_key);
            let route = Routes::destination(env.ai);
            let destination = route.label();
            if c.displayed_route != destination || !route.supports_images() {
                c.attach_window = false;
                c.displayed_route.clone_from(&destination);
            }
            let verb = if route.is_local() { "uses" } else { "sends the brief and current pattern to" };
            ui.small(format!("Generate {verb} {destination}."));
            ui.add_enabled(route.supports_images(), egui::Checkbox::new(&mut c.attach_window, "Attach Studio window"))
                .on_hover_text(
                    "Include the visible Ferrite main window with this request. Text context is always included.",
                );
            if !route.supports_images() {
                ui.small("This route receives text context.");
            }
            if let Some(image) = c.preview_pixels.take() {
                let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.data);
                c.preview_texture =
                    Some(ui.ctx().load_texture("studio-window-preview", pixels, egui::TextureOptions::LINEAR));
            }
            ui.collapsing("Context sent", |ui| {
                if ui.button("Preview window").clicked() {
                    c.preview_texture = None;
                    c.preview_requested = true;
                    ui.ctx().request_repaint();
                }
                if let Some(tex) = &c.preview_texture {
                    ui.label(format!("Window preview · {} × {}", tex.size()[0], tex.size()[1]));
                    ui.add(egui::Image::new(tex).max_width(ui.available_width()));
                }
                ui.small("Each request includes the Studio and Spectrum reference, current view, machine, song, pattern rows and channel locks.");
            });
            ui.collapsing("View full prompt", |ui| {
                egui::ScrollArea::vertical().id_salt("music-ai-brief").max_height(160.0).show(ui, |ui| {
                    ui.monospace(self.composition_brief(env.overview));
                });
            });
        }
        let c = &mut self.composer;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Key");
            egui::ComboBox::from_id_salt("compose-root")
                .width(48.0)
                .selected_text(compose::KEYS[c.options.root as usize])
                .show_ui(ui, |ui| {
                    for (i, name) in compose::KEYS.iter().enumerate() {
                        ui.selectable_value(&mut c.options.root, i as u8, *name);
                    }
                });
            ui.selectable_value(&mut c.options.minor, true, "Minor");
            ui.selectable_value(&mut c.options.minor, false, "Major");
        });
        ui.checkbox(&mut c.options.keep_rhythm, "Keep rhythm")
            .on_hover_text("Change pitches at existing notes and keep rests, timing and instrument commands.");
        ui.add(egui::Slider::new(&mut c.options.density, 1..=10).text("Density"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Seed");
            ui.add(egui::DragValue::new(&mut c.options.seed));
            ui.checkbox(&mut c.lock_seed, "Lock seed")
                .on_hover_text("Use this seed each time you generate. Unlock it for fresh variations.");
            if ui.button("Next seed").clicked() {
                c.options.seed = c.options.seed.wrapping_add(1);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Lock channels");
            for (lock, label) in c.options.locked.iter_mut().zip(["A", "B", "C"]) {
                ui.checkbox(lock, label).on_hover_text("Keep this channel exactly as it is in the current pattern.");
            }
        });
        let enabled = c.pending.is_none() && c.options.locked.contains(&false);
        if ui.add_enabled(enabled, egui::Button::new("Generate phrase")).clicked() {
            self.stop();
            self.generate(env);
            return;
        }
        if c.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Composing…");
            });
        }
        if !c.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &c.message);
        }
        let Some(d) = c.draft.as_ref() else { return };
        ui.separator();
        let stale = self.song != d.original || self.tracker.pos != d.position;
        ui.strong(format!("Draft · position {:02} · seed {}", d.position, d.seed));
        let p = &d.song.patterns[d.song.order[d.position] as usize];
        ui.small(&d.source_label);
        draft_overview(ui, p);
        if stale {
            ui.label("The pattern or song changed. Generate a fresh draft to apply it.");
        }
        let mut listen = false;
        let mut accept = false;
        let mut discard = false;
        ui.horizontal_wrapped(|ui| {
            listen = ui.button("Audition draft").clicked();
            accept = ui.add_enabled(!stale, egui::Button::new("Use phrase")).clicked();
            discard = ui.button("Discard").clicked();
        });
        if listen {
            let pos = d.position;
            let preview = Song {
                order: vec![d.song.order[pos]],
                loop_position: 0,
                speed: super::speed_at(&d.song, pos, 0),
                ..d.song.clone()
            };
            self.play_song(&preview, true, (0, 0), |_, r| (pos, r));
        } else if accept {
            let d = self.composer.draft.take().unwrap();
            self.stop();
            self.checkpoint();
            self.song = d.song;
            self.status = format!("Applied phrase to position {:02}", d.position);
        } else if discard {
            self.stop();
            self.composer.draft = None;
        }
    }
}

/// Show both pitch and row position before the user auditions or applies the phrase.
fn draft_overview(ui: &mut egui::Ui, pattern: &zx_music::Pattern) {
    let colors = super::roll::CHAN_COLOURS;
    for (ch, color) in colors.into_iter().take(3).enumerate() {
        ui.horizontal(|ui| {
            ui.monospace(["A", "B", "C"][ch]);
            let (rail, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::hover());
            let painter = ui.painter_at(rail);
            painter.rect_filled(rail, 2.0, ui.visuals().extreme_bg_color);
            let step = rail.width() / pattern.rows.len().max(1) as f32;
            let x = |row: usize| rail.left() + step * row as f32;
            for row in (0..pattern.rows.len()).step_by(4) {
                painter.vline(x(row), rail.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
            }
            let mut sounding = None;
            let mut count = 0;
            let mut nearest = None;
            let hover_x = response.hover_pos().map(|p| p.x);
            for (row, cmd) in
                pattern.rows.iter().map(|r| r.cells[ch].note).chain(std::iter::once(Note::Off)).enumerate()
            {
                if cmd == Note::Empty {
                    continue;
                }
                if let Some((start, pitch)) = sounding.take() {
                    let y = rail.bottom() - 2.0 - f32::from(pitch) * (rail.height() - 4.0) / 95.0;
                    let end = (x(row) - 1.0).max(x(start) + 1.0);
                    painter.hline(x(start)..=end, y, egui::Stroke::new(2.5, color));
                    if hover_x.is_some_and(|v| x(start) <= v && v < x(row)) {
                        nearest = Some((start, pitch));
                    }
                }
                if let Note::On(pitch) = cmd {
                    sounding = Some((row, pitch));
                    count += 1;
                }
            }
            if let Some((row, pitch)) = nearest {
                response.on_hover_text(format!("Row {row} · {}", zx_music::note_name(pitch)));
            } else {
                response.on_hover_text(format!("{count} notes over {} rows", pattern.rows.len()));
            }
        });
    }
}

impl Composer {
    pub(super) fn clear_draft(&mut self) {
        self.pending = None;
        self.capture = None;
        self.draft = None;
        self.message.clear();
    }

    pub(super) fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{TabId, UiMode};
    use crate::script::Harness;

    #[test]
    fn prompt_response_goes_through_the_same_pt3_validation() {
        let song = Song::default();
        let options = Settings::default();
        let data = json!({"response":r#"{"voices":[[[0,48],[4,52]],[[0,24]],[[2,36]]]}"#});
        let notes = parse_notes(data["response"].as_str().unwrap()).unwrap();
        let generated = compose::draft(&song, 0, &notes, &options).unwrap();
        assert_eq!(generated.patterns[0].rows[4].cells[0].note, Note::On(52));
        assert!(zx_music::to_pt3(&generated).is_ok());
        assert!(parse_notes("explanation").is_err());
        assert!(parse_notes("{}").is_err());
    }

    #[test]
    fn brief_contains_live_context_and_the_actual_tracker_state() {
        let mut music = MusicStudio::default();
        music.composer.prompt = "A quiet crossing".into();
        music.composer.options.locked[1] = true;
        music.song.title = "Northbound".into();
        music.tracker.row = 11;
        let state = r#"{"emulated_machine":"ZX Spectrum 48K","workspace":"Music Studio"}"#;
        let brief = music.composition_brief(state);
        assert!(brief.contains("Ferrite AI operator guide"));
        assert!(!brief.contains("cat >"), "the composer needs the overview only");
        for detail in [
            state,
            "Northbound",
            "A quiet crossing",
            "one-bit beeper",
            "audition_machine",
            "R--",
            "exactly three arrays",
            "C1=0",
            r#""cursor_row":11"#,
            r#""locked_ABC":[false,true,false]"#,
        ] {
            assert!(brief.contains(detail), "missing {detail}");
        }
        let first_row = super::super::tracker::row_text(0, &music.song.patterns[0].rows[0]).0;
        assert!(brief.contains(&first_row));
    }

    #[test]
    fn preview_window_is_local_and_does_not_attach_it_to_a_future_request() {
        let mut music = MusicStudio::default();
        music.composer.preview_requested = true;
        let image = zx_gfx::Image::new(9, 5);
        music.capture_ready(Ok(image.encode_png()));
        assert_eq!(music.composer.preview_pixels.as_ref().unwrap().width, 9);
        assert!(!music.capture_pending());
        assert!(!music.composer.attach_window);
    }

    #[test]
    fn discard_then_generate_varies_the_notes_unless_the_seed_is_locked() {
        let mut h = Harness::new(UiMode::Studio);
        let song = h.ui.music.song.clone();
        h.ui.open_tab(TabId::Music);
        let generate = |h: &mut Harness, setup: &str| {
            let script = format!("wait 2\n{setup}\nclick \"Generate phrase\"\nwait-until \"Use phrase\" 120");
            let failures = h.run(&script, 160);
            assert!(failures.is_empty(), "{failures:?}");
            let d = h.ui.music.composer.draft.as_ref().unwrap();
            (d.seed, d.song.clone())
        };
        let first = generate(&mut h, "");
        let second = generate(&mut h, "click \"Discard\"");
        assert_ne!(first.0, second.0);
        assert_ne!(first.1, second.1);
        let locked = generate(&mut h, "click \"Lock seed\"\nclick \"Discard\"");
        assert_eq!(second, locked);
        assert_eq!(song, h.ui.music.song);
    }

    #[test]
    fn typing_in_the_visible_brief_selects_the_local_model() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.open_tab(TabId::Music);
        let failures = h.run(
            r#"
            wait 3
            expect text "Describe your music"
            click "A slow space theme with a pulsing bass"
            type "Create me something like Interstellar"
            expect text "Local Ollama model"
        "#,
            420,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(h.ui.music.composer.prompt, "Create me something like Interstellar");
    }

    #[test]
    fn workspace_draft_accept_undo_and_return_to_previous_docks() {
        let mut h = Harness::new(UiMode::Studio);
        let before = h.ui.music.song.clone();
        let docks = h.cfg.ui.layout.clone();
        h.ui.open_tab(TabId::Music);
        let failures = h.run(
            r#"
            wait 4
            expect visible music
            click "Generate phrase"
            wait-until "Use phrase" 120
            expect text "Audition draft"
        "#,
            180,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(h.ui.music.song, before);
        assert!(h.ui.music.composer.draft.is_some());
        let failures = h.run(
            r#"
            wait 2
            click "Use phrase"
            wait 2
            expect text "Applied phrase"
        "#,
            40,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_ne!(h.ui.music.song, before);
        h.ui.music.undo();
        assert_eq!(h.ui.music.song, before);
        let failures = h.run(
            r#"
            wait 2
            click "Back to Studio"
            wait 2
            expect visible project
        "#,
            40,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(docks.left, h.cfg.ui.layout.left);
        assert_eq!(docks.right, h.cfg.ui.layout.right);
        assert_eq!(docks.bottom, h.cfg.ui.layout.bottom);
    }
}
