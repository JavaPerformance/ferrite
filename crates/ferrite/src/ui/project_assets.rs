//! Connect editable files to the project build and show the last linked size.
use super::{Action, Ui, messages::Note};
use crate::{
    config::TabId,
    project::assets::{SourceWrite, relative, save_if_current},
};
use std::path::{Path, PathBuf};

pub(super) struct Form {
    project: PathBuf,
    path: String,
    label: String,
    existing: Option<String>,
    new_bytes: Option<Vec<u8>>,
    music: bool,
    save_graphics: bool,
    open_graphics_copy: bool,
    replace: Option<Vec<u8>>,
    error: Option<String>,
}

impl Form {
    fn show(&mut self, ctx: &egui::Context) -> (bool, bool, bool) {
        let mut open = true;
        let mut apply = false;
        let mut unlink = false;
        egui::Modal::new(egui::Id::unique("project-asset")).show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.heading("Game asset");
            ui.label("Project file");
            if self.new_bytes.is_some() && self.replace.is_none() {
                ui.text_edit_singleline(&mut self.path);
            } else {
                ui.monospace(&self.path);
            }
            if self.replace.is_some() {
                ui.label("This replaces the previously exported game file.");
            }
            ui.label("Game label");
            ui.text_edit_singleline(&mut self.label);
            if self.path.ends_with(".zxa") || self.path.ends_with(".anim") {
                ui.small(format!("Each frame and animation also has a label starting with {}_.", self.label));
            }
            ui.small("C programs use assets.h. BASIC programs use assets.bas. Assembly can use the label directly.");
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    open = false;
                }
                apply = ui
                    .button(if self.replace.is_some() {
                        "Replace game file"
                    } else if self.new_bytes.is_some() || self.music || self.save_graphics {
                        "Save and use in game"
                    } else {
                        "Apply to project"
                    })
                    .clicked();
                if self.existing.is_some() && self.new_bytes.is_none() {
                    unlink =
                        ui.button("Remove from build").on_hover_text("Keep the editable file in the project").clicked();
                }
            });
        });
        (open, apply, unlink)
    }
}

impl Ui {
    pub fn music_saved(&mut self, path: PathBuf, bytes: Vec<u8>) {
        self.music.source = Some((path, bytes));
    }

    fn show_asset_form(&mut self, path: String, data: Option<Vec<u8>>, music: bool) {
        let Some(p) = self.project.project.as_ref() else {
            self.note(Note::wrap("Use in game", "Open a game project first"));
            return;
        };
        let existing = p.manifest.assets.iter().find(|(_, file)| *file == path).map(|(label, _)| label.clone());
        let mut label = zx_gfx::export::label(Path::new(&path).file_stem().and_then(|x| x.to_str()).unwrap_or("asset"));
        if !label.starts_with(|c: char| c.is_ascii_alphabetic()) {
            label = format!("asset{label}");
        }
        self.asset_form = Some(Form {
            project: p.dir.clone(),
            path,
            label: existing.clone().unwrap_or(label),
            existing,
            new_bytes: data,
            music,
            save_graphics: false,
            open_graphics_copy: false,
            replace: None,
            error: None,
        });
    }

    pub(super) fn asset_bar(&mut self, ui: &mut egui::Ui, tab: TabId, actions: &mut Vec<Action>) {
        let Some(project) = &self.project.project else { return };
        let gfx = tab == TabId::AssetEditor;
        let path = if gfx {
            self.studio.gfx.session.path.as_deref()
        } else {
            self.music.source.as_ref().map(|(p, _)| p.as_path())
        };
        if gfx && path.is_none() {
            return;
        }
        let registration = path
            .and_then(|p| p.strip_prefix(&project.dir).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .and_then(|rel| project.manifest.assets.iter().find(|(_, f)| *f == rel));
        let mut save_music = false;
        ui.horizontal_wrapped(|ui| {
            if let Some((label, _)) = registration {
                ui.strong(format!("Used in game as {label}"));
                if let Some(bytes) = self.project.asset_size(label) {
                    ui.small(format!("{bytes} bytes at last build"));
                }
                if !gfx {
                    save_music = ui.button("Save to project").clicked();
                }
                if ui.small_button("Settings…").clicked()
                    && let Some(path) = path
                {
                    actions.push(Action::AssetSettings(path.to_owned()));
                }
            } else {
                let legacy = gfx
                    && self.studio.gfx.session.doc.export.as_ref().is_some_and(|e| self.project.live_reads(&e.path));
                ui.weak(if legacy { "Included via assembler export" } else { "Outside the asset list" });
                if ui.button("Use in game…").on_hover_text("Connect this source file to the game build").clicked() {
                    if gfx {
                        if let Some(path) = path {
                            actions.push(Action::UseGraphicsAsset(path.to_owned()));
                        }
                    } else {
                        actions.push(Action::UseMusicAsset);
                    }
                }
            }
        });
        if save_music {
            let result = self.music.asset_bytes().and_then(|bytes| {
                let (path, original) = self.music.source.as_mut().ok_or("Open a project song first")?;
                save_if_current(path, original, &bytes)?;
                *original = bytes;
                Ok(())
            });
            self.note(match result {
                Ok(()) => Note::success("Saved project music"),
                Err(e) => Note::wrap("Save project music", e),
            });
        }
    }

    pub fn choose_game_asset(&mut self, path: &Path) -> Result<(), String> {
        let project = self.project.project.as_ref().ok_or("Open a game project first")?;
        if let Some(rel) = relative(&project.dir, path) {
            self.show_asset_form(rel, None, false);
        } else {
            let name = path.file_name().and_then(|s| s.to_str()).ok_or("Choose an asset file")?;
            let folder = if name.to_ascii_lowercase().ends_with(".pt3") || name.to_ascii_lowercase().ends_with(".fcues")
            {
                "music"
            } else {
                "gfx"
            };
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            self.show_asset_form(format!("{folder}/{name}"), Some(bytes), false);
        }
        Ok(())
    }

    fn begin_asset(&mut self, action: &Action) -> Result<(), String> {
        let p = self.project.project.as_ref().ok_or("Open a game project first")?;
        match action {
            Action::UseGraphicsAsset(path) if relative(&p.dir, path).is_none() => {
                let name = path.file_name().and_then(|n| n.to_str()).ok_or("Choose a graphics file")?;
                let data = if self.studio.gfx.session.dirty() {
                    self.studio.gfx.session.doc.to_text().into_bytes()
                } else {
                    std::fs::read(path).map_err(|e| e.to_string())?
                };
                self.show_asset_form(format!("gfx/{name}"), Some(data), false);
                if let Some(form) = &mut self.asset_form {
                    form.open_graphics_copy = true;
                }
            }
            Action::AssetSettings(path) | Action::UseGraphicsAsset(path) => {
                let rel = relative(&p.dir, path)
                    .or_else(|| {
                        // A registered source can still be removed after being deleted.
                        p.manifest.assets.iter().find(|(_, f)| p.dir.join(f) == *path).map(|(_, f)| f.clone())
                    })
                    .ok_or("Choose a source inside the open project")?;
                self.show_asset_form(rel, None, false);
                if let Some(form) = &mut self.asset_form {
                    form.save_graphics =
                        matches!(action, Action::UseGraphicsAsset(_)) && self.studio.gfx.session.dirty();
                }
            }
            Action::UseMusicAsset => {
                if let Some((path, _)) = &self.music.source
                    && let Some(rel) = relative(&p.dir, path)
                {
                    self.show_asset_form(rel, None, true);
                } else {
                    let bytes = self.music.asset_bytes()?;
                    self.show_asset_form(format!("music/{}", self.music.asset_name()), Some(bytes), true);
                }
            }
            Action::UseExportAsset { name, data } => {
                let rel = format!("gfx/{name}");
                let original = if p.manifest.assets.iter().any(|(_, path)| *path == rel) {
                    let path = p.dir.join(&rel);
                    if relative(&p.dir, &path).as_deref() != Some(&rel) {
                        return Err("Reopen the project asset before replacing it".into());
                    }
                    Some(std::fs::read(path).map_err(|e| e.to_string())?)
                } else {
                    None
                };
                self.show_asset_form(rel, Some(data.clone()), false);
                if let Some(form) = &mut self.asset_form {
                    form.replace = original;
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    pub(super) fn asset_actions(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        actions.retain(|a| {
            match a {
                Action::EditMusicFile(path) => match std::fs::read(path) {
                    Ok(bytes) => self.music_file_opened(path.clone(), bytes),
                    Err(e) => self.note(Note::failed("Open music", path, e)),
                },
                Action::AssetSettings(_)
                | Action::UseGraphicsAsset(_)
                | Action::UseMusicAsset
                | Action::UseExportAsset { .. } => {
                    if let Err(e) = self.begin_asset(a) {
                        self.note(Note::wrap("Use in game", e));
                    }
                }
                _ => return true,
            }
            false
        });
        let Some(mut form) = self.asset_form.take() else { return };
        let Some(project) = self.project.project.as_mut().filter(|p| p.dir == form.project) else { return };
        let (open, apply, unlink) = form.show(ctx);
        if !open {
            return;
        }
        if apply || unlink {
            let result = (|| {
                if self.assembler.file_marks().get(&project.manifest_path()).copied().unwrap_or(false) {
                    return Err("Save your open manifest edits before updating project assets".to_owned());
                }
                let rel = form.path.trim();
                let label = form.label.trim();
                if form.new_bytes.is_some() && form.music {
                    let expected = Path::new(&self.music.asset_name()).extension().unwrap().to_owned();
                    if !Path::new(rel).extension().is_some_and(|x| x.eq_ignore_ascii_case(&expected)) {
                        return Err(format!("Use a .{} filename for this song", expected.to_string_lossy()));
                    }
                }
                let edited_music = if !unlink && form.music && form.new_bytes.is_none() {
                    Some(self.music.asset_bytes()?)
                } else {
                    None
                };
                let write = if unlink {
                    SourceWrite::Existing
                } else if let Some(bytes) = form.new_bytes.as_deref() {
                    match form.replace.as_deref() {
                        Some(original) => SourceWrite::Replace { original, bytes },
                        None => SourceWrite::Create(bytes),
                    }
                } else if let Some(bytes) = &edited_music {
                    let (_, original) = self.music.source.as_ref().ok_or("Reopen the song to save it")?;
                    SourceWrite::Replace { original, bytes }
                } else {
                    if form.save_graphics {
                        self.studio.gfx.session.save()?;
                    }
                    SourceWrite::Existing
                };
                project.set_asset(rel, (!unlink).then_some(label), write)?;
                self.assembler.refresh_clean_file(&project.manifest_path());
                if form.open_graphics_copy {
                    self.studio.gfx.session.open(&project.dir.join(rel))?;
                }
                if form.music
                    && let Some(bytes) = edited_music.or_else(|| form.new_bytes.take())
                {
                    self.music.source = Some((project.dir.join(rel), bytes));
                }
                Ok(())
            })();
            match result {
                Ok(()) => {
                    self.note(Note::success(if unlink {
                        "Removed from the game build"
                    } else {
                        "Game asset linked. Build & Run to use it."
                    }));
                    return;
                }
                Err(e) => form.error = Some(e),
            }
        }
        self.asset_form = Some(form);
    }
}
