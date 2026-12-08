//! Measured costs against the contracts (`ferrite --test-project DIR
//! --measure`): the T-states of the project's tests, per routine, beside
//! the routine's `;@ cost`, and written back into the `;@` lines where
//! the declared cost does not hold (or is missing).
//!
//! Only tests that passed and returned count. Costs with per-item terms
//! (`cost 120 + 40 per pixel`) are reported but never rewritten: a test
//! does not say how many items it had.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zxc_contract::Cost;

use crate::project::ProjectFiles;
use crate::runner::Report;

/// One routine's measurements.
#[derive(Clone, Debug)]
pub struct Measured {
    pub routine: String,
    /// The project file with the contract, and the contract's first line.
    pub file: String,
    pub line: usize,
    pub declared: Option<Cost>,
    pub min: u64,
    pub max: u64,
    pub tests: usize,
}

impl Measured {
    /// Does the declared cost cover every measurement? `None`: no cost, or
    /// one with per-item terms.
    pub fn holds(&self) -> Option<bool> {
        let c = self.declared.as_ref()?;
        if !c.items().is_empty() {
            return None;
        }
        Some(c.holds(self.min, &|_| 1) && c.holds(self.max, &|_| 1))
    }

    /// Should the cost line be (re)written?
    pub fn rewrite(&self) -> bool {
        match &self.declared {
            None => true,
            Some(_) => self.holds() == Some(false),
        }
    }

    /// The measured cost as a `;@` attribute (`cost 120`, `cost 96..140`).
    pub fn cost_text(&self) -> String {
        if self.min == self.max { format!("cost {}", self.min) } else { format!("cost {}..{}", self.min, self.max) }
    }
}

/// The routines with a `;@` contract in the build's project files that
/// the report's tests called, with their T-states.
pub fn measure(project: &dyn ProjectFiles, report: &Report, files: &[String]) -> Vec<Measured> {
    let mut times: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for r in &report.results {
        if r.passed
            && r.end == Some(crate::End::Returned)
            && let Some(t) = r.tstates
        {
            times.entry(r.routine.as_str()).or_default().push(t);
        }
    }
    let mut out = Vec::new();
    for f in files.iter().filter(|f| crate::routines::is_source(f)) {
        let Ok(bytes) = project.read(f) else { continue };
        for c in zxc_contract::parse_source(&String::from_utf8_lossy(&bytes)).contracts {
            let Some(ts) = times.get(c.name.as_str()) else { continue };
            out.push(Measured {
                routine: c.name.clone(),
                file: f.clone(),
                line: c.line,
                declared: c.cost.clone(),
                min: *ts.iter().min().unwrap(),
                max: *ts.iter().max().unwrap(),
                tests: ts.len(),
            });
        }
    }
    out
}

/// The report as text: one line per routine.
pub fn text(m: &[Measured]) -> String {
    let mut s = String::new();
    for x in m {
        let declared = x.declared.as_ref().map_or("no cost".to_string(), |c| format!("cost {c}"));
        let verdict = match (x.holds(), &x.declared) {
            (_, None) => "missing",
            (Some(true), _) => "ok",
            (Some(false), _) => "DOES NOT HOLD",
            (None, _) => "per-item cost: not judged",
        };
        let _ = writeln!(
            s,
            "{}:{} {}: measured {}..{} T over {} test{}; declared {declared}: {verdict}",
            x.file,
            x.line,
            x.routine,
            x.min,
            x.max,
            x.tests,
            if x.tests == 1 { "" } else { "s" }
        );
    }
    if m.is_empty() {
        s.push_str("no test called a routine with a ;@ contract\n");
    }
    s
}

/// `text` with the `cost` attribute of each routine to rewrite replaced
/// (or added after its last `;@` line). Returns the new text and the
/// routines changed; one-line contracts with an inline cost are left
/// alone (and not counted).
pub fn write_back(text: &str, m: &[&Measured]) -> (String, Vec<String>) {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut changed = Vec::new();
    // From the bottom, so earlier line numbers stay valid.
    let mut todo: Vec<&&Measured> = m.iter().filter(|x| x.rewrite()).collect();
    todo.sort_by_key(|x| std::cmp::Reverse(x.line));
    for x in todo {
        let first = x.line.saturating_sub(1);
        if first >= lines.len() || zxc_contract::contract_comment(&lines[first]).is_none() {
            continue;
        }
        if zxc_contract::contract_comment(&lines[first]).is_some_and(|c| c.split_whitespace().any(|w| w == "cost")) {
            continue;
        }
        let mut end = first + 1;
        let mut at = None;
        while end < lines.len()
            && let Some(c) = zxc_contract::contract_comment(&lines[end])
            && lines[end].trim_start().starts_with(";@ ")
            && c.starts_with(char::is_whitespace)
        {
            if c.trim_start().starts_with("cost ") || c.trim() == "cost" {
                at = Some(end);
            }
            end += 1;
        }
        let new = format!(";@   {}", x.cost_text());
        match at {
            Some(i) => lines[i] = new,
            None => lines.insert(end, new),
        }
        changed.push(x.routine.clone());
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    (out, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(routine: &str, line: usize, declared: Option<&str>, min: u64, max: u64) -> Measured {
        let declared = declared.map(|d| zxc_contract::parse_source(&format!(";@ x()\n;@   {d}")).contracts[0].cost.clone().unwrap());
        Measured { routine: routine.into(), file: "a.asm".into(), line, declared, min, max, tests: 1 }
    }

    #[test]
    fn costs_are_written_back() {
        let text = ";@ a(A=x:u8)\n;@   clobbers AF\n;@   cost 10\na: ret\n;@ b()\nb: ret\n;@ c()\n;@   cost 5 + 2 per item\nc: ret\n;@ d() cost 4\nd: ret\n";
        let ms = [m("a", 1, Some("cost 10"), 10, 14), m("b", 5, None, 7, 7), m("c", 7, Some("cost 5 + 2 per item"), 99, 99), m("d", 10, Some("cost 4"), 9, 9)];
        assert_eq!(ms[0].holds(), Some(false));
        assert_eq!(ms[2].holds(), None);
        let refs: Vec<&Measured> = ms.iter().collect();
        let (out, changed) = write_back(text, &refs);
        assert_eq!(changed, ["b", "a"]);
        assert_eq!(
            out,
            ";@ a(A=x:u8)\n;@   clobbers AF\n;@   cost 10..14\na: ret\n;@ b()\n;@   cost 7\nb: ret\n;@ c()\n;@   cost 5 + 2 per item\nc: ret\n;@ d() cost 4\nd: ret\n"
        );
        // Rewritten costs hold.
        let d = zxc_contract::parse_source(&out);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert!(d.contract("a").unwrap().cost.as_ref().unwrap().holds(12, &|_| 1));
    }
}
