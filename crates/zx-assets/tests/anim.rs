//! U5.3: the animation studio's model. Easing values at known points,
//! keyframe tracks evaluated and baked, motion paths fitted to K3 path
//! tables that replay (on the engine's arithmetic) within a pixel, the
//! formation's wave, and the same bytes on every run.

use zx_assets::anim::{self, cubic, ease};
use zx_assets::model::{AnimItem, Document, Ease, Item};
use zx_assets::path::{self, End, Formation, Node, PathItem, PathStep};
use zx_gfx::anim::Step;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn every_ease_at_known_points() {
    // (ease, [(u, value)]): the curves the timeline promises.
    let cases: [(Ease, [(f64, f64); 5]); 7] = [
        (Ease::Hold, [(0.0, 0.0), (0.25, 0.0), (0.5, 0.0), (0.99, 0.0), (1.0, 1.0)]),
        (Ease::Linear, [(0.0, 0.0), (0.25, 0.25), (0.5, 0.5), (0.75, 0.75), (1.0, 1.0)]),
        (Ease::In, [(0.0, 0.0), (0.25, 0.0625), (0.5, 0.25), (0.75, 0.5625), (1.0, 1.0)]),
        (Ease::Out, [(0.0, 0.0), (0.25, 0.4375), (0.5, 0.75), (0.75, 0.9375), (1.0, 1.0)]),
        (Ease::InOut, [(0.0, 0.0), (0.25, 0.125), (0.5, 0.5), (0.75, 0.875), (1.0, 1.0)]),
        // Handles on the diagonal: a straight line.
        (Ease::Cubic(0, 0, 100, 100), [(0.0, 0.0), (0.3, 0.3), (0.5, 0.5), (0.8, 0.8), (1.0, 1.0)]),
        // CSS ease-in-out.
        (Ease::Cubic(42, 0, 58, 100), [(0.0, 0.0), (0.25, 0.129_161_931_047_319_8), (0.5, 0.5), (0.75, 0.870_838_068_952_680_2), (1.0, 1.0)]),
    ];
    for (e, pts) in cases {
        for (u, want) in pts {
            let got = ease(e, u);
            assert!((got - want).abs() < 1e-6, "{e:?} at {u}: {got}, want {want}");
        }
        // Outside 0-1 the ends hold.
        assert!(close(ease(e, -1.0), 0.0) && close(ease(e, 2.0), 1.0), "{e:?}");
    }
    // CSS ease (25, 10, 25, 100) at the middle: 0.8024 (the browsers' figure).
    assert!((cubic(0.25, 0.1, 0.25, 1.0, 0.5) - 0.802_403_387_584_857).abs() < 1e-9);
    // Overshoot handles (back-out): above 1 before the end.
    assert!(ease(Ease::Cubic(34, 156, 64, 100), 0.6) > 1.0);
}

#[test]
fn tracks_interpolate_between_keys_and_bake_deterministically() {
    let text = "format 2\nimage a 8 8\n|########|\n|#......#|\n|#......#|\n|#......#|\n|#......#|\n|#......#|\n|#......#|\n|########|\nimage b 8 8\n|........|\n|.######.|\n|.#....#.|\n|.#....#.|\n|.#....#.|\n|.#....#.|\n|.######.|\n|........|\n\
anim hop fps 25\nshow a 4\nshow b 4\nloop 0\ntrack arc y\nkey 0 0 inout\nkey 8 -2 hold\ntrack shift x\nkey 0 0 cubic 42 0 58 100\nkey 10 10 linear\ntrack tint colour\nkey 0 2 hold\nkey 6 14\ntrack seen visible\nkey 0 1 hold\nkey 3 0 hold\nkey 5 1\n";
    let doc = zx_assets::text::parse(text).unwrap();
    // The cubic ease survives the text round trip.
    assert_eq!(doc.to_text(), text);
    let a = doc.anim("hop").unwrap();
    assert_eq!(anim::duration(a), 11);
    let s2 = anim::evaluate(&doc, a, 2);
    assert!(close(s2.y, -0.25), "{s2:?}");
    assert!((s2.x - 10.0 * 0.0818).abs() < 0.01, "{s2:?}"); // ease-in-out at 0.2
    assert_eq!(s2.colour, Some(2));
    assert_eq!(anim::evaluate(&doc, a, 6).colour, Some(14));
    assert_eq!(anim::evaluate(&doc, a, 5).image.as_deref(), Some("b"));
    assert!(!anim::evaluate(&doc, a, 3).visible && anim::evaluate(&doc, a, 3).image.is_none());
    assert!(anim::evaluate(&doc, a, 5).visible);
    let s8 = anim::evaluate(&doc, a, 8);
    assert!(close(s8.y, -2.0) && close(s8.x, 10.0 * ease(Ease::Cubic(42, 0, 58, 100), 0.8)), "{s8:?}");
    // The same numbers every time.
    assert_eq!(anim::bake(&doc, a), anim::bake(&doc, a));
}

#[test]
fn templates_make_the_named_sequences() {
    let frames = vec!["f0".to_string(), "f1".into(), "f2".into(), "f3".into()];
    for k in anim::SEQUENCES {
        let a = anim::template(k, k, &frames);
        assert!(!a.steps.is_empty(), "{k}");
        assert!(anim::duration(&a) >= 8, "{k}");
    }
    let jump = anim::template("jump", "jump", &frames);
    let doc = Document { items: vec![Item::Anim(jump.clone())], ..Default::default() };
    let top = anim::bake(&doc, &jump).iter().map(|s| s.y).fold(0.0f64, f64::min);
    assert!(close(top, -24.0));
    let die = anim::template("die", "die", &frames);
    let doc = Document { items: vec![Item::Anim(die.clone())], ..Default::default() };
    assert_eq!(anim::bake(&doc, &die).iter().filter(|s| !s.visible).count(), 8);
    assert!(matches!(die.steps.last(), Some(Step::Hide)));
}

/// An S-shaped swoop from beyond the left edge, as Swarm's arrivals fly.
pub fn swoop() -> PathItem {
    let mut p = PathItem::new(
        "swoop",
        vec![
            Node { x: -12.0, y: 24.0, hin: (0.0, 0.0), hout: (70.0, 10.0) },
            Node { x: 96.0, y: 132.0, hin: (-40.0, -20.0), hout: (40.0, 20.0) },
            Node { x: 176.0, y: 112.0, hin: (0.0, 40.0), hout: (0.0, -40.0) },
            Node { x: 120.0, y: 56.0, hin: (40.0, 0.0), hout: (0.0, 0.0) },
        ],
    );
    p.speed = vec![(0.0, 3.0), (60.0, 2.0), (100.0, 1.25)];
    p.end = End::Home(56);
    p.formation = Formation { n: 8, spacing: 6, dx: 0, dy: 0, mirror: true, ty: 1 };
    p
}

#[test]
fn a_path_compiles_to_k3_steps_that_replay_within_a_pixel() {
    let p = swoop();
    let samples = p.samples();
    let e = path::export(&p);
    let f = &e.fit;
    assert_eq!(f.frames, samples.len() - 1);
    assert_eq!(f.too_fast, 0);
    // Every update's drawn pixel against the curve.
    let r = path::replay(f.start.0, f.start.1, &f.steps, f.frames);
    assert_eq!(r.len(), samples.len(), "the table plays for as long as the curve");
    let mut worst: f64 = 0.0;
    for (k, s) in r.iter().enumerate() {
        let (x, y) = s.pixel();
        let d = ((x as f64 - samples[k].0).powi(2) + (y as f64 - samples[k].1).powi(2)).sqrt();
        worst = worst.max(d);
    }
    assert!(worst <= 1.0, "worst {worst}");
    assert!((worst - f.max_err).abs() < 1e-12);
    let m = e.mirror.as_ref().unwrap();
    assert!(m.max_err <= 1.0, "mirror {}", m.max_err);
    // The end: home, then PATH_END.
    assert_eq!(f.steps[f.steps.len() - 2], PathStep { cmd: path::PATH_HOME, a: 56, b: 0, n: 0 });
    assert_eq!(f.steps.last().unwrap().cmd, path::PATH_END);
    // The table is small: a step every few updates on the curve.
    assert!(f.steps.len() * 4 < f.frames, "{} steps for {} updates", f.steps.len(), f.frames);
    eprintln!(
        "swoop: {} updates, {} steps ({} bytes) + mirror {} steps; max error {:.3} px (mirror {:.3}), mean {:.3}; wave {} bytes",
        f.frames,
        f.steps.len(),
        f.bytes(),
        m.steps.len(),
        f.max_err,
        m.max_err,
        f.mean_err,
        e.wave_bytes
    );
    // A tighter tolerance: more steps, smaller error.
    let mut tight = p.clone();
    tight.tolerance = 0.1;
    let t = path::export(&tight);
    assert!(t.fit.steps.len() >= f.steps.len() && t.fit.max_err <= f.max_err + 1e-9);
}

#[test]
fn the_formation_is_a_wave_and_the_export_is_the_same_every_time() {
    let p = swoop();
    let e = path::export(&p);
    assert_eq!(e.wave.len(), 8);
    // Alternate sides, the mirror's start mirrored about x = 128.
    assert_eq!((e.wave[0].path.as_str(), e.wave[1].path.as_str()), ("swoop", "swoop_m"));
    assert_eq!(e.wave[0].x, -12);
    assert_eq!(e.wave[1].x, 268);
    assert!(e.wave.iter().all(|w| w.delay == 6 && w.ty == 1 && w.y == 24));
    // Bytes: 4 a path step, 8 a wave step and the end byte.
    assert_eq!(e.path_bytes, 4 * (e.fit.steps.len() + e.mirror.as_ref().unwrap().steps.len()));
    assert_eq!(e.wave_bytes, 8 * 8 + 1);
    let bytes = path::table_bytes(&e, 0x9000);
    assert_eq!(bytes.len(), e.path_bytes + e.wave_bytes);
    // The C and the assembler list the same steps.
    assert_eq!(e.c.matches("{ KIT_PATH_").count(), e.fit.steps.len() + e.mirror.as_ref().unwrap().steps.len());
    assert_eq!(e.asm.matches("db PATH_").count(), e.c.matches("{ KIT_PATH_").count());
    assert!(e.c.contains("static kit_wave_step swoop_wave[]"));
    // Deterministic: twice the same, and through the text format.
    assert_eq!(path::export(&p), e);
    let again = PathItem::from_lines("swoop", &p.to_lines()).unwrap();
    assert_eq!(path::export(&again).c, e.c);
    // dx, dy: each actor's start moves along.
    let mut q = p.clone();
    q.formation = Formation { n: 4, spacing: 10, dx: 16, dy: -4, mirror: false, ty: 3 };
    let w = path::export(&q).wave;
    assert_eq!(w.iter().map(|s| (s.x, s.y)).collect::<Vec<_>>(), [(-12, 24), (4, 20), (20, 16), (36, 12)]);
}

#[test]
fn a_sequence_follows_its_path_by_progress_or_speed() {
    let p = swoop();
    let mut a = AnimItem::new("arrive", Vec::new());
    anim::set_key(&mut a, "swoop", "path", 0, "0", Ease::Linear);
    anim::set_key(&mut a, "swoop", "path", 100, "100", Ease::Linear);
    let doc = Document { items: vec![Item::Stub(p.to_stub()), Item::Anim(a.clone())], ..Default::default() };
    let s0 = anim::evaluate(&doc, &a, 0);
    assert!(close(s0.x, -12.0) && close(s0.y, 24.0));
    let s100 = anim::evaluate(&doc, &a, 100);
    assert!((s100.x - 120.0).abs() < 1e-6 && (s100.y - 56.0).abs() < 1e-6, "{s100:?}");
    assert_eq!(anim::evaluate(&doc, &a, 50).progress, Some(50.0));
    // A speed track instead: 2 px an update.
    let mut b = AnimItem::new("fly", Vec::new());
    anim::set_key(&mut b, "swoop", "speed", 0, "2", Ease::Hold);
    anim::set_key(&mut b, "swoop", "speed", 10, "2", Ease::Hold);
    let doc = Document { items: vec![Item::Stub(p.to_stub()), Item::Anim(b.clone())], ..Default::default() };
    let (s5, s6) = (anim::evaluate(&doc, &b, 5), anim::evaluate(&doc, &b, 6));
    let step = ((s6.x - s5.x).powi(2) + (s6.y - s5.y).powi(2)).sqrt();
    assert!((step - 2.0).abs() < 0.05, "{step}");
    // The motion of a keyframed sequence compiles like a drawn path.
    let m = anim::motion(&doc, &b);
    let f = path::fit(&m, 0.2, End::Stop);
    assert!(f.max_err <= 1.0);
}

#[test]
fn smoothing_takes_the_corners_off_a_jerky_path() {
    let p = PathItem::new("zig", vec![Node::at(0.0, 0.0), Node::at(40.0, 30.0), Node::at(80.0, 0.0), Node::at(120.0, 30.0)]);
    let before = path::jerk(&p);
    let s = path::smooth(&p, 1.0);
    let after = path::jerk(&s);
    assert!(before > 60.0 && after < 10.0, "{before} -> {after}");
    assert_eq!(s.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(), p.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>());
    assert_eq!(path::smooth(&p, 1.0), s);
}

const DEMO: &str = include_str!("../../../docs/studio/ux/u53/demo/u53.zxa");

/// The Kit's path constants (actor.asm defines them in a game).
const EQUS: &str = "PATH_END equ 0\nPATH_VEL equ 1\nPATH_TURN equ 2\nPATH_HOME equ 3\nWAVE_END equ $FF\nANIM_END equ 0\nANIM_GOTO equ 1\nANIM_EVENT equ 2\nANIM_HIDE equ 3\n        org $8000\n";

#[test]
fn a_sequences_bytes_match_its_export() {
    let doc = zx_assets::text::parse(DEMO).unwrap();
    assert_eq!(doc.to_text(), DEMO, "the demo file is written back as it was");
    let mut checked = 0;
    for a in doc.anims() {
        let e = anim::sequence_export(&doc, a, "gfx_");
        let asm = z80_asm::assemble(&format!("{EQUS}{}", e.asm)).unwrap_or_else(|err| panic!("{}: {err:?}\n{}", a.name, e.asm));
        let laid: usize = asm.chunks.iter().map(|(_, b)| b.len()).sum();
        assert_eq!(laid, e.total(), "{}: assembled {laid}, counted {}", a.name, e.total());
        // The path table in the assembly is the fit's bytes.
        if let Some(f) = &e.fit {
            let at = asm.symbols.iter().find(|(n, _)| n.starts_with("gfx_") && (n.ends_with("_motion") || n == "gfx_swoop")).map(|(_, v)| *v).unwrap();
            let (base, bytes) = &asm.chunks[0];
            let off = (at - base) as usize;
            let want: Vec<u8> = f.steps.iter().flat_map(|s| s.bytes()).collect();
            assert_eq!(&bytes[off..off + want.len()], &want[..], "{}", a.name);
        }
        eprintln!("{}: {} bytes (frames {}, steps {}, path {}, wave {}, tracks {})", a.name, e.total(), e.frame_bytes, e.step_bytes, e.path_bytes, e.wave_bytes, e.track_bytes);
        checked += 1;
    }
    assert_eq!(checked, 6);
    // The moth's sequence carries the formation: 8 drones, mirrored.
    let fly = anim::sequence_export(&doc, doc.anim("moth_fly").unwrap(), "gfx_");
    assert_eq!(fly.wave_bytes, 65);
    assert!(fly.fit.as_ref().unwrap().max_err <= 1.0);
    // The same bytes every time.
    assert_eq!(anim::sequence_export(&doc, doc.anim("kid_walk").unwrap(), "gfx_"), anim::sequence_export(&doc, doc.anim("kid_walk").unwrap(), "gfx_"));
}

#[test]
fn a_sequences_cost_per_update() {
    let doc = zx_assets::text::parse(DEMO).unwrap();
    let style = zx_assets::StyleSheet::default();
    let walk = anim::sequence_cost(&doc, doc.anim("kid_walk").unwrap(), &style, zx_assets::Target::Zx48, 1);
    assert!(walk.draw > 3000 && walk.anim == anim::ANIM_TICK_SLOT && walk.actor == anim::ACT_UPDATE_ACTOR, "{walk:?}");
    assert_eq!(walk.total, walk.draw + walk.anim + walk.actor);
    assert_eq!(walk.frame_t, 69_888);
    let fly = anim::sequence_cost(&doc, doc.anim("moth_fly").unwrap(), &style, zx_assets::Target::Zx48, 3);
    assert_eq!(fly.total, 3 * (fly.draw + fly.anim + fly.actor));
    assert_eq!(fly.fps, 50);
    eprintln!("kid_walk {} T ({:.1} %), moth_fly x3 {} T ({:.1} %)", walk.total, walk.pct(), fly.total, fly.pct());
    // Every demo sequence: its bytes as exported and T-states an update
    // (the numbers in docs/studio/U5.md).
    for a in doc.anims() {
        let e = anim::sequence_export(&doc, a, "gfx_");
        let c = anim::sequence_cost(&doc, a, &style, zx_assets::Target::Zx48, 1);
        eprintln!(
            "{}: {} B (frames {}, steps {}, path {}, wave {}, tracks {}); {} T an update = draw {} + anim {} + actor {} ({:.1} %)",
            a.name,
            e.total(),
            e.frame_bytes,
            e.step_bytes,
            e.path_bytes,
            e.wave_bytes,
            e.track_bytes,
            c.total,
            c.draw,
            c.anim,
            c.actor,
            c.pct()
        );
        assert!(e.total() > 0 && c.total > 0);
    }
}

fn demo_rig(doc: &Document) -> zx_assets::rig::Rig {
    doc.items
        .iter()
        .find_map(|i| match i {
            Item::Stub(s) if s.kind == zx_assets::model::Kind::Rig => Some(zx_assets::rig::Rig::from_stub(s).unwrap()),
            _ => None,
        })
        .expect("the demo's rig")
}

/// The demo's cut-out bot: it reads and writes back unchanged, bakes to
/// the same frames every time (and the same as a fresh parse bakes), the
/// frames differ through the cycle and the fix-pixels pass is counted.
#[test]
fn baked_rig_frames_are_deterministic() {
    use zx_assets::rig;
    let doc = zx_assets::text::parse(DEMO).unwrap();
    let r = demo_rig(&doc);
    assert_eq!((r.parts.len(), r.bones.len(), r.cycle), (4, 6, 16));
    assert_eq!(rig::Rig::from_lines("bot", &r.to_lines()).unwrap(), r, "the text round trip");
    let (a, seq, fixed) = rig::bake(&r, "bot_cycle", 8, true);
    let again = zx_assets::text::parse(DEMO).unwrap();
    let (b, seq2, fixed2) = rig::bake(&demo_rig(&again), "bot_cycle", 8, true);
    assert_eq!(a, b, "the same frames");
    assert_eq!((seq.clone(), fixed.clone()), (seq2, fixed2));
    assert_eq!(a.len(), 8);
    assert_eq!(anim::frames_of(&seq).len(), 8);
    assert_eq!(anim::duration(&seq), 16, "8 frames of 2 ticks: the cycle");
    let distinct: std::collections::BTreeSet<Vec<u8>> = a.iter().map(|i| format!("{:?}", i.flattened()).into_bytes()).collect();
    assert!(distinct.len() >= 4, "the poses change the picture: {} distinct", distinct.len());
    // A hotspot at the rig's origin, a hit box round the pixels.
    assert_eq!((a[0].geom.hot_x, a[0].geom.hot_y), (12, 15));
    assert!(a.iter().all(|i| i.geom.box_w > 0 && i.geom.box_h > 0));
    eprintln!("bot: fixed pixels per frame {fixed:?}");
    // Without the fix pass the frames are the raw rotation.
    let (raw, _, none) = rig::bake(&r, "x", 8, false);
    assert!(none.iter().all(|&n| n == 0));
    assert_eq!(fixed.iter().sum::<usize>() > 0, raw.iter().zip(&a).any(|(p, q)| p.flattened() != q.flattened()));
    // Costs: baked frames against parts, both counted.
    let c = rig::cost(&r, 8, &zx_assets::StyleSheet::default());
    eprintln!("bot cost: {c:?}");
    assert_eq!(c.baked_bytes, 8 * zx_gfx::anim::frame_bytes(&zx_gfx::Sprite::new(24, 24), 8));
    assert!(c.part_pictures >= r.bones.len() && c.parts_bytes > 0 && c.parts_t > c.baked_t);
    // A walk cycle and in-betweens are new poses, deterministic too.
    let w = rig::cycle(&r, "walk").unwrap();
    assert_eq!(w, rig::cycle(&r, "walk").unwrap());
    assert_eq!((w.poses.len(), w.cycle), (4, 16));
    let ib = rig::inbetweens(&w, 0, 4, 1);
    assert_eq!(ib.poses.iter().map(|p| p.t).collect::<Vec<_>>(), [0, 2, 4, 8, 12]);
    assert!(rig::cycle(&r, "dance").is_err());
}

/// In-betweens of two pictures: the shapes morph (each in-between lies
/// between its keys in ink count), the same every time.
#[test]
fn picture_inbetweens_morph_between_the_keys() {
    let doc = zx_assets::text::parse(DEMO).unwrap();
    let (a, b) = (doc.image("kid_0").unwrap(), doc.image("kid_2").unwrap());
    let ibs = anim::inbetween_images(a, b, 3, "ib").unwrap();
    assert_eq!(ibs.len(), 3);
    assert_eq!(ibs, anim::inbetween_images(a, b, 3, "ib").unwrap());
    let ink = |i: &zx_assets::model::ImageItem| {
        let s = i.flattened();
        (0..s.height).flat_map(|y| (0..s.width).map(move |x| (x, y))).filter(|&(x, y)| s.opaque(x, y) && s.pixel(x, y)).count()
    };
    let (ia, ib) = (ink(a), ink(b));
    for i in &ibs {
        let n = ink(i);
        eprintln!("{}: {n} ink (keys {ia}, {ib})", i.name);
        assert!(n * 10 >= ia.min(ib) * 9 && n * 10 <= ia.max(ib) * 11, "{}: {n} ink between {ia} and {ib}", i.name);
        // Ink both keys have (the hotspots line up here) stays.
        let (fa, fb, fi) = (a.flattened(), b.flattened(), i.flattened());
        for y in 0..fa.height {
            for x in 0..fa.width {
                let on = |s: &zx_gfx::Sprite| s.opaque(x, y) && s.pixel(x, y);
                assert!(!(on(&fa) && on(&fb)) || on(&fi), "{}: ({x},{y}) is ink in both keys", i.name);
            }
        }
    }
    assert_eq!((a.geom.hot_x, a.geom.hot_y), (b.geom.hot_x, b.geom.hot_y));
    assert!(anim::inbetween_images(a, &zx_assets::model::ImageItem::new("small", 8, 8), 1, "x").is_err(), "frames of different sizes");
}

/// An arc at one speed: the fit uses PATH_TURN where it covers more
/// updates than a VEL (a loop of radius 40 at 2 pixels an update), still
/// within a pixel. The gain is small: a VEL's velocity is in 1/16 pixel,
/// and the engine's turn wobbles the speed by about rate/512.
#[test]
fn an_arc_at_one_speed_compiles_to_turn_steps() {
    let k = 0.5523 * 40.0;
    let mut p = PathItem::new(
        "loop",
        vec![
            Node { x: 128.0, y: 40.0, hin: (0.0, 0.0), hout: (k, 0.0) },
            Node { x: 168.0, y: 80.0, hin: (0.0, -k), hout: (0.0, k) },
            Node { x: 128.0, y: 120.0, hin: (k, 0.0), hout: (-k, 0.0) },
            Node { x: 88.0, y: 80.0, hin: (0.0, k), hout: (0.0, -k) },
            Node { x: 128.0, y: 40.0, hin: (-k, 0.0), hout: (0.0, 0.0) },
        ],
    );
    p.speed = vec![(0.0, 2.0)];
    p.end = End::Stop;
    let e = path::export(&p);
    let f = &e.fit;
    let turns = f.curve.iter().filter(|s| s.cmd == path::PATH_TURN).count();
    eprintln!("loop: {} updates, {} steps ({} TURN), max {:.3} px: {:?}", f.frames, f.curve.len(), turns, f.max_err, f.curve);
    assert!(turns >= 1 && f.max_err <= 1.0, "{f:?}");
    assert!(f.curve.len() * 4 < f.frames, "{} steps for {} updates", f.curve.len(), f.frames);
    // Replayed on the engine model: the same error the fit reports.
    assert!((path::error(&p.samples(), f.start, &f.steps).0 - f.max_err).abs() < 1e-12);
}
