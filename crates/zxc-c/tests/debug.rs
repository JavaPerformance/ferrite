//! Debug information: stmt markers, dbg.declare for locals and params,
//! lexical scopes, debug types and precise locations.
mod common;

use zxc_ir::{DbgType, Op, interp::Interp};

const SRC: &str = "struct node { int v; struct node *next; };
typedef unsigned char byte;
int sum(int n, struct node *p)
{
    int s = 0;
    for (int i = 0; i < n; i++) {
        byte b = (byte)i;
        s += b;
    }
    while (p) {
        s += p->v;
        p = p->next;
    }
    return s;
}
int main(void)
{
    struct node b = { 2, 0 }, a = { 1, &b };
    return sum(3, &a);
}
";

#[test]
fn locals_params_scopes_and_types() {
    let m = common::module(SRC);
    let f = m.function("sum").unwrap();
    let names: Vec<(&str, Option<u32>, u32)> = f.vars.iter().map(|v| (v.name.as_str(), v.param, v.line)).collect();
    assert_eq!(names, vec![("n", Some(0), 3), ("p", Some(1), 3), ("s", None, 5), ("i", None, 6), ("b", None, 7)]);
    // Every variable lives in a slot announced by dbg.declare.
    let declared: Vec<u32> = f.blocks.iter().flat_map(|b| &b.insts).filter_map(|i| if let Op::DbgDeclare(v, _) = i.op { Some(v.0) } else { None }).collect();
    assert_eq!(declared.len(), 5);
    // Scopes: function, for, for body, while body.
    assert_eq!(f.scopes.len(), 4);
    let i = &f.vars[3];
    let b = &f.vars[4];
    assert_eq!(f.scopes[b.scope as usize].parent, Some(i.scope));
    assert_ne!(i.scope, 0);
    // Debug types.
    match &m.types[f.vars[4].ty as usize] {
        DbgType::Typedef { name, ty } => {
            assert_eq!(name, "byte");
            assert_eq!(m.types[*ty as usize], DbgType::Char { signed: false });
        }
        t => panic!("{t:?}"),
    }
    let DbgType::Pointer { to: Some(st) } = &m.types[f.vars[1].ty as usize] else { panic!() };
    let DbgType::Struct { name, size, fields, .. } = &m.types[*st as usize] else { panic!() };
    assert_eq!((name.as_str(), *size, fields.len()), ("node", 4, 2));
    assert_eq!(m.types[fields[1].ty as usize], DbgType::Pointer { to: Some(*st) }); // recursive
    assert!(matches!(m.types[f.dbg_ty.unwrap() as usize], DbgType::Function { .. }));
}

#[test]
fn statement_markers_and_locations() {
    let m = common::module(SRC);
    for f in &m.functions {
        for b in &f.blocks {
            for i in &b.insts {
                let compiler_const = matches!(i.op, Op::Const(_));
                assert!(compiler_const || i.loc.line != 0, "{}: {:?} without a location", f.name, i.op);
            }
        }
    }
    let mut it = Interp::new(&m).unwrap();
    it.stmt_trace = Some(Vec::new());
    assert_eq!(it.call("main", &[]).unwrap(), Some(6));
    let lines: Vec<u32> = it.stmt_trace.unwrap().iter().map(|l| l.line).collect();
    // main: decl; return -> sum: s = 0; for init; (cond, body x2, inc) x3; cond; while...; return.
    assert_eq!(lines[..4], [18, 19, 5, 6]);
    assert!(lines.contains(&7) && lines.contains(&8) && lines.contains(&11) && lines.contains(&12) && lines.contains(&14), "{lines:?}");
    assert_eq!(lines.iter().filter(|&&l| l == 8).count(), 3);
    assert_eq!(lines.iter().filter(|&&l| l == 11).count(), 2);
    assert_eq!(lines.iter().filter(|&&l| l == 10).count(), 3);
}
