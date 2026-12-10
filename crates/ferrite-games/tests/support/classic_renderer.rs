//! Rebuild the same demo with the classic two-pass sprite renderer for
//! the byte-identity regression and the beam detector's positive control.
use ferrite_games::Project;
use zx_pack::Manifest;

pub fn project(mut p: Project) -> (Project, Manifest) {
    let mut manifest = p.manifest().unwrap();
    if let Some(kit) = manifest.kit.as_mut() {
        kit.config.retain(|(key, _, _)| !key.eq_ignore_ascii_case("spr_cells") && !key.eq_ignore_ascii_case("spr_backdrop"));
    } else {
        let source = String::from_utf8(p.read(&manifest.source).unwrap()).unwrap();
        let classic: String = source.lines().filter(|line| {
            !matches!(line.split_whitespace().next(), Some("SPR_CELLS" | "SPR_BACKDROP"))
        }).map(|line| format!("{line}\n")).collect();
        p.generated.insert(manifest.source.clone(), classic.into_bytes());
    }
    (p, manifest)
}
