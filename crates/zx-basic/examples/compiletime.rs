//! Compile a generated program of N lines and report the time.
fn main() {
    let n: usize = std::env::args().nth(1).map(|s| s.parse().unwrap()).unwrap_or(400);
    let mut src = String::from("0 LET g=0\n1 LET s=0: LET t=0\n");
    for i in 0..n {
        let l = 10 + i * 10;
        src += &match i % 5 {
            0 => format!("{l} LET a{i}={i}: LET s=s+a{i}\n"),
            1 => format!("{l} IF s>{} THEN GO SUB 9000\n", i * 3),
            2 => format!("{l} FOR q=1 TO 2: LET t=t+q: NEXT q\n"),
            3 => format!("{l} LET b$=(STR$ s)( TO 1)\n"),
            _ => format!("{l} IF t>{} THEN GO TO {}\n", i * 2, l + 10),
        };
    }
    src += "8000 PRINT s: STOP\n9000 LET g=g+1: RETURN\n";
    let t = std::time::Instant::now();
    let p = zx_basic::compile_listing(&src);
    println!("{} lines: {:?} ok={}", n, t.elapsed(), p.is_ok());
}
