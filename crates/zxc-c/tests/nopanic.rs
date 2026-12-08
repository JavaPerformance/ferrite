//! The frontend never panics: token soup and mutated programs give
//! diagnostics (or a verified module), never a crash.
mod common;

use zxc_c::fuzz::generate;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const VOCAB: &[&str] = &[
    "int", "char", "long", "unsigned", "signed", "short", "void", "_Bool", "struct", "union", "enum", "typedef", "static", "extern",
    "const", "volatile", "if", "else", "while", "do", "for", "switch", "case", "default", "break", "continue", "return", "goto",
    "sizeof", "x", "y", "f", "main", "s", "T", "0", "1", "42", "0x7fff", "'a'", "\"str\"", "(", ")", "[", "]", "{", "}", ";", ",",
    ":", "?", "=", "+=", "<<=", "+", "-", "*", "/", "%", "&", "|", "^", "~", "!", "&&", "||", "<", ">", "<=", "==", "!=", "<<",
    ">>", "++", "--", "->", ".", "...", "#", "##", "\n#define ", "\n#if ", "\n#endif\n", "\n#include ", "__contract", "float",
    "__builtin_memcpy", "\\", "\n", ".x", "[2]", "= {", "}, {", ".a[1].v =",
];

/// Iterations, scaled by ZXC_NOPANIC_SCALE (default 1).
fn n(base: usize) -> usize {
    base * std::env::var("ZXC_NOPANIC_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}

fn compile(src: &str) {
    if let Ok(o) = zxc_c::compile_one("soup.c", src) {
        zxc_ir::verify::module(&o.module).unwrap();
    }
}

/// Run `inputs` through the compiler on a worker thread; fail (showing
/// the input) if one takes more than 60 s, so a hang is reported rather
/// than stalling the test run.
fn compile_all(inputs: Vec<String>) {
    use std::sync::{Arc, Mutex, mpsc};
    let current = Arc::new(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel();
    let cur = current.clone();
    let worker = std::thread::spawn(move || {
        for s in inputs {
            *cur.lock().unwrap() = s.clone();
            compile(&s);
            let _ = tx.send(());
        }
    });
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(60)) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the compiler hangs on:\n{}", current.lock().unwrap()),
        }
    }
    if let Err(e) = worker.join() {
        std::panic::resume_unwind(e);
    }
}

#[test]
fn token_soup() {
    let mut r = Rng(0x1234_5678_9ABC_DEF1);
    let mut inputs = Vec::new();
    for _ in 0..n(3000) {
        let n = 1 + r.below(60);
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(VOCAB[r.below(VOCAB.len())]);
            s.push(' ');
        }
        inputs.push(s);
    }
    compile_all(inputs);
}

#[test]
fn mutated_programs() {
    let mut r = Rng(0xDEAD_BEEF_CAFE_F00D);
    let mut bases: Vec<String> = (0..20).map(generate).collect();
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../zxc/tests/corpus");
    if let Ok(rd) = std::fs::read_dir(dir) {
        bases.extend(rd.filter_map(|e| e.ok()).filter_map(|e| std::fs::read_to_string(e.path()).ok()));
    }
    let mut inputs = Vec::new();
    for _ in 0..n(1500) {
        let base = &bases[r.below(bases.len())];
        let mut b: Vec<u8> = base.as_bytes().to_vec();
        for _ in 0..1 + r.below(4) {
            if b.is_empty() {
                break;
            }
            let at = r.below(b.len());
            match r.below(5) {
                0 => {
                    let len = r.below(40).min(b.len() - at);
                    b.drain(at..at + len);
                }
                1 => {
                    let tok = VOCAB[r.below(VOCAB.len())].as_bytes();
                    b.splice(at..at, tok.iter().copied());
                }
                2 => {
                    let len = r.below(60).min(b.len() - at);
                    let piece: Vec<u8> = b[at..at + len].to_vec();
                    let to = r.below(b.len());
                    b.splice(to..to, piece);
                }
                3 => {
                    let set = b"(){};,*&+-0x\"'\\#";
                    b[at] = set[r.below(set.len())];
                }
                _ => b.truncate(at),
            }
        }
        inputs.push(String::from_utf8_lossy(&b).into_owned());
    }
    compile_all(inputs);
}

/// Inputs at the nesting limits compile (or fail cleanly) on a 2 MB stack,
/// the default for spawned threads.
#[test]
fn deep_nesting_fits_a_small_stack() {
    let inputs: Vec<String> = vec![
        format!("int main(void) {{ return {}1{}; }}", "(".repeat(195), ")".repeat(195)),
        format!("int main(void) {{ return {}1{}; }}", "(".repeat(5000), ")".repeat(5000)),
        format!("int main(void) {{ int x = 0; {} return x; }}", "if (x) x++; else ".repeat(590)),
        format!("int main(void) {{ {} return 1; {} }}", "{".repeat(590), "}".repeat(590)),
        format!("int main(void) {{ {} return 1; {} }}", "{".repeat(5000), "}".repeat(5000)),
        format!("int main(void) {{ int x = 1; return {}; }}", vec!["x"; 1990].join("+")),
        format!("int main(void) {{ return {}1; }}", "- ".repeat(195)),
        format!("int x = {}1{};", "{".repeat(195), "}".repeat(195)),
        format!("#if {}1{}\n#endif\n", "(".repeat(250), ")".repeat(250)),
    ];
    let h = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            for s in &inputs {
                compile(s);
            }
        })
        .unwrap();
    h.join().unwrap();
}
