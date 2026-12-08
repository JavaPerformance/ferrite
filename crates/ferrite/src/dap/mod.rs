//! U7.6: a Debug Adapter Protocol server on the emulator (`ferrite --dap`,
//! docs/studio/DAP.md). Editors (VS Code, Neovim's nvim-dap, Zed) start
//! it, launch a game project (built here), a tape or a snapshot with its
//! `.fdbg`, and debug at source level in asm, C and BASIC.
//!
//! The debugging itself is M5's UI-free engine, the one the studio's
//! Source tab and the AI tools drive: `zxdb` (breakpoints by file:line
//! with conditions in the source language, data breakpoints, stepping by
//! line, the call stack through banked calls, typed variables) over
//! `zxc-debug`'s line maps, location lists and unwinder. This module only
//! maps requests to it and owns a headless machine:
//!
//! * `mod.rs`: the wire (Content-Length framing over stdin/stdout), the
//!   serve loop (a reader thread; the machine runs in slices between
//!   requests, paced at 50 frames a second or as fast as it goes);
//! * `adapter.rs`: the session and the requests;
//! * `launch.rs`: building or loading the program, running it to its
//!   start;
//! * `vars.rs`: scopes, variables, registers, evaluate, setVariable;
//! * `util.rs`: numbers, memory references, base64.
//!
//! JSON is written by hand with `serde_json` (no protocol crate).

mod adapter;
mod launch;
#[cfg(test)]
mod tests;
mod util;
mod vars;

use std::io::{BufRead, BufReader, Read, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::Value;

pub use adapter::Adapter;

/// Read one message: `Content-Length: N` headers, a blank line, N bytes of
/// JSON. `Ok(None)` at the end of the input.
pub fn read_message(r: &mut impl BufRead) -> std::io::Result<Option<Value>> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            if len.is_some() {
                break;
            }
            continue;
        }
        if let Some((k, v)) = t.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().ok();
        }
    }
    let mut body = vec![0u8; len.unwrap_or(0)];
    r.read_exact(&mut body)?;
    match serde_json::from_slice(&body) {
        Ok(v) => Ok(Some(v)),
        Err(e) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("not JSON: {e}"))),
    }
}

/// Write one message with its header.
pub fn write_message(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(v).map_err(std::io::Error::other)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

/// `ferrite --dap`: serve stdin/stdout until `disconnect` or the end of
/// stdin.
pub fn run_stdio() -> ExitCode {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match serve(stdin, &mut stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ferrite --dap: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The serve loop: requests from `input` (read on a thread of its own),
/// responses and events to `out`, the machine run in slices while it
/// runs. Returns after `disconnect` (or `terminate` and then the end of
/// input) or at the end of the input.
pub fn serve<R: Read + Send + 'static>(input: R, out: &mut impl Write) -> std::io::Result<()> {
    let (tx, rx) = mpsc::channel::<Value>();
    // The reader ends with the input; at a disconnect the process (or the
    // caller) leaves it blocked in its read, which owns nothing else.
    std::thread::Builder::new().name("dap-reader".into()).spawn(move || {
        let mut r = BufReader::new(input);
        while let Ok(Some(v)) = read_message(&mut r) {
            if tx.send(v).is_err() {
                break;
            }
        }
    })?;
    let mut a = Adapter::new();
    let mut next_frame = Instant::now();
    loop {
        let msg = if a.running() {
            let wait = next_frame.saturating_duration_since(Instant::now());
            match rx.recv_timeout(if a.realtime() { wait } else { Duration::ZERO }) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            }
        };
        if let Some(m) = msg {
            a.handle(&m);
        }
        if a.running() && Instant::now() >= next_frame {
            if a.realtime() {
                a.run_frames(1);
                next_frame += Duration::from_millis(20);
                // Behind by more than a few frames (a slow host, a long
                // request): start again from now rather than racing.
                if Instant::now().saturating_duration_since(next_frame) > Duration::from_millis(100) {
                    next_frame = Instant::now();
                }
            } else {
                a.run_for(Duration::from_millis(15));
                next_frame = Instant::now();
            }
        } else if !a.running() {
            next_frame = Instant::now();
        }
        for m in a.take_output() {
            write_message(out, &m)?;
        }
        if a.finished() {
            break;
        }
    }
    a.shutdown();
    for m in a.take_output() {
        let _ = write_message(out, &m);
    }
    Ok(())
}
