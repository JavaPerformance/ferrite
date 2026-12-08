//! Tapes as audio: the inserted tape or a game project's tape rendered as
//! a WAV file (`zx_tape::Tape::to_wav`) to play into a real Spectrum's EAR
//! socket. File > Export > Tape as audio (WAV) and `--to-wav`.

use std::path::Path;
use std::process::ExitCode;

use zx_tape::WavOptions;

use crate::project::Project;

/// The sample rates and sizes the menu offers.
pub const RATES: [u32; 2] = [44_100, 48_000];
pub const BITS: [u16; 2] = [8, 16];

/// A tape file as audio.
pub fn tape_file_wav(name: &str, data: &[u8], o: &WavOptions) -> Result<Vec<u8>, String> {
    let tape = zx_tape::Tape::from_bytes(data, name).map_err(|e| format!("{name}: {e}"))?;
    tape.to_wav(o).map_err(|e| format!("{name}: {e}"))
}

/// A game project's tape as audio: the project built with `formats =
/// ["wav"]` (its `.tzx`, standard speed or turbo as the manifest says, as
/// audio). Returns the file name (`<output>.wav`) and the bytes.
pub fn project_wav(project: &Project, o: &WavOptions) -> Result<(String, Vec<u8>), String> {
    let mut manifest = project.manifest.clone();
    manifest.formats = vec![zx_pack::Format::Wav];
    manifest.wav = *o;
    let p = Project { dir: project.dir.clone(), manifest };
    let built = p.build().map_err(|e| e.to_string())?;
    let f = built.project.output.files.into_iter().find(|f| f.name.ends_with(".wav")).ok_or("the build wrote no .wav")?;
    Ok((f.name, f.data))
}

/// `ferrite FILE --to-wav OUT`: a tape file or a game project (its folder
/// or manifest) as audio.
pub fn run_cli(file: Option<&Path>, out: &Path, rate: u32, bits: u16) -> ExitCode {
    let Some(file) = file else {
        eprintln!("--to-wav: name the tape or game project to convert");
        return ExitCode::from(2);
    };
    let o = WavOptions { rate, bits, ..Default::default() };
    let result = match crate::cli::project_path(file) {
        Some(manifest) => Project::open(&manifest).and_then(|p| project_wav(&p, &o)).map(|(_, data)| data),
        None => std::fs::read(file)
            .map_err(|e| format!("{}: {e}", file.display()))
            .and_then(|data| tape_file_wav(&file.file_name().unwrap_or_default().to_string_lossy(), &data, &o)),
    };
    match result.and_then(|data| std::fs::write(out, &data).map(|()| data.len()).map_err(|e| format!("{}: {e}", out.display()))) {
        Ok(n) => {
            let secs = (n.saturating_sub(44)) as f64 / (rate as f64 * (bits / 8) as f64);
            println!("{}: {:.1} s of audio, {rate} Hz {bits}-bit mono", out.display(), secs);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project's tape and a tape file as audio, read back by zx-tape.
    #[test]
    fn project_and_file_as_wav() {
        let dir = std::env::temp_dir().join(format!("ferrite-wav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ferrite-game.toml"), "name = \"beep\"\nsource = \"main.asm\"\nformats = [\"tap\"]\n").unwrap();
        std::fs::write(dir.join("main.asm"), " org $8000\nstart: ret\n").unwrap();
        let p = Project::open(&dir).unwrap();
        let o = WavOptions { rate: 48_000, bits: 8, ..Default::default() };
        let (name, wav) = project_wav(&p, &o).unwrap();
        assert_eq!(name, "beep.wav");
        let t = zx_tape::Tape::from_bytes(&wav, &name).unwrap();
        assert_eq!(t.format, zx_tape::TapeFormat::Wav);
        assert!(t.blocks()[0].description.starts_with("48000 Hz 8-bit mono"), "{}", t.blocks()[0].description);
        // The same tape from the file.
        let tap = p.build().unwrap().project.output.file("beep.tap").unwrap().to_vec();
        let from_file = tape_file_wav("beep.tap", &tap, &o).unwrap();
        assert_eq!(from_file, wav, "the .tap and the project's .tzx play the same");
        assert!(tape_file_wav("x.bin", b"junk", &o).is_err());
        let out = dir.join("out.wav");
        assert_eq!(run_cli(Some(&dir), &out, 44_100, 16), ExitCode::SUCCESS);
        assert_eq!(&std::fs::read(&out).unwrap()[..4], b"RIFF");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
