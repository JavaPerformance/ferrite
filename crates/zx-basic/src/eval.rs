//! An expression interpreter over the runtime, for what is only known at
//! run time: VAL and VAL$ strings, DATA items (READ) and typed INPUT.

use crate::num::{self, op};
use crate::parse::{BinOp, Expr, NumFn, NumStrFn, StrNumFn, SubItem};
use crate::rt::*;

pub type R<T> = Result<T, u8>;

#[derive(Clone, Debug)]
pub enum Val {
    N(f64),
    S(Vec<u8>),
}

pub struct Ev<'a> {
    pub rt: &'a mut Rt,
    pub vars: *mut f64,
    pub params: Vec<Val>,
    pub depth: u32,
}

fn binop_code(o: BinOp) -> u32 {
    match o {
        BinOp::Add => op::ADD,
        BinOp::Sub => op::SUB,
        BinOp::Mul => op::MUL,
        BinOp::Div => op::DIV,
        BinOp::Pow => op::POW,
        BinOp::Eq => op::EQ,
        BinOp::Ne => op::NE,
        BinOp::Lt => op::LT,
        BinOp::Gt => op::GT,
        BinOp::Le => op::LE,
        BinOp::Ge => op::GE,
        BinOp::And => op::AND,
        BinOp::Or => op::OR,
    }
}

pub fn numfn_code(f: NumFn) -> u32 {
    match f {
        NumFn::Sin => op::SIN,
        NumFn::Cos => op::COS,
        NumFn::Tan => op::TAN,
        NumFn::Asn => op::ASN,
        NumFn::Acs => op::ACS,
        NumFn::Atn => op::ATN,
        NumFn::Ln => op::LN,
        NumFn::Exp => op::EXP,
        NumFn::Int => op::INT,
        NumFn::Sqr => op::SQR,
        NumFn::Sgn => op::SGN,
        NumFn::Abs => op::ABS,
        _ => u32::MAX,
    }
}

pub fn pi() -> f64 {
    crate::romfp::to_f64([0x82, 0x49, 0x0F, 0xDA, 0xA2])
}

pub fn str_cmp(o: BinOp, a: &[u8], b: &[u8]) -> f64 {
    let r = match o {
        BinOp::Eq => a == b,
        BinOp::Ne => a != b,
        BinOp::Lt => a < b,
        BinOp::Gt => a > b,
        BinOp::Le => a <= b,
        BinOp::Ge => a >= b,
        _ => false,
    };
    if r { 1.0 } else { 0.0 }
}

/// USR "a": the address of a user-defined graphic.
pub fn usr_str(rt: &Rt, s: &[u8]) -> R<f64> {
    if s.len() != 1 {
        return Err(E_INVALID_ARG);
    }
    let c = s[0];
    let idx = if c.is_ascii_alphabetic() {
        (c | 0x20) - b'a'
    } else if (0x90..0xA5).contains(&c) {
        c - 0x90
    } else {
        return Err(E_INVALID_ARG);
    };
    if idx >= 21 {
        return Err(E_INVALID_ARG);
    }
    let udg = rt.m().r16(crate::screen::UDG);
    Ok(udg.wrapping_add(idx as u16 * 8) as f64)
}

impl<'a> Ev<'a> {
    pub fn new(rt: &'a mut Rt, vars: *mut f64) -> Ev<'a> {
        Ev { rt, vars, params: Vec::new(), depth: 0 }
    }

    fn bin(&self, o: u32, x: f64, y: f64) -> R<f64> {
        if self.rt.exact { num::binary_exact(o, x, y) } else { num::binary(o, x, y) }
    }

    fn un(&self, o: u32, x: f64) -> R<f64> {
        if self.rt.exact { num::unary_exact(o, x) } else { num::unary(o, x) }
    }

    pub fn subs(&mut self, groups: &[Vec<SubItem>]) -> R<Vec<Vec<SubVal>>> {
        let mut out = Vec::with_capacity(groups.len());
        for g in groups {
            let mut v = Vec::with_capacity(g.len());
            for it in g {
                v.push(match it {
                    SubItem::Expr(e) => SubVal::Num(self.num(e)?),
                    SubItem::Range(a, b) => {
                        let a = match a {
                            Some(e) => Some(self.num(e)?),
                            None => None,
                        };
                        let b = match b {
                            Some(e) => Some(self.num(e)?),
                            None => None,
                        };
                        SubVal::Range(a, b)
                    }
                });
            }
            out.push(v);
        }
        Ok(out)
    }

    pub fn num(&mut self, e: &Expr) -> R<f64> {
        Ok(match e {
            Expr::Num(v) => *v,
            Expr::NumVar(s) => {
                let s = *s as usize;
                if s >= self.rt.n_num {
                    return Err(E_VAR_NOT_FOUND);
                }
                let v = unsafe { *self.vars.add(s) };
                if v.to_bits() == UNDEF_BITS {
                    return Err(E_VAR_NOT_FOUND);
                }
                v
            }
            Expr::NumArr(a, subs) => {
                let mut v = Vec::with_capacity(subs.len());
                for s in subs {
                    v.push(self.num(s)?);
                }
                let i = self.rt.num_index(*a, &v)?;
                self.rt.num_get(*a, i)
            }
            Expr::Neg(x) => {
                let v = self.num(x)?;
                self.un(op::NEG, v)?
            }
            Expr::Not(x) => {
                let v = self.num(x)?;
                self.un(op::NOT, v)?
            }
            Expr::Bin(o, a, b) => {
                let x = self.num(a)?;
                let y = self.num(b)?;
                self.bin(binop_code(*o), x, y)?
            }
            Expr::SBin(o, a, b) => {
                let x = self.str(a)?;
                let y = self.str(b)?;
                str_cmp(*o, &x, &y)
            }
            Expr::Fn(f, x) => {
                let v = self.num(x)?;
                match f {
                    NumFn::Peek => {
                        let a = find_int2(v)?;
                        self.rt.peek(a) as f64
                    }
                    NumFn::In => {
                        let p = find_int2(v)?;
                        self.rt.port_in(p) as f64
                    }
                    NumFn::Usr => return Err(E_NONSENSE),
                    _ => self.un(numfn_code(*f), v)?,
                }
            }
            Expr::StrNum(f, x) => {
                let s = self.str(x)?;
                match f {
                    StrNumFn::Code => s.first().copied().unwrap_or(0) as f64,
                    StrNumFn::Len => s.len() as f64,
                    StrNumFn::Val => self.val(&s)?,
                    StrNumFn::UsrStr => usr_str(self.rt, &s)?,
                }
            }
            // integer arithmetic makes RND exact in both modes
            Expr::Rnd => self.rt.rnd(),
            Expr::Pi => pi(),
            Expr::Point(x, y) => {
                let a = self.num(x)?;
                let b = self.num(y)?;
                self.rt.scr.point(a, b)?
            }
            Expr::Attr(x, y) => {
                let a = self.num(x)?;
                let b = self.num(y)?;
                self.rt.scr.attr(a, b)?
            }
            Expr::Call(..) => match self.call(e)? {
                Val::N(v) => v,
                Val::S(_) => return Err(E_NONSENSE),
            },
            Expr::Param(i, false) => match self.params.get(*i) {
                Some(Val::N(v)) => *v,
                _ => return Err(E_PARAM),
            },
            _ => return Err(E_NONSENSE),
        })
    }

    pub fn str(&mut self, e: &Expr) -> R<Vec<u8>> {
        Ok(match e {
            Expr::Str(s) => s.clone(),
            Expr::StrVar(v, groups) => {
                let g = self.subs(groups)?;
                self.rt.str_ref(*v, &g)?
            }
            Expr::Slice(x, groups) => {
                let mut s = self.str(x)?;
                let g = self.subs(groups)?;
                for gr in &g {
                    s = slice(&s, gr)?;
                }
                s
            }
            Expr::SBin(BinOp::Add, a, b) => {
                let mut x = self.str(a)?;
                let y = self.str(b)?;
                x.extend_from_slice(&y);
                x
            }
            Expr::SAnd(a, b) => {
                let x = self.str(a)?;
                let y = self.num(b)?;
                if y != 0.0 { x } else { Vec::new() }
            }
            Expr::NumStr(f, x) => {
                let v = self.num(x)?;
                match f {
                    NumStrFn::Str => num::to_text(v),
                    NumStrFn::Chr => vec![find_int1(v)?],
                }
            }
            Expr::ValStr(x) => {
                let s = self.str(x)?;
                self.val_str(&s)?
            }
            Expr::Inkey => self.rt.inkey(),
            Expr::Screen(x, y) => {
                let a = self.num(x)?;
                let b = self.num(y)?;
                self.rt.scr.screen_s(a, b)?
            }
            Expr::Call(..) => match self.call(e)? {
                Val::S(s) => s,
                Val::N(_) => return Err(E_NONSENSE),
            },
            Expr::Param(i, true) => match self.params.get(*i) {
                Some(Val::S(s)) => s.clone(),
                _ => return Err(E_PARAM),
            },
            _ => return Err(E_NONSENSE),
        })
    }

    pub fn value(&mut self, e: &Expr) -> R<Val> {
        if e.is_str() { Ok(Val::S(self.str(e)?)) } else { Ok(Val::N(self.num(e)?)) }
    }

    fn call(&mut self, e: &Expr) -> R<Val> {
        let Expr::Call(def, is_str, args) = e else { unreachable!() };
        let Some(d) = def else { return Err(E_FN_WITHOUT_DEF) };
        let d = *d;
        let (params, body) = {
            let def = &self.rt.defs[d];
            (def.params.clone(), def.body.clone())
        };
        if params.len() != args.len() {
            return Err(E_PARAM);
        }
        let mut vals = Vec::with_capacity(args.len());
        for (a, &(_, ps)) in args.iter().zip(params.iter()) {
            if a.is_str() != ps {
                return Err(E_PARAM);
            }
            vals.push(self.value(a)?);
        }
        let Some(body) = body else { return Err(E_NONSENSE) };
        if self.depth > 200 {
            return Err(E_OUT_OF_MEMORY);
        }
        let saved = std::mem::replace(&mut self.params, vals);
        self.depth += 1;
        let r = if *is_str { self.str(&body).map(Val::S) } else { self.num(&body).map(Val::N) };
        self.depth -= 1;
        self.params = saved;
        r
    }

    /// Parse a string as an expression the way VAL does.
    fn parse(&mut self, s: &[u8]) -> R<Expr> {
        let mut b = s.to_vec();
        b.push(0x0D);
        crate::parse::parse_runtime_expr(&b, &mut self.rt.syms, &self.rt.defs).map_err(|_| E_NONSENSE)
    }

    pub fn val(&mut self, s: &[u8]) -> R<f64> {
        let e = self.parse(s)?;
        if e.is_str() {
            return Err(E_NONSENSE);
        }
        self.num(&e)
    }

    pub fn val_str(&mut self, s: &[u8]) -> R<Vec<u8>> {
        let e = self.parse(s)?;
        if !e.is_str() {
            return Err(E_NONSENSE);
        }
        self.str(&e)
    }
}
