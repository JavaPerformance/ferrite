//! Clean builds from editable assets, including old-style graphics includes.
use std::{collections::HashMap, io};
use zx_pack::Manifest;
use zxc::project::{ProjectBuild, build_project};

fn build(
    main: &str,
    text: &str,
    assets: &str,
    files: &[(&str, &[u8])],
) -> Result<ProjectBuild, zx_pack::ProjectFailure> {
    let manifest = Manifest::parse(&format!("name = \"assets\"\nsource = \"{main}\"\ncompress = false\nformats = [\"tap\"]\n[assets]\n{assets}\n")).unwrap();
    let mut inputs: HashMap<&str, &[u8]> = files.iter().copied().collect();
    inputs.insert(main, text.as_bytes());
    build_project(&manifest, &|name| {
        inputs
            .get(name)
            .map(|b| b.to_vec())
            .ok_or_else(|| io::Error::other(format!("missing {name}")))
    })
}

const ART: &[u8] =
    include_bytes!("../../../tools/qualification/studio/graphics/project/gfx/art.zxa");
const CODE: &str = include_str!("../../../tools/qualification/studio/graphics/project/main.asm");

#[test]
fn clean_build_serves_old_graphics_includes_once_and_uses_new_art() {
    let make = |bytes: &[u8]| {
        build(
            "main.asm",
            CODE,
            "wing = \"gfx/art.zxa\"",
            &[("gfx/art.zxa", bytes)],
        )
        .unwrap()
    };
    let a = make(ART);
    let asm = &a.build.assembly;
    assert_eq!(
        asm.symbol("g_silkwing_0_0"),
        asm.symbol("wing_silkwing_0_0")
    );
    let first = asm.symbol("wing").unwrap();
    assert_eq!(asm.symbol("g_silkwing_0"), Some(first));
    assert!(a.files.iter().any(|p| p == "gfx/art.zxa"));
    let managed = build(
        "main.asm",
        " org $8000\nstart: ret\n",
        "wing = \"gfx/art.zxa\"",
        &[("gfx/art.zxa", ART)],
    )
    .unwrap();
    assert_eq!(
        asm.symbol("__ferrite_asset_end_wing").unwrap() - first,
        managed
            .build
            .assembly
            .symbol("__ferrite_asset_end_wing")
            .unwrap()
            - managed.build.assembly.symbol("wing").unwrap()
    );
    let edited =
        std::str::from_utf8(ART)
            .unwrap()
            .replacen("|                |", "| #              |", 1);
    assert_ne!(
        a.output.file("assets.tap"),
        make(edited.as_bytes()).output.file("assets.tap")
    );
}

#[test]
fn asm_c_and_basic_read_the_same_asset_and_embed_the_exact_module() {
    let song = zx_music::to_pt3(&zx_music::demo_song()).unwrap();
    for (main, src) in [
        ("main.asm", " org $8000\nstart: ld hl,(title_music)\n ret\n"),
        (
            "main.c",
            "#include \"assets.h\"\nint main(void) { return title_music[0]; }",
        ),
        (
            "main.bas",
            "#include \"assets.bas\"\nPRINT title_music(0)\n",
        ),
    ] {
        let b = build(
            main,
            src,
            "title_music = \"music/title.pt3\"",
            &[("music/title.pt3", &song)],
        )
        .unwrap_or_else(|e| panic!("{main}: {e}"));
        let tape = b.output.file("assets.tap").unwrap();
        assert_eq!(
            tape.windows(song.len()).filter(|&w| w == &song[..]).count(),
            1
        );
        let addr = b.build.assembly.symbol("title_music").unwrap();
        assert_eq!(b.build.assembly.symbol("_title_music"), Some(addr));
        assert_eq!(
            b.build.assembly.symbol("__ferrite_asset_end_title_music"),
            Some(addr + song.len() as u16)
        );
        let run = zxc::run::Session::new(&b.build, None, true).finish(12_000_000);
        assert!(run.returned, "{main}");
        match main {
            "main.c" => assert_eq!(run.hl, song[0] as u16),
            "main.bas" => {
                assert!(zxc::run::screen_text(&run.machine).contains(&song[0].to_string()))
            }
            _ => assert_eq!(run.hl, u16::from_le_bytes([song[0], song[1]])),
        }
    }
}

#[test]
fn broken_sources_and_label_collisions_are_actionable() {
    assert!(
        build("main.asm", " org $8000\n ret", "tune = \"gone.pt3\"", &[])
            .unwrap_err()
            .to_string()
            .contains("gone.pt3")
    );
    assert!(
        build(
            "main.asm",
            " org $8000\n ret",
            "ship = \"a.zxa\"\nship_silkwing_0 = \"b.bin\"",
            &[("a.zxa", ART), ("b.bin", &[1])]
        )
        .unwrap_err()
        .to_string()
        .contains("duplicate game symbol")
    );
}

#[test]
fn a_game_plays_its_registered_tune_on_the_128k_ay() {
    let song = zx_music::to_pt3(&zx_music::demo_song()).unwrap();
    let player = zx_music::z80player::player_source(&Default::default());
    let project = build(
        "main.asm",
        " org $8000\nstart: ld sp,$fffe\n ld hl,tune\n call pt3_init\n call pt3_play\ndone: halt\n include \"music/pt3-player.asm\"\n",
        "tune = \"music/song.pt3\"",
        &[("music/song.pt3", &song), ("music/pt3-player.asm", player.as_bytes())],
    ).unwrap();
    let mut machine = zx::Machine::new_boxed(zx::Model::Spectrum128k);
    for (start, data) in project.build.image() {
        for (off, byte) in data.into_iter().enumerate() {
            machine.poke(start + off as u16, byte);
        }
    }
    let done = project.build.assembly.symbol("done").unwrap();
    machine.cpu_mut().pc = project.build.assembly.symbol("start").unwrap();
    for _ in 0..100_000 {
        if machine.cpu().pc == done {
            break;
        }
        machine.step_instruction();
    }
    assert_eq!(machine.cpu().pc, done);
    let regs = machine.ay_registers().unwrap();
    let expected = zx_music::Pt3Player::new(&song).next_frame().regs;
    assert_eq!(&regs[..6], &expected[..6]);
    assert_eq!(&regs[8..11], &expected[8..11]);
    assert!(regs[8..11].iter().any(|&vol| vol != 0));
}
