//! S7b: the user's own names and comments, kept in a side file
//! (`notes.json` in the study's folder) so that a re-analysis keeps
//! them: the analysis is redone from the session, the notes are laid
//! over it by address.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "notes.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    /// Label names by address ("8A3C" → "draw_sprite").
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Comments by address.
    #[serde(default)]
    pub comments: BTreeMap<String, String>,
}

fn key(addr: u16) -> String {
    format!("{addr:04X}")
}

/// A name the assembler takes as a label: a letter or `_` first, then
/// letters, digits and `_`; not a register, condition or mnemonic.
pub fn valid_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let ok_first = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !ok_first || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("\"{name}\" is not a label name: a letter or _ first, then letters, digits or _"));
    }
    let up = name.to_ascii_uppercase();
    let reserved = z80_asm::tooling::is_register(name)
        || z80_asm::tooling::mnemonics().iter().any(|m| m.eq_ignore_ascii_case(&up))
        || z80_asm::tooling::directives().iter().any(|m| m.eq_ignore_ascii_case(&up))
        || matches!(up.as_str(), "NZ" | "Z" | "NC" | "C" | "PO" | "PE" | "P" | "M" | "HIGH" | "LOW" | "AF'");
    if reserved {
        return Err(format!("\"{name}\" is a register, condition or instruction name"));
    }
    Ok(())
}

impl Notes {
    pub fn load(dir: &Path) -> Notes {
        std::fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(dir.join(FILE), text).map_err(|e| format!("{}: {e}", dir.join(FILE).display()))
    }

    pub fn label(&self, addr: u16) -> Option<&str> {
        self.labels.get(&key(addr)).map(|s| s.as_str())
    }

    pub fn comment(&self, addr: u16) -> Option<&str> {
        self.comments.get(&key(addr)).map(|s| s.as_str())
    }

    /// Rename the label at `addr` (an empty name puts the study's back).
    /// `taken`: the names in use at other addresses.
    pub fn rename(&mut self, addr: u16, name: &str, taken: &dyn Fn(&str) -> Option<u16>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            self.labels.remove(&key(addr));
            return Ok(());
        }
        valid_name(name)?;
        if let Some(other) = taken(name).filter(|&a| a != addr) {
            return Err(format!("\"{name}\" is already the label at ${other:04X}"));
        }
        self.labels.insert(key(addr), name.to_string());
        Ok(())
    }

    /// Set the comment at `addr` (empty removes it).
    pub fn set_comment(&mut self, addr: u16, text: &str) {
        let t = text.trim().replace(['\n', '\r'], " ");
        if t.is_empty() {
            self.comments.remove(&key(addr));
        } else {
            self.comments.insert(key(addr), t);
        }
    }

    /// (address, name) of the renames.
    pub fn renames(&self) -> Vec<(u16, String)> {
        self.labels.iter().filter_map(|(k, v)| u16::from_str_radix(k, 16).ok().map(|a| (a, v.clone()))).collect()
    }

    pub fn comment_list(&self) -> Vec<(u16, String)> {
        self.comments.iter().filter_map(|(k, v)| u16::from_str_radix(k, 16).ok().map(|a| (a, v.clone()))).collect()
    }
}
