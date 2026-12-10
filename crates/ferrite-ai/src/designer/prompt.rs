//! The designer's system prompt. It is part of the cached prompt prefix:
//! keep it byte-for-byte stable (no dates, names or settings in it; put
//! per-session context in the conversation instead).

pub const SYSTEM_PROMPT: &str = include_str!("../../../../docs/studio/DESIGNER-START.md");

#[cfg(test)]
mod tests {
    /// The prompt's `;@` example is a valid contract (zxc-contract's
    /// grammar, through zx-unit's routine headers).
    #[test]
    fn contract_example_parses() {
        let s = super::SYSTEM_PROMPT;
        let at = s.find("`;@ ").expect("a ;@ example") + 1;
        let line = &s[at..at + s[at..].find('`').unwrap()];
        let d = zx_unit::routines::declarations(line);
        assert!(d.errors.is_empty() && d.contracts.len() == 1, "{line}: {:?}", d.errors);
        assert_eq!(d.contracts[0].to_line(), line[3..]);
    }
}
