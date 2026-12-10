//! Exercise the editable demos through the same project builder and guest input as Studio.
use ferrite_games::harness::{Game, screen_text};
use ferrite_games::{Project, games_dir, glimmerwood2, loworbit, rooms, tricks};
use zx::{Key, Machine, Model, Options};

fn boot(project: Project) -> Game {
    let manifest = project.manifest().unwrap();
    let output = project.build(&manifest).unwrap().output;
    let tape = format!("{}.tap", manifest.name);
    let model = Model::Spectrum48k;
    let mut m = Machine::new(model);
    m.set_options(Options {
        tape_sound: false,
        ..Default::default()
    });
    m.load_file(&tape, output.file(&tape).unwrap()).unwrap();
    let mut g = Game {
        m,
        symbols: output.symbols,
        model,
    };
    g.run(350);
    g
}

fn tap(game: &mut Game, key: Key) {
    game.press(&[key], 8);
    game.run(12);
}

#[test]
fn lanterns_show_the_edited_tile_and_accept_a_complete_call() {
    let mut p = Project::new(games_dir().join("examples/lantern-signals"));
    let path = "gfx/harbour.zxa";
    let art = String::from_utf8(p.read(path).unwrap()).unwrap();
    assert!(art.contains("|...##...|"));
    p.generated.insert(
        path.into(),
        art.replacen("|...##...|", "|#..##...|", 1).into_bytes(),
    );
    let mut g = boot(p);
    let first_lantern = 0x4000 + zx_gfx::line_offset(9 * 8) as u16 + 5;
    assert_eq!(g.m.peek(first_lantern), 0b10011000);
    assert!(screen_text(&g.m).join(" ").contains("SPACE TO WATCH"));
    tap(&mut g, Key::Space);
    g.run(210);
    assert!(screen_text(&g.m).join(" ").contains("YOUR TURN"));
    tap(&mut g, Key::P);
    tap(&mut g, Key::Space); // wrong first station, the call repeats
    g.run(210);
    assert_eq!(g.peek("_answered"), 0);
    for size in 3..=5 {
        for &n in &[0u8, 2, 1, 1, 0][..size] {
            let from = g.peek("_station");
            for _ in 0..from.abs_diff(n) {
                tap(&mut g, if from < n { Key::P } else { Key::O });
            }
            assert_eq!(g.peek("_station"), n);
            tap(&mut g, Key::Space);
        }
        g.run(240);
    }
    assert!(screen_text(&g.m).join(" ").contains("HOME SAFE"));
    tap(&mut g, Key::Space);
    g.run(200);
    assert_eq!((g.peek("_length"), g.peek("_answered")), (3, 0));
}

fn peak(game: &mut Game, frames: usize) -> f32 {
    let mut samples = Vec::new();
    let mut peak = 0.0_f32;
    for _ in 0..frames {
        game.run(1);
        samples.clear();
        game.m.take_audio(&mut samples);
        for &s in &samples {
            peak = peak.max(s.abs());
        }
    }
    peak
}

#[test]
fn pocket_rhythm_edits_two_voices_plays_the_beeper_and_stops() {
    let mut g = boot(Project::new(games_dir().join("examples/pocket-rhythm")));
    assert_eq!(g.peek("_beats"), 1);
    tap(&mut g, Key::A);
    tap(&mut g, Key::N1);
    assert_eq!(g.peek("_beats"), 3);
    tap(&mut g, Key::Q);
    tap(&mut g, Key::N1);
    assert_eq!(g.peek("_beats"), 2);
    tap(&mut g, Key::P);
    assert_eq!(g.peek("_period"), 7);
    g.m.take_audio(&mut Vec::new());
    let quiet = peak(&mut g, 30);
    tap(&mut g, Key::Space);
    assert_eq!(g.peek("_playing"), 1);
    let sound = peak(&mut g, 100);
    assert!(
        sound > quiet + 0.01,
        "playing peak {sound}, stopped peak {quiet}"
    );
    tap(&mut g, Key::Space);
    g.run(60);
    assert_eq!(g.peek("_playing"), 0);
    assert_eq!(g.peek("_stepIndex"), 0);
    assert!(peak(&mut g, 30) < sound * 0.1);
}

#[test]
fn standalone_projects_have_the_default_generators_tape_inputs() {
    for generated in [
        glimmerwood2::project(),
        loworbit::project(),
        rooms::project(),
        tricks::project(),
    ] {
        let ordinary = Project::new(&generated.dir);
        let manifest = ordinary.manifest().unwrap();
        let name = format!("{}.tap", manifest.name);
        let expected = generated.build(&manifest).unwrap().output;
        let actual = ordinary.build(&manifest).unwrap().output;
        assert!(
            actual.file(&name).unwrap() == expected.file(&name).unwrap(),
            "{} differs; refresh its exported assets",
            manifest.name
        );
    }
}
