//! Calling compiled (C and BASIC) functions by name (`function = "name"`
//! in a test): the arguments go where the function's calling convention
//! puts them (the default one, DESIGN.md section 4: A/HL, E/DE, C/BC,
//! 32-bit in DEHL or BCDE, then the stack, pushed right to left; BASIC's
//! STDCALL: all on the stack as words, 8-bit values in the high byte, the
//! function pops them; FASTCALL: the first in A/HL/DEHL, the rest as for
//! STDCALL), the result is read from A, HL or DEHL, and failures name the
//! function's source line (and where it stopped, when it did not return)
//! from the build's debug info. BASIC SUBs and FUNCTIONs are found by
//! name in any case (`Fact` finds `fact`) when that is unambiguous.

use zx::z80::Z80;
use zxc_contract::{CType, Contract, Loc, Width, default_ret_loc};

use crate::call::Reg;

/// A function call prepared from the program's IR and debug info.
#[derive(Clone, Debug)]
pub struct FunctionCall {
    pub name: String,
    pub address: u16,
    /// Registers to set (16-bit pairs and single registers).
    pub registers: Vec<(Reg, u16)>,
    /// Arguments 4+ as the caller pushes them (right to left, words; the
    /// lowest address first).
    pub stack: Vec<u8>,
    /// Where the result is (None: void).
    pub result: Option<(Loc, Width)>,
    /// The result is a bool (A = 0/1).
    pub bool_result: bool,
    /// Where the function is defined (file, line).
    pub defined: Option<(String, u32)>,
    /// Stack bytes the function pops itself (STDCALL, FASTCALL).
    pub callee_pops: u16,
}

/// How a function takes its stack arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stacking {
    /// 8-bit arguments in the high byte of their word (pushed with
    /// `push af`: BASIC's STDCALL and FASTCALL).
    pub high_bytes: bool,
    /// The function pops its stack arguments.
    pub callee_pops: bool,
}

/// Compiled function `name`: by its name, else (BASIC names are not case
/// sensitive with `#pragma case_insensitive`) the one function of that
/// name in any case.
pub fn find<'a>(b: &'a zxc::Build, name: &str) -> Option<&'a zxc_ir::Function> {
    b.module.function(name).or_else(|| {
        let mut it = b.module.functions.iter().filter(|f| f.name.eq_ignore_ascii_case(name));
        match (it.next(), it.next()) {
            (Some(f), None) => Some(f),
            _ => None,
        }
    })
}

/// How compiled function `name` takes its stack arguments.
pub fn stacking(b: &zxc::Build, name: &str) -> Stacking {
    match find(b, name).map(|f| f.attrs.conv) {
        Some(zxc_ir::CallConv::Stdcall | zxc_ir::CallConv::Fastcall) => Stacking { high_bytes: true, callee_pops: true },
        _ => Stacking::default(),
    }
}

impl FunctionCall {
    /// "name (file:line)".
    pub fn describe(&self) -> String {
        match &self.defined {
            Some((f, l)) => format!("{} ({f}:{l})", self.name),
            None => self.name.clone(),
        }
    }

    /// The returned value (unsigned, the result's width).
    pub fn result_value(&self, c: &Z80) -> Option<u64> {
        let (loc, _) = self.result.as_ref()?;
        Some(match loc {
            Loc::Reg8(_) => (c.af >> 8) as u64,
            Loc::Reg16(_) => c.hl as u64,
            Loc::Dehl => (c.de as u64) << 16 | c.hl as u64,
            Loc::Bcde => (c.bc as u64) << 16 | c.de as u64,
            _ => return None,
        })
    }

    /// Bits of the result.
    pub fn result_bits(&self) -> u32 {
        match self.result.as_ref().map(|r| r.1) {
            Some(Width::W8) => 8,
            Some(Width::W16) => 16,
            Some(Width::W32) => 32,
            None => 0,
        }
    }
}

fn width(t: zxc_ir::Ty) -> Result<Width, String> {
    Ok(match t {
        zxc_ir::Ty::I1 | zxc_ir::Ty::I8 => Width::W8,
        zxc_ir::Ty::I16 | zxc_ir::Ty::Ptr => Width::W16,
        zxc_ir::Ty::I32 => Width::W32,
        zxc_ir::Ty::F40 => return Err("float parameters are not supported yet".into()),
    })
}

/// The contract of compiled function `name` under its calling convention
/// (parameter names from the debug info).
pub fn contract(b: &zxc::Build, name: &str) -> Result<Contract, String> {
    let Some(f) = find(b, name) else {
        let known: Vec<&str> = b.module.functions.iter().map(|f| f.name.as_str()).take(12).collect();
        return Err(if known.is_empty() {
            format!("function {name}: the program has no compiled functions")
        } else {
            format!("no compiled function {name} (functions: {})", known.join(", "))
        });
    };
    let name = f.name.as_str();
    let dbg = b.debug.function(name);
    let pnames: Vec<String> = dbg.map_or(Vec::new(), |d| {
        d.params.iter().filter_map(|v| b.debug.variables.get(*v as usize)).map(|v| v.name.clone()).collect()
    });
    let ctype = |t: zxc_ir::Ty| match t {
        zxc_ir::Ty::I1 => CType::Bool,
        zxc_ir::Ty::I8 => CType::U8,
        zxc_ir::Ty::I16 => CType::U16,
        zxc_ir::Ty::I32 => CType::U32,
        zxc_ir::Ty::Ptr => CType::Ptr(None),
        zxc_ir::Ty::F40 => CType::Float,
    };
    let args: Vec<(String, CType)> = f
        .entry_params()
        .iter()
        .enumerate()
        .map(|(i, p)| (pnames.get(i).cloned().unwrap_or_else(|| format!("arg{}", i + 1)), ctype(f.ty(*p))))
        .collect();
    let ret = f.ret.map(|t| if f.attrs.ret_bool { CType::Bool } else { ctype(t) });
    let mut c = zxc_contract::default_abi(name, &args, ret);
    // The first argument of a FASTCALL function is where the default
    // convention puts a sole argument (A, HL, DEHL).
    let first_in_register = match f.attrs.conv {
        zxc_ir::CallConv::Default => return Ok(c),
        zxc_ir::CallConv::Stdcall => 0,
        zxc_ir::CallConv::Fastcall => 1,
    };
    for p in c.inputs.iter_mut().skip(first_in_register) {
        p.loc = Loc::Stack;
    }
    Ok(c)
}

fn type_width(t: &CType) -> Result<Width, String> {
    match t {
        CType::Fixed | CType::Float => Err(format!("{t} arguments are not supported yet")),
        t => Ok(match t.bytes() {
            1 => Width::W8,
            4 => Width::W32,
            _ => Width::W16,
        }),
    }
}

/// Registers to set and the bytes pushed before a call.
pub type Placed = (Vec<(Reg, u16)>, Vec<u8>);

/// Where the arguments of a call of `c` go: registers to set and the bytes
/// the caller pushes (stack arguments, lowest address first). `args` are
/// in order or by input name.
pub fn place(c: &Contract, args: &[(Option<String>, i64)]) -> Result<Placed, String> {
    place_with(c, args, Stacking::default())
}

/// [`place`] for a function that takes stack arguments as `s` says.
pub fn place_with(c: &Contract, args: &[(Option<String>, i64)], s: Stacking) -> Result<Placed, String> {
    let name = &c.name;
    let pnames: Vec<&str> = c.inputs.iter().map(|p| p.name.as_str()).collect();
    let mut vals: Vec<Option<i64>> = vec![None; c.inputs.len()];
    for (i, (n, v)) in args.iter().enumerate() {
        let k = match n {
            Some(n) => pnames.iter().position(|p| p == n).ok_or_else(|| {
                format!("{name} has no parameter {n} (parameters: {})", if pnames.is_empty() { "none".into() } else { pnames.join(", ") })
            })?,
            None => i,
        };
        if k >= vals.len() {
            return Err(format!("{name} takes {} argument{}, {} given", vals.len(), if vals.len() == 1 { "" } else { "s" }, args.len()));
        }
        vals[k] = Some(*v);
    }
    if let Some(k) = vals.iter().position(|v| v.is_none()) {
        return Err(format!("{name}: no value for parameter {}", pnames[k]));
    }
    let mut registers = Vec::new();
    let mut stack = Vec::new();
    for (p, v) in c.inputs.iter().zip(&vals) {
        let v = v.unwrap();
        let w = type_width(&p.ty).map_err(|e| format!("{name}: {}: {e}", p.name))?;
        let range = match w {
            Width::W8 => -128..=255,
            Width::W16 => -32768..=65535,
            Width::W32 => i64::from(i32::MIN)..=i64::from(u32::MAX),
        };
        if !range.contains(&v) {
            return Err(format!("{name}: argument {v} does not fit the parameter"));
        }
        let u = v as u64;
        let reg = |n: &str| Reg::parse(n).ok_or_else(|| format!("{name}: {}: register {n}", p.name));
        match &p.loc {
            Loc::Reg8(r) => registers.push((reg(r)?, (u & 0xFF) as u16)),
            Loc::Reg16(r) => registers.push((reg(r)?, (u & 0xFFFF) as u16)),
            Loc::Dehl => {
                registers.push((reg("DE")?, (u >> 16 & 0xFFFF) as u16));
                registers.push((reg("HL")?, (u & 0xFFFF) as u16));
            }
            Loc::Bcde => {
                registers.push((reg("BC")?, (u >> 16 & 0xFFFF) as u16));
                registers.push((reg("DE")?, (u & 0xFFFF) as u16));
            }
            // Pushed right to left: in argument order upwards from SP;
            // 8-bit values as words, 32-bit ones low word first.
            Loc::Stack => {
                let u = match w {
                    Width::W8 if s.high_bytes => (u & 0xFF) << 8,
                    Width::W8 => u & 0xFF,
                    _ => u,
                };
                let n = if w == Width::W32 { 4 } else { 2 };
                stack.extend((0..n).map(|k| (u >> (8 * k)) as u8));
            }
            l => return Err(format!("{name}: an argument in {l} is not supported")),
        }
    }
    Ok((registers, stack))
}

/// The outputs of `c` after a call, decoded by type: (name, location,
/// value as text).
pub fn outputs(c: &Contract, cpu: &Z80) -> Vec<(String, String, String)> {
    use zxc_contract::Cond;
    let mut out = Vec::new();
    for p in &c.outputs {
        let raw: Option<u64> = match &p.loc {
            Loc::Reg8(r) => Reg::parse(r).map(|x| x.get(cpu) as u64 & 0xFF),
            Loc::Reg16(r) => Reg::parse(r).map(|x| x.get(cpu) as u64),
            Loc::Dehl => Some((cpu.de as u64) << 16 | cpu.hl as u64),
            Loc::Bcde => Some((cpu.bc as u64) << 16 | cpu.de as u64),
            Loc::Flag(k) => {
                let f = cpu.af as u8;
                let bit = |b: u8| f >> b & 1 == 1;
                Some(match k {
                    Cond::Z => bit(6),
                    Cond::Nz => !bit(6),
                    Cond::C => bit(0),
                    Cond::Nc => !bit(0),
                    Cond::Pe => bit(2),
                    Cond::Po => !bit(2),
                    Cond::M => bit(7),
                    Cond::P => !bit(7),
                } as u64)
            }
            _ => None,
        };
        let text = match raw {
            None => "?".to_string(),
            Some(v) => match &p.ty {
                CType::Bool => if v != 0 { "true" } else { "false" }.to_string(),
                CType::I8 => format!("{}", v as u8 as i8),
                CType::I16 => format!("{}", v as u16 as i16),
                CType::I32 => format!("{}", v as u32 as i32),
                CType::Char if (0x20..0x7F).contains(&v) => format!("'{}' ({v})", v as u8 as char),
                CType::Ptr(_) | CType::Fn | CType::Callback(_) => format!("{v:04X}"),
                _ => {
                    let digits = (p.ty.bytes().max(1) as usize) * 2;
                    format!("{v} ({v:0digits$X})")
                }
            },
        };
        out.push((p.name.clone(), p.loc.to_string(), text));
    }
    out
}

/// Prepare a call of compiled function `name` with `args` (in order, or
/// by parameter name).
pub fn prepare(b: &zxc::Build, name: &str, args: &[(Option<String>, i64)]) -> Result<FunctionCall, String> {
    let c = contract(b, name)?;
    let f = find(b, name).ok_or("unreachable")?;
    let name = f.name.as_str();
    let address = b.symbol(&f.symbol).ok_or_else(|| format!("function {name}: symbol {} not in the program", f.symbol))?;
    let dbg = b.debug.function(name);
    let defined = dbg.map(|d| (b.debug.files.get(d.file as usize).map_or(String::new(), |x| x.path.clone()), d.line));
    let st = stacking(b, name);
    let (registers, stack) = place_with(&c, args, st)?;
    let callee_pops = if st.callee_pops { stack.len() as u16 } else { 0 };
    let result = match f.ret {
        Some(t) => {
            let w = width(t)?;
            Some((default_ret_loc(w), w))
        }
        None => None,
    };
    Ok(FunctionCall {
        name: name.to_string(),
        address,
        registers,
        stack,
        result,
        bool_result: f.attrs.ret_bool,
        defined,
        callee_pops,
    })
}

/// Source file and line of an address in compiled code or project asm.
pub fn source_line(b: &zxc::Build, pc: u16) -> Option<(String, u32)> {
    let row = b.debug.line_at(zxc_debug::Addr::flat(pc))?;
    Some((b.debug.files.get(row.file as usize)?.path.clone(), row.line))
}
