//! Garbage in must not crash the compiler or the runtime.
mod common;
use common::*;
use std::time::Duration;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SEEDS: &[&str] = &[
    "10 FOR i=1 TO 10: PRINT AT i,i;\"x\";i*i: NEXT i",
    "10 DIM a$(3,4): LET a$(2)=\"hello\": PRINT a$(2,2 TO 3);LEN a$(1)",
    "10 DEF FN f(x,y$)=x+LEN y$: PRINT FN f(2,\"abc\")",
    "10 READ a,b$: PRINT a,b$: DATA 1,\"x\": RESTORE: READ c",
    "10 PLOT 10,10: DRAW 50,50,PI/2: CIRCLE 100,100,20",
    "10 GO SUB 20: STOP\n20 PRINT VAL \"1+2\";VAL$ \"\"\"q\"\"\": RETURN",
    "10 LET x=RND*10: IF x>5 THEN GO TO 10\n20 PRINT INT x",
];

fn run_some(bytes: &[u8]) {
    let mut m = start(bytes);
    if let Ok(mut p) = zx_basic::compile_bytes(
        &{
            let prog = m.peek(23635) as u16 | (m.peek(23636) as u16) << 8;
            let vars = m.peek(23627) as u16 | (m.peek(23628) as u16) << 8;
            (prog..vars).map(|a| m.peek(a)).collect::<Vec<u8>>()
        },
        zx_basic::Options::default(),
    ) {
        m.set_cpu_held(true);
        for _ in 0..20 {
            if let zx_basic::RunState::Finished(_) = p.run(&mut m, Duration::from_millis(2)) {
                break;
            }
            m.run_frame();
        }
    }
}

#[test]
fn random_programs_do_not_crash() {
    let mut r = Rng(0x5eed);
    let alphabet: Vec<u8> = b"0123456789abcxyz$()+-*/^=<>,;:'\" .".iter().copied().chain(0xA5..=0xFF).collect();
    for _ in 0..150 {
        // token soup
        let n = 1 + r.below(30) as usize;
        let mut body: Vec<u8> = (0..n).map(|_| alphabet[r.below(alphabet.len() as u64) as usize]).collect();
        body.push(0x0D);
        let mut bytes = vec![0, 10];
        bytes.extend_from_slice(&(body.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&body);
        let _ = zx_basic::compile_bytes(&bytes, zx_basic::Options::default());
        // mutated valid programs
        let src = SEEDS[r.below(SEEDS.len() as u64) as usize];
        let mut b = zx_basic::tokenize_listing(src).unwrap();
        for _ in 0..1 + r.below(3) {
            let i = 4 + r.below(b.len() as u64 - 5) as usize;
            b[i] = alphabet[r.below(alphabet.len() as u64) as usize];
        }
        if zx_basic::compile_bytes(&b, zx_basic::Options::default()).is_ok() {
            run_some(&b);
        }
    }
}
