//! A streaming reader of MySQL / MariaDB dumps (the ZXDB `ZXDB_mysql.sql`).
//!
//! The dump is untrusted input: nothing in it is executed. The reader only
//! recognises `CREATE TABLE` (for column names) and `INSERT INTO`
//! statements (single or multi-row, with or without a column list) and
//! hands the rows of the tables the caller wants to a callback. Every
//! other statement and comment is skipped. Strings are decoded with
//! MySQL's backslash escapes and doubled quotes; `NULL` becomes `None`;
//! numbers and other bare words are kept as text. CRLF and LF line endings
//! are both accepted. Malformed input is an error with its line number,
//! never a panic; limits bound memory use.

use std::collections::HashMap;
use std::io::Read;

use crate::LibError;

/// Longest value accepted (ZXDB's longest notes are a few KB).
const MAX_VALUE: usize = 4 << 20;
/// Most columns in a table.
const MAX_COLUMNS: usize = 512;
/// Longest statement that is not an INSERT (CREATE TABLE, SET...).
const MAX_STATEMENT: usize = 1 << 20;

/// One row of an INSERT. Values are `None` for NULL.
pub struct Row<'a> {
    pub table: &'a str,
    pub columns: &'a [String],
    values: &'a [Option<String>],
}

impl<'a> Row<'a> {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Value of column `i` (None: NULL or no such column).
    pub fn at(&self, i: usize) -> Option<&'a str> {
        self.values.get(i).and_then(|v| v.as_deref())
    }

    /// Index of a column by name.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c == name)
    }

    /// Value of a column by name.
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.index(name).and_then(|i| self.at(i))
    }
}

/// Byte source with a line counter and one byte of lookahead.
struct Src<R: Read> {
    r: R,
    buf: Vec<u8>,
    pos: usize,
    len: usize,
    line: u64,
    consumed: u64,
}

impl<R: Read> Src<R> {
    fn new(r: R) -> Self {
        Src { r, buf: vec![0; 1 << 16], pos: 0, len: 0, line: 1, consumed: 0 }
    }

    fn fill(&mut self) -> Result<bool, LibError> {
        if self.pos < self.len {
            return Ok(true);
        }
        loop {
            match self.r.read(&mut self.buf) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.pos = 0;
                    self.len = n;
                    return Ok(true);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(LibError::Parse(format!("reading the dump: {e}"))),
            }
        }
    }

    #[inline]
    fn peek(&mut self) -> Result<Option<u8>, LibError> {
        if self.pos < self.len {
            return Ok(Some(self.buf[self.pos]));
        }
        Ok(if self.fill()? { Some(self.buf[self.pos]) } else { None })
    }

    #[inline]
    fn next(&mut self) -> Result<Option<u8>, LibError> {
        let b = self.peek()?;
        if let Some(c) = b {
            self.pos += 1;
            self.consumed += 1;
            if c == b'\n' {
                self.line += 1;
            }
        }
        Ok(b)
    }

    fn err(&self, what: &str) -> LibError {
        LibError::Parse(format!("dump line {}: {what}", self.line))
    }

    fn skip_ws(&mut self) -> Result<(), LibError> {
        while let Some(c) = self.peek()? {
            if c.is_ascii_whitespace() {
                self.next()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn expect(&mut self, want: u8) -> Result<(), LibError> {
        self.skip_ws()?;
        match self.next()? {
            Some(c) if c == want => Ok(()),
            Some(c) => Err(self.err(&format!("expected '{}', found '{}'", want as char, c.escape_ascii()))),
            None => Err(self.err(&format!("expected '{}', found the end", want as char))),
        }
    }

    /// A bare word (letters, digits, '_', '$', '.', '-', '+').
    fn word(&mut self) -> Result<String, LibError> {
        let mut w = String::new();
        while let Some(c) = self.peek()? {
            if c.is_ascii_alphanumeric() || b"_$.-+".contains(&c) {
                w.push(c as char);
                self.next()?;
                if w.len() > 256 {
                    return Err(self.err("word too long"));
                }
            } else {
                break;
            }
        }
        Ok(w)
    }

    /// `name` or a bare name.
    fn ident(&mut self) -> Result<String, LibError> {
        self.skip_ws()?;
        if self.peek()? == Some(b'`') {
            self.next()?;
            let mut out = Vec::new();
            loop {
                match self.next()? {
                    Some(b'`') if self.peek()? == Some(b'`') => {
                        self.next()?;
                        out.push(b'`');
                    }
                    Some(b'`') => break,
                    Some(c) => out.push(c),
                    None => return Err(self.err("unterminated identifier")),
                }
                if out.len() > 256 {
                    return Err(self.err("identifier too long"));
                }
            }
            Ok(String::from_utf8_lossy(&out).into_owned())
        } else {
            let w = self.word()?;
            if w.is_empty() { Err(self.err("expected a name")) } else { Ok(w) }
        }
    }

    /// A quoted string (the opening quote already read). MySQL escapes and
    /// doubled quotes are decoded.
    fn string(&mut self, quote: u8, out: &mut Vec<u8>) -> Result<(), LibError> {
        loop {
            // Fast path: copy plain bytes straight from the buffer.
            if self.pos < self.len {
                let chunk = &self.buf[self.pos..self.len];
                let n = chunk.iter().position(|&c| c == quote || c == b'\\').unwrap_or(chunk.len());
                if n > 0 {
                    let lines = chunk[..n].iter().filter(|&&c| c == b'\n').count() as u64;
                    out.extend_from_slice(&chunk[..n]);
                    self.pos += n;
                    self.consumed += n as u64;
                    self.line += lines;
                    if out.len() > MAX_VALUE {
                        return Err(self.err("value too long"));
                    }
                    continue;
                }
            }
            match self.next()? {
                None => return Err(self.err("unterminated string")),
                Some(c) if c == quote => {
                    if self.peek()? == Some(quote) {
                        self.next()?;
                        out.push(quote);
                    } else {
                        return Ok(());
                    }
                }
                Some(b'\\') => {
                    let e = self.next()?.ok_or_else(|| self.err("unterminated string"))?;
                    // \' \" \\ give the character; \% and \_ (LIKE patterns)
                    // keep their backslash.
                    if e == b'%' || e == b'_' {
                        out.push(b'\\');
                    }
                    out.push(match e {
                        b'0' => 0,
                        b'b' => 8,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'Z' => 26,
                        other => other,
                    });
                }
                Some(c) => out.push(c),
            }
        }
    }

    /// Skip a quoted string or identifier (opening quote already read).
    fn skip_quoted(&mut self, quote: u8) -> Result<(), LibError> {
        loop {
            match self.next()? {
                None => return Err(self.err("unterminated string")),
                Some(b'\\') if quote != b'`' => {
                    self.next()?;
                }
                Some(c) if c == quote => {
                    if self.peek()? == Some(quote) {
                        self.next()?;
                    } else {
                        return Ok(());
                    }
                }
                Some(_) => {}
            }
        }
    }
}

/// Reads a dump and calls `on_row` for every row of the tables `want`
/// accepts. Returns the number of rows delivered.
pub struct DumpReader<'w> {
    want: Box<dyn Fn(&str) -> bool + 'w>,
    /// Columns of each table, from CREATE TABLE.
    columns: HashMap<String, Vec<String>>,
}

impl<'w> DumpReader<'w> {
    pub fn new(want: impl Fn(&str) -> bool + 'w) -> Self {
        DumpReader { want: Box::new(want), columns: HashMap::new() }
    }

    /// Parse the whole dump. `on_row` may return an error to stop.
    /// `progress(bytes_read)` is called every few hundred KB and stops the
    /// parse (with `Err(Cancelled)`) when it returns false.
    pub fn read<R: Read>(
        &mut self,
        r: R,
        mut on_row: impl FnMut(&Row) -> Result<(), LibError>,
        mut progress: impl FnMut(u64) -> bool,
    ) -> Result<u64, LibError> {
        let mut s = Src::new(r);
        let mut rows = 0u64;
        let mut last_report = 0u64;
        loop {
            if s.consumed - last_report > 256 << 10 {
                last_report = s.consumed;
                if !progress(s.consumed) {
                    return Err(LibError::Cancelled);
                }
            }
            s.skip_ws()?;
            let Some(c) = s.peek()? else { break };
            match c {
                b'-' => {
                    s.next()?;
                    if s.peek()? == Some(b'-') {
                        skip_line(&mut s)?;
                    } else {
                        skip_statement(&mut s, None)?;
                    }
                }
                b'#' => skip_line(&mut s)?,
                b'/' => {
                    s.next()?;
                    if s.peek()? == Some(b'*') {
                        s.next()?;
                        skip_comment(&mut s)?;
                        // `/*!40101 SET ... */;`
                        s.skip_ws()?;
                        if s.peek()? == Some(b';') {
                            s.next()?;
                        }
                    } else {
                        skip_statement(&mut s, None)?;
                    }
                }
                b';' => {
                    s.next()?;
                }
                c if c.is_ascii_alphabetic() => {
                    let kw = s.word()?.to_ascii_uppercase();
                    match kw.as_str() {
                        "INSERT" | "REPLACE" => rows += self.insert(&mut s, &mut on_row)?,
                        "CREATE" => self.create(&mut s)?,
                        _ => skip_statement(&mut s, None)?,
                    }
                }
                _ => skip_statement(&mut s, None)?,
            }
        }
        progress(s.consumed);
        Ok(rows)
    }

    fn create(&mut self, s: &mut Src<impl Read>) -> Result<(), LibError> {
        s.skip_ws()?;
        let kw = s.word()?.to_ascii_uppercase();
        if kw != "TABLE" {
            return skip_statement(s, None);
        }
        // [IF NOT EXISTS] name
        let mut name = s.ident()?;
        if name.eq_ignore_ascii_case("IF") {
            let not = s.ident()?;
            let exists = s.ident()?;
            if !not.eq_ignore_ascii_case("NOT") || !exists.eq_ignore_ascii_case("EXISTS") {
                return Err(s.err("bad CREATE TABLE"));
            }
            name = s.ident()?;
        }
        s.expect(b'(')?;
        // Column definitions: each top-level item that starts with a name
        // other than a key / constraint keyword.
        let mut cols: Vec<String> = Vec::new();
        let mut depth = 0usize;
        let mut at_item = true;
        let mut text_len = 0usize;
        loop {
            s.skip_ws()?;
            let c = s.peek()?.ok_or_else(|| s.err("unterminated CREATE TABLE"))?;
            if at_item && depth == 0 {
                at_item = false;
                let item = if c == b'`' { Some(s.ident()?) } else { None };
                match item {
                    Some(n) => {
                        if cols.len() >= MAX_COLUMNS {
                            return Err(s.err("too many columns"));
                        }
                        cols.push(n);
                    }
                    None => {
                        let w = s.word()?.to_ascii_uppercase();
                        let keyword = matches!(
                            w.as_str(),
                            "PRIMARY" | "KEY" | "INDEX" | "UNIQUE" | "CONSTRAINT" | "FOREIGN" | "FULLTEXT" | "SPATIAL"
                                | "CHECK" | ""
                        );
                        if !keyword {
                            cols.push(w.to_ascii_lowercase());
                        }
                    }
                }
                continue;
            }
            s.next()?;
            text_len += 1;
            if text_len > MAX_STATEMENT {
                return Err(s.err("CREATE TABLE too long"));
            }
            match c {
                b'\'' | b'"' | b'`' => s.skip_quoted(c)?,
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                b',' if depth == 0 => at_item = true,
                _ => {}
            }
        }
        skip_statement(s, None)?;
        self.columns.insert(name, cols);
        Ok(())
    }

    fn insert(
        &mut self,
        s: &mut Src<impl Read>,
        on_row: &mut impl FnMut(&Row) -> Result<(), LibError>,
    ) -> Result<u64, LibError> {
        // INSERT [IGNORE] [INTO] name [(cols)] VALUES (...), (...);
        let mut name = s.ident()?;
        for _ in 0..2 {
            let up = name.to_ascii_uppercase();
            if up == "IGNORE" || up == "INTO" || up == "LOW_PRIORITY" || up == "DELAYED" || up == "HIGH_PRIORITY" {
                name = s.ident()?;
            }
        }
        if name.eq_ignore_ascii_case("INTO") {
            name = s.ident()?;
        }
        s.skip_ws()?;
        let columns: Vec<String> = if s.peek()? == Some(b'(') {
            s.next()?;
            let mut cols = Vec::new();
            loop {
                cols.push(s.ident()?);
                if cols.len() > MAX_COLUMNS {
                    return Err(s.err("too many columns"));
                }
                s.skip_ws()?;
                match s.next()? {
                    Some(b',') => continue,
                    Some(b')') => break,
                    _ => return Err(s.err("bad column list")),
                }
            }
            cols
        } else {
            self.columns.get(&name).cloned().unwrap_or_default()
        };
        s.skip_ws()?;
        let kw = s.word()?.to_ascii_uppercase();
        if kw != "VALUES" && kw != "VALUE" {
            // INSERT ... SELECT and the like: not data.
            skip_statement(s, None)?;
            return Ok(0);
        }
        let wanted = (self.want)(&name);
        if !wanted {
            skip_statement(s, None)?;
            return Ok(0);
        }
        let mut rows = 0u64;
        let mut values: Vec<Option<String>> = Vec::with_capacity(columns.len());
        let mut scratch: Vec<u8> = Vec::new();
        loop {
            s.expect(b'(')?;
            values.clear();
            loop {
                s.skip_ws()?;
                let c = s.peek()?.ok_or_else(|| s.err("unterminated row"))?;
                let v = match c {
                    b'\'' | b'"' => {
                        s.next()?;
                        scratch.clear();
                        s.string(c, &mut scratch)?;
                        Some(bytes_to_string(&mut scratch))
                    }
                    b')' if values.is_empty() => {
                        break;
                    }
                    _ => {
                        let w = s.word()?;
                        if w.is_empty() {
                            return Err(s.err(&format!("unexpected '{}' in a row", c.escape_ascii())));
                        }
                        if w.eq_ignore_ascii_case("NULL") {
                            None
                        } else if w.starts_with('_') && matches!(s.peek()?, Some(b'\'')) {
                            // _utf8mb4'text' / _binary'...'
                            s.next()?;
                            scratch.clear();
                            s.string(b'\'', &mut scratch)?;
                            Some(bytes_to_string(&mut scratch))
                        } else {
                            Some(w)
                        }
                    }
                };
                values.push(v);
                if values.len() > MAX_COLUMNS {
                    return Err(s.err("too many values in a row"));
                }
                s.skip_ws()?;
                match s.next()? {
                    Some(b',') => continue,
                    Some(b')') => break,
                    Some(c) => return Err(s.err(&format!("expected ',' or ')' in a row, found '{}'", c.escape_ascii()))),
                    None => return Err(s.err("unterminated row")),
                }
            }
            if !columns.is_empty() && values.len() != columns.len() {
                return Err(s.err(&format!(
                    "a row of `{name}` has {} values for {} columns",
                    values.len(),
                    columns.len()
                )));
            }
            on_row(&Row { table: &name, columns: &columns, values: &values })?;
            rows += 1;
            s.skip_ws()?;
            match s.next()? {
                Some(b',') => continue,
                Some(b';') | None => break,
                Some(c) => return Err(s.err(&format!("expected ',' or ';' after a row, found '{}'", c.escape_ascii()))),
            }
        }
        Ok(rows)
    }
}

fn bytes_to_string(b: &mut Vec<u8>) -> String {
    match String::from_utf8(std::mem::take(b)) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

fn skip_line(s: &mut Src<impl Read>) -> Result<(), LibError> {
    while let Some(c) = s.next()? {
        if c == b'\n' {
            break;
        }
    }
    Ok(())
}

fn skip_comment(s: &mut Src<impl Read>) -> Result<(), LibError> {
    let mut star = false;
    loop {
        match s.next()? {
            None => return Err(s.err("unterminated comment")),
            Some(b'/') if star => return Ok(()),
            Some(c) => star = c == b'*',
        }
    }
}

/// Skip to the end of the statement (the `;` outside quotes).
fn skip_statement(s: &mut Src<impl Read>, _hint: Option<&str>) -> Result<(), LibError> {
    loop {
        match s.next()? {
            None | Some(b';') => return Ok(()),
            Some(c @ (b'\'' | b'"' | b'`')) => s.skip_quoted(c)?,
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(dump: &str, table: &str) -> Vec<Vec<Option<String>>> {
        let mut out = Vec::new();
        DumpReader::new(|t| t == table)
            .read(
                dump.as_bytes(),
                |r| {
                    out.push((0..r.len()).map(|i| r.at(i).map(str::to_string)).collect());
                    Ok(())
                },
                |_| true,
            )
            .unwrap();
        out
    }

    #[test]
    fn escapes_nulls_and_multi_row_inserts_with_crlf() {
        let dump = "-- comment\r\n/*!40101 SET NAMES utf8 */;\r\n\
            CREATE TABLE IF NOT EXISTS `t` (\r\n  `id` int(11) NOT NULL,\r\n  `name` varchar(50) DEFAULT NULL,\r\n  \
            PRIMARY KEY (`id`)\r\n) ENGINE=InnoDB;\r\n\
            INSERT INTO `t` (`id`, `name`) VALUES\r\n\t(1, 'It\\'s'),\r\n\t(2, NULL),\r\n\t(3, 'a\\\\b ''q'' \\\"x\\\" \\r\\n\\t\\0;),('),\r\n\t(-4, 'Café');\r\n\
            INSERT INTO `other` VALUES (9, 'skip; me');\r\n";
        let r = rows(dump, "t");
        assert_eq!(r.len(), 4);
        assert_eq!(r[0], [Some("1".into()), Some("It's".into())]);
        assert_eq!(r[1], [Some("2".into()), None]);
        assert_eq!(r[2][1].as_deref(), Some("a\\b 'q' \"x\" \r\n\t\0;),("));
        assert_eq!(r[3], [Some("-4".into()), Some("Café".into())]);
    }

    #[test]
    fn insert_without_column_list_uses_create_table() {
        let dump = "CREATE TABLE `u` (`a` int, `b` text, KEY `k` (`a`), CONSTRAINT `c` CHECK (`a` > 0));\n\
            INSERT INTO `u` VALUES (1,'x'),(2,'y');\n";
        let mut cols = Vec::new();
        let mut n = 0;
        DumpReader::new(|t| t == "u")
            .read(
                dump.as_bytes(),
                |r| {
                    cols = r.columns.to_vec();
                    assert_eq!(r.get("b"), Some(if n == 0 { "x" } else { "y" }));
                    n += 1;
                    Ok(())
                },
                |_| true,
            )
            .unwrap();
        assert_eq!(cols, ["a", "b"]);
        assert_eq!(n, 2);
    }

    #[test]
    fn malformed_input_is_an_error_not_a_panic() {
        for bad in [
            "INSERT INTO `t` (`a`) VALUES ('unterminated",
            "INSERT INTO `t` (`a`, `b`) VALUES (1);",
            "INSERT INTO `t` (`a`) VALUES (1) (2);",
            "INSERT INTO `t` (`a`) VALUES (@);",
            "/* never closed",
        ] {
            let r = DumpReader::new(|_| true).read(bad.as_bytes(), |_| Ok(()), |_| true);
            assert!(matches!(r, Err(LibError::Parse(_))), "{bad}: {r:?}");
        }
        // Random bytes: an error or nothing, never a panic.
        let mut x: u32 = 12345;
        for _ in 0..200 {
            let junk: Vec<u8> = (0..300)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    b"INSERT INTO `t` VALUES ('\\),;(NULL 1-*/`\"\n"[(x >> 16) as usize % 38]
                })
                .collect();
            let _ = DumpReader::new(|_| true).read(&junk[..], |_| Ok(()), |_| true);
        }
    }

    #[test]
    fn unwanted_tables_are_skipped_whole() {
        let dump = "INSERT INTO `a` VALUES ('x;y', 'it''s; ok');\nINSERT INTO `b` VALUES (1);\n";
        assert_eq!(rows(dump, "b"), [[Some("1".to_string())]]);
    }
}
