//! Music tool (zx-music): AY songs in zx-music's text format (Pro Tracker
//! 3 compatible), checked, previewed with the reference player and
//! exported as a .pt3 module plus the Z80 player source. Beeper effects
//! are the separate `sound_effect` tool (sfx.rs).

use std::fmt::Write as _;

use serde_json::json;
use zx_music::{Cell, Note, Ornament, Pattern, Pt3Player, Sample, SampleTick, Song};

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn status() -> &'static str {
    "AY songs (zx-music text format -> .pt3 + Z80 player) via the music tool (AY: 128K or an AY interface)"
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "music",
            "AY music (128K, or a 48K with an AY interface) with zx-music. Songs are text files in zx-music's \
             Pro Tracker 3 compatible format: [song] settings (title, speed = frames per row, order = pattern list, \
             loop), [sample N] instruments (one tick line per frame), [ornament N] arpeggios, and [pattern N] rows \
             `ENV.|NO|note SEOV effect|...` for channels A B C (note like C-4, --- none, R-- off; SEOV = sample, \
             envelope, ornament, volume, '.' = unchanged). Actions: example (write a working example song to start \
             from), check (parse and validate, duration), preview (run the reference player: which notes and \
             volumes each channel plays over time), export (write the .pt3 module, its DB data and the Z80 player \
             source: call pt3_init with HL = module once, then pt3_play once per frame, e.g. from the kit's \
             isr_hook).",
            Effect::Writes,
            object(
                json!({
                    "action": {"type": "string", "enum": ["example", "check", "preview", "export"]},
                    "path": {"type": "string", "description": "The song text file (project-relative). Default music/song.txt."},
                    "frames": {"type": "integer", "minimum": 1, "maximum": 15000, "description": "preview: frames to play. Default 200."},
                    "label": {"type": "string", "description": "export: label of the module data. Default from the file name."}
                }),
                &["action"],
            ),
            music,
        )
        .approval(|ws, a| {
            let path = a.str("path").unwrap_or("music/song.txt");
            match a.str("action") {
                Some("example") => super::files::write_approval(ws, "music", path),
                Some("export") => {
                    let base = path.strip_suffix(".txt").unwrap_or(path);
                    let mut v = super::files::write_approval(ws, "music", &format!("{base}.pt3"));
                    v.extend(super::files::write_approval(ws, "music", &format!("{base}_data.asm")));
                    v.extend(super::files::write_approval(ws, "music", "music/pt3player.asm"));
                    v
                }
                _ => Vec::new(),
            }
        }),
    ]
}

/// A short, valid example song: an arpeggiated melody on A, bass on B.
pub fn example_song(title: &str) -> Song {
    let mut s = Song { title: title.into(), author: "Ferrite".into(), speed: 6, ..Song::default() };
    // Sample 1: a short decaying pluck. Sample 2: a steady bass.
    let pluck: Vec<SampleTick> = [15u8, 14, 13, 12, 11, 10, 9, 9, 8, 8].iter().map(|&v| SampleTick::tone(v)).collect();
    s.samples[1] = Some(Sample { loop_start: (pluck.len() - 1) as u8, ticks: pluck });
    s.samples[2] = Some(Sample::constant(SampleTick::tone(12)));
    s.ornaments[1] = Some(Ornament::arpeggio(&[0, 4, 7]));
    let mut p = Pattern::new(16);
    let melody = [(0, "C-", 4), (2, "E-", 4), (4, "G-", 4), (6, "C-", 5), (8, "A-", 4), (10, "F-", 4), (12, "G-", 4), (14, "B-", 4)];
    for (row, name, oct) in melody {
        if let Some(n) = zx_music::note_number(name, oct) {
            p.rows[row].cells[0] = Cell::note(n, 1);
        }
    }
    p.rows[0].cells[0].ornament = Some(1);
    for (row, name) in [(0, "C-"), (4, "C-"), (8, "F-"), (12, "G-")] {
        if let Some(n) = zx_music::note_number(name, 2) {
            p.rows[row].cells[1] = Cell::note(n, 2);
        }
    }
    p.rows[15].cells[1].note = Note::Off;
    s.patterns = vec![p];
    s.order = vec![0, 0];
    s.loop_position = 0;
    s
}

fn load_song(ws: &Workspace, path: &str) -> Result<Song, String> {
    let text = ws.read_text(path)?;
    let song = zx_music::text::from_text(&text).map_err(|e| format!("{path}: {e}"))?;
    let problems = song.validate();
    if !problems.is_empty() {
        let list: Vec<String> = problems.iter().take(10).map(|p| p.to_string()).collect();
        return Err(format!("{path}: {} problem(s):\n  {}", problems.len(), list.join("\n  ")));
    }
    Ok(song)
}

fn summary(song: &Song) -> String {
    let frames = song.duration_frames();
    let samples = song.samples.iter().filter(|s| s.is_some()).count();
    let ornaments = song.ornaments.iter().filter(|o| o.is_some()).count();
    format!(
        "'{}': speed {}, order {:?} (loop to position {}), {} patterns, {samples} samples, {ornaments} ornaments; one pass = {frames} frames ({:.1} s)",
        song.title,
        song.speed,
        song.order,
        song.loop_position,
        song.patterns.len(),
        frames as f64 / 50.0
    )
}

fn compile(song: &Song) -> Result<Vec<u8>, String> {
    zx_music::to_pt3(song).map_err(|e| format!("cannot write the module: {e}"))
}

/// The nearest note name for an AY tone period.
fn note_for(period: u16, periods: &[u16; 96]) -> String {
    let (i, _) = periods.iter().enumerate().min_by_key(|(_, p)| (**p as i32 - period as i32).abs()).unwrap_or((0, &0));
    zx_music::note_name(i as u8)
}

fn music(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.str("path").unwrap_or("music/song.txt");
    match a.req_str("action")? {
        "example" => {
            let song = example_song("Example");
            let text = zx_music::text::to_text(&song);
            // The format is zx-music's; make sure it reads back.
            zx_music::text::from_text(&text).map_err(|e| format!("zx-music cannot read its own example ({e}); music is unavailable"))?;
            ws.write(path, text.as_bytes())?;
            Ok(ToolOutput::text(format!("wrote {path}: {}\n{text}", summary(&song))))
        }
        "check" => {
            let song = load_song(ws, path)?;
            let pt3 = compile(&song)?;
            Ok(ToolOutput::text(format!("{path} is valid: {}; module {} bytes", summary(&song), pt3.len())))
        }
        "preview" => {
            let song = load_song(ws, path)?;
            let pt3 = compile(&song)?;
            let frames = a.u64_or("frames", 200).clamp(1, 15000) as usize;
            let mut player = Pt3Player::new(&pt3);
            let regs = player.frames(frames);
            let periods = zx_music::tables::ToneTableVariant::select(song.tone_table, song.version).periods();
            let mut s = format!("{}\nreference player, {frames} frames (rows of 10 frames: note/volume per channel A B C):\n", summary(&song));
            for (i, chunk) in regs.chunks(10).enumerate().take(60) {
                let f = &chunk[0].regs;
                let mut cols = Vec::new();
                for ch in 0..3 {
                    let period = f[ch * 2] as u16 | ((f[ch * 2 + 1] as u16 & 0x0F) << 8);
                    let vol = f[8 + ch] & 0x1F;
                    let tone_on = f[7] & (1 << ch) == 0;
                    let noise_on = f[7] & (8 << ch) == 0;
                    cols.push(if vol == 0 || (!tone_on && !noise_on) {
                        "  ---   ".to_string()
                    } else {
                        format!(
                            "{}{} v{:<2}",
                            if tone_on { note_for(period, periods) } else { "   ".into() },
                            if noise_on { "n" } else { " " },
                            if vol & 0x10 != 0 { "E".into() } else { vol.to_string() }
                        )
                    });
                }
                let _ = writeln!(s, "{:5}  {}", i * 10, cols.join(" | "));
            }
            if regs.len() > 600 {
                let _ = writeln!(s, "[... {} more frames]", regs.len() - 600);
            }
            let _ = writeln!(s, "song end reached {} time(s)", player.loops());
            Ok(ToolOutput::text(s))
        }
        "export" => {
            let song = load_song(ws, path)?;
            let pt3 = compile(&song)?;
            let base = path.strip_suffix(".txt").unwrap_or(path).to_string();
            let file_label = base.rsplit('/').next().unwrap_or(&base).to_string();
            let label = zx_gfx::export::label(a.str("label").unwrap_or(&file_label));
            ws.write(&format!("{base}.pt3"), &pt3)?;
            let data = zx_gfx::export::bytes_asm(&label, &pt3, zx_gfx::export::Radix::Hex, 16, Some(&format!("PT3 module from {path} ({} bytes)", pt3.len())));
            ws.write(&format!("{base}_data.asm"), data.as_bytes())?;
            let config = zx_music::z80player::PlayerConfig::for_modules(&[&pt3]);
            let player = zx_music::z80player::player_source(&config);
            let check = z80_asm::assemble(&format!("        org $8000\n{player}\n"));
            ws.write("music/pt3player.asm", player.as_bytes())?;
            let size = check.as_ref().map(|a| a.chunks.iter().map(|c| c.1.len()).sum::<usize>()).unwrap_or(0);
            Ok(ToolOutput::text(format!(
                "exported {}: {base}.pt3 ({} bytes), {base}_data.asm (label {label}), music/pt3player.asm ({}).\n\
                 Use: include \"music/pt3player.asm\" and include \"{base}_data.asm\"; ld hl,{label} : call pt3_init once; \
                 call pt3_play every frame (interrupt hook); call pt3_mute to stop. AY only (128K or AY interface).",
                summary(&song),
                pt3.len(),
                match check {
                    Ok(_) => format!("{size} bytes assembled with its tables"),
                    Err(e) => format!("WARNING: does not assemble on its own: {}", e[0]),
                }
            )))
        }
        other => Err(format!("unknown action '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn example_round_trips() {
        let song = super::example_song("T");
        assert!(song.validate().is_empty(), "{:?}", song.validate());
        let text = zx_music::text::to_text(&song);
        let back = zx_music::text::from_text(&text).unwrap();
        assert_eq!(back, song);
        assert!(zx_music::to_pt3(&song).is_ok());
    }
}
