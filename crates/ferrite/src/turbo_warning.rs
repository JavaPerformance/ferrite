//! The turbo-CPU warning (docs/HARDWARE.md, "CPU speed (turbo)"; S2.1).
//! Beam-racing code counts T-states from the interrupt, so it only works
//! at 3.5 MHz: at a turbo CPU speed (Machine > CPU speed, Shift+F9) the
//! Kit's multicolour band (`mc_`) falls back to a plain picture (its
//! `tg_check` notices) and hand-made raster effects tear. The studio says
//! so, in the status bar and when turbo is switched on, when the program
//! races the beam: the Kit's `mc_` / `tg_` routines are in its symbols,
//! or its ferrite-game.toml says `beam_racing = true` under `[hardware]`.

use crate::symbols::Symbols;

/// Why the program races the beam (for the warning), or None. `manifest`:
/// the open project's `[hardware] beam_racing`.
pub fn beam_racing(symbols: &Symbols, manifest: bool) -> Option<&'static str> {
    if manifest {
        Some("its ferrite-game.toml says beam_racing")
    } else if symbols.exact("mc_on").is_some() || symbols.exact("mc_isr").is_some() {
        Some("the Kit's multicolour band, mc_")
    } else if symbols.exact("tg_check").is_some() {
        Some("the Kit's turbo guard, tg_check")
    } else {
        None
    }
}

/// The status bar's short form.
pub const SHORT: &str = "⚠ beam racing needs 3.5 MHz";

/// The warning in full, when the CPU runs faster than 3.5 MHz
/// (`cpu_multiplier` above 1) and the program races the beam (`reason`).
pub fn warning(cpu_multiplier: u32, reason: Option<&str>) -> Option<String> {
    let reason = reason.filter(|_| cpu_multiplier > 1)?;
    Some(format!(
        "The CPU runs at {}x (turbo), and this program races the beam ({reason}): that only works at 3.5 MHz. \
         Its raster effects fall back to a plain picture or tear. Shift+F9 or Machine > CPU speed: Real.",
        cpu_multiplier
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_at_turbo_for_beam_racing() {
        let mut s = Symbols::default();
        assert_eq!(beam_racing(&s, false), None);
        assert_eq!(warning(4, beam_racing(&s, false)), None);
        assert!(beam_racing(&s, true).unwrap().contains("beam_racing"));
        s.set_source("project", [("tg_check".to_string(), 0x8000)]);
        assert!(beam_racing(&s, false).unwrap().contains("tg_check"));
        s.set_source("project", [("mc_on".to_string(), 0x8000), ("tg_check".to_string(), 0x8100)]);
        let why = beam_racing(&s, false);
        assert!(why.unwrap().contains("mc_"));
        assert_eq!(warning(1, why), None, "3.5 MHz: no warning");
        let w = warning(2, why).unwrap();
        assert!(w.contains("2x") && w.contains("3.5 MHz") && w.contains("mc_"), "{w}");
        // Another program's symbols (a plain local label is not the Kit's).
        s.set_source("project", [("mc_onward".to_string(), 0x8000)]);
        assert_eq!(beam_racing(&s, false), None);
    }
}
