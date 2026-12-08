//! Diagnostics: file:line:col, M6 features, all errors reported.
mod common;
use common::*;

fn has(src: &str, want: &str) {
    let e = errors(src);
    assert!(e.iter().any(|m| m.contains(want)), "wanted {want:?} in {e:#?}");
}

#[test]
fn unsupported_features_name_m6() {
    has("long long x;", "t.c:1:1: error: 'long long' is not supported in zxc's C: long (32 bits)");
    has("long x = 1LL;", "'long long' constants are not supported in zxc's C: use the L suffix");
    has("int main(void) {\n  float f;\n  return 0; }", "t.c:2:3: error: 'float' (floating point) is not supported in zxc's C: use an integer type");
    has("double d;", "'double' (floating point) is not supported in zxc's C");
    has("int f(int n) { int a[n]; return 0; }", "t.c:1:22: error: variable-length arrays are not supported in zxc's C: give the size as a constant");
    has("int main(void) { return 1.5; }", "floating-point constants are not supported in zxc's C (there is no float type)");
    has("_Complex c;", "t.c:1:1: error: complex types are not supported in zxc's C (there is no floating point)");
}

#[test]
fn m6_bitfield_designator_and_varargs_errors() {
    has("struct S { int *p : 3; };", "t.c:1:19: error: bit-field 'p' has the type 'int *' (a bit-field must have an integer type)");
    has("struct S { int a : 17; };", "the width of bit-field 'a' (17) exceeds its type 'int' (16 bits)");
    has("struct S { long a : 33; };", "exceeds its type 'long' (32 bits)");
    has("struct S { _Bool b : 2; };", "exceeds its type '_Bool' (1 bits)");
    has("struct S { unsigned a : 0; };", "bit-field 'a' has zero width");
    has("struct S { unsigned a : -1; };", "bit-field 'a' has a negative width");
    has("struct S { unsigned a : 3, a : 2; };", "duplicate member 'a'");
    has("struct S { unsigned a : 3; } s; unsigned *p = &s.a;", "cannot take the address of a bit-field");
    has("struct S { unsigned a : 3; } s; int n = sizeof s.a;", "sizeof applied to a bit-field");
    has("struct S { int a, b; } s = { .c = 1 };", "t.c:1:31: error: 'struct S' has no member named 'c'");
    has("int a[3] = { [3] = 1 };", "t.c:1:14: error: array index 3 in the initialiser is outside the array");
    has("int a[3] = { [-1] = 1 };", "outside the array");
    has("int a[3] = { .x = 1 };", "a field designator in an array initialiser");
    has("struct S { int a; } s = { [0] = 1 };", "an array designator in a struct initialiser");
    has("int a[9] = { [1 ... 3] = 1 };", "designator ranges ([a ... b]) are not supported");
    has("struct S { unsigned a : 3; } s = { .a.b = 1 };", "designator into a bit-field");
    has("int x = { .a = 1 };", "designator in the initialiser of a scalar");
    has("int f(...);", "a function with variable arguments needs a named parameter before '...'");
    has("#include <stdarg.h>\nint f(int n) { va_list ap; va_start(ap, n); return 0; }", "va_start used in a function without variable arguments");
    has("#include <stdarg.h>\nint f(int n, ...) { int x = 0; return va_arg(x, int); }", "va_arg needs a va_list variable");
    has("#include <stdarg.h>\nint f(int n, ...) { va_list ap; va_start(ap, n); va_arg(ap, void); return 0; }", "va_arg cannot read a 'void'");
    has("int f(int n, ...); void g(void); int main(void) { return f(1, g()); }", "void value used as an argument");
}

#[test]
fn positions_and_messages() {
    has("int main(void) {\n  return x;\n}", "t.c:2:10: error: 'x' undeclared");
    has("int main(void) {\n  int a;\n  a = ;\n}", "t.c:3:7: error: expected an expression");
    has("int main(void) { foo(); }", "implicit declaration of function 'foo'");
    has("int main(void) { int a; a.x = 1; }", "request for member 'x'");
    has("struct S { int a; }; int main(void) { struct S s; return s.b; }", "has no member named 'b'");
    has("int main(void) { const int c = 1; c = 2; return c; }", "read-only");
    has("int f(int a, int b); int main(void) { return f(1); }", "f: 1 argument given, 2 expected\n  note: t.c:1: int f(int a, int b)");
    has("int main(void) { break; }", "'break' outside a loop or switch");
    has("int main(void) { goto nowhere; }", "label 'nowhere' used but not defined");
    has("int main(void) { switch (1) { case 1: case 1: break; } }", "duplicate case value");
    has("int x = 1; int x = 2;", "redefinition of 'x'");
    has("#error stop here\n", "t.c:1:2: error:");
    has("#if 1\nint x;\n", "unterminated #if");
    has("int g; int *p = &g + 1; int y = g;", "not a constant");
}

#[test]
fn every_error_is_reported() {
    let e = errors("int main(void) {\n  a = 1;\n  b = 2;\n  return c;\n}\n");
    assert!(e.len() >= 3, "{e:#?}");
    assert!(e[0].starts_with("t.c:2:"), "{e:#?}");
    assert!(e.iter().any(|m| m.starts_with("t.c:4:")), "{e:#?}");
}
