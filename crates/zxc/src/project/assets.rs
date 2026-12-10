//! Compile each registered asset from its editable project file. The generated
//! `assets.h` and `assets.bas` declare labels for the same assembled bytes.
//! Projects with an explicit ASM include keep control of the asset's placement.
use super::*;
use std::fmt::Write as _;

/// Public data names are identical in assembler, C and BASIC.
pub struct AssetData {
    pub assembly: String,
    pub symbols: Vec<String>,
    legacy: Option<zx_assets::model::Export>,
}

pub fn supported(path: &str) -> bool {
    matches!(
        lang(path).to_ascii_lowercase().as_str(),
        "anim" | "zxa" | "pt3" | "fcues" | "scr" | "bin"
    )
}

pub fn compile(label: &str, path: &str, bytes: &[u8]) -> Result<AssetData, String> {
    let mut legacy = None;
    let mut symbols = vec![label.to_owned()];
    let mut assembly = format!("{label}:\n");
    if bytes.is_empty() {
        return Err("empty asset file".into());
    }
    match lang(path).to_ascii_lowercase().as_str() {
        "anim" | "zxa" => {
            let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            let doc = zx_assets::text::parse(text)?;
            doc.check()?;
            legacy = doc.export.clone();
            if doc.bank.is_some()
                || doc
                    .items
                    .iter()
                    .any(|i| matches!(i, zx_assets::Item::Stub(_)))
            {
                return Err("this document uses bank placement or a specialised editor. Use its project export for this format".into());
            }
            if doc.items.is_empty() {
                return Err("the document contains no game items".into());
            }
            let prefix = format!("{label}_");
            let (data, _) = zx_assets::export::to_asm(&doc, &prefix);
            // The public .anim export uses the Kit's symbolic command names.
            // Emit their wire values here so a bare-metal project also builds.
            for line in data.lines() {
                let line = match line.trim() {
                    "dw ANIM_END" => "        dw 0",
                    "dw ANIM_GOTO" => "        dw 1",
                    "dw ANIM_EVENT" => "        dw 2",
                    "dw ANIM_HIDE" => "        dw 3",
                    _ => line,
                };
                writeln!(assembly, "{line}").unwrap();
            }
            for item in &doc.items {
                symbols.push(zx_assets::export::item_label(&prefix, item.name()));
            }
        }
        "fcues" => {
            let (_, cues) = zx_music::cue_bank::BankFile::decode(bytes)?;
            for cue in &cues {
                writeln!(assembly, "        dw {label}_{}", cue.label).unwrap();
            }
            for cue in cues {
                let name = format!("{label}_{}", cue.label);
                let module = zx_music::to_pt3(&cue.score).map_err(|e| e.to_string())?;
                assembly += &zx_music::export::bytes_asm(&name, &module);
                symbols.push(name);
            }
        }
        "pt3" | "scr" | "bin" => {
            if path.to_ascii_lowercase().ends_with(".pt3") {
                zx_music::from_pt3(bytes).map_err(|e| e.to_string())?;
            } else if path.to_ascii_lowercase().ends_with(".scr") && bytes.len() != 6912 {
                return Err(format!(
                    "a Spectrum screen is 6912 bytes, found {}",
                    bytes.len()
                ));
            }
            assembly = zx_music::export::bytes_asm(label, bytes);
        }
        _ => {
            return Err(
                "supported asset files are .anim, .zxa, .pt3, .fcues, .scr and .bin".into(),
            );
        }
    }
    Ok(AssetData {
        assembly,
        symbols,
        legacy,
    })
}

struct Prepared {
    label: String,
    source: String,
    symbols: Vec<String>,
    text: String,
    legacy_path: Option<String>,
}

#[derive(Default)]
pub(super) struct Assets {
    entries: Vec<Prepared>,
    includes: std::collections::HashMap<String, String>,
}

impl Assets {
    pub fn prepare(
        manifest: &Manifest,
        read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    ) -> Result<Self, ProjectFailure> {
        let mut prepared = Self::default();
        let mut names = std::collections::HashSet::new();
        for (label, path) in &manifest.assets {
            let bytes = read(path).map_err(|e| plain(format!("asset {label} ({path}): {e}")))?;
            let asset = compile(label, path, &bytes)
                .map_err(|e| plain(format!("asset {label} ({path}): {e}")))?;
            let mut text = asset.assembly;
            writeln!(text, "__ferrite_asset_end_{label}:").unwrap();
            for name in &asset.symbols {
                if !names.insert(name.to_ascii_lowercase()) {
                    return Err(plain(format!("{path}: duplicate game symbol {name}")));
                }
                writeln!(text, "_{name} equ {name}").unwrap();
            }
            // Old projects can already include this document's ASM export at a
            // specific ORG. Supply it from the editable source at that same
            // address, including the original names of pre-shifted copies.
            let mut legacy_path = None;
            if let Some(export) = asset.legacy {
                let output = normalise(&export.path);
                if !output.to_ascii_lowercase().ends_with(".asm")
                    || output == normalise(&manifest.source)
                    || output.starts_with("../")
                {
                    return Err(plain(format!(
                        "{path}: invalid assembler export path {}",
                        export.path
                    )));
                }
                let mut include = text.clone();
                let prefix = format!("{label}_");
                if export.prefix != prefix {
                    for name in text
                        .lines()
                        .filter_map(|line| line.strip_suffix(':'))
                        .filter(|s| s.starts_with(&prefix))
                    {
                        writeln!(
                            include,
                            "{}{} equ {name}",
                            export.prefix,
                            &name[prefix.len()..]
                        )
                        .unwrap();
                    }
                }
                if prepared.includes.insert(output.clone(), include).is_some() {
                    return Err(plain(format!(
                        "more than one registered document exports {output}"
                    )));
                }
                legacy_path = Some(output);
            }
            prepared.entries.push(Prepared {
                label: label.clone(),
                source: path.clone(),
                text,
                symbols: asset.symbols,
                legacy_path,
            });
        }
        Ok(prepared)
    }

    pub fn read(
        &self,
        name: &str,
        disk: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    ) -> io::Result<Vec<u8>> {
        match self.includes.get(name) {
            Some(text) => Ok(text.as_bytes().to_vec()),
            None => disk(name),
        }
    }

    pub fn attach(
        &self,
        asm: &mut AsmInput,
        files: &mut Vec<String>,
        generated: &mut Vec<(String, String)>,
        headers: &mut Vec<(String, String)>,
    ) {
        if self.entries.is_empty() {
            return;
        }
        let declarations = bindings(self.entries.iter().flat_map(|a| a.symbols.iter()));
        for asset in &self.entries {
            let output = format!("build/assets/{}.asm", asset.label);
            let included = asset.legacy_path.as_ref().filter(|p| files.contains(p));
            // An expanded legacy include already contributed its bytes at
            // the project's chosen address. Append only assets still missing.
            if included.is_none() {
                add_generated(&output, &asset.text, asm, None);
            }
            let text = included
                .and_then(|path| self.includes.get(path))
                .unwrap_or(&asset.text);
            generated.push((output, text.clone()));
            files.push(asset.source.clone());
        }
        for (name, source) in declarations {
            generated.push((format!("build/include/{name}"), source.clone()));
            headers.push((name.into(), source));
        }
    }
}

/// Provide the same headers and assembler includes to the language service on a
/// clean checkout. Keep raw byte lists out of its symbol index.
pub fn editor_files(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
) -> Result<Vec<(String, String)>, ProjectFailure> {
    let prepared = Assets::prepare(manifest, read)?;
    let mut files: Vec<_> = bindings(
        prepared
            .entries
            .iter()
            .flat_map(|asset| asset.symbols.iter()),
    )
    .into_iter()
    .map(|(name, text)| (format!("build/include/{name}"), text))
    .collect();
    for asset in prepared.entries {
        let path = format!("build/assets/{}.asm", asset.label);
        let mut index = String::new();
        for line in asset
            .text
            .lines()
            .filter(|line| line.ends_with(':') || line.contains(" equ "))
        {
            writeln!(index, "{line}").unwrap();
        }
        files.push((path, index));
    }
    files.extend(prepared.includes);
    Ok(files)
}

/// Bindings for both the compiler and the source editor.
fn bindings<'a>(names: impl Iterator<Item = &'a String>) -> [(&'static str, String); 2] {
    let mut c =
        String::from("#ifndef FERRITE_PROJECT_ASSETS_H\n#define FERRITE_PROJECT_ASSETS_H\n");
    let mut basic =
        String::from("#ifndef FERRITE_PROJECT_ASSETS_BAS\n#define FERRITE_PROJECT_ASSETS_BAS\n");
    for name in names {
        writeln!(c, "extern const unsigned char {name}[];").unwrap();
        writeln!(basic, "DECLARE EXTERN {name}() AS UByte AT \"{name}\"").unwrap();
    }
    c.push_str("#endif\n");
    basic.push_str("#endif\n");
    [("assets.h", c), ("assets.bas", basic)]
}
