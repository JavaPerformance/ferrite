//! C types with `int` = 16 bits: sizes (no padding: every alignment is 1
//! on the Z80), integer promotions and the usual arithmetic conversions.

use std::rc::Rc;

use zxc_ir::Ty;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IntKind {
    Bool,
    Char,
    Short,
    Int,
    Long,
}

#[derive(Clone, Debug)]
pub enum K {
    Void,
    /// `plain`: the type `char` (distinct from signed/unsigned char).
    Int { kind: IntKind, unsigned: bool, plain: bool },
    /// An enum type (index into the TU's enum table); behaves as int.
    Enum(u32),
    Ptr(Rc<CType>),
    /// Element type, length (None = incomplete).
    Array(Rc<CType>, Option<u32>),
    Func(Rc<FnType>),
    /// Struct or union (index into the TU's struct table).
    Struct(u32),
}

#[derive(Clone, Debug)]
pub struct CType {
    pub k: K,
    pub konst: bool,
    pub vol: bool,
    /// The typedef name it was written with (debug info only).
    pub tdname: Option<Rc<str>>,
}

#[derive(Clone, Debug)]
pub struct FnType {
    pub ret: CType,
    pub params: Vec<CType>,
    pub variadic: bool,
    /// Declared with a prototype (`()` is not one).
    pub proto: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    /// The declared type (a bit-field's declared integer type).
    pub ty: CType,
    /// Byte offset (a bit-field's storage unit).
    pub offset: u32,
    pub bf: Option<BitField>,
    /// An anonymous struct or union member (`name` is empty): the
    /// number of its members that follow it, lifted into this struct
    /// (with their offsets here). Initialisers fill it as one member;
    /// names find the lifted ones.
    pub lifted: u32,
}

/// Where a bit-field lives: bits `bit..bit + width` of the little-endian
/// storage unit at the member's offset, which is 1 byte when the bits fit
/// in one ([`BitField::unit`]), else 2 or 4 (wide fields start at bit 0).
/// Layout (SDCC's for the Z80, M6 decision): fields are allocated from
/// the lowest bit up; a field of up to 8 bits never crosses a byte (it
/// starts in the next byte when it does not fit in the current one); a
/// wider field starts at a byte boundary and fills 2 bytes (9-16 bits) or
/// 4 (17-32, `long` only), and a following narrow field may share its
/// last byte; a zero-width field ends the current byte; the declared type
/// only sets the signedness and the largest width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitField {
    pub bit: u8,
    pub width: u8,
    /// The bits are sign-extended when read.
    pub signed: bool,
}

impl BitField {
    /// Bytes of the storage unit read and written.
    pub fn unit(&self) -> u32 {
        zxc_debug::bitfield_unit(self.bit, self.width)
    }
    /// The unit's IR type.
    pub fn unit_ty(&self) -> Ty {
        match self.unit() {
            1 => Ty::I8,
            2 => Ty::I16,
            _ => Ty::I32,
        }
    }
    /// The field's bits, unshifted.
    pub fn mask(&self) -> u64 {
        (1u64 << self.width.clamp(1, 32)) - 1
    }
}

/// The type a bit-field's value has (what reading it gives): `_Bool`
/// stays; narrower than `int` (or a signed 16-bit field) is `int`, as
/// C99's integer promotions say; otherwise the declared type (`unsigned
/// int:16`, `long:20`).
pub fn bitfield_value_type(declared: &CType, bf: &BitField) -> CType {
    if declared.is_bool() {
        return CType::bool_();
    }
    let w = bf.width as u32;
    if w < 16 || (w == 16 && bf.signed) {
        return CType::int();
    }
    let kind = match declared.int_kind() {
        Some(IntKind::Long) => IntKind::Long,
        _ => IntKind::Int,
    };
    CType::int_of(kind, !bf.signed)
}

#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub union: bool,
    pub complete: bool,
    pub members: Vec<Member>,
    pub size: u32,
}

#[derive(Clone, Debug)]
pub struct EnumDef {
    pub name: String,
    pub values: Vec<(String, i64)>,
}

impl CType {
    pub fn new(k: K) -> CType {
        CType { k, konst: false, vol: false, tdname: None }
    }
    pub fn void() -> CType {
        CType::new(K::Void)
    }
    pub fn int_of(kind: IntKind, unsigned: bool) -> CType {
        CType::new(K::Int { kind, unsigned, plain: false })
    }
    pub fn int() -> CType {
        CType::int_of(IntKind::Int, false)
    }
    pub fn uint() -> CType {
        CType::int_of(IntKind::Int, true)
    }
    pub fn long() -> CType {
        CType::int_of(IntKind::Long, false)
    }
    pub fn ulong() -> CType {
        CType::int_of(IntKind::Long, true)
    }
    pub fn uchar() -> CType {
        CType::int_of(IntKind::Char, true)
    }
    pub fn bool_() -> CType {
        CType::int_of(IntKind::Bool, true)
    }
    pub fn ptr(to: CType) -> CType {
        CType::new(K::Ptr(Rc::new(to)))
    }
    pub fn array(of: CType, n: Option<u32>) -> CType {
        CType::new(K::Array(Rc::new(of), n))
    }
    /// Without qualifiers and typedef name.
    pub fn unqual(&self) -> CType {
        CType { k: self.k.clone(), konst: false, vol: false, tdname: None }
    }

    pub fn is_void(&self) -> bool {
        matches!(self.k, K::Void)
    }
    pub fn is_integer(&self) -> bool {
        matches!(self.k, K::Int { .. } | K::Enum(_))
    }
    pub fn is_arith(&self) -> bool {
        self.is_integer()
    }
    pub fn is_ptr(&self) -> bool {
        matches!(self.k, K::Ptr(_))
    }
    pub fn is_scalar(&self) -> bool {
        self.is_integer() || self.is_ptr()
    }
    pub fn is_array(&self) -> bool {
        matches!(self.k, K::Array(..))
    }
    pub fn is_func(&self) -> bool {
        matches!(self.k, K::Func(_))
    }
    pub fn is_struct(&self) -> bool {
        matches!(self.k, K::Struct(_))
    }
    pub fn is_bool(&self) -> bool {
        matches!(self.k, K::Int { kind: IntKind::Bool, .. })
    }
    pub fn is_unsigned(&self) -> bool {
        match self.k {
            K::Int { unsigned, .. } => unsigned,
            K::Ptr(_) => true,
            _ => false,
        }
    }
    /// Pointed-to or element type.
    pub fn base(&self) -> Option<&CType> {
        match &self.k {
            K::Ptr(t) | K::Array(t, _) => Some(t),
            _ => None,
        }
    }
    pub fn func(&self) -> Option<&Rc<FnType>> {
        match &self.k {
            K::Func(f) => Some(f),
            K::Ptr(t) => match &t.k {
                K::Func(f) => Some(f),
                _ => None,
            },
            _ => None,
        }
    }
    pub fn int_kind(&self) -> Option<IntKind> {
        match self.k {
            K::Int { kind, .. } => Some(kind),
            K::Enum(_) => Some(IntKind::Int),
            _ => None,
        }
    }

    /// The IR type of a value of this type (None for aggregates, void,
    /// functions).
    pub fn ir(&self) -> Option<Ty> {
        match &self.k {
            K::Int { kind: IntKind::Bool | IntKind::Char, .. } => Some(Ty::I8),
            K::Int { kind: IntKind::Short | IntKind::Int, .. } | K::Enum(_) => Some(Ty::I16),
            K::Int { kind: IntKind::Long, .. } => Some(Ty::I32),
            K::Ptr(_) => Some(Ty::Ptr),
            _ => None,
        }
    }
}

/// Size in bytes (no padding: every alignment is 1).
pub fn size_of(t: &CType, structs: &[StructDef]) -> u32 {
    match &t.k {
        K::Void | K::Func(_) => 1,
        K::Int { kind, .. } => int_bits(*kind) / 8,
        K::Enum(_) | K::Ptr(_) => 2,
        K::Array(e, n) => n.unwrap_or(0).saturating_mul(size_of(e, structs)),
        K::Struct(i) => structs[*i as usize].size,
    }
}

/// Integer promotion with 16-bit int: bool, char, short -> int;
/// unsigned short -> unsigned int (int cannot hold all its values).
pub fn promote(t: &CType) -> CType {
    match t.k {
        K::Int { kind: IntKind::Bool | IntKind::Char, .. } => CType::int(),
        K::Int { kind: IntKind::Short, unsigned, .. } => CType::int_of(IntKind::Int, unsigned),
        K::Int { kind, unsigned, .. } => CType::int_of(kind, unsigned),
        K::Enum(_) => CType::int(),
        _ => t.unqual(),
    }
}

/// The usual arithmetic conversions of two promoted integer types.
pub fn common(a: &CType, b: &CType) -> CType {
    let (a, b) = (promote(a), promote(b));
    let (ka, ua) = (a.int_kind().unwrap_or(IntKind::Int), a.is_unsigned());
    let (kb, ub) = (b.int_kind().unwrap_or(IntKind::Int), b.is_unsigned());
    if ka == kb {
        return CType::int_of(ka, ua || ub);
    }
    if ua == ub {
        return CType::int_of(ka.max(kb), ua);
    }
    let (sk, uk) = if ua { (kb, ka) } else { (ka, kb) };
    if uk >= sk {
        return CType::int_of(uk, true);
    }
    // The signed type is wider (long vs unsigned int): it holds every value.
    CType::int_of(sk, false)
}

/// Bits of an integer type.
pub fn int_bits(k: IntKind) -> u32 {
    match k {
        IntKind::Bool => 8,
        IntKind::Char => 8,
        IntKind::Short | IntKind::Int => 16,
        IntKind::Long => 32,
    }
}

/// Wrap `v` to the integer type `t` (sign-extended if signed).
pub fn wrap_int(t: &CType, v: i64) -> i64 {
    let Some(k) = t.int_kind() else { return v as u16 as i64 };
    if k == IntKind::Bool {
        return (v != 0) as i64;
    }
    let bits = int_bits(k);
    let m = (1i64 << bits) - 1;
    let u = v & m;
    if t.is_unsigned() || matches!(t.k, K::Ptr(_)) { u } else if u >> (bits - 1) & 1 == 1 { u - (1i64 << bits) } else { u }
}

/// A readable spelling for messages.
pub fn name(t: &CType, structs: &[StructDef], enums: &[EnumDef]) -> String {
    let q = |s: String| {
        let mut p = String::new();
        if t.konst {
            p.push_str("const ");
        }
        if t.vol {
            p.push_str("volatile ");
        }
        p + &s
    };
    if let Some(n) = &t.tdname {
        return q(n.to_string());
    }
    match &t.k {
        K::Void => q("void".into()),
        K::Int { kind, unsigned, plain } => {
            let base = match kind {
                IntKind::Bool => return q("_Bool".into()),
                IntKind::Char => "char",
                IntKind::Short => "short",
                IntKind::Int => "int",
                IntKind::Long => "long",
            };
            let s = if *plain {
                "char".to_string()
            } else if *kind == IntKind::Char {
                if *unsigned { "unsigned char".into() } else { "signed char".into() }
            } else if *unsigned {
                format!("unsigned {base}")
            } else {
                base.to_string()
            };
            q(s)
        }
        K::Enum(i) => q(format!("enum {}", enums.get(*i as usize).map_or("?", |e| e.name.as_str()))),
        K::Ptr(b) => match &b.k {
            K::Func(f) => format!("{} (*)({})", name(&f.ret, structs, enums), params_name(f, structs, enums)),
            _ => q(format!("{} *", name(b, structs, enums))),
        },
        K::Array(b, n) => format!("{}[{}]", name(b, structs, enums), n.map_or(String::new(), |n| n.to_string())),
        K::Func(f) => format!("{} ({})", name(&f.ret, structs, enums), params_name(f, structs, enums)),
        K::Struct(i) => {
            let d = &structs[*i as usize];
            q(format!("{} {}", if d.union { "union" } else { "struct" }, if d.name.is_empty() { "<anonymous>" } else { &d.name }))
        }
    }
}

fn params_name(f: &FnType, structs: &[StructDef], enums: &[EnumDef]) -> String {
    let mut v: Vec<String> = f.params.iter().map(|p| name(p, structs, enums)).collect();
    if f.variadic {
        v.push("...".into());
    }
    if v.is_empty() && f.proto {
        v.push("void".into());
    }
    v.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_with_16_bit_int() {
        let us = CType::int_of(IntKind::Short, true);
        assert!(promote(&us).is_unsigned());
        assert!(!promote(&CType::uchar()).is_unsigned());
        let c = common(&CType::uint(), &CType::long());
        assert_eq!((c.int_kind(), c.is_unsigned()), (Some(IntKind::Long), false));
        let c = common(&CType::ulong(), &CType::int());
        assert_eq!((c.int_kind(), c.is_unsigned()), (Some(IntKind::Long), true));
        let c = common(&CType::uint(), &CType::int());
        assert_eq!((c.int_kind(), c.is_unsigned()), (Some(IntKind::Int), true));
        assert_eq!(wrap_int(&CType::int(), 40000), 40000 - 65536);
        assert_eq!(wrap_int(&CType::uchar(), -1), 255);
    }
}
