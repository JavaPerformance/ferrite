//! Preview sheets of the game's art (written to the scratchpad).

#[test]
fn art_preview() {
    for d in ferrite_games::art::SPRITES {
        for r in d.art.iter() {
            assert_eq!(r.chars().count(), 16, "{}: {r:?}", d.label);
        }
    }
    let dir = ferrite_games::harness::shots_dir();
    let dir = dir.as_path();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("art-preview.png"), ferrite_games::art::preview().encode_png()).unwrap();
    // Pip in the dark and in lantern light, as the game paints him
    let pip = ferrite_games::art::pip_preview();
    std::fs::write(dir.join("pip-1x.png"), pip.encode_png()).unwrap();
    std::fs::write(dir.join("pip-3x.png"), pip.scaled(3).encode_png()).unwrap();
}

#[test]
fn loading_screen_preview() {
    let dir = ferrite_games::harness::shots_dir();
    let dir = dir.as_path();
    std::fs::create_dir_all(dir).unwrap();
    let scr = ferrite_games::screens::loading_screen();
    let screen = zx_gfx::Screen::from_scr(&scr).unwrap();
    let img = screen.render(false);
    std::fs::write(dir.join("loading.png"), img.scaled(3).encode_png()).unwrap();
    let (g, rows) = ferrite_games::screens::logo();
    eprintln!("logo: {} glyphs, {} cells wide", g.len(), rows[0].len());
}
