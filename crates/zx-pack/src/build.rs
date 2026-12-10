//! `build`: manifest -> assembled game -> tape files, symbols and a report.

use std::fmt;
use std::io;

use crate::BuildError;
use crate::manifest::{Format, Manifest, parse_int};
use crate::tape::{LoaderOptions, Packing, TapeBuilder, TapeInfo};
use crate::turbo::Turbo;

/// One output file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputFile {
    /// File name (`<output>.tap`, `<output>.tzx`, `<output>.wav`).
    pub name: String,
    pub data: Vec<u8>,
}

/// The result of [`build`].
#[derive(Clone, Debug)]
pub struct BuildOutput {
    pub files: Vec<OutputFile>,
    /// The assembler's symbol table (sorted by name).
    pub symbols: Vec<(String, u16)>,
    pub entry: Option<u16>,
    pub report: Report,
}

impl BuildOutput {
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.iter().find(|f| f.name == name).map(|f| &f.data[..])
    }
}

/// One code block in the report.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockReport {
    pub name: String,
    pub addr: u16,
    pub len: usize,
    /// Bytes on the tape (compressed size when packed).
    pub stored: usize,
    pub packing: Packing,
    pub load_addr: u16,
    pub delta: usize,
    /// Z80 decompression time (T-states, uncontended).
    pub decompress_tstates: u64,
    pub note: Option<String>,
    /// The 128K RAM bank of a bank block (`bank = N`; loaded by the boot
    /// code, after the main blocks on the tape). `None`: main memory.
    pub bank: Option<u8>,
}

/// Sizes and times of a build.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub blocks: Vec<BlockReport>,
    pub entry: Option<u16>,
    pub clear: Option<u16>,
    /// The ROM-speed boot block (decompressors), if any: address, size.
    pub boot: Option<(u16, usize)>,
    /// The turbo tape's boot block (turbo loader + decompressors).
    pub turbo_boot: Option<(u16, usize)>,
    pub turbo: Option<Turbo>,
    /// Tape playing times in seconds.
    pub tap_seconds: Option<f64>,
    pub tzx_seconds: Option<f64>,
    /// The BASIC loader, listed.
    pub basic: String,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{:<12} {:>5} {:>6} {:>6} {:>6} {:<9} {:>5} {:>6}  decompress", "block", "addr", "bytes", "tape", "%", "packing", "load", "delta")?;
        for b in &self.blocks {
            let pk = match b.packing {
                Packing::Stored => "stored",
                Packing::Zx0 => "zx0",
                Packing::Zx0Backwards => "zx0 back",
            };
            write!(
                f,
                "{:<12} {:04X} {:>6} {:>6} {:>5.1}% {:<9} {:04X} {:>6}",
                b.name,
                b.addr,
                b.len,
                b.stored,
                100.0 * b.stored as f64 / b.len.max(1) as f64,
                pk,
                b.load_addr,
                b.delta
            )?;
            if b.decompress_tstates > 0 {
                write!(
                    f,
                    "  {} T ({:.1} T/byte, {:.2} frames)",
                    b.decompress_tstates,
                    b.decompress_tstates as f64 / b.len as f64,
                    b.decompress_tstates as f64 / 69_888.0
                )?;
            }
            if let Some(n) = &b.note {
                write!(f, "  {n}")?;
            }
            writeln!(f)?;
        }
        let total: usize = self.blocks.iter().map(|b| b.len).sum();
        let stored: usize = self.blocks.iter().map(|b| b.stored).sum();
        writeln!(f, "total        {total:>11} {stored:>6} {:>5.1}%", 100.0 * stored as f64 / total.max(1) as f64)?;
        if let Some(e) = self.entry {
            writeln!(f, "entry {e:04X} ({e})")?;
        }
        if let Some(c) = self.clear {
            writeln!(f, "CLEAR {c}")?;
        }
        let bk = if self.blocks.iter().any(|b| b.bank.is_some()) { "bank loader + " } else { "" };
        if let Some((a, n)) = self.boot {
            writeln!(f, "boot code ({bk}decompressor): {n} bytes at {a:04X}")?;
        }
        if let Some((a, n)) = self.turbo_boot {
            writeln!(f, "boot code (turbo loader + {bk}decompressor): {n} bytes at {a:04X}")?;
        }
        if let Some(s) = self.tap_seconds {
            writeln!(f, ".tap playing time: {}", mmss(s))?;
        }
        if let Some(s) = self.tzx_seconds {
            match &self.turbo {
                Some(t) => writeln!(f, ".tzx playing time: {} (turbo {:.1}x, {:.0} bytes/s)", mmss(s), t.factor(), t.bytes_per_second())?,
                None => writeln!(f, ".tzx playing time: {}", mmss(s))?,
            }
        }
        write!(f, "BASIC loader:\n{}", self.basic)
    }
}

fn mmss(s: f64) -> String {
    format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0)
}

fn io_err(file: &str, e: io::Error) -> BuildError {
    BuildError::Io { file: file.to_string(), message: e.to_string() }
}

/// Resolve a label or a number against the assembly.
fn resolve(asm: &z80_asm::Assembly, what: &str) -> Option<u16> {
    asm.symbol(what).or_else(|| parse_int(what).filter(|n| (0..=0xFFFF).contains(n)).map(|n| n as u16))
}

/// Build the game described by `manifest`. `read` loads the files it
/// names (source, INCBIN files, loading screen, binary blocks), relative
/// to wherever the caller keeps the project.
pub fn build(manifest: &Manifest, read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<BuildOutput, BuildError> {
    if !manifest.assets.is_empty() {
        return Err(BuildError::Layout("Build this asset project through Studio or zxc build".into()));
    }
    let src_bytes = read(&manifest.source).map_err(|e| io_err(&manifest.source, e))?;
    let source = String::from_utf8(src_bytes)
        .map_err(|_| BuildError::Io { file: manifest.source.clone(), message: "not UTF-8 text".into() })?;
    let asm = z80_asm::assemble_with(&source, &|name| read(name).ok())
        .map_err(|errors| BuildError::Asm { file: manifest.source.clone(), errors })?;
    package(manifest, &asm, read)
}

/// Package an assembled program as `manifest` says: blocks, loader,
/// tapes, symbols and report. `read` loads the other files the manifest
/// names (loading screen, binary blocks). The compilers' driver assembles
/// itself and calls this.
pub fn package(
    manifest: &Manifest,
    asm: &z80_asm::Assembly,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
) -> Result<BuildOutput, BuildError> {
    if asm.chunks.is_empty() {
        return Err(BuildError::Layout(format!("{}: no code assembled", manifest.source)));
    }

    let entry = match &manifest.entry {
        Some(e) => Some(resolve(asm, e).ok_or_else(|| BuildError::Layout(format!("entry '{e}' is not a label or address")))?),
        None => asm.entry.or(Some(asm.chunks[0].0)),
    };

    // Blocks: assembled chunks with their overrides, then binary files.
    let mut specs_used = vec![false; manifest.blocks.len()];
    let mut blocks: Vec<(String, u16, Vec<u8>, bool)> = Vec::new();
    for (k, (addr, data)) in asm.chunks.iter().enumerate() {
        let (start, end) = (*addr as u32, *addr as u32 + data.len() as u32);
        let mut name = if k == 0 { "code".to_string() } else { format!("code{}", k + 1) };
        let mut compress = manifest.compress;
        for (i, spec) in manifest.blocks.iter().enumerate() {
            let Some(at) = &spec.at else { continue };
            let a = resolve(asm, at).ok_or_else(|| BuildError::Manifest {
                line: spec.line,
                message: format!("'{at}' is not a label or address"),
            })? as u32;
            if (start..end).contains(&a) {
                specs_used[i] = true;
                if let Some(n) = &spec.name {
                    name = n.clone();
                }
                if let Some(c) = spec.compress {
                    compress = c;
                }
            }
        }
        blocks.push((name, *addr, data.clone(), compress));
    }
    // 128K bank blocks (`bank = N`): name, bank, address, data. First
    // the assembler's `BANK n` sections (compiled banked code and data,
    // M8): one block a bank, from its first byte to its last.
    let mut banks: Vec<(String, u8, u16, Vec<u8>)> = Vec::new();
    for n in 0..8u8 {
        let runs: Vec<&(u8, u16, Vec<u8>)> = asm.banks.iter().filter(|r| r.0 == n).collect();
        let (Some(first), Some(last)) = (runs.first(), runs.last()) else { continue };
        let (start, end) = (first.1 as usize, last.1 as usize + last.2.len());
        let mut data = vec![0u8; end - start];
        for (_, a, d) in &runs {
            data[*a as usize - start..*a as usize - start + d.len()].copy_from_slice(d);
        }
        banks.push((format!("bank{n}"), n, start as u16, data));
    }
    for (i, spec) in manifest.blocks.iter().enumerate() {
        if let Some(file) = &spec.file {
            let data = read(file).map_err(|e| io_err(file, e))?;
            let name = spec.name.clone().unwrap_or_else(|| file.rsplit(['/', '\\']).next().unwrap_or(file).to_string());
            if let Some(bank) = spec.bank {
                let addr = spec.addr.unwrap_or(0xC000);
                if addr as usize + data.len() > 0x10000 {
                    return Err(BuildError::Manifest {
                        line: spec.line,
                        message: format!("bank block '{name}' ({} bytes from ${addr:04X}) runs past $FFFF: a bank is paged in at $C000-$FFFF", data.len()),
                    });
                }
                banks.push((name, bank, addr, data));
                specs_used[i] = true;
                continue;
            }
            blocks.push((name, spec.addr.unwrap(), data, spec.compress.unwrap_or(manifest.compress)));
            specs_used[i] = true;
        } else if !specs_used[i] {
            return Err(BuildError::Manifest {
                line: spec.line,
                message: format!("'{}' is not inside any assembled code", spec.at.as_deref().unwrap_or("")),
            });
        }
    }

    let mut t = TapeBuilder::new(&manifest.name);
    t.basic_loader(LoaderOptions {
        clear: manifest.clear,
        border: manifest.border,
        paper: manifest.paper,
        ink: manifest.ink,
        entry,
        boot_addr: manifest.boot,
        show_messages: false,
        needs_48k: manifest.needs_48k,
    });
    if let Some(scr) = &manifest.screen {
        let data = read(scr).map_err(|e| io_err(scr, e))?;
        if data.len() != 6912 {
            return Err(BuildError::Io { file: scr.clone(), message: format!("a screen is 6912 bytes, this is {}", data.len()) });
        }
        t.loading_screen(&data);
    }
    for (name, addr, data, compress) in &blocks {
        if *compress {
            t.code_compressed(name, *addr, data);
        } else {
            t.code(name, *addr, data);
        }
    }
    // Bank blocks; an empty one (generators may make empty banks) is left
    // out of the tape, with a note in the report.
    for (name, bank, addr, data) in banks.iter().filter(|b| !b.3.is_empty()) {
        t.code_bank(name, *bank, *addr, data);
    }
    t.info(TapeInfo {
        title: manifest.title.clone(),
        author: manifest.author.clone(),
        year: manifest.year.clone(),
        publisher: None,
        comment: Some("Built with Ferrite zx-pack (ZX0 compression)".into()),
    });
    t.target(manifest.model);
    // `models` / `best`: the hardware block lists them (a `model`-only
    // manifest keeps the block `target` writes, byte for byte).
    if !manifest.models.is_empty() || manifest.best.is_some() {
        t.machines(&manifest.machines(), manifest.best);
    }
    // `[hardware]`: the AY, joysticks and mouse after the computers.
    t.devices(&manifest.hardware.tzx_entries());

    let base = manifest.output_name();
    let mut files = Vec::new();
    let std_layout = t.layout(None)?;
    let mut report = Report {
        blocks: std_layout
            .blocks
            .iter()
            .map(|b| BlockReport {
                name: b.name.clone(),
                addr: b.addr,
                len: b.len,
                stored: b.stored.len(),
                packing: b.packing,
                load_addr: b.load_addr,
                delta: b.delta,
                decompress_tstates: b.decompress_tstates,
                note: b.note.clone(),
                bank: None,
            })
            .chain(banks.iter().map(|(name, bank, addr, data)| BlockReport {
                name: name.clone(),
                addr: *addr,
                len: data.len(),
                stored: data.len(),
                packing: Packing::Stored,
                load_addr: *addr,
                delta: 0,
                decompress_tstates: 0,
                note: Some(if data.is_empty() {
                    format!("empty: left out of the tape (bank {bank})")
                } else {
                    format!("loaded by the boot code into bank {bank}; skipped on a 48K")
                }),
                bank: Some(*bank),
            }))
            .collect(),
        entry,
        clear: std_layout.clear,
        boot: std_layout.boot.as_ref().map(|b| (b.addr, b.code.len())),
        turbo_boot: None,
        turbo: manifest.turbo,
        tap_seconds: None,
        tzx_seconds: None,
        basic: crate::basic::list(&std_layout.basic),
    };
    for f in &manifest.formats {
        match f {
            Format::Tap => {
                files.push(OutputFile { name: format!("{base}.tap"), data: t.try_to_tap()? });
                report.tap_seconds = Some(t.tape_seconds(None)?);
            }
            Format::Wav => {
                let tzx = t.try_to_tzx(manifest.turbo)?;
                let wav = zx_tape::Tape::from_bytes(&tzx, "tape.tzx")
                    .and_then(|tape| tape.to_wav(&manifest.wav))
                    .map_err(|e| BuildError::Layout(format!("{base}.wav: {e}")))?;
                files.push(OutputFile { name: format!("{base}.wav"), data: wav });
            }
            Format::Tzx => {
                files.push(OutputFile { name: format!("{base}.tzx"), data: t.try_to_tzx(manifest.turbo)? });
                report.tzx_seconds = Some(t.tape_seconds(manifest.turbo)?);
                if manifest.turbo.is_some() {
                    let l = t.layout(manifest.turbo)?;
                    report.turbo_boot = l.boot.as_ref().map(|b| (b.addr, b.code.len()));
                }
            }
        }
    }
    Ok(BuildOutput { files, symbols: asm.symbols.clone(), entry, report })
}
