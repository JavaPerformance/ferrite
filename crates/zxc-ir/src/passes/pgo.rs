//! Profile-guided optimisation: a stored profile (T-states per function
//! and per source line, measured on the emulator by Ferrite's profiler or
//! `zxc profile`) steers the decisions that trade size for speed. Opt-in
//! (`[compile] profile = "FILE"`, `--profile-use FILE`); the decisions
//! depend only on the file, so builds stay deterministic. Names and lines
//! are the source's, so a profile stays usable while the program changes
//! (what it does not mention counts as never run).
//!
//! Text format, one record a line (`#` comments):
//!
//! ```text
//! # zxc profile 1
//! total 123456
//! fn main 100000
//! line main.c 12 4567
//! ```
//!
//! Decisions (DESIGN.md, "M7 decisions"):
//! * inlining: a call that grows the code is inlined only on a hot line
//!   (at least `HOT_PER_MILLE` of the total), up to the in-loop size,
//!   hottest first within the growth budget; calls on lines that never ran
//!   only when that shrinks the code;
//! * functions that never ran are not unrolled.

use std::collections::HashMap;

/// A call site is hot from this share of the profile's T-states (per
/// mille).
pub const HOT_PER_MILLE: u64 = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub total: u64,
    /// T-states in each function (its own code and the code inlined into
    /// it from elsewhere counts for the inlined function).
    pub funcs: HashMap<String, u64>,
    /// T-states on each source line: (file path, line).
    pub lines: HashMap<(String, u32), u64>,
}

impl Profile {
    pub fn parse(text: &str) -> Result<Profile, String> {
        let mut p = Profile::default();
        let mut header = false;
        for (n, l) in text.lines().enumerate() {
            let l = l.trim();
            if l.starts_with("# zxc profile") {
                header = true;
                continue;
            }
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let bad = || format!("profile line {}: expected `total T`, `fn NAME T` or `line FILE LINE T`: {l}", n + 1);
            let w: Vec<&str> = l.split_whitespace().collect();
            match w.as_slice() {
                ["total", t] => p.total = t.parse().map_err(|_| bad())?,
                ["fn", name, t] => {
                    p.funcs.insert(name.to_string(), t.parse().map_err(|_| bad())?);
                }
                ["line", file @ .., line, t] if !file.is_empty() => {
                    let file = file.join(" ");
                    p.lines.insert((file, line.parse().map_err(|_| bad())?), t.parse().map_err(|_| bad())?);
                }
                _ => return Err(bad()),
            }
        }
        if !header {
            return Err("not a zxc profile (no `# zxc profile` line)".into());
        }
        if p.total == 0 {
            p.total = p.funcs.values().sum();
        }
        Ok(p)
    }

    /// The text form, sorted (hottest first, then by name).
    pub fn to_text(&self) -> String {
        let mut s = format!("# zxc profile 1\n# T-states measured on the emulator; written by zxc\ntotal {}\n", self.total);
        let mut f: Vec<(&String, &u64)> = self.funcs.iter().collect();
        f.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (n, t) in f {
            s += &format!("fn {n} {t}\n");
        }
        let mut l: Vec<(&(String, u32), &u64)> = self.lines.iter().collect();
        l.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for ((file, line), t) in l {
            s += &format!("line {file} {line} {t}\n");
        }
        s
    }

    pub fn func(&self, name: &str) -> u64 {
        self.funcs.get(name).copied().unwrap_or(0)
    }

    pub fn line(&self, file: &str, line: u32) -> u64 {
        self.lines.get(&(file.to_string(), line)).copied().unwrap_or(0)
    }

    /// At least `HOT_PER_MILLE` of the total.
    pub fn hot(&self, t: u64) -> bool {
        self.total > 0 && t * 1000 >= self.total * HOT_PER_MILLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut p = Profile { total: 1000, ..Default::default() };
        p.funcs.insert("main".into(), 900);
        p.funcs.insert("plot".into(), 100);
        p.lines.insert(("my game.c".into(), 12), 450);
        let back = Profile::parse(&p.to_text()).unwrap();
        assert_eq!(back, p);
        assert!(p.hot(5) && !p.hot(4));
        assert!(Profile::parse("fn main 1\n").is_err());
        assert!(Profile::parse("# zxc profile 1\nfn main x\n").is_err());
    }
}
