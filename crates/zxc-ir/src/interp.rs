//! The reference interpreter: runs IR with exactly the target semantics
//! (16-bit pointers, wrapping arithmetic, little-endian memory, the
//! defined division-by-zero results). Used for constant folding checks,
//! pass checking (same results before and after) and differential tests
//! (frontend vs optimiser vs backend).
//!
//! Memory is a flat 64K. Globals are laid out from [`DATA_BASE`]; frame
//! slots of each call are taken from a stack growing down from
//! [`STACK_TOP`]; functions get distinct pseudo-addresses below
//! [`FN_BASE`] + 4 * count so that function pointers work.

use std::collections::HashMap;

use crate::*;

pub const DATA_BASE: u16 = 0x6000;
pub const STACK_TOP: u16 = 0xFF00;
pub const STACK_LIMIT: u16 = 0xD000;
pub const FN_BASE: u16 = 0x0100;

/// Handles calls to externs: name, arguments, memory; returns the result.
pub type ExternFn<'a> = Box<dyn FnMut(&str, &[u64], &mut [u8]) -> Result<Option<u64>, String> + 'a>;

pub struct Interp<'m> {
    pub m: &'m Module,
    pub mem: Vec<u8>,
    /// Address of every global and function.
    pub symbols: HashMap<String, u16>,
    fn_at: HashMap<u16, usize>,
    sp: u16,
    depth: usize,
    pub steps: u64,
    pub max_steps: u64,
    pub max_depth: usize,
    /// Locations of executed `stmt` markers, when enabled.
    pub stmt_trace: Option<Vec<Loc>>,
    /// Port writes (`out`), in order.
    pub port_writes: Vec<(u16, u8)>,
    /// Value returned by `in`.
    pub port_input: u8,
    pub externs: Option<ExternFn<'m>>,
}

impl<'m> Interp<'m> {
    /// Lay out the module's globals and functions. Fails if the data does
    /// not fit.
    pub fn new(m: &'m Module) -> Result<Interp<'m>, String> {
        let mut it = Interp {
            m,
            mem: vec![0; 65536],
            symbols: HashMap::new(),
            fn_at: HashMap::new(),
            sp: STACK_TOP,
            depth: 0,
            steps: 0,
            max_steps: 50_000_000,
            max_depth: 2000,
            stmt_trace: None,
            port_writes: Vec::new(),
            port_input: 0xFF,
            externs: None,
        };
        for (i, f) in m.functions.iter().enumerate() {
            let a = FN_BASE + 4 * i as u16;
            it.symbols.insert(f.name.clone(), a);
            it.fn_at.insert(a, i);
        }
        let base = FN_BASE + 4 * m.functions.len() as u16;
        for (i, e) in m.externs.iter().enumerate() {
            it.symbols.insert(e.name.clone(), base + 4 * i as u16);
        }
        let mut at = DATA_BASE as u32;
        for g in &m.globals {
            let al = g.align.max(1) as u32;
            at = at.div_ceil(al) * al;
            it.symbols.insert(g.name.clone(), at as u16);
            at += g.size as u32;
            if at > STACK_LIMIT as u32 {
                return Err("globals do not fit in the interpreter's memory".into());
            }
        }
        // Initial values (after every symbol is known).
        for g in &m.globals {
            let mut a = it.symbols[&g.name];
            for item in g.init.iter().flatten() {
                match item {
                    Init::Bytes(b) => {
                        for &x in b {
                            it.mem[a as usize] = x;
                            a = a.wrapping_add(1);
                        }
                    }
                    Init::Addr(s, o) => {
                        let v = it.symbols.get(s).copied().ok_or_else(|| format!("unknown symbol @{s}"))?.wrapping_add(*o as u16);
                        it.mem[a as usize] = v as u8;
                        it.mem[a.wrapping_add(1) as usize] = (v >> 8) as u8;
                        a = a.wrapping_add(2);
                    }
                    Init::Zero(n) => a = a.wrapping_add(*n),
                }
            }
        }
        Ok(it)
    }

    pub fn read(&self, addr: u16, t: Ty) -> u64 {
        let n = t.bytes();
        let mut v = 0u64;
        for i in 0..n.min(8) {
            v |= (self.mem[addr.wrapping_add(i) as usize] as u64) << (8 * i);
        }
        t.wrap(v)
    }

    pub fn write(&mut self, addr: u16, t: Ty, v: u64) {
        for i in 0..t.bytes().min(8) {
            self.mem[addr.wrapping_add(i) as usize] = (v >> (8 * i)) as u8;
        }
    }

    /// The bytes of a global.
    pub fn global_bytes(&self, name: &str) -> Option<&[u8]> {
        let g = self.m.global(name)?;
        let a = *self.symbols.get(name)? as usize;
        Some(&self.mem[a..a + g.size as usize])
    }

    /// Call a function by IR name.
    pub fn call(&mut self, name: &str, args: &[u64]) -> Result<Option<u64>, String> {
        let k = self.m.functions.iter().position(|f| f.name == name).ok_or_else(|| format!("no function @{name}"))?;
        self.run(k, args)
    }

    fn run(&mut self, fi: usize, args: &[u64]) -> Result<Option<u64>, String> {
        let m = self.m;
        let f = &m.functions[fi];
        if args.len() != f.params.len() {
            return Err(format!("@{}: {} arguments for {} parameters", f.name, args.len(), f.params.len()));
        }
        self.depth += 1;
        if self.depth > self.max_depth {
            return Err("call depth limit (runaway recursion?)".into());
        }
        // Frame slots.
        let sp0 = self.sp;
        let mut slot_addr = Vec::with_capacity(f.slots.len());
        for s in &f.slots {
            let al = s.align.max(1);
            let mut a = self.sp.wrapping_sub(s.size);
            a -= a % al;
            if a < STACK_LIMIT {
                return Err("stack overflow".into());
            }
            self.sp = a;
            slot_addr.push(a);
        }
        let mut env = vec![0u64; f.vtypes.len()];
        for (p, a) in f.blocks[0].params.iter().zip(args) {
            env[p.0 as usize] = f.ty(*p).wrap(*a);
        }
        // Stack parameters (stdcall, fastcall) start in their slots.
        for (k, s) in f.slots.iter().enumerate() {
            if let Some(pi) = s.param
                && let (Some(&t), Some(&a)) = (f.params.get(pi as usize), args.get(pi as usize))
            {
                self.write(slot_addr[k], t, a);
            }
        }
        let mut b = 0usize;
        let result = 'run: loop {
            let blk = &f.blocks[b];
            for inst in &blk.insts {
                self.steps += 1;
                if self.steps > self.max_steps {
                    break 'run Err("step limit (endless loop?)".to_string());
                }
                let rt = inst.res.map(|r| f.ty(r));
                let g = |v: &Value| env[v.0 as usize];
                let val: Option<u64> = match &inst.op {
                    Op::Const(c) => Some(*c as u64),
                    Op::Addr(n, o) => {
                        let Some(a) = self.symbols.get(n) else { break 'run Err(format!("unknown symbol @{n}")) };
                        Some(a.wrapping_add(*o as u16) as u64)
                    }
                    Op::SlotAddr(s) => Some(slot_addr[s.0 as usize] as u64),
                    Op::Bin(op, a, bb) => Some(eval_bin(*op, f.ty(*a), g(a), g(bb))),
                    Op::Un(op, a) => Some(eval_un(*op, f.ty(*a), g(a))),
                    Op::Cmp(op, a, bb) => Some(eval_cmp(*op, f.ty(*a), g(a), g(bb)) as u64),
                    Op::Cast(op, a) => Some(eval_cast(*op, f.ty(*a), rt.unwrap(), g(a))),
                    Op::PtrAdd(p, n) => Some((g(p) as u16).wrapping_add(g(n) as u16) as u64),
                    Op::Select(c, a, bb) => Some(if g(c) & 1 != 0 { g(a) } else { g(bb) }),
                    Op::Load(p, _) => Some(self.read(g(p) as u16, rt.unwrap())),
                    Op::Store(p, v, _) => {
                        let t = f.ty(*v);
                        self.write(g(p) as u16, t, g(v));
                        None
                    }
                    Op::Call(c, cargs) => {
                        let av: Vec<u64> = cargs.iter().map(g).collect();
                        let r = match c {
                            Callee::Direct(n) => match m.functions.iter().position(|x| x.name == *n) {
                                Some(k) => self.run(k, &av),
                                None => self.call_extern(n, &av),
                            },
                            Callee::Indirect(p) => {
                                let a = g(p) as u16;
                                match self.fn_at.get(&a) {
                                    Some(&k) => self.run(k, &av),
                                    None => Err(format!("indirect call to {a:#06x}, which is not a function")),
                                }
                            }
                        };
                        match r {
                            Ok(v) => v.map(|x| rt.map_or(x, |t| t.wrap(x))),
                            Err(e) => break 'run Err(e),
                        }
                    }
                    Op::Intrinsic(k, a) => match k {
                        Intr::MemCpy => {
                            let (d, s, n) = (g(&a[0]) as u16, g(&a[1]) as u16, g(&a[2]) as u16);
                            for i in 0..n {
                                self.mem[d.wrapping_add(i) as usize] = self.mem[s.wrapping_add(i) as usize];
                            }
                            None
                        }
                        Intr::MemSet => {
                            let (d, v, n) = (g(&a[0]) as u16, g(&a[1]) as u8, g(&a[2]) as u16);
                            for i in 0..n {
                                self.mem[d.wrapping_add(i) as usize] = v;
                            }
                            None
                        }
                        Intr::In => Some(self.port_input as u64),
                        Intr::Out => {
                            self.port_writes.push((g(&a[0]) as u16, g(&a[1]) as u8));
                            None
                        }
                        Intr::Halt | Intr::Di | Intr::Ei => None,
                    },
                    Op::Stmt => {
                        if let Some(t) = &mut self.stmt_trace {
                            t.push(inst.loc);
                        }
                        None
                    }
                    Op::DbgValue(..) | Op::DbgDeclare(..) => None,
                    Op::Asm(_) => break 'run Err("inline assembler cannot be interpreted".to_string()),
                };
                if let (Some(r), Some(v)) = (inst.res, val) {
                    env[r.0 as usize] = f.ty(r).wrap(v);
                }
            }
            self.steps += 1;
            let jump = |t: &Target, env: &mut Vec<u64>| {
                let vals: Vec<u64> = t.args.iter().map(|a| env[a.0 as usize]).collect();
                for (p, v) in f.blocks[t.block.0 as usize].params.iter().zip(vals) {
                    env[p.0 as usize] = v;
                }
                t.block.0 as usize
            };
            match &blk.term {
                Term::Br(t) => b = jump(t, &mut env),
                Term::CondBr(c, t, e) => {
                    b = if env[c.0 as usize] & 1 != 0 { jump(t, &mut env) } else { jump(e, &mut env) };
                }
                Term::Switch(v, cases, d) => {
                    let t = f.ty(*v);
                    let x = env[v.0 as usize];
                    let tgt = cases.iter().find(|(c, _)| t.wrap(*c as u64) == x).map_or(d, |(_, tg)| tg);
                    b = jump(tgt, &mut env);
                }
                Term::Ret(v) => break Ok(v.map(|v| env[v.0 as usize])),
                Term::Unreachable => break Err(format!("@{}: reached 'unreachable'", f.name)),
            }
        };
        self.sp = sp0;
        self.depth -= 1;
        result
    }

    fn call_extern(&mut self, name: &str, args: &[u64]) -> Result<Option<u64>, String> {
        match self.externs.as_mut() {
            Some(h) => h(name, args, &mut self.mem),
            None => Err(format!("call to extern @{name} (no handler)")),
        }
    }
}

/// Run `@name` of a module with fresh memory; returns the result and the
/// interpreter (for memory checks).
pub fn run<'m>(m: &'m Module, name: &str, args: &[u64]) -> Result<(Option<u64>, Interp<'m>), String> {
    let mut it = Interp::new(m)?;
    let r = it.call(name, args)?;
    Ok((r, it))
}

#[cfg(test)]
mod tests {
    use crate::parse::module as parse;

    #[test]
    fn factorial_and_memory() {
        let m = parse(
            r#"global @out: size 2 align 1 sym "_out" = zero
func @fact(i16) -> i16 {
b0(%0: i16):
  %1 = const i16 1
  %2 = cmp sle %0, %1
  condbr %2, b1, b2
b1:
  ret %1
b2:
  %3 = sub i16 %0, %1
  %4 = call i16 @fact(%3)
  %5 = mul i16 %0, %4
  %6 = addr @out
  store %6, %5
  ret %5
}
"#,
        )
        .unwrap();
        crate::verify::module(&m).unwrap();
        let (r, it) = super::run(&m, "fact", &[7]).unwrap();
        assert_eq!(r, Some(5040));
        assert_eq!(it.global_bytes("out").unwrap(), &[0xB0, 0x13]);
        // 9! wraps at 16 bits.
        assert_eq!(super::run(&m, "fact", &[9]).unwrap().0, Some(362880 % 65536));
    }
}
