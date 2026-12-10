//! Provider choices for a single Music Studio request. Only nonsecret choices enter the config file.
use super::providers::{self, Hosted};
use crate::config::{AiBackend, AiCfg};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Route {
    #[default]
    Ollama,
    Designer,
    ClaudeCode,
    Codex,
    GeminiCli,
    Api(Hosted),
    Compatible,
}

impl Route {
    fn label(self) -> &'static str {
        match self {
            Self::Ollama => "Local Ollama",
            Self::Designer => "Use AI Designer selection",
            Self::ClaudeCode => "Claude Code CLI",
            Self::Codex => "Codex CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::Api(p) => p.label(),
            Self::Compatible => "OpenAI-compatible endpoint",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicAiPreferences {
    route: Route,
    ollama_model: Option<String>,
    models: HashMap<Hosted, String>,
    custom_base: String,
    custom_model: String,
}

#[derive(Default)]
pub(super) struct Routes {
    session_keys: HashMap<Hosted, String>,
    custom_base_input: Option<String>,
    custom_key: String,
    feedback: String,
}

/// A request keeps the chosen credentials, destination and model even if the user switches views.
#[derive(Clone)]
pub(super) enum Selection {
    Ollama { model: String, port: u16, images: bool },
    LocalServer { port: u16, model: String, images: bool },
    Api {
        provider: Hosted,
        model: String,
        session_key: String,
    },
    Compatible {
        base: String,
        model: String,
        key: String,
    },
    #[cfg(feature = "ai")]
    Cli {
        kind: ferrite_ai::designer::cli::CliKind,
        program: Option<std::path::PathBuf>,
        model: Option<String>,
        effort: Option<String>,
    },
    #[cfg(not(feature = "ai"))]
    Unavailable,
}

impl Selection {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Ollama { port, model, .. } => format!("Local Ollama · {model} · port {port}"),
            Self::LocalServer { port, model, .. } => format!("127.0.0.1:{port} · {model}"),
            Self::Api { provider, model, .. } => format!("{} · {model}", provider.label()),
            Self::Compatible { base, model, .. } => providers::custom_endpoint(base)
                .map(|url| format!("{url} · {model}"))
                .unwrap_or_else(|_| "Custom HTTPS endpoint (enter a valid URL)".into()),
            #[cfg(feature = "ai")]
            Self::Cli { kind, model, .. } => {
                format!("{} CLI · {}", kind.name(), model.as_deref().unwrap_or("CLI default"))
            }
            #[cfg(not(feature = "ai"))]
            Self::Unavailable => "CLI support unavailable".into(),
        }
    }

    pub(super) fn is_local(&self) -> bool {
        matches!(self, Self::Ollama { .. } | Self::LocalServer { .. })
    }

    pub(super) fn supports_images(&self) -> bool {
        match self {
            Self::Api { provider, model, .. } => provider.supports_images(model),
            #[cfg(feature = "ai")]
            Self::Cli { kind: ferrite_ai::designer::cli::CliKind::Gemini, .. } => false,
            Self::Ollama { images, .. } | Self::LocalServer { images, .. } => *images,
            #[cfg(not(feature = "ai"))]
            Self::Unavailable => false,
            _ => true,
        }
    }

    pub(super) fn generate(
        &self,
        prompt: &str,
        image: Option<&[u8]>,
        rows: usize,
        seed: u32,
    ) -> Result<String, String> {
        match self {
            Self::Ollama { port, model, .. } => super::composer::ollama(*port, model, prompt, image, rows, seed),
            Self::LocalServer { port, model, .. } => providers::local_request(*port, model, prompt, image),
            Self::Api { provider, model, session_key } => {
                providers::request(*provider, model, provider.resolve_key(session_key)?, prompt, image)
            }
            Self::Compatible { base, model, key } => providers::custom_request(base, model, key.clone(), prompt, image),
            #[cfg(feature = "ai")]
            Self::Cli { kind, program, model, effort } => ferrite_ai::designer::cli::studio_prompt(
                *kind,
                program.clone(),
                model.clone(),
                effort.clone(),
                prompt,
                image,
            ),
            #[cfg(not(feature = "ai"))]
            Self::Unavailable => Err("The CLI route requires a build with AI Designer enabled.".into()),
        }
    }
}

fn inherited_route(backend: AiBackend) -> Route {
    match backend {
        AiBackend::Api => Route::Api(Hosted::Anthropic),
        AiBackend::ClaudeCode => Route::ClaudeCode,
        AiBackend::Codex => Route::Codex,
        AiBackend::GeminiCli => Route::GeminiCli,
        other => other.hosted().map_or(Route::Designer, Route::Api),
    }
}

impl Routes {
    pub(super) fn selection(&self, cfg: &AiCfg, designer_key: Option<(Hosted, &str)>) -> Selection {
        let mut selected = Self::destination(cfg);
        match &mut selected {
            Selection::Api { provider, session_key, .. } => {
                let fallback = designer_key.filter(|(p, _)| p == provider).map(|(_, key)| key);
                if let Some(k) =
                    self.session_keys.get(provider).map(String::as_str).filter(|k| !k.trim().is_empty()).or(fallback)
                {
                    session_key.push_str(k);
                }
            }
            Selection::Compatible { base, key, .. } if self.custom_base_input.as_ref() == Some(base) => {
                key.clone_from(&self.custom_key);
            }
            _ => {}
        }
        selected
    }

    /// Render labels and capabilities without copying credentials into the frame.
    pub(super) fn destination(cfg: &AiCfg) -> Selection {
        let p = &cfg.music;
        let follow = p.route == Route::Designer;
        let route = if follow { inherited_route(cfg.backend) } else { p.route };
        match route {
            Route::Ollama => Selection::Ollama { model: p.ollama_model.as_deref().unwrap_or("qwen3:8b").trim().to_owned(), port:11434, images:true },
            Route::Api(provider) => {
                let model = if follow {
                    cfg.active_model()
                } else {
                    p.models.get(&provider).map(String::as_str).unwrap_or(provider.default_model())
                };
                Selection::Api { provider, model: model.trim().to_owned(), session_key: String::new() }
            }
            Route::Compatible => Selection::Compatible {
                base: p.custom_base.clone(),
                model: p.custom_model.trim().to_owned(),
                key: String::new(),
            },
            Route::ClaudeCode | Route::Codex | Route::GeminiCli => {
                #[cfg(feature = "ai")]
                {
                    use ferrite_ai::designer::cli::CliKind;
                    let (backend, kind, path) = if route == Route::ClaudeCode {
                        (AiBackend::ClaudeCode, CliKind::ClaudeCode, &cfg.claude_code_path)
                    } else if route == Route::GeminiCli {
                        (AiBackend::GeminiCli, CliKind::Gemini, &cfg.gemini_path)
                    } else {
                        (AiBackend::Codex, CliKind::Codex, &cfg.codex_path)
                    };
                    let mode = cfg.modes(backend).get(cfg.mode);
                    let model = mode.model.trim();
                    let model = (!model.is_empty() && !model.eq_ignore_ascii_case("default")).then(|| model.to_owned());
                    let effort = mode.effort.trim();
                    let effort = (!effort.is_empty()).then(|| effort.to_owned());
                    let program = (!path.trim().is_empty()).then(|| path.trim().into());
                    Selection::Cli { kind, program, model, effort }
                }
                #[cfg(not(feature = "ai"))]
                {
                    Selection::Unavailable
                }
            }
            Route::Designer => {
                let port = cfg.server_port().expect("local Designer backend");
                let model = cfg.active_model().to_owned();
                let images = cfg.model_images.get(&cfg.backend) == Some(&true);
                if cfg.backend == AiBackend::Ollama { Selection::Ollama { port, model, images } }
                else { Selection::LocalServer { port, model, images } }
            }
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut AiCfg, designer_key: Option<(Hosted, &str)>) {
        let old = cfg.music.route;
        ui.label("AI provider");
        egui::ComboBox::from_id_salt("music-ai-provider").height(360.0).selected_text(old.label()).show_ui(ui, |ui| {
            let mut choose = |r: Route| {
                ui.selectable_value(&mut cfg.music.route, r, r.label());
            };
            choose(Route::Ollama);
            #[cfg(feature = "ai")]
            for route in [Route::Designer, Route::ClaudeCode, Route::Codex, Route::GeminiCli] {
                choose(route);
            }
            for p in Hosted::ALL {
                choose(Route::Api(p));
            }
            choose(Route::Compatible);
        });
        let selected = cfg.music.route;
        if old != selected {
            self.feedback.clear();
        }
        let route = if selected == Route::Designer { inherited_route(cfg.backend) } else { selected };
        match route {
            Route::Ollama => {
                let name = ui.label("Local Ollama model");
                let model = cfg.music.ollama_model.get_or_insert_with(|| "qwen3:8b".into());
                ui.add(egui::TextEdit::singleline(model).desired_width(f32::INFINITY)).labelled_by(name.id);
            }
            Route::Api(provider) => {
                if selected != Route::Designer {
                    let model = cfg.music.models.entry(provider).or_insert_with(|| provider.default_model().into());
                    let name = ui.label("API model");
                    ui.add(egui::TextEdit::singleline(model).desired_width(f32::INFINITY)).labelled_by(name.id);
                } else {
                    ui.small(format!("Using the Designer’s {} model, {}.", cfg.mode.label(), cfg.active_model()));
                }
                ui.push_id(("music-api-key", provider), |ui| {
                    ui.collapsing("API key", |ui| self.key_ui(ui, provider, designer_key));
                });
            }
            Route::Compatible => {
                let base = self.custom_base_input.get_or_insert_with(|| cfg.music.custom_base.clone());
                let name = ui.label("HTTPS API base URL");
                let url_field = ui
                    .add(
                        egui::TextEdit::singleline(base)
                            .hint_text("https://host.example/v1")
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(name.id);
                if url_field.changed() {
                    self.custom_key.clear();
                    cfg.music.custom_base.clear();
                }
                let valid = providers::custom_endpoint(base).is_ok();
                // Only persist a completed valid URL. A partial paste or half-typed
                // user-info / query string must never become a saved destination.
                if url_field.lost_focus() && valid {
                    cfg.music.custom_base.clone_from(base);
                }
                if !valid && !base.is_empty() {
                    ui.small("Enter an HTTPS URL without credentials, a query or a fragment.");
                }
                let name = ui.label("API model");
                ui.add(egui::TextEdit::singleline(&mut cfg.music.custom_model).desired_width(f32::INFINITY))
                    .labelled_by(name.id);
                ui.collapsing("Endpoint API key", |ui| {
                    let name = ui.label("Session key for this endpoint");
                    ui.add_enabled(
                        valid,
                        egui::TextEdit::singleline(&mut self.custom_key).password(true).desired_width(f32::INFINITY),
                    )
                    .labelled_by(name.id);
                });
            }
            Route::ClaudeCode | Route::Codex | Route::GeminiCli => {
                ui.small(format!("Uses your signed-in CLI and the AI Designer’s {} mode.", cfg.mode.label()));
            }
            Route::Designer => { ui.small(Self::destination(cfg).label()); }
        }
    }

    fn key_ui(&mut self, ui: &mut egui::Ui, provider: Hosted, designer_key: Option<(Hosted, &str)>) {
        let key = self.session_keys.entry(provider).or_default();
        let label = ui.label("Session API key");
        ui.add(egui::TextEdit::singleline(key).password(true).desired_width(f32::INFINITY)).labelled_by(label.id);
        ui.small(format!("Also reads {} or a saved key.", provider.env_var()));
        if designer_key.is_some_and(|(p, s)| p == provider && !s.is_empty()) {
            ui.small("The Designer’s session key is available.");
        }
        #[cfg(feature = "ai")]
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!key.trim().is_empty(), egui::Button::new("Save in keyring")).clicked() {
                self.feedback =
                    provider.store_key(Some(key)).map(|_| "Saved in OS keyring.".to_owned()).unwrap_or_else(|e| e);
            }
            if ui.button("Forget saved key").clicked() {
                match provider.store_key(None) {
                    Ok(()) => {
                        self.feedback = "Removed the saved key.".to_owned();
                        key.clear();
                    }
                    Err(e) => self.feedback = e,
                }
            }
        });
        if !self.feedback.is_empty() {
            ui.small(&self.feedback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_excludes_credentials_and_defaults_to_local() {
        let mut cfg = AiCfg::default();
        let mut routes = Routes::default();
        assert!(routes.selection(&cfg, None).is_local());
        cfg.music.route = Route::Api(Hosted::OpenAi);
        cfg.music.models.insert(Hosted::OpenAi, "model-fixture".into());
        routes.session_keys.insert(Hosted::OpenAi, "secret-fixture".into());
        let saved = toml::to_string(&cfg).unwrap();
        assert!(!saved.contains("secret-fixture"));
        let restored: AiCfg = toml::from_str(&saved).unwrap();
        assert_eq!(cfg.music, restored.music);
        assert!(routes.selection(&cfg, None).label().contains("model-fixture"));
    }

    #[test]
    fn credentials_belong_to_the_chosen_destination() {
        let mut cfg = AiCfg::default();
        let mut r = Routes::default();
        r.session_keys.insert(Hosted::OpenAi, "openai-fixture".into());
        cfg.music.route = Route::Api(Hosted::Gemini);
        assert!(
            matches!(r.selection(&cfg, Some((Hosted::Anthropic, "anthropic-fixture"))), Selection::Api{session_key,..} if session_key.is_empty())
        );
        cfg.music.route = Route::Designer;
        assert!(
            matches!(r.selection(&cfg, Some((Hosted::Anthropic, "anthropic-fixture"))), Selection::Api{session_key,model,..} if session_key=="anthropic-fixture" && model == cfg.current().model)
        );
        cfg.music.route = Route::Compatible;
        cfg.music.custom_base = "https://a.example/v1".into();
        r.custom_base_input = Some(cfg.music.custom_base.clone());
        r.custom_key = "endpoint-fixture".into();
        assert!(
            matches!(r.selection(&cfg, Some((Hosted::Anthropic, "anthropic-fixture"))), Selection::Compatible{key,..} if key=="endpoint-fixture")
        );
        cfg.music.custom_base = "https://b.example/v1".into();
        assert!(
            matches!(r.selection(&cfg, Some((Hosted::Anthropic, "anthropic-fixture"))), Selection::Compatible{key,..} if key.is_empty())
        );
    }

    #[test]
    fn follow_designer_keeps_local_ports_models_and_hosted_keys_separate() {
        let mut cfg = AiCfg::default();
        cfg.music.route = Route::Designer;
        let routes = Routes::default();
        for backend in [AiBackend::Ollama, AiBackend::LmStudio, AiBackend::LlamaCpp] {
            cfg.backend = backend;
            cfg.local_ports.insert(backend, 9123);
            cfg.modes_mut(backend).normal.model = "my-local-model".into();
            let route = routes.selection(&cfg, Some((Hosted::OpenAi, "hosted-fixture")));
            assert!(route.is_local());
            assert!(route.label().contains("9123") && route.label().contains("my-local-model"));
            assert!(!route.supports_images());
        }
        cfg.backend = AiBackend::OpenAi;
        assert!(matches!(routes.selection(&cfg, Some((Hosted::OpenAi, "openai-fixture"))),
            Selection::Api { provider: Hosted::OpenAi, model, session_key } if model == cfg.active_model() && session_key == "openai-fixture"));
        cfg.backend = AiBackend::Groq;
        assert!(matches!(routes.selection(&cfg, Some((Hosted::OpenAi, "openai-fixture"))),
            Selection::Api { provider: Hosted::Groq, session_key, .. } if session_key.is_empty()));
        let restored: AiCfg = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(restored.local_ports, cfg.local_ports);
        assert_eq!(restored.chat_modes, cfg.chat_modes);
    }

    #[cfg(feature = "ai")]
    #[test]
    fn follow_designer_tracks_cli_binary_model_and_effort() {
        use crate::config::AiMode;
        use ferrite_ai::designer::cli::CliKind;
        let mut cfg = AiCfg::default();
        cfg.music.route = Route::Designer;
        cfg.backend = AiBackend::Codex;
        cfg.codex_path = "/path/to/codex-fixture".into();
        cfg.mode = AiMode::Deep;
        cfg.codex_modes.deep.model = "codex-fixture".into();
        match Routes::default().selection(&cfg, None) {
            Selection::Cli { kind, program, model, effort } => {
                assert_eq!(kind, CliKind::Codex);
                assert_eq!(program.as_deref(), Some(std::path::Path::new("/path/to/codex-fixture")));
                assert_eq!(model.as_deref(), Some("codex-fixture"));
                assert_eq!(effort.as_deref(), Some("high"));
            }
            _ => panic!("wrong backend"),
        }
    }
}
