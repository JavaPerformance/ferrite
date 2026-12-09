//! Play the same three shifts on a 48K using the C and compiled BASIC bell
//! dispatchers. Compare the live game state after every keyboard command.
use ferrite_games::harness::Game;
use ferrite_games::{Project, games_dir};
use zx::{Key, Machine, Model, Options};

fn load(project_dir: &str) -> Game {
    let project = Project::new(
        games_dir()
            .join("anthology/the-bell-below")
            .join(project_dir),
    );
    let manifest = project.manifest().unwrap();
    let build = project.build(&manifest).unwrap();
    let tap = format!("{}.tap", manifest.name);
    let mut machine = Machine::new(Model::Spectrum48k);
    machine.set_options(Options {
        tape_sound: false,
        tape_fast_load: true,
        ..Default::default()
    });
    machine
        .load_file(&tap, build.output.file(&tap).unwrap())
        .unwrap();
    let mut game = Game {
        m: machine,
        symbols: build.output.symbols,
        model: Model::Spectrum48k,
    };
    game.run(280);
    game
}

fn checkpoint(game: &Game) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, length) in [
        ("_rescued", 1),
        ("_lost", 1),
        ("_worker", 6),
        ("_floor_at", 2),
        ("_open_valve", 4),
        ("_water", 4),
        ("_load", 2),
        ("_elapsed", 2),
    ] {
        let address = game.sym(name);
        bytes.extend((0..length).map(|offset| game.m.peek(address + offset)));
    }
    bytes
}

fn play(game: &mut Game) -> Vec<Vec<u8>> {
    fn act(game: &mut Game, log: &mut Vec<Vec<u8>>, key: Key, frames: usize) {
        game.press(&[key], 4);
        game.run(frames - 4);
        log.push(checkpoint(game));
    }
    let mut log = Vec::new();
    act(game, &mut log, Key::Space, 36);
    for shift in 0..3 {
        let deep_floor = if shift == 2 { 3 } else { 4 };
        for (key, floors) in [(Key::O, [1, 3, deep_floor]), (Key::P, [2, 3, 4])] {
            act(game, &mut log, key, 8);
            for floor in floors {
                for _ in 0..floor {
                    act(game, &mut log, Key::A, 32);
                }
                act(game, &mut log, Key::Space, 8);
                for _ in 0..floor {
                    act(game, &mut log, Key::Q, 32);
                }
            }
        }
        assert_eq!(
            (game.peek("_rescued"), game.peek("_lost")),
            (6, 0),
            "shift {}",
            shift + 1
        );
        act(game, &mut log, Key::Space, 36);
    }
    for _ in 0..20 {
        if game.peek("_ended") != 0 {
            break;
        }
        game.run(400);
    }
    assert!(game.peek("_lost") > 0);
    act(game, &mut log, Key::Space, 36);
    assert_eq!((game.peek("_ended"), game.peek("_rescued")), (0, 0));
    log
}

#[test]
fn dispatchers_agree_on_three_rescues_a_flood_and_restart() {
    let expected = play(&mut load(""));
    assert_eq!(expected.len(), 129);
    assert_eq!(play(&mut load("basic")), expected);
}
