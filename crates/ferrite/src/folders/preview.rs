//! A private Spectrum for the folder gallery. It never attaches host audio,
//! writes media back, or changes the machine the user is playing.
use std::time::{Duration, Instant};

use zx::{Key, LoadKind, Machine, Model};
use zx_sweep::ocr::{self, Sign};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Loading = 1,
    Program = 2,
    Snapshot = 3,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Loading => "Captured while loading your file",
            Self::Program => "Captured from your running program",
            Self::Snapshot => "Screen from your snapshot",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Preview {
    pub source: Source,
    pub screen: Vec<u8>,
}

impl Preview {
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let (&tag, screen) = bytes.split_first()?;
        let source = match tag {
            1 => Source::Loading,
            2 => Source::Program,
            3 => Source::Snapshot,
            _ => return None,
        };
        (screen.len() == 6912).then(|| Self { source, screen: screen.to_vec() })
    }
}

// A 48 BASIC tape with an autostart line above 9999 returns to the editor.
// Only that case needs RUN. Leave autostart games and their controls alone.
fn needs_run(machine: &Machine) -> bool {
    machine
        .tape_image()
        .and_then(|tape| {
            (0..tape.blocks().len()).find_map(|i| tape.block_data(i).filter(|b| b.len() == 19 && b[0] == 0))
        })
        .is_some_and(|b| b[1] == 0 && u16::from_le_bytes([b[14], b[15]]) > 9999)
}

fn score(screen: &[u8]) -> usize {
    // Count visible cells. A ROM SAVE/LOAD header, copyright screen, or empty
    // editor prompt can otherwise be the first picture on almost every tape.
    let visible = (0..768)
        .filter(|&cell| {
            let attr = screen[6144 + cell];
            let offset = (cell / 256) * 2048 + cell % 256;
            attr & 7 != (attr >> 3) & 7 && (0..8).any(|y| screen[offset + y * 256] != 0)
        })
        .count();
    if visible == 0 {
        return 0;
    }
    let lines = ocr::screen_text(screen);
    if ocr::signs(&lines).iter().any(|s| matches!(s, Sign::Copyright(_) | Sign::LoadError(_))) {
        return 0;
    }
    let content = lines.iter().map(|s| s.trim()).any(|s| {
        s.chars().count() >= 2
            && !s.starts_with("Program:")
            && !s.starts_with("Bytes:")
            && !s.starts_with("LOAD ")
            && !s.starts_with("RUN ")
            && s != "RUN"
            && !matches!(s.trim_end_matches('.').to_ascii_uppercase().as_str(), "PLEASE WAIT" | "LOADING")
            && ocr::report(s).is_none()
    });
    if content { visible } else { 0 }
}

pub(super) fn capture(name: &str, data: &[u8], cancelled: impl Fn() -> bool) -> Option<Preview> {
    if cancelled() {
        return None;
    }
    let model =
        zx::assess(name, data, &zx::Known::default(), zx::Budget::STATIC).map(|a| a.best).unwrap_or(Model::Spectrum48k);
    let mut machine = Machine::new(model);
    let info = machine.load_file(name, data).ok()?;
    machine.set_frame_skip(true); // ULA drawing is skipped; the program still writes its actual screen RAM.
    if info.kind == LoadKind::Snapshot {
        let screen = machine.save_screen();
        machine.run_frame();
        return Some(Preview { source: Source::Snapshot, screen });
    }
    let tape = info.kind == LoadKind::Tape;
    let stored = tape.then(|| super::screen_of(name, data)).flatten();
    let manual = tape && needs_run(&machine);
    let keyword = machine.model().is_48k_class() || info.tape_start.is_some_and(|s| s.mode.uses_48_basic());
    let run_keys: &[Key] = if keyword { &[Key::R, Key::Enter] } else { &[Key::R, Key::U, Key::N, Key::Enter] };
    let mut run_at = None;
    let mut best: Option<Preview> = None;
    let mut best_score = 0;
    let mut first_picture = None;
    let mut last_improvement = 0;
    let mut last_screen = Vec::new();
    let mut audio = Vec::new();
    let started = Instant::now();
    for frame in 0..12_000 {
        if frame % 8 == 0 {
            if cancelled() {
                return None;
            }
            if started.elapsed() >= Duration::from_secs(3) {
                break;
            }
        }
        let state = machine.tape_summary();
        if let Some(start) = run_at {
            if frame >= start {
                let elapsed = frame - start;
                if let Some(&key) = run_keys.get(elapsed / 12) {
                    match elapsed % 12 {
                        0 => machine.key(key, true),
                        5 => machine.key(key, false),
                        _ => {}
                    }
                }
            }
        }
        machine.run_frame();
        audio.clear();
        machine.take_audio(&mut audio);
        if frame < 90 || state.is_some_and(|s| s.current == 0 && !s.playing) {
            continue;
        }
        if stored.is_none() && frame % 8 != 0 {
            continue;
        }
        let screen = machine.save_screen();
        if manual && run_at.is_none() && frame % 8 == 0 && state.is_some_and(|s| !s.playing) {
            // The ROM trap can leave the deck stopped on its final block.
            // The ROM's "0 OK" confirms that LOAD actually returned to BASIC.
            if ocr::screen_text(&screen).iter().any(|s| ocr::report(s.trim()).is_some_and(|(code, _)| code == '0')) {
                run_at = Some(frame + 12);
            }
        }
        if stored.as_ref() == Some(&screen) {
            return Some(Preview { source: Source::Loading, screen });
        }
        if frame % 8 != 0 {
            continue;
        }
        // Some BASIC programs reveal their title one row at a time. Let
        // it finish painting while retaining a bound for animated screens.
        // A known screen block takes priority until it reaches display RAM.
        if stored.is_none() && first_picture.is_some_and(|first| frame - last_improvement >= 160 || frame - first >= 1200) {
            break;
        }
        if screen == last_screen {
            continue;
        }
        if manual && run_at.is_none_or(|start| frame < start + run_keys.len() * 12) {
            continue;
        }
        last_screen.clone_from(&screen);
        let rank = score(&screen);
        if rank > best_score {
            best_score = rank;
            let loading = state.is_some_and(|s| s.playing || s.current + 1 < s.blocks);
            let source = if loading { Source::Loading } else { Source::Program };
            best = Some(Preview { source, screen });
            last_improvement = frame;
            first_picture.get_or_insert(frame);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    // One BASIC line: 10 PRINT "LOCAL PREVIEW". No screen block on this tape.
    fn basic_tape(autostart: u16) -> Vec<u8> {
        basic_program(autostart, b"\xf5\"LOCAL PREVIEW\"\x0d")
    }

    fn basic_program(autostart: u16, text: &[u8]) -> Vec<u8> {
        let mut line = vec![0, 10];
        line.extend((text.len() as u16).to_le_bytes());
        line.extend(text);
        let length = (line.len() as u16).to_le_bytes();
        let mut header = b"\x00\x00PREVIEW   ".to_vec();
        header.extend(length);
        header.extend(autostart.to_le_bytes());
        header.extend(length);
        let mut program = vec![255];
        program.extend(line);
        let mut tape = Vec::new();
        for block in [header, program] {
            tape.extend(((block.len() + 1) as u16).to_le_bytes());
            tape.extend(&block);
            tape.push(block.iter().fold(0, |a, b| a ^ b));
        }
        tape
    }

    #[test]
    fn captures_the_programs_own_display_with_or_without_autostart() {
        for line in [10, 32768] {
            let tape = basic_tape(line);
            let p = capture("Preview (48K).tap", &tape, || false).expect("BASIC should reach PRINT");
            assert_eq!(p.source, Source::Program);
            assert!(ocr::screen_text(&p.screen).iter().any(|s| s.contains("LOCAL PREVIEW")));
            assert!(super::super::screen_of("Preview.tap", &tape).is_none());
        }
    }

    #[test]
    fn captures_a_loading_block_when_it_reaches_the_display() {
        let tape = super::super::tests::tap_with_screen(0x55);
        let p = capture("Loading.tap", &tape, || false).expect("loading screen");
        assert_eq!(p.source, Source::Loading);
        assert_eq!(p.screen, vec![0x55; 6912]);
    }

    #[test]
    fn allows_a_slow_title_to_finish_drawing() {
        // PRINT, PAUSE 100, PRINT, PAUSE 100, PRINT in tokenised Spectrum BASIC.
        let pause = b":\xf2100\x0e\x00\x00\x64\x00\x00:";
        let line = [b"\xf5\"LUNAR\"".as_slice(), pause, b"\xf5\"BUGGY\"", pause, b"\xf5\"READY TO PLAY\"\x0d"].concat();
        let tape = basic_program(10, &line);
        let p = capture("Intro.tap", &tape, || false).unwrap();
        assert!(ocr::screen_text(&p.screen).iter().any(|s| s.contains("READY TO PLAY")));
    }

    #[test]
    fn a_cancelled_capture_does_not_start_the_machine() {
        assert!(capture("Preview.tap", &basic_tape(10), || true).is_none());
    }
}
