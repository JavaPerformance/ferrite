//! JSON-RPC 2.0 with LSP's base protocol (`Content-Length` headers) on
//! byte streams, written by hand on `serde_json::Value`.

use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// LSP error codes the server sends.
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const SERVER_NOT_INITIALIZED: i64 = -32002;
pub const REQUEST_FAILED: i64 = -32803;
pub const REQUEST_CANCELLED: i64 = -32800;

/// One message read: `Ok(None)` at the end of the stream. A body that is
/// not JSON comes back as `Err` with the parser's message (the stream
/// stays usable: the next message starts after it).
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Result<Value, String>>> {
    let mut len: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let l = line.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            if len.is_some() {
                break;
            }
            continue;
        }
        if let Some((k, v)) = l.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().ok();
        }
    }
    let mut body = vec![0; len.unwrap_or(0)];
    r.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body).map_err(|e| e.to_string())))
}

/// Writes whole messages; shared by the reader and the worker thread (a
/// message is never interleaved with another).
#[derive(Clone)]
pub struct Out(Arc<Mutex<Box<dyn Write + Send>>>);

impl Out {
    pub fn stdout() -> Out {
        Out(Arc::new(Mutex::new(Box::new(io::stdout()))))
    }

    pub fn send(&self, v: &Value) {
        let body = serde_json::to_vec(v).unwrap_or_default();
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // A closed stdout: the client is gone; `exit` or EOF ends us.
        let _ = write!(w, "Content-Length: {}\r\n\r\n", body.len()).and_then(|_| w.write_all(&body)).and_then(|_| w.flush());
    }

    pub fn respond(&self, id: &Value, result: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    pub fn error(&self, id: &Value, code: i64, message: &str) {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// A request to the client (its answer is read and ignored).
    pub fn request(&self, id: &str, method: &str, params: Value) {
        let mut m = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if !params.is_null() {
            m["params"] = params;
        }
        self.send(&m);
    }
}

/// A request id as a map key (`1` and `"1"` differ).
pub fn id_key(id: &Value) -> String {
    id.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let a = json!({"jsonrpc": "2.0", "id": 1, "method": "x", "params": {"s": "é"}});
        let body = serde_json::to_vec(&a).unwrap();
        let mut bytes = format!("Content-Length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n", body.len()).into_bytes();
        bytes.extend(&body);
        bytes.extend(b"Content-Length: 3\r\n\r\n{x}");
        let mut r = io::BufReader::new(&bytes[..]);
        assert_eq!(read_message(&mut r).unwrap().unwrap().unwrap(), a);
        assert!(read_message(&mut r).unwrap().unwrap().is_err());
        assert!(read_message(&mut r).unwrap().is_none());
    }
}
