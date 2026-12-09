use std::fs;
use std::path::Path;

use tempfile::tempdir;

use crate::config::Config;
use crate::project::{self, Template};
use crate::ui::{ConfirmAnswer, Ui};

fn open_game(root: &Path) -> (Ui, Config) {
    let manifest = project::create(root, Template::Minimal).unwrap();
    let mut ui = Ui::new();
    let mut cfg = Config::default();
    ui.open_project(&manifest, &mut cfg).unwrap();
    (ui, cfg)
}

#[test]
fn close_project_saves_its_sources_and_preserves_other_edits() {
    let root = tempdir().unwrap();
    let game = root.path().join("first");
    let (mut ui, mut cfg) = open_game(&game);
    let main = game.join("main.asm");
    let manifest = game.join(project::MANIFEST);
    let other = root.path().join("standalone.asm");
    fs::write(&other, "nop").unwrap();
    ui.assembler.edit_proposal(&main, "halt");
    ui.assembler.open_at(&manifest, 1).unwrap();
    ui.assembler.edit_proposal(&other, "ret");
    ui.assembler.new_tab();
    ui.assembler.insert_text("; an untitled draft");

    assert!(!ui.close_project(&mut cfg, None));
    assert_eq!(ui.project.close_prompt.as_ref().unwrap().files, [main.clone()]);
    assert!(!ui.close_project(&mut cfg, Some(ConfirmAnswer::Cancel)));
    assert!(ui.project.close_prompt.is_none());
    assert_eq!(cfg.studio.project.as_ref(), Some(&manifest));
    assert_eq!(ui.assembler.file_marks().get(&main), Some(&true));
    assert!(!ui.close_project(&mut cfg, None));
    assert!(ui.close_project(&mut cfg, Some(ConfirmAnswer::SaveAll)));

    assert_eq!(fs::read_to_string(&main).unwrap(), "halt");
    assert_eq!(fs::read_to_string(&other).unwrap(), "nop");
    let marks = ui.assembler.file_marks();
    assert!(!marks.contains_key(&main));
    assert!(!marks.contains_key(&manifest));
    assert_eq!(marks.get(&other), Some(&true));
    assert!(ui.assembler.path().is_none());
    assert_eq!(ui.assembler.text(), "; an untitled draft\n");
    ui.assembler.open_at(&other, 1).unwrap();
    assert_eq!(ui.assembler.text(), "ret");
}

#[test]
fn close_project_discard_clears_build_state_and_preserves_recent_games_and_imported_symbols() {
    let root = tempdir().unwrap();
    let first = root.path().join("first");
    let (mut ui, mut cfg) = open_game(&first);
    let src = first.join("main.asm");
    let original = fs::read_to_string(&src).unwrap();
    let first_manifest = first.join(project::MANIFEST);
    ui.debug.symbols.set_source("standalone.sym", [("external_symbol".into(), 42)]);
    assert!(ui.project.build(&mut ui.debug.symbols));
    assert!(ui.debug.symbols.sources().any(|(s, count)| s == "project" && count > 0));
    ui.project.request_build(true);
    ui.assembler.edit_proposal(&src, "halt");

    assert!(!ui.close_project(&mut cfg, None));
    assert!(ui.close_project(&mut cfg, Some(ConfirmAnswer::Discard)));
    assert!(ui.project.dir().is_none());
    assert!(ui.project.debug_info().is_none());
    assert!(ui.project.pending_build().is_none());
    assert!(cfg.studio.project.is_none());
    assert_eq!(cfg.ui.recent_projects.first(), Some(&first_manifest.canonicalize().unwrap()));
    let settings = root.path().join("studio.toml");
    crate::config::save(&settings, &cfg).unwrap();
    let restored = crate::config::load(Some(&settings));
    assert!(restored.studio.project.is_none());
    assert_eq!(restored.ui.recent_projects, cfg.ui.recent_projects);
    assert!(!ui.debug.symbols.sources().any(|(s, _)| s == "project"));
    assert_eq!(ui.debug.symbols.exact("external_symbol"), Some(42));
    assert_eq!(fs::read_to_string(&src).unwrap(), original);
    assert!(!ui.close_project(&mut cfg, None));

    let second_manifest = project::create(&root.path().join("second"), Template::Minimal).unwrap();
    ui.open_project(&second_manifest, &mut cfg).unwrap();
    assert_eq!(cfg.studio.project.as_ref(), Some(&second_manifest));
    assert_eq!(&cfg.ui.recent_projects[..2], &[second_manifest.canonicalize().unwrap(), first_manifest.canonicalize().unwrap()]);
    assert!(ui.project.built().is_none());
    assert!(ui.close_project(&mut cfg, None));
    ui.open_project(&first_manifest, &mut cfg).unwrap();
    ui.assembler.open_at(&src, 1).unwrap();
    assert_eq!(ui.assembler.text(), original);
    assert_eq!(ui.assembler.file_marks().get(&src), Some(&false));
}

#[test]
fn close_project_failed_save_preserves_the_buffer_and_can_be_retried() {
    let root = tempdir().unwrap();
    let game = root.path().join("first");
    let (mut ui, mut cfg) = open_game(&game);
    let src = game.join("main.asm");
    ui.assembler.edit_proposal(&src, "ret");
    assert!(!ui.close_project(&mut cfg, None));
    // A directory in place of the file makes the write fail even under root.
    fs::remove_file(&src).unwrap();
    fs::create_dir(&src).unwrap();
    assert!(!ui.close_project(&mut cfg, Some(ConfirmAnswer::SaveAll)));
    assert!(ui.project.close_prompt.as_ref().unwrap().error.as_deref().unwrap().contains("main.asm"));
    assert_eq!(ui.project.dir().as_deref(), Some(game.as_path()));
    assert_eq!(ui.assembler.text(), "ret");
    assert_eq!(ui.assembler.file_marks().get(&src), Some(&true));
    fs::remove_dir(&src).unwrap();
    assert!(ui.close_project(&mut cfg, Some(ConfirmAnswer::SaveAll)));
    assert_eq!(fs::read_to_string(src).unwrap(), "ret");
}

#[test]
fn close_project_preserves_conflicting_colour_plan_edits() {
    let root = tempdir().unwrap();
    let game = root.path().join("first");
    let (mut ui, mut cfg) = open_game(&game);
    let file = game.join(zx_assets::clash::PLAN_FILE);
    let plan = zx_assets::clash::Plan::default();
    let original = plan.new_file("first");
    fs::write(&file, &original).unwrap();
    ui.studio.gfx.clash.set_project(Some(&game));
    ui.studio.gfx.clash.apply("Paper", zx_assets::clash::Plan { field_paper: 4, ..plan });
    ui.assembler.edit_proposal(&file, "; independent editor draft");
    assert!(!ui.close_project(&mut cfg, None));
    assert_eq!(ui.project.close_prompt.as_ref().unwrap().files, [file.clone()]);
    assert!(!ui.close_project(&mut cfg, Some(ConfirmAnswer::SaveAll)));
    assert!(ui.project.close_prompt.as_ref().unwrap().error.is_some());
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    assert_eq!(ui.assembler.text(), "; independent editor draft");
    assert_eq!(ui.studio.gfx.clash.dirty_path(), Some(file.clone()));
    assert!(ui.close_project(&mut cfg, Some(ConfirmAnswer::Discard)));
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    assert!(ui.studio.gfx.clash.dirty_path().is_none());
}
