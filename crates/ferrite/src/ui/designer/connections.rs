//! Connection controls for a hosted API or a model server on this computer.
use crate::config::{AiBackend, AiCfg};
use std::{collections::HashMap, sync::mpsc, time::Duration};

#[derive(Default)]
pub(super) struct Connections {
    keys: HashMap<AiBackend, String>,
    discovery: Option<mpsc::Receiver<Result<Vec<String>, String>>>,
    origin: Option<(AiBackend, Option<u16>)>,
    models: Vec<String>,
    feedback: String,
}

fn model_ids(value: &serde_json::Value, backend: AiBackend) -> Result<Vec<String>, String> {
    let rows = value["data"].as_array().ok_or("The server did not return a model list.")?;
    let mut ids: Vec<_> = rows
        .iter()
        .filter_map(|row| row["id"].as_str())
        .filter(|id| {
            !id.trim().is_empty()
                && !(backend == AiBackend::Ollama && (id.ends_with(":cloud") || id.ends_with("-cloud")))
        })
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn discover(backend: AiBackend, port: u16) -> Result<Vec<String>, String> {
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let mut reply = agent
        .get(format!("http://127.0.0.1:{port}/v1/models"))
        .call()
        .map_err(|_| format!("Start the model server on port {port}, then try Find models again."))?;
    if !reply.status().is_success() {
        return Err("Model discovery requires a successful local response.".into());
    }
    let raw = reply
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(|_| "Could not read the model list.")?;
    model_ids(&serde_json::from_str(&raw).map_err(|_| "The model list was invalid JSON.")?, backend)
}

impl Connections {
    pub(super) fn key(&self, backend: AiBackend) -> Option<&str> {
        self.keys.get(&backend).map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, cfg: &mut AiCfg) {
        let backend = cfg.backend;
        if let Some(default) = backend.local_port() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Local port");
                ui.add(egui::DragValue::new(cfg.local_ports.entry(backend).or_insert(default)).range(1..=u16::MAX));
            });
        }
        let port = cfg.server_port();
        if self.origin != Some((backend, port)) {
            self.origin = Some((backend, port));
            self.discovery = None;
            self.models.clear();
            self.feedback.clear();
        }
        if let Some(port) = port {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.discovery.is_none(), egui::Button::new("Find models")).clicked() {
                    let (tx, rx) = mpsc::channel();
                    self.discovery = Some(rx);
                    self.models.clear();
                    self.feedback.clear();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(discover(backend, port));
                        ctx.request_repaint();
                    });
                }
                if let Some(rx) = &self.discovery {
                    match rx.try_recv() {
                        Ok(result) => {
                            self.discovery = None;
                            match result {
                                Ok(names) if names.is_empty() => {
                                    self.feedback =
                                        "Load a tool-calling model in your server, then search again.".into()
                                }
                                Ok(names) => self.models = names,
                                Err(e) => self.feedback = e,
                            }
                        }
                        Err(mpsc::TryRecvError::Empty) => {
                            ui.spinner();
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.discovery = None;
                            self.feedback = "Model discovery stopped.".into();
                        }
                    }
                }
                if !self.models.is_empty() {
                    egui::ComboBox::from_id_salt(("designer-local-models", backend))
                        .selected_text("Choose a model")
                        .show_ui(ui, |ui| {
                            let mode = cfg.mode;
                            let model = &mut cfg.modes_mut(backend).get_mut(mode).model;
                            for name in &self.models {
                                ui.selectable_value(model, name.clone(), name);
                            }
                        });
                }
            });
        }
        let mode = cfg.mode;
        ui.horizontal_wrapped(|ui| {
            let id = ui.label(format!("{} model", mode.label())).id;
            let model = &mut cfg.modes_mut(backend).get_mut(mode).model;
            ui.add(egui::TextEdit::singleline(model).desired_width(195.0).hint_text("Tool-calling model ID"))
                .labelled_by(id);
        });
        ui.checkbox(cfg.model_images.entry(backend).or_default(), "Model accepts images")
            .on_hover_text("Enable for a vision model to send image results and attach the Studio window.");
        if let Some(provider) = backend.hosted() {
            ui.push_id(backend, |ui| {
                ui.collapsing("API key", |ui| {
                    let key = self.keys.entry(backend).or_default();
                    ui.add(egui::TextEdit::singleline(key).password(true).hint_text("Session key"));
                    ui.small(format!("Also reads {} or the OS keyring.", provider.env_var()));
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!key.trim().is_empty(), egui::Button::new("Save in keyring")).clicked() {
                            self.feedback = provider
                                .store_key(Some(key.trim()))
                                .map(|_| "Saved in OS keyring.".into())
                                .unwrap_or_else(|e| e);
                        }
                        if ui.button("Forget saved key").clicked() {
                            match provider.store_key(None) {
                                Ok(()) => {
                                    key.clear();
                                    self.feedback = "Removed the saved key.".into();
                                }
                                Err(e) => self.feedback = e,
                            }
                        }
                    });
                })
            });
        }
        if !self.feedback.is_empty() {
            ui.small(&self.feedback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_list_filters_cloud_aliases_and_deduplicates_models() {
        let value = serde_json::json!({"data":[{"id":"z"},{"id":"q:cloud"},{"id":"a"},{"id":"a"},{}]});
        assert_eq!(model_ids(&value, AiBackend::Ollama).unwrap(), ["a", "z"]);
        assert!(model_ids(&serde_json::json!({}), AiBackend::LmStudio).is_err());
    }
}
