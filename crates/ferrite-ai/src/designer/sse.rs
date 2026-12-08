//! A Server-Sent Events parser (`event:` / `data:` lines, blank line ends
//! an event), fed with arbitrary byte chunks.

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: String,
}

/// One event: its name (`message` if none was given) and data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=nl).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.is_empty() {
                if !self.data.is_empty() || self.event.is_some() {
                    let data = std::mem::take(&mut self.data);
                    out.push(SseEvent {
                        event: self.event.take().unwrap_or_else(|| "message".into()),
                        data: data.strip_suffix('\n').unwrap_or(&data).to_string(),
                    });
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f.to_string(), v.strip_prefix(' ').unwrap_or(v).to_string()),
                None => (line.clone(), String::new()),
            };
            match field.as_str() {
                "event" => self.event = Some(value),
                "data" => {
                    self.data.push_str(&value);
                    self.data.push('\n');
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks() {
        let mut p = SseParser::default();
        let text = b"event: a\r\ndata: {\"x\":\ndata: 1}\r\n\r\n: comment\n\nevent: b\ndata: 2\n\n";
        let mut got = Vec::new();
        for c in text.chunks(3) {
            got.extend(p.feed(c));
        }
        assert_eq!(got, vec![SseEvent { event: "a".into(), data: "{\"x\":\n1}".into() }, SseEvent { event: "b".into(), data: "2".into() }]);
    }
}
