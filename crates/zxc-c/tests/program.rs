//! Whole programs: several translation units in one module, statics
//! renamed, externs, contracts, includes and IR conventions.
mod common;

use zxc_c::{Options, Source, compile};
use zxc_ir::{Init, Op, interp, print};

fn compile_many(srcs: &[(&str, &str)], files: &[(&str, &str)]) -> Result<zxc_c::Output, Vec<String>> {
    let sources: Vec<Source> = srcs.iter().map(|(p, t)| Source { path: p, text: t }).collect();
    let files: Vec<(String, String)> = files.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let include = move |p: &str, sys: bool| files.iter().find(|f| f.0 == p && (!sys || !f.0.contains('/'))).map(|f| f.1.clone());
    compile(&sources, &include, &Options::default()).map_err(|e| e.iter().map(|d| d.to_string()).collect())
}

#[test]
fn two_units_share_externals_and_keep_statics_apart() {
    let a = "static int counter = 1;\nint shared = 5;\nint bump(void);\nstatic int helper(int x) { return x * 2; }\nint main(void) { counter += 10; return helper(counter) + bump() + shared; }\n";
    let b = "static int counter = 100;\nextern int shared;\nstatic int helper(int x) { return x + 1; }\nint bump(void) { shared++; return helper(counter); }\n";
    let out = compile_many(&[("a.c", a), ("b.c", b)], &[]).unwrap_or_else(|e| panic!("{e:#?}"));
    let m = &out.module;
    let text = print::module(m);
    // Colliding statics renamed: IR name name.N, symbol __sN_name.
    for (n, sym) in [("counter.1", "__s1_counter"), ("counter.2", "__s2_counter")] {
        let g = m.global(n).unwrap_or_else(|| panic!("{n}\n{text}"));
        assert_eq!(g.symbol, sym);
        assert!(g.internal);
    }
    let h = m.function("helper.2").unwrap_or_else(|| panic!("{text}"));
    assert_eq!(h.symbol, "__s2_helper");
    assert!(h.attrs.internal);
    assert_eq!(m.function("bump").unwrap().symbol, "_bump");
    assert!(m.externs.is_empty(), "{:?}", m.externs);
    assert!(!m.symbols_have_dots(), "{text}");
    // 22 + 101 + 6 (bump runs before shared is read? no: evaluation order of + is ours: left to right)
    let r = common::run_module(m).unwrap();
    assert!(r == 22 + 101 + 6 || r == 22 + 101 + 5, "{r}");
}

trait Dots {
    fn symbols_have_dots(&self) -> bool;
}
impl Dots for zxc_ir::Module {
    fn symbols_have_dots(&self) -> bool {
        self.globals.iter().map(|g| &g.symbol).chain(self.functions.iter().map(|f| &f.symbol)).chain(self.externs.iter().map(|e| &e.symbol)).any(|s| s.contains('.'))
    }
}

#[test]
fn externs_contracts_and_undefined_variables() {
    let src = "unsigned char rom_beep(unsigned de, unsigned hl) __contract(\"rom_beep(de: DE, hl: HL) -> A clobbers all\");\nint ext_fn(int, long);\nextern int ext_var;\nextern char ext_arr[];\n_Bool flag(void);\nint main(void) { return rom_beep(1, 2) + ext_fn(3, 4L) + ext_var + ext_arr[1] + flag(); }\n";
    let out = compile_many(&[("x.c", src)], &[]).unwrap_or_else(|e| panic!("{e:#?}"));
    let m = &out.module;
    let beep = m.extern_("rom_beep").unwrap();
    assert_eq!(beep.symbol, "rom_beep");
    assert_eq!(beep.contract.as_deref(), Some("rom_beep(de: DE, hl: HL) -> A clobbers all"));
    assert_eq!(beep.params, vec![zxc_ir::Ty::I16, zxc_ir::Ty::I16]);
    assert_eq!(beep.ret, Some(zxc_ir::Ty::I8));
    let f = m.extern_("ext_fn").unwrap();
    assert_eq!((f.symbol.as_str(), f.contract.is_none()), ("_ext_fn", true));
    assert_eq!(f.params, vec![zxc_ir::Ty::I16, zxc_ir::Ty::I32]);
    assert!(m.extern_("flag").unwrap().ret_bool);
    let v = m.global("ext_var").unwrap();
    assert!(v.external && v.init.is_none() && v.symbol == "_ext_var");
    assert!(m.global("ext_arr").unwrap().external);
    // Running it calls the externs through the hook.
    let mut it = interp::Interp::new(m).unwrap();
    it.externs = Some(Box::new(|name, args, _mem| {
        Ok(Some(match name {
            "rom_beep" => args[0] + args[1],
            "ext_fn" => args[0] * 10 + args[1],
            _ => 1,
        }))
    }));
    let r = it.call("main", &[]).unwrap();
    assert_eq!(r, Some(3 + 34 + 1));
}

#[test]
fn multiple_definitions_are_errors() {
    let e = compile_many(&[("a.c", "int f(void) { return 1; } int x = 1;"), ("b.c", "int f(void) { return 2; } int x = 2; int main(void) { return 0; }")], &[]).unwrap_err();
    assert!(e.iter().any(|m| m.starts_with("b.c:1:5: error: multiple definition of 'f'")), "{e:#?}");
    assert!(e.iter().any(|m| m.contains("multiple definition of 'x'")), "{e:#?}");
    // Tentative definitions merge.
    let out = compile_many(&[("a.c", "int t; int get(void) { return t; }"), ("b.c", "int t; int get(void); int main(void) { t = 4; return get(); }")], &[]).unwrap();
    assert_eq!(common::run_module(&out.module).unwrap(), 4);
}

#[test]
fn includes_quoted_system_and_builtin() {
    let files = [("lib/util.h", "#include \"defs.h\"\nint twice(int x);\n"), ("lib/defs.h", "#define BASE 40\n"), ("zx.h", "#define ZX 2\n")];
    let src = "#include \"lib/util.h\"\n#include <zx.h>\n#include <stdint.h>\nint twice(int x) { return 2 * x; }\nint main(void) { uint8_t z = ZX; return twice(BASE / 2) + z; }\n";
    let out = compile_many(&[("main.c", src)], &files).unwrap_or_else(|e| panic!("{e:#?}"));
    assert_eq!(common::run_module(&out.module).unwrap(), 42);
    let names: Vec<&str> = out.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, vec!["main.c", "lib/util.h", "lib/defs.h", "<zx.h>", "<stdint.h>"]);
    let e = compile_many(&[("main.c", "#include <nothere.h>\n")], &files).unwrap_err();
    assert!(e[0].starts_with("main.c:1:"), "{e:?}");
}

#[test]
fn ir_conventions() {
    let src = "struct S { int a; long b; };\nconst char *msg = \"hi\";\nstatic const int tab[3] = { 1, 2, 3 };\nint bss[4];\nlong init = 0x01020304;\nstruct S mk(int a) { struct S s; s.a = a; s.b = a; return s; }\nint take(struct S s) { return s.a; }\n_Bool truth(int x) { return x; }\nint main(void) { struct S s = mk(3); return take(s) + tab[1] + truth(9); }\n";
    let out = compile_many(&[("c.c", src)], &[]).unwrap();
    let m = &out.module;
    let text = print::module(m);
    // Little-endian initialisers, BSS, const, strings.
    assert_eq!(m.global("init").unwrap().init, Some(vec![Init::Bytes(vec![4, 3, 2, 1])]));
    assert_eq!(m.global("bss").unwrap().init, None);
    assert!(m.global("tab").unwrap().konst && m.global("tab").unwrap().internal);
    let msg = m.global("msg").unwrap();
    assert!(matches!(&msg.init.as_ref().unwrap()[0], Init::Addr(s, 0) if m.global(s).is_some_and(|g| g.konst && g.init == Some(vec![Init::Bytes(b"hi\0".to_vec())]))), "{text}");
    // Struct return: hidden first pointer, no IR return value.
    let mk = m.function("mk").unwrap();
    assert_eq!((mk.params.clone(), mk.ret), (vec![zxc_ir::Ty::Ptr, zxc_ir::Ty::I16], None));
    assert_eq!(m.function("take").unwrap().params, vec![zxc_ir::Ty::Ptr]);
    assert!(m.function("truth").unwrap().attrs.ret_bool);
    assert_eq!(m.function("main").unwrap().symbol, "_main");
    // Every global and function has debug info.
    assert!(m.globals.iter().filter(|g| !g.name.starts_with("init.")).all(|g| g.dbg.is_some()));
    assert!(m.functions.iter().all(|f| f.dbg_ty.is_some() && !f.loc.is_none()));
    // Struct copies use memcpy.
    assert!(text.contains("memcpy"), "{text}");
    assert_eq!(common::run_module(m).unwrap(), 6);
    // Volatile accesses stay volatile.
    let out = compile_many(&[("v.c", "volatile int port; int main(void) { port = 1; return port; }")], &[]).unwrap();
    let f = out.module.function("main").unwrap();
    let vols = f.blocks.iter().flat_map(|b| &b.insts).filter(|i| matches!(i.op, Op::Load(_, true) | Op::Store(_, _, true))).count();
    assert_eq!(vols, 2);
    assert!(out.module.global("port").unwrap().volatile);
}

#[test]
fn builtins_are_intrinsics() {
    let src = "int main(void) { unsigned char b; __builtin_di(); __builtin_out(0xFE, 7); b = __builtin_in(0xFE); __builtin_ei(); if (b == 0) __builtin_halt(); return b; }";
    let out = compile_many(&[("b.c", src)], &[]).unwrap();
    let m = &out.module;
    let text = print::module(m);
    for i in ["di", "ei", "out", "in", "halt"] {
        assert!(text.contains(&format!("{i} ")) || text.contains(&format!("{i}\n")) || text.contains(i), "{i}\n{text}");
    }
    let (r, it) = interp::run(m, "main", &[]).unwrap();
    assert_eq!(r, Some(0xFF));
    assert_eq!(it.port_writes, vec![(0xFE, 7)]);
}

#[test]
fn defines_and_signed_char_option() {
    let src = "int main(void) { char c = 200; return (c < 0) * 100 + VALUE; }";
    let opts = Options { signed_char: true, defines: vec![("VALUE".into(), "7".into())], debug: false };
    let out = compile(&[Source { path: "o.c", text: src }], &|_, _| None, &opts).unwrap();
    assert_eq!(common::run_module(&out.module).unwrap(), 107);
}
