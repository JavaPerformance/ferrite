//! Beeper sound effects (zx-music's beeper engine): effects described as
//! segments in a JSON file in the project, the presets, a preview (exact
//! duration from zx-music's OUT-by-OUT model, optional WAV) and export of
//! the Z80 engine plus effect data as one .asm file. Works on every model
//! (the speaker is port 0xFE bit 4).

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx::Model;
use zx_music::beeper::{self, BeeperTiming, Segment, SoundEffect};

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub const DEFAULT_FILE: &str = "sound/effects.json";
pub const DEFAULT_ASM: &str = "sound/beeper.asm";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "sound_effect",
            "Beeper sound effects for every Spectrum model (zx-music's engine: `ld hl,sfx_NAME : call beep_play`). \
             IMPORTANT: the engine plays in a busy loop with interrupts off, so the game stops for the whole effect: \
             a 100 ms effect costs 5 frames. Keep in-game effects to 20-60 ms (1-3 frames); longer ones for \
             menus, deaths and level ends. Effects live in a JSON file in the project (default sound/effects.json). \
             Actions: list (presets and the project's effects with duration and size), set (add or replace effect \
             `name` from `segments` or a copy of preset `from_preset`), remove, preview (exact duration, frames \
             blocked, pitch range; wav=true writes a WAV under .ferrite/ for the person to listen to), export (write \
             the engine and every effect as one .asm to include; labels sfx_<name>, beep_play, beep_border). \
             Segments: {\"type\":\"tone\",\"hz\":988,\"ms\":60}, {\"type\":\"sweep\",\"from_hz\":300,\"to_hz\":1200,\"ms\":120,\"duty\":128} \
             (duty 1-255, 128 = square, lower = thinner), {\"type\":\"noise\",\"from\":2,\"to\":120,\"ms\":500} (noise clock \
             period 1-255, higher = lower rumble), {\"type\":\"pause\",\"ms\":20}, or exact engine segments \
             raw_tone {steps, iterations, freq, freq_slide, duty, duty_slide}, raw_noise {steps, iterations, period, \
             period_slide}, raw_pause {steps, iterations}.",
            Effect::Writes,
            object(
                json!({
                    "action": {"type": "string", "enum": ["list", "set", "remove", "preview", "export"]},
                    "name": {"type": "string", "maxLength": 32, "description": "Effect name (letters, digits, _): the label is sfx_<name>."},
                    "segments": {
                        "type": "array", "maxItems": 64,
                        "items": {
                            "type": "object",
                            "properties": {
                                "type": {"type": "string", "enum": ["tone", "sweep", "noise", "pause", "raw_tone", "raw_noise", "raw_pause"]},
                                "hz": {"type": "number", "minimum": 20, "maximum": 20000},
                                "from_hz": {"type": "number", "minimum": 20, "maximum": 20000},
                                "to_hz": {"type": "number", "minimum": 20, "maximum": 20000},
                                "ms": {"type": "number", "minimum": 0.1, "maximum": 5000},
                                "duty": {"type": "integer", "minimum": 0, "maximum": 255},
                                "from": {"type": "integer", "minimum": 1, "maximum": 255},
                                "to": {"type": "integer", "minimum": 1, "maximum": 255},
                                "steps": {"type": "integer", "minimum": 1, "maximum": 256},
                                "iterations": {"type": "integer", "minimum": 1, "maximum": 256},
                                "freq": {"type": "integer", "minimum": 0, "maximum": 65535},
                                "freq_slide": {"type": "integer", "minimum": -32768, "maximum": 32767},
                                "duty_slide": {"type": "integer", "minimum": -128, "maximum": 127},
                                "period": {"type": "integer", "minimum": 1, "maximum": 256},
                                "period_slide": {"type": "integer", "minimum": -128, "maximum": 127}
                            },
                            "required": ["type"],
                            "additionalProperties": false
                        }
                    },
                    "from_preset": {"type": "string", "description": "set: copy this preset (jump, coin, laser, explosion, hit, powerup, step)."},
                    "file": {"type": "string", "description": "The effects file. Default sound/effects.json."},
                    "output": {"type": "string", "description": "export: the .asm to write. Default sound/beeper.asm."},
                    "wav": {"type": "boolean", "description": "preview: also write .ferrite/sfx_<name>.wav. Default false."}
                }),
                &["action"],
            ),
            sound_effect,
        )
        .approval(|ws, a| {
            let file = a.str("file").unwrap_or(DEFAULT_FILE);
            match a.str("action") {
                Some("set" | "remove") => super::files::write_approval(ws, "sound_effect", file),
                Some("export") => super::files::write_approval(ws, "sound_effect", a.str("output").unwrap_or(DEFAULT_ASM)),
                _ => Vec::new(),
            }
        }),
    ]
}

/// The beeper timing of the machine's model.
fn timing(m: Model) -> BeeperTiming {
    match m {
        Model::Spectrum128k | Model::SpectrumPlus2 => BeeperTiming::SPECTRUM_128K,
        Model::SpectrumPlus2A | Model::SpectrumPlus3 => BeeperTiming::SPECTRUM_PLUS3,
        Model::Pentagon128 => BeeperTiming::PENTAGON,
        _ => BeeperTiming::SPECTRUM_48K,
    }
}

fn label_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || n.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(format!("effect name '{name}': use letters, digits and _ (not starting with a digit)"));
    }
    Ok(n.to_string())
}

fn num(o: &serde_json::Map<String, Value>, k: &str) -> Option<f64> {
    o.get(k).and_then(Value::as_f64)
}

/// A JSON segment description -> an engine segment.
pub fn parse_segment(v: &Value, i: usize) -> Result<Segment, String> {
    let o = v.as_object().ok_or_else(|| format!("segments[{i}]: an object"))?;
    let need = |k: &str| num(o, k).ok_or_else(|| format!("segments[{i}] ({}): needs '{k}'", o["type"]));
    let int = |k: &str, d: f64| num(o, k).unwrap_or(d);
    let seg = match o.get("type").and_then(Value::as_str).unwrap_or("") {
        "tone" => Segment::tone(need("hz")?, need("ms")?),
        "sweep" => Segment::sweep(need("from_hz")?, need("to_hz")?, need("ms")?, int("duty", 128.0) as u8),
        "noise" => Segment::noise(int("from", 1.0) as u8, int("to", int("from", 1.0)) as u8, need("ms")?),
        "pause" => Segment::pause(need("ms")?),
        "raw_tone" => Segment::Tone {
            steps: need("steps")? as u16,
            iterations: need("iterations")? as u16,
            freq: need("freq")? as u16,
            freq_slide: int("freq_slide", 0.0) as i16,
            duty: int("duty", 128.0) as u8,
            duty_slide: int("duty_slide", 0.0) as i8,
        },
        "raw_noise" => Segment::Noise {
            steps: need("steps")? as u16,
            iterations: need("iterations")? as u16,
            period: need("period")? as u16,
            period_slide: int("period_slide", 0.0) as i8,
        },
        "raw_pause" => Segment::Pause { steps: need("steps")? as u16, iterations: need("iterations")? as u16 },
        t => return Err(format!("segments[{i}]: unknown type '{t}'")),
    };
    Ok(seg)
}

/// An engine segment in its exact JSON form.
pub fn segment_json(s: &Segment) -> Value {
    match *s {
        Segment::Tone { steps, iterations, freq, freq_slide, duty, duty_slide } => json!({
            "type": "raw_tone", "steps": steps, "iterations": iterations, "freq": freq,
            "freq_slide": freq_slide, "duty": duty, "duty_slide": duty_slide
        }),
        Segment::Noise { steps, iterations, period, period_slide } => {
            json!({"type": "raw_noise", "steps": steps, "iterations": iterations, "period": period, "period_slide": period_slide})
        }
        Segment::Pause { steps, iterations } => json!({"type": "raw_pause", "steps": steps, "iterations": iterations}),
    }
}

/// The project's effects file: `{"effects": [{"name", "segments": [...]}]}`
/// (segments as given, high-level or raw).
fn load(ws: &Workspace, file: &str) -> Result<Vec<Value>, String> {
    if !ws.exists(file) {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(&ws.read_text(file)?).map_err(|e| format!("{file}: {e}"))?;
    Ok(v.get("effects").and_then(Value::as_array).cloned().unwrap_or_default())
}

fn store(ws: &Workspace, file: &str, effects: &[Value]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!({
        "about": "Beeper sound effects (zx-music). Edit with the sound_effect tool; export writes the .asm.",
        "effects": effects
    }))
    .map_err(|e| e.to_string())?;
    ws.write(file, format!("{text}\n").as_bytes())?;
    Ok(())
}

fn effect_of(v: &Value) -> Result<SoundEffect, String> {
    let name = v.get("name").and_then(Value::as_str).unwrap_or("");
    let segs = v.get("segments").and_then(Value::as_array).cloned().unwrap_or_default();
    let segments = segs.iter().enumerate().map(|(i, s)| parse_segment(s, i)).collect::<Result<Vec<_>, _>>().map_err(|e| format!("{name}: {e}"))?;
    Ok(SoundEffect::new(name, segments))
}

/// Duration (T-states from the first to the last OUT), OUT count.
fn measure(e: &SoundEffect, t: &BeeperTiming) -> Result<(u64, usize, usize), String> {
    let bytes = e.to_bytes().map_err(|m| format!("{}: {m}", e.name))?;
    let outs = beeper::render_outs(&bytes, t, 0, 0);
    let dur = outs.last().map(|o| o.t).unwrap_or(0);
    Ok((dur, outs.len(), bytes.len()))
}

fn segment_text(s: &Segment, t: &BeeperTiming) -> String {
    let hz = |freq: f64, it: u16| freq * t.cpu_hz / (65536.0 * 64.0) * it as f64 / (it as f64 + 1.0);
    match *s {
        Segment::Tone { steps, iterations, freq, freq_slide, duty, .. } => {
            let end = freq as f64 + freq_slide as f64 * (steps as f64 - 1.0);
            if freq_slide == 0 {
                format!("tone {:.0} Hz duty {duty}", hz(freq as f64, iterations))
            } else {
                format!("sweep {:.0}->{:.0} Hz duty {duty}", hz(freq as f64, iterations), hz(end.max(0.0), iterations))
            }
        }
        Segment::Noise { period, period_slide, steps, .. } => {
            let end = period as i32 + period_slide as i32 * (steps as i32 - 1);
            format!("noise period {period}->{end}")
        }
        Segment::Pause { .. } => "pause".into(),
    }
}

fn summary(e: &SoundEffect, t: &BeeperTiming) -> Result<String, String> {
    let (dur, outs, bytes) = measure(e, t)?;
    let ms = dur as f64 / t.cpu_hz * 1000.0;
    let parts: Vec<String> = e.segments.iter().map(|s| segment_text(s, t)).collect();
    Ok(format!(
        "{}: {ms:.0} ms = {:.1} frames blocked, {bytes} bytes, {outs} OUTs; {}",
        e.name,
        dur as f64 / t.frame_len as f64,
        parts.join(", ")
    ))
}

fn sound_effect(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.str("file").unwrap_or(DEFAULT_FILE).to_string();
    let t = timing(ws.machine.model());
    let presets = SoundEffect::presets();
    match a.req_str("action")? {
        "list" => {
            let mut s = format!("timing: {} (durations differ ~1 % on other models)\npresets (copy with set + from_preset):\n", ws.machine.model().name());
            for p in &presets {
                let _ = writeln!(s, "  {}", summary(p, &t)?);
            }
            let mine = load(ws, &file)?;
            let _ = writeln!(s, "{file}: {}", if mine.is_empty() { "no effects yet".to_string() } else { format!("{} effects", mine.len()) });
            for v in &mine {
                match effect_of(v).and_then(|e| summary(&e, &t)) {
                    Ok(x) => {
                        let _ = writeln!(s, "  {x}");
                    }
                    Err(e) => {
                        let _ = writeln!(s, "  ERROR {e}");
                    }
                }
            }
            Ok(ToolOutput::text(s))
        }
        "set" => {
            let name = label_name(a.req_str("name")?)?;
            let segments: Vec<Value> = match a.str("from_preset") {
                Some(p) => {
                    let pre = presets.iter().find(|e| e.name == p).ok_or_else(|| {
                        format!("no preset '{p}' (presets: {})", presets.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", "))
                    })?;
                    pre.segments.iter().map(segment_json).collect()
                }
                None => a.array("segments").to_vec(),
            };
            if segments.is_empty() {
                return Err("give segments or from_preset".into());
            }
            let effect = effect_of(&json!({"name": name, "segments": segments}))?;
            let text = summary(&effect, &t)?;
            let mut all = load(ws, &file)?;
            let entry = json!({"name": name, "segments": segments});
            let replaced = match all.iter_mut().find(|v| v["name"] == name) {
                Some(slot) => {
                    *slot = entry;
                    true
                }
                None => {
                    all.push(entry);
                    false
                }
            };
            store(ws, &file, &all)?;
            Ok(ToolOutput::text(format!(
                "{} {name} in {file} ({} effects). {text}\nRun export to update the .asm.",
                if replaced { "replaced" } else { "added" },
                all.len()
            )))
        }
        "remove" => {
            let name = a.req_str("name")?;
            let mut all = load(ws, &file)?;
            let before = all.len();
            all.retain(|v| v["name"] != name);
            if all.len() == before {
                return Err(format!("no effect '{name}' in {file}"));
            }
            store(ws, &file, &all)?;
            Ok(ToolOutput::text(format!("removed {name}; {} effects left", all.len())))
        }
        "preview" => {
            let name = a.req_str("name")?;
            let effect = match load(ws, &file)?.iter().find(|v| v["name"] == name) {
                Some(v) => effect_of(v)?,
                None => presets.iter().find(|e| e.name == name).cloned().ok_or_else(|| format!("no effect or preset '{name}'"))?,
            };
            let mut s = summary(&effect, &t)?;
            if a.bool_or("wav", false) {
                let audio = beeper::render_audio(&effect, &t, 44_100)?;
                let rel = format!(".ferrite/sfx_{}.wav", label_name(&effect.name)?);
                ws.write_internal(&rel, &zx_music::render::wav(&audio, 1, 44_100))?;
                let _ = write!(s, "\nwrote {rel} ({:.2} s of audio) for the person to listen to: {}", audio.len() as f64 / 44_100.0, ws.reserved_dir().join(format!("sfx_{}.wav", effect.name)).display());
            }
            Ok(ToolOutput::text(s))
        }
        "export" => {
            let output = a.str("output").unwrap_or(DEFAULT_ASM);
            let mine = load(ws, &file)?;
            if mine.is_empty() {
                return Err(format!("{file} has no effects (add some with set, e.g. from_preset)"));
            }
            let effects = mine.iter().map(effect_of).collect::<Result<Vec<_>, _>>()?;
            let src = zx_music::export::beeper_asm(&effects, None)?;
            let size = z80_asm::assemble(&format!("        org $8000\n{src}"))
                .map(|a| a.chunks.iter().map(|c| c.1.len()).sum::<usize>())
                .map_err(|e| format!("internal: the exported source does not assemble: {}", e[0]))?;
            ws.write(output, src.as_bytes())?;
            let mut s = format!(
                "wrote {output} ({size} bytes: engine + {} effects). Use: include \"{output}\" (code at $8000 or above, \
                 uncontended), then `ld hl,sfx_NAME : call beep_play` (uses AF BC DE HL; interrupts are off while it \
                 plays, the border colour comes from beep_border).\n",
                effects.len()
            );
            for e in &effects {
                let _ = writeln!(s, "  sfx_{}", summary(e, &t)?);
            }
            Ok(ToolOutput::text(s))
        }
        other => Err(format!("unknown action '{other}'")),
    }
}
