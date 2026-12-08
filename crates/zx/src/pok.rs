//! .pok cheat files (the World of Spectrum "POKEs" format):
//!
//! ```text
//! NInfinite lives            trainer name
//! M  8 35899   0   53        more pokes follow: bank, address, value, original
//! Z  8 35900 256  201        last poke of the trainer (value 256 = ask the user)
//! Y                          end of file
//! ```
//!
//! Bank 8 means "whatever is paged in"; 0-7 is a 128K RAM bank.

/// One POKE of a trainer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poke {
    /// RAM bank (0-7), or None for the current memory map.
    pub bank: Option<u8>,
    pub address: u16,
    /// None: the user chooses the value.
    pub value: Option<u8>,
    /// The byte the game normally has there (0 if unknown).
    pub original: u8,
}

/// A named cheat: a group of POKEs applied together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trainer {
    pub name: String,
    pub pokes: Vec<Poke>,
}

impl Trainer {
    /// The trainer needs a value from the user (one of its POKEs is 256).
    pub fn asks_value(&self) -> bool {
        self.pokes.iter().any(|p| p.value.is_none())
    }
}

/// Parse a .pok file.
pub fn parse_pok(data: &[u8]) -> Result<Vec<Trainer>, String> {
    let text = String::from_utf8_lossy(data);
    let mut trainers = Vec::new();
    let mut current: Option<Trainer> = None;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end();
        let Some(kind) = line.chars().next() else { continue };
        match kind {
            'N' => {
                if let Some(t) = current.take() {
                    trainers.push(t);
                }
                current = Some(Trainer { name: line[1..].trim().to_string(), pokes: Vec::new() });
            }
            'M' | 'Z' => {
                let f: Vec<u32> = line[1..]
                    .split_whitespace()
                    .map(|x| x.parse::<u32>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| format!(".pok line {}: bad number", n + 1))?;
                if f.len() < 3 {
                    return Err(format!(".pok line {}: expected bank, address, value", n + 1));
                }
                let t = current.as_mut().ok_or_else(|| format!(".pok line {}: POKE outside a trainer", n + 1))?;
                if f[1] > 0xFFFF || f[2] > 256 {
                    return Err(format!(".pok line {}: value out of range", n + 1));
                }
                t.pokes.push(Poke {
                    bank: if f[0] & 8 != 0 { None } else { Some((f[0] & 7) as u8) },
                    address: f[1] as u16,
                    value: if f[2] == 256 { None } else { Some(f[2] as u8) },
                    original: f.get(3).copied().unwrap_or(0) as u8,
                });
                if kind == 'Z'
                    && let Some(t) = current.take()
                {
                    trainers.push(t);
                }
            }
            'Y' => break,
            _ => {}
        }
    }
    if let Some(t) = current.take() {
        trainers.push(t);
    }
    if trainers.is_empty() {
        return Err("no trainers in the .pok file".into());
    }
    Ok(trainers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_trainers() {
        let pok = b"NInfinite lives\nM  8 35899   0   53\nZ  8 35900 201  58\nNStart level\nZ  3 49152 256  1\nY\n";
        let t = parse_pok(pok).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].name, "Infinite lives");
        assert_eq!(t[0].pokes[1], Poke { bank: None, address: 35900, value: Some(201), original: 58 });
        assert!(t[1].asks_value());
        assert_eq!(t[1].pokes[0].bank, Some(3));
    }
}
