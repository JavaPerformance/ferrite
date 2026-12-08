//! Find and replace for the Editor: in one text (Ctrl+F, Ctrl+H) and the
//! matcher find in files uses. Plain text (ASCII case ignored unless
//! "Match case"), whole words, and regular expressions (`regex-lite`, with
//! `$1` / `${name}` in the replacement).

use regex_lite::{Regex, RegexBuilder};

/// The find bar's options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FindOpts {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// A query made ready to search with.
pub enum Matcher {
    None,
    Plain { needle: String, case: bool, word: bool },
    Regex(Regex),
}

impl Matcher {
    /// The matcher for `query`, or why the regular expression is wrong.
    pub fn new(query: &str, o: FindOpts) -> Result<Matcher, String> {
        if query.is_empty() {
            return Ok(Matcher::None);
        }
        if o.regex {
            let pat = if o.word { format!(r"\b(?:{query})\b") } else { query.to_string() };
            return RegexBuilder::new(&pat)
                .case_insensitive(!o.case)
                .multi_line(true)
                .build()
                .map(Matcher::Regex)
                .map_err(|e| e.to_string().lines().last().unwrap_or("not a valid pattern").trim().to_string());
        }
        let needle = if o.case { query.to_string() } else { query.to_ascii_lowercase() };
        Ok(Matcher::Plain { needle, case: o.case, word: o.word })
    }

    /// The matches in `hay` (byte ranges, not overlapping, never empty).
    pub fn find(&self, hay: &str, max: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        match self {
            Matcher::None => {}
            Matcher::Plain { needle, case, word } => {
                let lower;
                let h = if *case {
                    hay
                } else {
                    lower = hay.to_ascii_lowercase();
                    &lower
                };
                let mut at = 0;
                while out.len() < max
                    && let Some(i) = h[at..].find(needle.as_str())
                {
                    let (a, b) = (at + i, at + i + needle.len());
                    if !*word || whole_word(hay, a, b) {
                        out.push((a, b));
                        at = b;
                    } else {
                        at = a + hay[a..].chars().next().map_or(1, char::len_utf8);
                    }
                }
            }
            Matcher::Regex(r) => {
                for m in r.find_iter(hay) {
                    if out.len() >= max {
                        break;
                    }
                    if m.start() < m.end() {
                        out.push((m.start(), m.end()));
                    }
                }
            }
        }
        out
    }

    /// The text a match `a..b` of `hay` is replaced with.
    pub fn replacement(&self, hay: &str, a: usize, b: usize, with: &str) -> String {
        match self {
            Matcher::Regex(r) => match r.captures_at(hay, a).filter(|c| c.get(0).is_some_and(|m| m.start() == a && m.end() == b)) {
                Some(c) => {
                    let mut s = String::new();
                    c.expand(with, &mut s);
                    s
                }
                None => with.to_string(),
            },
            _ => with.to_string(),
        }
    }
}

fn whole_word(hay: &str, a: usize, b: usize) -> bool {
    let before = hay[..a].chars().next_back().is_some_and(super::buffer::is_word);
    let after = hay[b..].chars().next().is_some_and(super::buffer::is_word);
    !before && !after
}

/// The matches of `query` in `hay` (empty for a wrong pattern).
#[cfg(test)]
pub fn find_matches(hay: &str, query: &str, o: FindOpts) -> Vec<(usize, usize)> {
    Matcher::new(query, o).map(|m| m.find(hay, usize::MAX)).unwrap_or_default()
}

/// Every match replaced (the new text and how many).
#[cfg(test)]
pub fn replace_all_in(hay: &str, query: &str, o: FindOpts, with: &str) -> (String, usize) {
    let Ok(m) = Matcher::new(query, o) else { return (hay.to_string(), 0) };
    let found = m.find(hay, usize::MAX);
    let mut out = String::with_capacity(hay.len());
    let mut at = 0;
    for &(a, b) in &found {
        out.push_str(&hay[at..a]);
        out.push_str(&m.replacement(hay, a, b, with));
        at = b;
    }
    out.push_str(&hay[at..]);
    (out, found.len())
}
