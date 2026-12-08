//! Disassemble a range of a .tap's code block: dis FILE.tap BLOCK START COUNT
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&a[1]).unwrap();
    let want: usize = a[2].parse().unwrap();
    let mut o = 0;
    let mut blocks = Vec::new();
    while o + 2 <= data.len() {
        let n = u16::from_le_bytes([data[o], data[o + 1]]) as usize;
        blocks.push(&data[o + 2..o + 2 + n]);
        o += 2 + n;
    }
    for (i, b) in blocks.iter().enumerate() {
        if b[0] == 0 && b.len() >= 18 {
            let name = String::from_utf8_lossy(&b[2..12]);
            let p1 = u16::from_le_bytes([b[14], b[15]]);
            let p2 = u16::from_le_bytes([b[16], b[17]]);
            eprintln!("block {i}: header type {} '{name}' len {} p1 {p1} p2 {p2}", b[1], u16::from_le_bytes([b[12], b[13]]));
        } else {
            eprintln!("block {i}: data {} bytes", b.len());
        }
    }
    let blk = blocks[want];
    let base: u16 = u16::from_str_radix(&a[3], 16).unwrap();
    let mut mem = vec![0u8; 65536];
    for (i, &v) in blk[1..].iter().enumerate() {
        mem[(base as usize + i) & 0xFFFF] = v;
    }
    let start = u16::from_str_radix(&a[4], 16).unwrap();
    let count: usize = a[5].parse().unwrap();
    let mut pc = start;
    for _ in 0..count {
        let (t, l) = z80::disassemble(|x| mem[x as usize], pc);
        let bytes: Vec<String> = (0..l).map(|i| format!("{:02X}", mem[pc.wrapping_add(i) as usize])).collect();
        println!("{pc:04X}  {:<12} {t}", bytes.join(" "));
        pc = pc.wrapping_add(l);
    }
}
