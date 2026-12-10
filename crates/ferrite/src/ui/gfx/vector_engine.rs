//! U5.6: "Test in the engine". A model is built into a tiny program on
//! the Game Kit's wireframe module (games/kit/wire.asm, `w3_`): the
//! object's bytes, a camera at the origin and one instance in front of
//! it, turned through a set of views (yaw steps and the editor's own
//! view last). The program runs headless on the emulated 48K Spectrum
//! (`zx::Machine`, contention and all); breakpoints round each update
//! give the T-states of `w3_begin` (CLEAR: the view cleared), `w3_camera`
//! and `w3_draw`, and the screen after the last update is the real
//! Spectrum frame, compared with the reference renderer (zx_gfx::wire)
//! byte for byte.

use std::path::{Path, PathBuf};

use zx_gfx::model::Object;
use zx_gfx::wire::{self, Inst, Wire};

use super::vector_model::{Orbit, VIEW};

/// Where the test program keeps things (48K, uncontended RAM).
const ORG: u16 = 0x8000;

/// What a run measured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EngineRun {
    /// T-states of w3_draw for each view (the editor's view last).
    pub draw_t: Vec<u32>,
    /// T-states of a whole update (w3_begin's clear, w3_camera, w3_draw).
    pub update_t: Vec<u32>,
    /// The screen's 6,144 bytes after the last update.
    pub screen: Vec<u8>,
    /// The reference renderer's frame for the last view.
    pub reference: Vec<u8>,
    /// The object's bytes (header, vertices, faces, edges).
    pub bytes: usize,
    /// w3_stat after the last update: faces seen, edges, vertices, cuts.
    pub stat: [u8; 4],
}

impl EngineRun {
    pub fn avg_draw(&self) -> u32 {
        avg(&self.draw_t)
    }
    pub fn worst_draw(&self) -> u32 {
        self.draw_t.iter().copied().max().unwrap_or(0)
    }
    pub fn avg_update(&self) -> u32 {
        avg(&self.update_t)
    }
    /// The Spectrum's frame equals the reference renderer's.
    pub fn equal(&self) -> bool {
        self.screen == self.reference
    }
}

fn avg(v: &[u32]) -> u32 {
    if v.is_empty() { 0 } else { (v.iter().map(|x| *x as u64).sum::<u64>() / v.len() as u64) as u32 }
}

/// The Kit's folder: the project's sibling `kit` (a game in games/),
/// else the repository's.
pub fn kit_dir(project: Option<&Path>) -> PathBuf {
    if let Some(k) = project.and_then(Path::parent).map(|p| p.join("kit"))
        && k.join("wire.asm").is_file()
    {
        return k;
    }
    ferrite_games::games_dir().join("kit")
}

/// The views a run measures: `turns` yaw steps round the model at the
/// view's pitch and distance, then the view itself.
pub fn views(view: &Orbit, turns: usize) -> Vec<Orbit> {
    let mut v: Vec<Orbit> = (0..turns).map(|k| Orbit { yaw: view.yaw.wrapping_add((k * 256 / turns.max(1)) as u8), ..*view }).collect();
    v.push(*view);
    v
}

/// The camera's height over the model's base plane (y = 0), in object
/// space (world units).
pub fn cam_y(o: &Orbit) -> f64 {
    let inst = o.inst();
    -(0..3).map(|k| inst.axes[1][k] as f64 * inst.pos[k] as f64).sum::<f64>() / 16384.0
}

/// Views round a ground object, all from above: `turns` yaw steps, each
/// tilted by 8/256 of a turn in pitch or roll (wire::matrix turns in the
/// model's frame, so the tilt that looks down depends on the yaw), then
/// the view itself when it looks from above (else the first).
pub fn views_from_above(view: &Orbit, turns: usize) -> Vec<Orbit> {
    let mut v: Vec<Orbit> = (0..turns)
        .map(|k| {
            let yaw = view.yaw.wrapping_add((k * 256 / turns.max(1)) as u8);
            let tilts = [(8u8, 0u8), (248, 0), (0, 8), (0, 248), (8, 8), (8, 248), (248, 8), (248, 248)];
            tilts.iter().map(|&(pitch, roll)| Orbit { yaw, pitch, roll, dist: view.dist }).max_by(|a, b| cam_y(a).total_cmp(&cam_y(b))).unwrap()
        })
        .collect();
    v.push(if cam_y(view) > 0.0 { *view } else { v[0] });
    v
}

/// The test program's source.
pub fn program(obj: &Object, views: &[Orbit]) -> String {
    let mut s = format!(
        "; U5.6 vector studio: a model on w3_ (generated)
scr_hi  equ $5B0D
MX_QSQ  equ $C000
MX_SIN  equ $C400
GX_TAB  equ $C800
W3_VARS equ $CE00
W3_VC   equ $CF00
W3_LOG  equ $D200
W3_STAR_TAB equ $DA00
W3_SHADOW equ $E000
W3_ERASE equ 0
W3_STARS equ 0
        org ${ORG:04X}
start:  di
        ld a,$40
        ld (scr_hi),a
        call mx_init
        call gx_init
        ld hl,gx_view
        ld (hl),{}
        inc hl
        ld (hl),{}
        inc hl
        ld (hl),{}
        inc hl
        ld (hl),{}
        call w3_init
        ld hl,views
        ld (vp),hl
        ld a,{}
        ld (count),a
next:   ld hl,(vp)
        ld de,inst+8
        ld bc,18
        ldir
        ld (vp),hl
upd:    call w3_begin
        ld ix,cam
        call w3_camera
        ld ix,inst
draw:   call w3_draw
drawn:  ld hl,count
        dec (hl)
        jr nz,next
done:   jr done
vp:     dw 0
count:  db 0
cam:
",
        VIEW[0],
        VIEW[1],
        VIEW[2],
        VIEW[3],
        views.len()
    );
    let bytes = |s: &mut String, b: &[u8]| {
        for ch in b.chunks(16) {
            s.push_str("        db ");
            s.push_str(&ch.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
            s.push('\n');
        }
    };
    bytes(&mut s, &Inst::at([0, 0, 0]).to_bytes(0));
    s.push_str("inst:\n");
    let first = views.first().copied().unwrap_or_default();
    let mut ib = first.inst().to_bytes(0);
    ib[0] = 0;
    ib[1] = 0;
    s.push_str("        dw object\n");
    bytes(&mut s, &ib[2..]);
    s.push_str("views:\n");
    for v in views {
        let ax = v.inst().axes;
        let words: Vec<String> = ax.iter().flat_map(|a| a.iter().map(|c| c.to_string())).collect();
        s.push_str(&format!("        dw {}\n", words.join(",")));
    }
    s.push_str("object:\n");
    bytes(&mut s, &obj.to_bytes());
    s.push_str("        include \"maths.asm\"\n        include \"pixel.asm\"\n        include \"wire.asm\"\ncode_end:\n        assert code_end <= MX_QSQ\n");
    s
}

/// Assemble a program that includes Kit files from `kit`.
pub fn assemble(main: &str, kit: &Path) -> Result<z80_asm::Assembly, String> {
    let read = |path: &str| -> std::io::Result<Vec<u8>> { if path == "main.asm" { Ok(main.as_bytes().to_vec()) } else { std::fs::read(kit.join(path)) } };
    let ex = zx_pack::include::expand_includes("main.asm", &read)?;
    z80_asm::assemble(&ex.text).map_err(|errs| {
        errs.iter()
            .take(6)
            .map(|e| {
                let (f, l) = ex.origin(e.line).unwrap_or(("?", 0));
                format!("{f}:{l}: {}", e.message)
            })
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// Build the model into the test program and run it on the emulated 48K.
/// The views all keep the same distance (the instance's position is the
/// first view's).
pub fn run(obj: &Object, views: &[Orbit], kit: &Path) -> Result<EngineRun, String> {
    if views.is_empty() {
        return Err("no views".into());
    }
    let a = assemble(&program(obj, views), kit)?;
    let sym = |n: &str| a.symbol(n).ok_or_else(|| format!("no symbol {n}"));
    let mut mc = zx::Machine::new(zx::Model::Spectrum48k);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    ferrite_games::kit_support::poke_chunks(&mut mc, &a);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (sym("start")?, 0xFF00, false, false, false);
    }
    let (upd, draw, drawn, done) = (sym("upd")?, sym("draw")?, sym("drawn")?, sym("done")?);
    let frame_len = zx::Model::Spectrum48k.frame_tstates() as u64;
    mc.set_breakpoints(&[upd, draw, drawn, done]);
    let mut out = EngineRun { bytes: obj.to_bytes().len(), ..Default::default() };
    let (mut t_upd, mut t_draw) = (0u64, 0u64);
    let mut frames = 0;
    loop {
        let st = mc.run_frame();
        if !st.breakpoint {
            frames += 1;
            if frames > 50 * 60 {
                mc.set_breakpoints(&[]);
                return Err(format!("the test program did not finish (pc {:04X})", mc.cpu().pc));
            }
            continue;
        }
        let now = mc.frame_count() * frame_len + mc.frame_tstate() as u64;
        let pc = mc.cpu().pc;
        if pc == upd {
            t_upd = now;
        } else if pc == draw {
            t_draw = now;
        } else if pc == drawn {
            out.draw_t.push((now - t_draw) as u32);
            out.update_t.push((now - t_upd) as u32);
        } else if pc == done {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    out.screen = (0..6144u16).map(|i| mc.peek(0x4000 + i)).collect();
    let stat = sym("w3_stat")?;
    out.stat = [0, 1, 2, 3].map(|k| mc.peek(stat + k));
    // The reference: the last view drawn from scratch (CLEAR).
    let last = views[views.len() - 1];
    let mut inst = views[0].inst();
    inst.axes = last.inst().axes;
    let mut w = Wire::new(VIEW);
    w.camera(&Inst::at([0, 0, 0]));
    let (buf, _) = wire::render(&mut w, &[(obj, inst)]);
    out.reference = buf;
    Ok(out)
}

/// A 2D picture drawn by the Kit's player (vecpic.asm, `vp_draw`) on the
/// emulated 48K: the screen's bitmap and attributes after it, and the
/// T-states vp_draw took.
pub fn run_player(bytes: &[u8], kit: &Path) -> Result<(Vec<u8>, Vec<u8>, u32), String> {
    let mut s = String::from(
        "; U5.6 vector studio: a picture on vp_draw (generated)
scr_hi  equ $5B0D
GX_TAB  equ $C800
VP_VARS equ $CE00
        org $8000
start:  di
        ld a,$40
        ld (scr_hi),a
        ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        call gx_init
        ld hl,gx_view
        ld (hl),0
        inc hl
        ld (hl),0
        inc hl
        ld (hl),255
        inc hl
        ld (hl),191
        ld hl,picture
draw:   call vp_draw
done:   jr done
picture:
",
    );
    for ch in bytes.chunks(16) {
        s += &format!("        db {}\n", ch.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
    }
    s += "        include \"pixel.asm\"\n        include \"vecpic.asm\"\ncode_end:\n        assert code_end <= GX_TAB\n";
    let a = assemble(&s, kit)?;
    let sym = |n: &str| a.symbol(n).ok_or_else(|| format!("no symbol {n}"));
    let mut mc = zx::Machine::new(zx::Model::Spectrum48k);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    ferrite_games::kit_support::poke_chunks(&mut mc, &a);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (sym("start")?, 0xFF00, false, false, false);
    }
    let (draw, done) = (sym("draw")?, sym("done")?);
    let frame_len = zx::Model::Spectrum48k.frame_tstates() as u64;
    mc.set_breakpoints(&[draw, done]);
    let mut t0 = 0u64;
    let mut frames = 0;
    let t = loop {
        let st = mc.run_frame();
        if !st.breakpoint {
            frames += 1;
            if frames > 50 * 120 {
                mc.set_breakpoints(&[]);
                return Err(format!("vp_draw did not finish (pc {:04X})", mc.cpu().pc));
            }
            continue;
        }
        let now = mc.frame_count() * frame_len + mc.frame_tstate() as u64;
        if mc.cpu().pc == draw {
            t0 = now;
        } else {
            break (now - t0) as u32;
        }
    };
    mc.set_breakpoints(&[]);
    let screen = (0..6144u16).map(|i| mc.peek(0x4000 + i)).collect();
    let attrs = (0..768u16).map(|i| mc.peek(0x5800 + i)).collect();
    Ok((screen, attrs, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_gfx::model::{make_model, parse_model};

    #[test]
    fn a_model_runs_on_the_spectrum_as_the_reference_draws_it() {
        let p = ferrite_games::games_dir().join("vector/models/kestrel.toml");
        let (obj, rep) = make_model(&parse_model(&std::fs::read_to_string(p).unwrap()).unwrap()).unwrap();
        let view = Orbit { yaw: 30, pitch: 16, roll: 0, dist: Orbit::fit(&obj) };
        let r = run(&obj, &views(&view, 8), &kit_dir(None)).unwrap();
        assert_eq!(r.draw_t.len(), 9);
        assert!(r.equal(), "the Spectrum's frame differs from the reference");
        assert!(r.screen.iter().any(|b| *b != 0));
        assert_eq!(r.bytes, obj.to_bytes().len());
        // The measured draw is in the estimate's range (pixels not in it).
        let avg = r.avg_draw();
        assert!(avg > rep.cost_estimate / 3 && avg < rep.cost_estimate * 3, "{avg} T vs the estimate {}", rep.cost_estimate);
        assert!(r.avg_update() > avg, "an update clears the view too");
        // w3_stat: faces seen, edges drawn, vertices.
        assert!(r.stat[0] > 0 && r.stat[1] > 0 && r.stat[2] > 0, "{:?}", r.stat);
    }

    #[test]
    fn the_kit_player_draws_what_the_replay_shows() {
        use super::super::vector_pic::{self as pic, Picture};
        let mut lines: Vec<String> = pic::sample().to_lines();
        // Long and short strokes, a shape, a fill, text across the screen.
        lines.push("line 0 0 255 191 0 191".into());
        lines.push("line 200 20 203 22 210 22 217 15 210 10".into());
        lines.push("poly 180 120 240 120 240 180 180 180".into());
        lines.push("fill 210 150".into());
        lines.push("text 0 0 \"VECTOR 0123\"".into());
        let p = Picture::parse(&lines).unwrap();
        let bytes = pic::encode(&p);
        let (screen, attrs, t) = run_player(&bytes, &kit_dir(None)).unwrap();
        let r = pic::replay(&p).unwrap();
        let want = r.screen_at(u32::MAX);
        let diff = (0..6144).filter(|&i| screen[i] != want[i]).count();
        assert_eq!(diff, 0, "{diff} bytes differ from the replay");
        assert!(attrs.iter().all(|a| *a == p.attr()));
        // The replay's T-states (calibrated per step kind) are within 15 %
        // of the measured time.
        let est = r.total();
        assert!((est as f64 - t as f64).abs() < t as f64 * 0.15, "replay {est} T, measured {t} T");
        eprintln!("vp_draw: {} bytes, {t} T measured, {est} T in the replay", bytes.len());
    }

    #[test]
    #[ignore]
    fn calibrate_the_player() {
        use super::super::vector_pic::{self as pic, Picture};
        for case in [
            vec!["line 0 0 255 191"],
            vec!["line 0 0 255 191 0 191 255 0"],
            vec!["line 10 10 13 12 20 12 27 5 30 9 33 12 40 12 47 5"],
            vec!["poly 10 10 110 10 110 110 10 110", "fill 50 50"],
            vec!["poly 10 10 30 10 30 30 10 30", "fill 20 20"],
            vec!["text 0 0 \"ABCDEFGHIJ\""],
            vec!["ink 7 paper 1 bright 0"],
        ] {
            let p = Picture::parse(&case.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
            let (_, _, t) = run_player(&pic::encode(&p), &kit_dir(None)).unwrap();
            let r = pic::replay(&p).unwrap();
            let px: Vec<usize> = { let mut b = vec![0u8; 6144]; r.steps.iter().map(|s| pic::draw_step(&mut b, s)).collect() };
            eprintln!("{case:?}: measured {t} T, replay {} T, steps {:?} pixels {px:?}", r.total(), r.steps.len());
        }
    }
}
