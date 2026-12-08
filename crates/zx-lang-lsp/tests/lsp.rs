//! Scripted LSP sessions with the real `zx-lang-server` binary, on copies
//! of the Game Kit's demo projects (asm, C, BASIC) in a scratch folder:
//! each feature's answer, an edit followed by its diagnostics, a rename
//! across files and languages, cancellation, a slow request that does not
//! hold up edits, and 200 rapid changes to a 10,000-line file whose last
//! diagnostics equal a fresh check. Every server is shut down (or killed)
//! before its test ends.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const SERVER: &str = env!("CARGO_BIN_EXE_zx-lang-server");
const WAIT: Duration = Duration::from_secs(30);

fn games() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games")
}

/// A scratch folder, removed when the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            // The demos' build outputs are not sources.
            if e.file_name() != "build" {
                copy_dir(&src, &dst);
            }
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A copy of `games/kit` (its demos inside) in a scratch folder.
fn kit_copy(tag: &str) -> Scratch {
    let root = std::env::temp_dir().join(format!("zx-lang-lsp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy_dir(&games().join("kit"), &root.join("kit"));
    Scratch(root)
}

fn uri(p: &Path) -> String {
    format!("file://{}", p.display()).replace(' ', "%20")
}

/// The LSP position of the `nth` `needle` in `text`, `delta` characters
/// on (ASCII lines: UTF-16 columns are characters).
fn at(text: &str, needle: &str, nth: usize, delta: u32) -> Value {
    let off = text.match_indices(needle).nth(nth).unwrap_or_else(|| panic!("'{needle}' #{nth}")).0;
    let line = text[..off].matches('\n').count();
    let ls = text[..off].rfind('\n').map_or(0, |i| i + 1);
    json!({ "line": line, "character": text[ls..off].chars().count() as u32 + delta })
}

/// Apply LSP text edits (one file, ASCII) to a text.
fn apply(text: &str, edits: &[Value]) -> String {
    let off = |p: &Value| {
        let (l, c) = (p["line"].as_u64().unwrap() as usize, p["character"].as_u64().unwrap() as usize);
        text.split_inclusive('\n').take(l).map(str::len).sum::<usize>() + c
    };
    let mut es: Vec<(usize, usize, String)> = edits.iter().map(|e| (off(&e["range"]["start"]), off(&e["range"]["end"]), e["newText"].as_str().unwrap().to_string())).collect();
    es.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut t = text.to_string();
    for (a, b, n) in es {
        t.replace_range(a..b, &n);
    }
    t
}

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    next: i64,
    backlog: Vec<Value>,
}

fn default_caps() -> Value {
    json!({
        "textDocument": {
            "hover": { "contentFormat": ["markdown", "plaintext"] },
            "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
            "signatureHelp": { "signatureInformation": { "parameterInformation": { "labelOffsetSupport": true } } }
        },
        "workspace": { "inlayHint": { "refreshSupport": true } }
    })
}

impl Client {
    fn spawn(cache: &Path) -> Client {
        let mut child = Command::new(SERVER)
            .env("ZX_LANG_SERVER_DEBUG", "1")
            .env("ZX_LANG_SERVER_CACHE", cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("zx-lang-server");
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let l = line.trim();
                    if l.is_empty() {
                        break;
                    }
                    if let Some(v) = l.strip_prefix("Content-Length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                if r.read_exact(&mut body).is_err() {
                    return;
                }
                if tx.send(serde_json::from_slice::<Value>(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let stdin = child.stdin.take();
        Client { child, stdin, rx, next: 0, backlog: Vec::new() }
    }

    /// A server, initialized with `caps` for the folder `root`.
    fn start(root: &Path, caps: Value) -> (Client, Value) {
        let mut c = Client::spawn(&root.join("cache"));
        let init = c.request("initialize", json!({ "processId": null, "rootUri": uri(root), "capabilities": caps }));
        c.notify("initialized", json!({}));
        (c, init)
    }

    fn send(&mut self, v: &Value) {
        let body = serde_json::to_vec(v).unwrap();
        let w = self.stdin.as_mut().unwrap();
        write!(w, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        w.write_all(&body).unwrap();
        w.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn start_request(&mut self, method: &str, params: Value) -> i64 {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    fn next_message(&mut self, until: Instant) -> Option<Value> {
        match self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// The first message (kept back or new) that `f` accepts.
    fn wait_for(&mut self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.backlog.iter().position(&f) {
            return self.backlog.remove(i);
        }
        let until = Instant::now() + WAIT;
        while let Some(m) = self.next_message(until) {
            if f(&m) {
                return m;
            }
            self.backlog.push(m);
        }
        panic!("no {what} in {WAIT:?}; kept back: {:#?}", self.backlog.iter().map(|m| m.get("method").cloned().unwrap_or(m["id"].clone())).collect::<Vec<_>>());
    }

    /// The whole answer (result or error) to request `id`.
    fn response(&mut self, id: i64) -> Value {
        self.wait_for(&format!("answer to {id}"), |m| m.get("method").is_none() && m["id"] == json!(id))
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.start_request(method, params);
        let r = self.response(id);
        assert!(r.get("error").is_none(), "{method}: {r}");
        r["result"].clone()
    }

    /// The next diagnostics published for `uri` (at `version`, if given).
    fn diagnostics(&mut self, uri: &str, version: Option<i64>) -> Vec<Value> {
        let m = self.wait_for(&format!("diagnostics of {uri} v{version:?}"), |m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri && version.is_none_or(|v| m["params"]["version"] == json!(v))
        });
        m["params"]["diagnostics"].as_array().cloned().unwrap_or_default()
    }

    fn open(&mut self, path: &Path, lang: &str) -> (String, String) {
        let text = std::fs::read_to_string(path).unwrap();
        let u = uri(path);
        self.notify("textDocument/didOpen", json!({ "textDocument": { "uri": u, "languageId": lang, "version": 1, "text": text } }));
        (u, text)
    }

    fn change_all(&mut self, uri: &str, version: i64, text: &str) {
        self.notify("textDocument/didChange", json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": text }] }));
    }

    fn change(&mut self, uri: &str, version: i64, start: Value, end: Value, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "range": { "start": start, "end": end }, "text": text }] }),
        );
    }

    /// `shutdown`, `exit`: the server's exit code.
    fn finish(mut self) -> i32 {
        let r = self.request("shutdown", Value::Null);
        assert!(r.is_null());
        self.notify("exit", Value::Null);
        self.wait_exit()
    }

    fn wait_exit(&mut self) -> i32 {
        drop(self.stdin.take());
        let t0 = Instant::now();
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code().unwrap_or(-1);
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "the server did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // A failed test leaves no server behind.
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn errors(ds: &[Value]) -> Vec<&Value> {
    ds.iter().filter(|d| d["severity"] == 1).collect()
}

fn td(u: &str) -> Value {
    json!({ "uri": u })
}

// ------------------------------------------------------------ C

#[test]
fn c_session() {
    let s = kit_copy("c");
    let dir = s.0.join("kit/demo-c");
    let (mut c, init) = Client::start(&s.0.join("kit"), default_caps());
    let caps = &init["capabilities"];
    assert_eq!(caps["positionEncoding"], "utf-16");
    assert_eq!(caps["textDocumentSync"]["change"], 2);
    assert_eq!(caps["renameProvider"]["prepareProvider"], true);
    let (u, text) = c.open(&dir.join("main.c"), "c");
    assert_eq!(c.diagnostics(&u, Some(1)), Vec::<Value>::new());

    // Hover: a Kit routine's `;@` contract.
    let call = at(&text, "kit_spr_set(slot", 0, 3);
    let h = c.request("textDocument/hover", json!({ "textDocument": td(&u), "position": call }));
    let v = h["contents"]["value"].as_str().unwrap();
    assert_eq!(h["contents"]["kind"], "markdown");
    assert!(v.contains("spr_set(A=slot:u8") && v.contains("cost 225..312"), "{v}");
    assert_eq!(h["range"]["start"]["character"], 8);

    // Signature help: the second parameter after the first comma.
    let sig = c.request("textDocument/signatureHelp", json!({ "textDocument": td(&u), "position": at(&text, "kit_spr_set(slot, x", 0, 18) }));
    let s0 = &sig["signatures"][0];
    let label = s0["label"].as_str().unwrap();
    assert_eq!(sig["activeParameter"], 1);
    let p1 = &s0["parameters"][1]["label"];
    assert_eq!(&label[p1[0].as_u64().unwrap() as usize..p1[1].as_u64().unwrap() as usize], "uint8_t x");
    assert!(s0["documentation"]["value"].as_str().unwrap().contains("clobbers: AF"));

    // Completion after `->`: the struct's fields, replacing the word.
    let comp = c.request(
        "textDocument/completion",
        json!({ "textDocument": td(&u), "position": at(&text, "s->x = x", 0, 3), "context": { "triggerKind": 2, "triggerCharacter": ">" } }),
    );
    let items = comp["items"].as_array().unwrap();
    let x = items.iter().find(|i| i["label"] == "x").expect("field x");
    assert_eq!(x["kind"], 5);
    assert!(x["detail"].as_str().unwrap().contains("uint8_t"));
    assert_eq!(x["textEdit"]["newText"], "x");
    // `>` of a comparison opens nothing.
    let none = c.request(
        "textDocument/completion",
        json!({ "textDocument": td(&u), "position": at(&text, "s->x < 238", 0, 6), "context": { "triggerKind": 2, "triggerCharacter": ">" } }),
    );
    assert_eq!(none["items"], json!([]));

    // Definition: the asm routine first, then the binding in kit.h (a
    // generated file, written to the cache).
    let defs = c.request("textDocument/definition", json!({ "textDocument": td(&u), "position": call }));
    let defs = defs.as_array().unwrap();
    assert!(defs[0]["uri"].as_str().unwrap().ends_with("/kit/sprites.asm"), "{defs:?}");
    let sprites = std::fs::read_to_string(s.0.join("kit/sprites.asm")).unwrap();
    assert_eq!(sprites.lines().nth(defs[0]["range"]["start"]["line"].as_u64().unwrap() as usize).unwrap().split(':').next(), Some("spr_set"));
    let kit_h = defs.iter().find(|d| d["uri"].as_str().unwrap().ends_with("build/include/kit.h")).expect("kit.h");
    let kit_h_uri = kit_h["uri"].as_str().unwrap().to_string();
    let kit_h_path = PathBuf::from(kit_h_uri.strip_prefix("file://").unwrap());
    assert!(kit_h_path.starts_with(s.0.join("kit/cache")), "{kit_h_path:?}");
    let kit_h_text = std::fs::read_to_string(&kit_h_path).unwrap();
    assert!(kit_h_text.lines().nth(kit_h["range"]["start"]["line"].as_u64().unwrap() as usize).unwrap().contains("kit_spr_set"));
    // A type of kit.h, and the generated file opened in the editor: it
    // maps back to the project's (hover works there, no overlay).
    let t = c.request("textDocument/definition", json!({ "textDocument": td(&u), "position": at(&text, "kit_sfx_step", 0, 3) }));
    assert_eq!(t[0]["uri"], kit_h_uri.as_str());
    c.notify("textDocument/didOpen", json!({ "textDocument": { "uri": kit_h_uri, "languageId": "c", "version": 1, "text": kit_h_text } }));
    let h2 = c.request("textDocument/hover", json!({ "textDocument": td(&kit_h_uri), "position": at(&kit_h_text, "kit_spr_set", 0, 2) }));
    assert!(h2["contents"]["value"].as_str().unwrap().contains("spr_set"), "{h2}");

    // References: the global's definition and its use.
    let refs = c.request("textDocument/references", json!({ "textDocument": td(&u), "position": at(&text, "ticks", 0, 1), "context": { "includeDeclaration": true } }));
    assert_eq!(refs.as_array().unwrap().len(), 2, "{refs}");
    let refs = c.request("textDocument/references", json!({ "textDocument": td(&u), "position": at(&text, "ticks", 0, 1), "context": { "includeDeclaration": false } }));
    assert_eq!(refs.as_array().unwrap().len(), 1, "{refs}");

    // Symbols: the outline (functions with their locals inside).
    let syms = c.request("textDocument/documentSymbol", json!({ "textDocument": td(&u) }));
    let draw = syms.as_array().unwrap().iter().find(|s| s["name"] == "draw_map").expect("draw_map");
    assert_eq!(draw["kind"], 12);
    assert!(draw["children"].as_array().is_some_and(|k| k.iter().any(|k| k["name"] == "map")), "{draw}");
    let ws = c.request("workspace/symbol", json!({ "query": "random_dir" }));
    assert!(ws.as_array().unwrap().iter().any(|s| s["name"] == "random_dir" && s["location"]["uri"] == u.as_str()), "{ws}");
    let ws = c.request("workspace/symbol", json!({ "query": "spr_set" }));
    assert!(ws.as_array().unwrap().iter().any(|s| s["name"] == "spr_set" && s["location"]["uri"].as_str().unwrap().ends_with("kit/sprites.asm")), "{ws}");

    // An edit: a misspelt call, its error (at the new version), the quick
    // fix, and the fix applied.
    let at_call = at(&text, "random_dir();", 0, 8);
    let end = json!({ "line": at_call["line"], "character": at_call["character"].as_u64().unwrap() + 1 });
    c.change(&u, 2, at_call.clone(), end, "");
    let text2 = text.replacen("random_dir();", "random_dr();", 1);
    let ds = c.diagnostics(&u, Some(2));
    let e = errors(&ds);
    assert_eq!(e.len(), 1, "{ds:?}");
    assert!(e[0]["message"].as_str().unwrap().contains("random_dr"), "{ds:?}");
    assert_eq!(e[0]["source"], "zx-lang/c");
    let acts = c.request("textDocument/codeAction", json!({ "textDocument": td(&u), "range": e[0]["range"], "context": { "diagnostics": [e[0]] } }));
    let fix = acts.as_array().unwrap().iter().find(|a| a["title"].as_str().unwrap().contains("random_dir")).unwrap_or_else(|| panic!("{acts}"));
    assert_eq!(fix["kind"], "quickfix");
    assert_eq!(fix["isPreferred"], true);
    let fixed = apply(&text2, fix["edit"]["changes"][u.as_str()].as_array().unwrap());
    assert_eq!(fixed, text);
    c.change_all(&u, 3, &fixed);
    assert_eq!(errors(&c.diagnostics(&u, Some(3))).len(), 0);

    // T-states: C lines have them after a build; a save builds and asks
    // the editor to refresh its inlay hints.
    let range = json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 400, "character": 0 } });
    assert_eq!(c.request("textDocument/inlayHint", json!({ "textDocument": td(&u), "range": range })), json!([]));
    c.notify("textDocument/didSave", json!({ "textDocument": td(&u) }));
    c.wait_for("inlay hint refresh", |m| m["method"] == "workspace/inlayHint/refresh");
    let hints = c.request("textDocument/inlayHint", json!({ "textDocument": td(&u), "range": range }));
    let hints = hints.as_array().unwrap();
    assert!(hints.len() > 10, "{hints:?}");
    assert!(hints.iter().all(|h| h["label"].as_str().unwrap().ends_with(" T")));
    assert!(hints[0]["tooltip"].as_str().unwrap().contains("From the last build"));
    // The build is in memory: nothing written into the project.
    assert!(!dir.join("build").exists());
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ asm

#[test]
fn asm_session() {
    let s = kit_copy("asm");
    let dir = s.0.join("kit/demo");
    let (mut c, _) = Client::start(&s.0.join("kit"), default_caps());
    let (u, text) = c.open(&dir.join("main.asm"), "zx-asm");
    assert_eq!(c.diagnostics(&u, Some(1)), Vec::<Value>::new());

    // An instruction's T-states on hover and as inlay hints.
    let h = c.request("textDocument/hover", json!({ "textDocument": td(&u), "position": at(&text, "djnz .ball", 0, 1) }));
    let v = h["contents"]["value"].as_str().unwrap();
    assert!(v.contains("13/8"), "{v}");
    let hints = c.request("textDocument/inlayHint", json!({ "textDocument": td(&u), "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 1000, "character": 0 } } }));
    let djnz = at(&text, "djnz .ball", 0, 0)["line"].clone();
    let hd = hints.as_array().unwrap().iter().find(|h| h["position"]["line"] == djnz).expect("a hint on the djnz line");
    assert_eq!(hd["label"], "13/8 T");
    let line_len = text.lines().nth(djnz.as_u64().unwrap() as usize).unwrap().len();
    assert_eq!(hd["position"]["character"], line_len);

    // Completion of a call's operand: the Kit's routines (this demo
    // includes the Kit's files, so they are the project's labels).
    let comp = c.request("textDocument/completion", json!({ "textDocument": td(&u), "position": at(&text, "call spr_set", 0, 8) }));
    let it = comp["items"].as_array().unwrap().iter().find(|i| i["label"] == "spr_set").expect("spr_set");
    assert!(it["kind"] == 3 || it["kind"] == 18, "{it}");
    assert!(it["textEdit"]["range"]["start"]["character"] == 13, "{it}");
    // Signature help on `call spr_set`: the contract.
    let sig = c.request("textDocument/signatureHelp", json!({ "textDocument": td(&u), "position": at(&text, "call spr_set", 0, 10) }));
    assert!(sig["signatures"][0]["label"].as_str().unwrap().starts_with("spr_set("), "{sig}");
    // Definition in the Kit beside the game.
    let d = c.request("textDocument/definition", json!({ "textDocument": td(&u), "position": at(&text, "call spr_set", 0, 7) }));
    assert!(d[0]["uri"].as_str().unwrap().ends_with("/kit/sprites.asm"));
    // Outline: routines holding their local labels.
    let syms = c.request("textDocument/documentSymbol", json!({ "textDocument": td(&u) }));
    let mb = syms.as_array().unwrap().iter().find(|s| s["name"] == "move_balls").expect("move_balls");
    assert!(mb["children"].as_array().unwrap().iter().any(|k| k["name"] == ".b" || k["name"] == "b" || k["name"].as_str().unwrap().ends_with(".b")), "{mb}");

    // The Kit's module opened from the game: it belongs to the game's
    // project (beside it), so its labels resolve.
    let (ku, ktext) = c.open(&s.0.join("kit/sprites.asm"), "zx-asm");
    let kd = c.diagnostics(&ku, Some(1));
    assert_eq!(errors(&kd).len(), 0, "{kd:?}");
    let r = c.request("textDocument/references", json!({ "textDocument": td(&ku), "position": at(&ktext, "spr_set:", 1, 2), "context": { "includeDeclaration": true } }));
    assert!(r.as_array().unwrap().iter().any(|l| l["uri"] == u.as_str()), "{r}");

    // An edit with an unknown name: its error, then undone.
    let p = at(&text, "call spr_set", 0, 5);
    let end = json!({ "line": p["line"], "character": p["character"].as_u64().unwrap() + 7 });
    c.change(&u, 2, p.clone(), end, "spr_sett");
    let ds = c.diagnostics(&u, Some(2));
    assert!(errors(&ds).iter().any(|d| d["message"].as_str().unwrap().contains("spr_sett")), "{ds:?}");
    let acts = c.request("textDocument/codeAction", json!({ "textDocument": td(&u), "range": { "start": p, "end": p } }));
    assert!(acts.as_array().unwrap().iter().any(|a| a["title"].as_str().unwrap().contains("spr_set")), "{acts} {p} {ds:?}");
    c.change_all(&u, 3, &text);
    assert_eq!(errors(&c.diagnostics(&u, Some(3))).len(), 0);
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ BASIC

#[test]
fn basic_session() {
    let s = kit_copy("bas");
    let dir = s.0.join("kit/demo-bas");
    let (mut c, _) = Client::start(&s.0.join("kit"), default_caps());
    let (u, text) = c.open(&dir.join("main.bas"), "zx-basic");
    let ds = c.diagnostics(&u, Some(1));
    assert_eq!(errors(&ds).len(), 0, "{ds:?}");

    let h = c.request("textDocument/hover", json!({ "textDocument": td(&u), "position": at(&text, "moveShip(kit_spr", 0, 2) }));
    assert!(h["contents"]["value"].as_str().unwrap().contains("SUB moveShip"), "{h}");
    // TYPE fields after `.`.
    let comp = c.request("textDocument/completion", json!({ "textDocument": td(&u), "position": at(&text, "s.x < 238", 0, 2), "context": { "triggerKind": 2, "triggerCharacter": "." } }));
    let labels: Vec<&str> = comp["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
    assert!(labels.contains(&"x") && labels.contains(&"y"), "{labels:?}");
    let sig = c.request("textDocument/signatureHelp", json!({ "textDocument": td(&u), "position": at(&text, "moveShip(kit_spr", 0, 9) }));
    assert!(sig["signatures"][0]["label"].as_str().unwrap().to_uppercase().starts_with("SUB MOVESHIP("), "{sig}");
    assert_eq!(sig["activeParameter"], 0);

    // Rename a FUNCTION: prepare, then the edits (definition and calls).
    let pos = at(&text, "randomDir()", 1, 2);
    let prep = c.request("textDocument/prepareRename", json!({ "textDocument": td(&u), "position": pos }));
    assert_eq!(prep["placeholder"], "randomDir");
    let we = c.request("textDocument/rename", json!({ "textDocument": td(&u), "position": pos, "newName": "pickDir" }));
    let edits = we["changes"][u.as_str()].as_array().unwrap();
    assert_eq!(edits.len(), text.matches("randomDir").count(), "{we}");
    let renamed = apply(&text, edits);
    assert_eq!(renamed, text.replace("randomDir", "pickDir"));
    c.change_all(&u, 2, &renamed);
    assert_eq!(errors(&c.diagnostics(&u, Some(2))).len(), 0);
    // A field that is not there.
    let bad = renamed.replacen("kit_spr(i).x = x", "kit_spr(i).q = x", 1);
    c.change_all(&u, 3, &bad);
    let ds = c.diagnostics(&u, Some(3));
    assert!(!errors(&ds).is_empty(), "{ds:?}");
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ rename

#[test]
fn rename_across_files_and_languages() {
    let s = kit_copy("rename");
    let dir = s.0.join("kit/demo-c");
    // A routine of the game's own asm with a contract, called from C
    // through the generated asm.h.
    let data = std::fs::read_to_string(dir.join("data.asm")).unwrap()
        + "\n;@ flash_border(A=colour:u8)\n;@   cost 21\nflash_border:\n        out ($fe),a\n        ret\n";
    std::fs::write(dir.join("data.asm"), &data).unwrap();
    let main = std::fs::read_to_string(dir.join("main.c")).unwrap().replacen("    kit_setup();", "    kit_setup();\n    flash_border(2);", 1);
    std::fs::write(dir.join("main.c"), &main).unwrap();

    let (mut c, _) = Client::start(&dir, default_caps());
    let (mu, mtext) = c.open(&dir.join("main.c"), "c");
    let (du, dtext) = c.open(&dir.join("data.asm"), "zx-asm");
    assert_eq!(errors(&c.diagnostics(&mu, Some(1))).len(), 0);
    assert_eq!(errors(&c.diagnostics(&du, Some(1))).len(), 0);

    let pos = at(&mtext, "flash_border(2)", 0, 3);
    let refs = c.request("textDocument/references", json!({ "textDocument": td(&mu), "position": pos, "context": { "includeDeclaration": true } }));
    assert!(refs.as_array().unwrap().iter().any(|l| l["uri"] == du.as_str()), "{refs}");
    let prep = c.request("textDocument/prepareRename", json!({ "textDocument": td(&mu), "position": pos }));
    assert_eq!(prep["placeholder"], "flash_border");
    // Conflicts and Kit names are refused with the reason.
    let id = c.start_request("textDocument/rename", json!({ "textDocument": td(&mu), "position": pos, "newName": "draw_map" }));
    let r = c.response(id);
    assert!(r["error"]["message"].as_str().unwrap().contains("already defined"), "{r}");
    let id = c.start_request("textDocument/prepareRename", json!({ "textDocument": td(&mu), "position": at(&mtext, "kit_setup()", 0, 4) }));
    let r = c.response(id);
    assert!(r["error"]["message"].as_str().unwrap().contains("Game Kit's API"), "{r}");

    let we = c.request("textDocument/rename", json!({ "textDocument": td(&mu), "position": pos, "newName": "border_flash" }));
    let ch = we["changes"].as_object().unwrap();
    assert_eq!(ch.len(), 2, "only main.c and data.asm: {we}");
    let m2 = apply(&mtext, ch[&mu].as_array().unwrap());
    let d2 = apply(&dtext, ch[&du].as_array().unwrap());
    assert_eq!(m2, mtext.replace("flash_border", "border_flash"));
    assert_eq!(d2, dtext.replace("flash_border", "border_flash"));
    // The client applies it, saves both: the project builds again.
    std::fs::write(dir.join("main.c"), &m2).unwrap();
    std::fs::write(dir.join("data.asm"), &d2).unwrap();
    c.change_all(&du, 2, &d2);
    c.change_all(&mu, 2, &m2);
    c.notify("textDocument/didSave", json!({ "textDocument": td(&du) }));
    c.notify("textDocument/didSave", json!({ "textDocument": td(&mu) }));
    c.wait_for("main.c without errors", |m| {
        m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == mu.as_str() && m["params"]["version"] == 2 && m["params"]["diagnostics"].as_array().unwrap().iter().all(|d| d["severity"] != 1)
    });
    c.wait_for("the build's refresh", |m| m["method"] == "workspace/inlayHint/refresh");
    let mut p = zx_lang::Project::open(&dir);
    let b = p.build();
    assert!(b.ok, "{}: {:?}", b.summary, b.diagnostics);
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ requests

#[test]
fn cancellation_and_a_slow_request() {
    let s = kit_copy("cancel");
    let dir = s.0.join("kit/demo-c");
    let (mut c, _) = Client::start(&dir, default_caps());
    let (u, text) = c.open(&dir.join("main.c"), "c");
    c.diagnostics(&u, Some(1));

    // A request cancelled while it runs, and one cancelled before it
    // starts: both answered RequestCancelled, at once.
    let t0 = Instant::now();
    let slow = c.start_request("zxLang/debugSleep", json!({ "ms": 5000 }));
    let hover = c.start_request("textDocument/hover", json!({ "textDocument": td(&u), "position": at(&text, "ticks", 1, 1) }));
    c.notify("$/cancelRequest", json!({ "id": hover }));
    std::thread::sleep(Duration::from_millis(100));
    c.notify("$/cancelRequest", json!({ "id": slow }));
    let r = c.response(slow);
    assert_eq!(r["error"]["code"], -32800, "{r}");
    assert!(t0.elapsed() < Duration::from_millis(2000), "{:?}", t0.elapsed());
    assert_eq!(c.response(hover)["error"]["code"], -32800);
    // Unknown methods.
    let id = c.start_request("textDocument/formatting", json!({ "textDocument": td(&u) }));
    assert_eq!(c.response(id)["error"]["code"], -32601);

    // Edits while a slow request runs: taken at once (the reader applies
    // them); requests after them see the new text; the diagnostics are
    // of the last version.
    let slow = c.start_request("zxLang/debugSleep", json!({ "ms": 700 }));
    let t1 = Instant::now();
    let mut t = text.clone();
    for (i, v) in (2..=51).enumerate() {
        let p = at(&t, "uint16_t ticks;", 0, 15);
        c.change(&u, v, p.clone(), p, if i == 49 { " int oops = nosuch;" } else { "" });
        if i == 49 {
            t = t.replacen("uint16_t ticks;", "uint16_t ticks; int oops = nosuch;", 1);
        }
    }
    let sent = t1.elapsed();
    let h = c.start_request("textDocument/hover", json!({ "textDocument": td(&u), "position": at(&t, "oops", 0, 1) }));
    let r = c.response(slow);
    assert_eq!(r["result"]["slept"], 700);
    let hv = c.response(h);
    assert!(hv["result"]["contents"]["value"].as_str().unwrap().contains("oops"), "{hv}");
    let ds = c.diagnostics(&u, Some(51));
    assert!(errors(&ds).iter().any(|d| d["message"].as_str().unwrap().contains("nosuch")), "{ds:?}");
    eprintln!("50 edits sent in {sent:?} while a 700 ms request ran; diagnostics of v51 {:?} after the first edit", t1.elapsed());
    assert!(sent < Duration::from_millis(300));
    assert_eq!(c.finish(), 0);
}

#[test]
fn ten_thousand_lines_two_hundred_changes() {
    let s = kit_copy("stress");
    let dir = s.0.join("kit/demo");
    // 10,000 lines: a label every 4 lines.
    let mut text = String::new();
    for i in 0..10_000 {
        if i % 4 == 0 {
            text.push_str(&format!("r{i}:    ld a,{}\n", i % 256));
        } else {
            text.push_str(&format!("        add a,{}\n", i % 7));
        }
    }
    std::fs::write(dir.join("big.asm"), &text).unwrap();
    let (mut c, _) = Client::start(&dir, default_caps());
    let (u, _) = c.open(&dir.join("big.asm"), "zx-asm");
    let first = c.diagnostics(&u, Some(1));
    assert_eq!(errors(&first).len(), 0, "{:?}", &first[..first.len().min(3)]);

    // 200 changes, as fast as they can be written: every third an unknown
    // name, the others other instructions; lines all over the file.
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let t0 = Instant::now();
    for k in 0..200u32 {
        let l = 4 * ((k * 37) % 2500) + 1;
        let new = if k % 3 == 0 { format!("        ld a,undef_{k}") } else { format!("        ld b,{}", k % 256) };
        let end = lines[l as usize].len();
        c.change(&u, 2 + k as i64, json!({ "line": l, "character": 0 }), json!({ "line": l, "character": end }), &new);
        lines[l as usize] = new;
    }
    let sent = t0.elapsed();
    let last = c.diagnostics(&u, Some(201));
    let took = t0.elapsed();
    let final_text = lines.join("\n") + "\n";

    // A fresh check of the final text.
    let mut p = zx_lang::Project::open(&dir);
    p.set_text("big.asm", &final_text);
    let fresh: Vec<Value> = p
        .check("big.asm")
        .into_iter()
        .filter(|d| d.path == "big.asm")
        .map(|d| {
            json!({
                "range": { "start": { "line": d.span.start.line, "character": d.span.start.col }, "end": { "line": d.span.end.line, "character": d.span.end.col } },
                "severity": if d.severity == zx_lang::Severity::Error { 1 } else { 2 },
                "message": d.message,
            })
        })
        .collect();
    let got: Vec<Value> = last.iter().map(|d| json!({ "range": d["range"], "severity": d["severity"], "message": d["message"] })).collect();
    assert_eq!(errors(&got).len(), 67);
    assert_eq!(got, fresh);
    eprintln!("200 changes to 10,000 lines sent in {sent:?}; the last version's diagnostics ({} errors) {took:?} after the first change", got.len());
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ files without a project

#[test]
fn files_outside_a_project_and_untitled() {
    let s = kit_copy("loose");
    let lone = s.0.join("lone");
    std::fs::create_dir_all(&lone).unwrap();
    std::fs::write(lone.join("lone.c"), "#include \"kit.h\"\n#include \"asm.h\"\nvoid f(void) { kit_setup(); }\n").unwrap();
    let (mut c, _) = Client::start(&lone, default_caps());
    let (u, _) = c.open(&lone.join("lone.c"), "c");
    let ds = c.diagnostics(&u, Some(1));
    assert!(ds[0]["message"].as_str().unwrap().starts_with("kit.h, asm.h: this file is not in a game project"), "{ds:?}");

    let text = "#include \"kit.h\"\nvoid f(void) { kit_setup(); }\n";
    c.notify("textDocument/didOpen", json!({ "textDocument": { "uri": "untitled:Untitled-1", "languageId": "c", "version": 1, "text": text } }));
    let ds = c.diagnostics("untitled:Untitled-1", Some(1));
    assert!(ds[0]["message"].as_str().unwrap().starts_with("kit.h: an untitled text has no game project"), "{ds:?}");

    let asm = "start:  ld b,8\n.loop:  djnz .loop\n        ret\n";
    c.notify("textDocument/didOpen", json!({ "textDocument": { "uri": "untitled:Untitled-2", "languageId": "zx-asm", "version": 1, "text": asm } }));
    assert_eq!(c.diagnostics("untitled:Untitled-2", Some(1)), Vec::<Value>::new());
    let hints = c.request("textDocument/inlayHint", json!({ "textDocument": td("untitled:Untitled-2"), "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 0 } } }));
    let labels: Vec<&str> = hints.as_array().unwrap().iter().map(|h| h["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["7 T", "13/8 T", "10 T"]);
    let d = c.request("textDocument/definition", json!({ "textDocument": td("untitled:Untitled-2"), "position": { "line": 1, "character": 15 } }));
    assert_eq!(d[0]["uri"], "untitled:Untitled-2");
    assert_eq!(d[0]["range"]["start"], json!({ "line": 1, "character": 0 }));
    c.notify("textDocument/didClose", json!({ "textDocument": td("untitled:Untitled-2") }));
    assert_eq!(c.diagnostics("untitled:Untitled-2", None), Vec::<Value>::new());
    assert_eq!(c.finish(), 0);
}

// ------------------------------------------------------------ the protocol

#[test]
fn protocol_encodings_and_lifecycle() {
    let s = kit_copy("proto");
    // Before initialize: refused.
    let mut c = Client::spawn(&s.0.join("cache"));
    let id = c.start_request("textDocument/hover", json!({}));
    assert_eq!(c.response(id)["error"]["code"], -32002);
    // `exit` without `shutdown`: exit code 1.
    c.notify("exit", Value::Null);
    assert_eq!(c.wait_exit(), 1);

    // UTF-16 (the default) and UTF-32 (offered): the same word after an
    // emoji (two UTF-16 units, one character).
    let text = "int zz;\nint f(void) { /* \u{1F600} */ return zz; }\n";
    let col_chars = text.lines().nth(1).unwrap().chars().position(|c| c == 'z').unwrap() as u64;
    for (offer, col) in [(json!(["utf-16"]), col_chars + 1), (json!(["utf-32", "utf-16"]), col_chars)] {
        let mut caps = default_caps();
        caps["general"] = json!({ "positionEncodings": offer });
        let (mut c, init) = Client::start(&s.0, caps);
        assert_eq!(init["capabilities"]["positionEncoding"], if col == col_chars { "utf-32" } else { "utf-16" });
        c.notify("textDocument/didOpen", json!({ "textDocument": { "uri": "untitled:u", "languageId": "c", "version": 1, "text": text } }));
        c.diagnostics("untitled:u", Some(1));
        let h = c.request("textDocument/hover", json!({ "textDocument": td("untitled:u"), "position": { "line": 1, "character": col + 1 } }));
        assert_eq!(h["range"]["start"], json!({ "line": 1, "character": col }), "{h}");
        // An incremental change after the emoji, in the client's units.
        c.change("untitled:u", 2, json!({ "line": 1, "character": col }), json!({ "line": 1, "character": col + 2 }), "yy");
        let ds = c.diagnostics("untitled:u", Some(2));
        assert!(errors(&ds).iter().any(|d| d["message"].as_str().unwrap().contains("yy") && d["range"]["start"]["character"] == col), "{ds:?}");
        // After shutdown: requests are refused; exit is clean.
        assert!(c.request("shutdown", Value::Null).is_null());
        let id = c.start_request("textDocument/hover", json!({ "textDocument": td("untitled:u"), "position": { "line": 0, "character": 5 } }));
        assert_eq!(c.response(id)["error"]["code"], -32600);
        c.notify("exit", Value::Null);
        assert_eq!(c.wait_exit(), 0);
    }
}
