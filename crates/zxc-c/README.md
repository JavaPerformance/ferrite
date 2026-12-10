# zxc-c — Ferrite's C frontend

A C99 subset for the Z80 with **16-bit `int`**. It runs the preprocessor, parses
and type-checks every translation unit, and lowers the whole program into **one**
`zxc_ir::Module`. That module passes `zxc_ir::verify::module`, carries debug
information, and runs in the IR interpreter.

```
pp.rs       preprocessor: lexer, directives, macro expansion with hide sets, #if
parse.rs    parser and type checker (one pass), typed AST (ast.rs), types (types.rs)
lower.rs    AST -> zxc-ir: names across units, globals, functions, debug types
headers.rs  built-in freestanding headers
fuzz.rs     csmith-style program generator and reducer (differential testing)
```

## API

```rust
pub struct Options { pub signed_char: bool, pub defines: Vec<(String, String)>, pub debug: bool }
pub struct Source<'a> { pub path: &'a str, pub text: &'a str }
pub struct Diagnostic { pub file: String, pub line: u32, pub col: u32, pub error: bool, pub message: String }
pub struct Output { pub module: zxc_ir::Module, pub warnings: Vec<Diagnostic>, pub files: Vec<(String, String)> }

pub fn compile(sources: &[Source], include: &dyn Fn(&str, bool) -> Option<String>, opts: &Options)
    -> Result<Output, Vec<Diagnostic>>;
pub fn compile_one(path: &str, text: &str) -> Result<Output, Vec<Diagnostic>>; // no includes, default options
pub mod fuzz { pub fn generate(seed: u64) -> String;
               pub fn reduce(src: &str, still_fails: &mut dyn FnMut(&str) -> bool) -> String; }
```

- Each `Source` is a translation unit (TU). Macros and statics belong to their
  TU. External symbols are merged across TUs.
- `include(path, system)` reads files:
  - `#include "x"` first tries the path joined with the including file's
    directory and normalised, with `system = false`. If that fails, it tries
    the built-in headers, then `include("x", true)`.
  - `#include <x>` tries the built-in headers first, then
    `include("x", true)`.
- `Output.files` lists every file read, in the order it was first read, as
  (path, text). Files found as `<x>` are listed as `"<x>"`, built-in headers
  included.
- `Diagnostic` displays as `file:line:col: error: message`, or with `warning:`
  for a warning. All errors are reported, up to 200 per TU: lexing, the
  preprocessor, parsing and lowering. Lowering only starts when parsing found
  no errors.
- `Options.debug` changes nothing. The frontend always emits statement markers
  and `dbg.declare`, so debug and release builds have the same semantics.
- `Options.defines` work like `-D name=value`. When plain `char` is unsigned
  (the default), `__CHAR_UNSIGNED__` is defined.
- Predefined macros: `__ZXC__ 1`, `__Z80__ 1`, `__SIZEOF_INT__ 2`,
  `__SIZEOF_LONG__ 4`, `__SIZEOF_POINTER__ 2`, `__STDC__ 1`,
  `__STDC_VERSION__ 199901L`, `__STDC_HOSTED__ 0`, `__CHAR_BIT__ 8`. Plus
  `__FILE__` and `__LINE__`.

## Language subset

| Feature | Status |
|---|---|
| `char` (unsigned by default; `Options.signed_char`), `signed`/`unsigned char` | 8 bits, IR `i8` |
| `short`, `int`, enums | 16 bits, IR `i16` |
| `long` | 32 bits, IR `i32` |
| `_Bool` | IR `i8`; converting to it means `x != 0` |
| pointers, function pointers | 16 bits, IR `ptr` |
| arrays (1-D and multi-dimensional), `struct`, `union`, `enum`, `typedef` | yes; layout is packed (see the decisions below) |
| `const`; `volatile` (→ volatile IR load/store and `Global.volatile`) | yes |
| `static`, `extern`, tentative definitions, static locals | yes |
| all operators, including `?:`, `,`, compound assignment, `++`/`--` | yes |
| `if`, `while`, `do`, `for` (with declarations), `switch` (→ IR `switch`), `goto`, labels, `break`, `continue` | yes |
| recursion, mutual recursion, calls through pointers | yes |
| initialisers: nested braces, brace elision, strings for `char` arrays, `char *s = "..."`, address constants, designators (`.f`, `[i]`, nested) | yes |
| struct assignment, struct parameters and returns | yes (memcpy, hidden pointers) |
| unprototyped `f()` declarations and calls | yes (default promotions) |
| Bit-fields, variadic definitions and calls | Supported, including `<stdarg.h>` and formatted integer output. |
| `long long`, `float`/`double`, VLAs, `_Complex` | Diagnosed as unsupported. |
| compound literals, statement expressions, wide strings, K&R parameter lists | error |
| `__attribute__((noinline))` | Keeps a routine out of line. |

Integer rules with a 16-bit `int`:

- `char`, `short` and `_Bool` promote to `int`. `unsigned short` promotes to
  `unsigned int`.
- In the usual arithmetic conversions, `long` beats `unsigned int`, because
  `long` holds every `unsigned int` value.
- Decimal constants are `int`, then `long`, then `unsigned long`. Hex and
  octal constants can also be `unsigned int`.
- Signed overflow wraps.
- Division by zero and over-wide shifts follow the IR rules:
  - `udiv x,0` gives all ones.
  - `sdiv x,0` gives -1 or 1.
  - Remainder by 0 gives `x`.
  - `INT_MIN / -1` gives `INT_MIN`.
  - A shift by at least the width gives 0, or the sign for an arithmetic
    `>>`.

### Preprocessor

- `#include "..."` and `<...>`. `#pragma once` is supported, and includes
  nest up to 32 deep.
- Object-like and function-like `#define` with `#`, `##` and `__VA_ARGS__`.
  `#undef`.
- Conditionals: `#if`, `#ifdef`, `#ifndef`, `#elif`, `#else`, `#endif`,
  with `defined`. Expressions use 64-bit signed or unsigned arithmetic.
- `#error` and `#warning`.
- `#pragma once` is known. Other pragmas are ignored with a warning.
- `#line N` changes the numbering of the following lines and of `__LINE__`.
- Macro expansion follows Prosser's algorithm with hide sets, and is checked
  against the C99 6.10.3.5 example.

### Built-in headers

- `<stdint.h>`: `int8_t` to `uint32_t`, the least and fast types,
  `intptr_t`, `intmax_t`, the `*_MIN`/`*_MAX` limits, `SIZE_MAX`, and the
  `INTn_C` macros.
- `<stdbool.h>`.
- `<stddef.h>`: `size_t = unsigned int`, `ptrdiff_t = int`, `NULL`,
  `offsetof`.
- `<limits.h>`: `INT_MAX = 32767` and the other limits.

Library headers such as `string.h`, `stdlib.h` and `zx.h` come from zxc-rt
through `include(name, true)`.

## Ferrite extensions

- `T name(params) __contract("routine(...) ...");` is a declaration only. It
  becomes an IR `Extern` whose `symbol` is the text before `(` and whose
  `contract` is the whole text. A `__contract` on a function that is defined
  in C is ignored, with a warning.
- These builtins become IR intrinsics:
  - `__builtin_memcpy(dst, src, n)` and `__builtin_memset(dst, byte, n)`
    return `dst`.
  - `__builtin_in(port)` returns an `unsigned char`.
  - `__builtin_out(port, byte)`.
  - `__builtin_halt()`, `__builtin_di()`, `__builtin_ei()`.

## IR conventions

### Names and symbols

- A function's IR name is its C name, with `symbol = "_" + name`.
- An internal (static) name that is also declared at file scope in another TU
  is renamed: IR name `name.N`, symbol `__sN_name`, where N is the 1-based
  index of its TU. Every colliding static is renamed, including the one in the
  first TU.
- Static locals:
  - IR name `func.var.k`.
  - Symbol `__sN_func__var__k`.
  - They get the same renaming as other statics.
- String literals are deduplicated per TU:
  - They are constant, NUL-terminated globals.
  - IR name `str.T.k`, symbol `__strN_k`.
- Symbols never contain dots.

### Externs and globals

- A function that is declared but defined in no TU becomes an `Extern`:
  - Its symbol is `_name`, or the contract's routine name.
  - `ret_bool` is set for `_Bool` returns.
- An extern variable that no TU defines becomes
  `Global { external: true, init: None, symbol: "_name" }`.
- Global initialisers:
  - They are little-endian `Init` items (`Bytes`, `Addr`, `Zero`).
  - All-zero non-const objects get `init: None` (BSS).
  - Const objects and strings get `konst`.
  - Every global gets `dbg: Some((type, loc))`, except compiler templates.

### Functions and calls

- Locals and parameters live in slots, with `dbg.declare` at their
  declaration.
- Parameters are stored into their slots in the entry block. `DbgVar.param`
  gives the C index.
- Lexical scopes come from `Function::add_scope`.
- `Function.dbg_ty` is set.
- `attrs.internal` is set for `static`, `attrs.ret_bool` for `_Bool` returns.
- Calls are `Direct` (by IR name) or `Indirect`. Argument types: `char` and
  `_Bool` → `i8`; `short`, `int` and enums → `i16`; `long` → `i32`;
  pointers and structs → `ptr`.
- A struct return is a hidden first `ptr` argument to the destination, and
  the IR function returns nothing.

### Instructions and blocks

- Comparisons give `i1`, which is zero-extended where an `int` is needed.
- `&&`, `||`, `!` and `?:` branch through blocks.
- Every instruction has a source location. Only constants made up by the
  compiler may have line 0; the corpus test checks this.
- There is an `Op::Stmt` at the start of every statement. In a `for`, there
  is one at the init, the condition and the increment. `while` and `do`
  conditions get one. A declaration gets one per line of initialised
  declarators.
- Dead code after `return`, `break`, `continue` or `goto` goes into a fresh
  block.
- Every block is terminated: unreachable leftovers end in `unreachable`.

## Tests

`cargo test -p zxc-c` runs these tests. Each test binary runs at most 4 gcc
at a time, behind a semaphore; set the threads to `--test-threads 4`.

| Test | What |
|---|---|
| `src/types.rs`, `src/fuzz.rs` units | promotions and conversions; generator determinism; the reducer |
| `tests/pp.rs` | macros (C99 6.10.3.5 example), conditionals, includes, `#line`, `__LINE__`/`__FILE__`, splices, pragmas |
| `tests/errors.rs` | `file:line:col` messages, M6 errors, every error reported |
| `tests/lang.rs` | language features run through the interpreter, before and after `passes::run` |
| `tests/program.rs` | several TUs (statics renamed, externs merged, multiple definitions), contracts, includes, IR conventions, intrinsics, options |
| `tests/debug.rs` | `dbg.declare`, params, scopes, debug types (recursive structs, typedefs), statement-trace order |
| `tests/corpus.rs` | every `crates/zxc/tests/corpus/NNN_name.c`: `// expect:` before and after the passes, locations, markers; `// host: yes` programs also with gcc |
| `tests/nopanic.rs` | token soup, mutated programs, deep nesting on a 2 MB stack; a watchdog reports hangs (`ZXC_NOPANIC_SCALE=N` multiplies the work) |
| `tests/fuzz.rs` | 300 generated programs, gcc against the interpreter before and after the passes (without gcc, only the interpreter); `--ignored`: 10,000 seeds on 4 threads |

### Corpus programs

- The first line is `// expect: N`, main's result as a u16.
- The second line is `// host: yes|no`.
- Host programs are compiled with
  `gcc -std=c99 -fwrapv -funsigned-char -O0 -Dmain=prog_main` plus a driver
  that prints `(unsigned)(uint16_t)prog_main()`. There, `int` is 32 bits, so
  host programs either keep values within 16 bits or use `<stdint.h>` types.
- `host: no` programs test 16-bit behaviour and IR-defined edge cases
  (`sizeof(int) == 2`, wrap-around, division by zero, wide shifts). Their
  expected values were worked out by hand.

### Fuzzing

The generated programs are portable between this compiler and a host with a
32-bit `int`:

- Every operation is cast back to a fixed-width type.
- Comparisons cast both sides to one type.
- Division goes through guarded helpers or uses non-zero constant divisors.
  `INT32_MIN / -1` is guarded too.
- Shift counts are masked below the promoted width. Array indexes are masked.
- Calls appear only as whole statements whose target address does not depend
  on the call, so evaluation order never matters.

`main` returns `checksum()`, a 16-bit hash of every global. A mismatch is
reduced automatically with `fuzz::reduce`, line by line and then expression by
expression, before it is reported. The debug tool `cargo run -p zxc-c
--example zxcc -- FILE.c [--ir] [--opt]` (or `-- --gen SEED`) compiles,
prints the IR and runs the program.

## M1 decisions

- **Packed layout.** Every alignment is 1, so structs have no padding
  (`sizeof(struct { char c; int i; long l; char *p; }) == 9`). The Z80 has no
  alignment rules, and packing saves memory.
- **Struct parameters.**
  - The caller copies the argument into a temporary and passes its address.
  - The callee copies it again into its own parameter slot. This keeps
    "parameters live in slots" and the debug info uniform.
  - The second copy can be removed later by an optimisation.
- **Falling off the end of a non-void function returns 0**, as `main` does,
  instead of being undefined.
- **Unprototyped calls.**
  - Arguments get the default promotions and are then converted to the
    callee's IR signature when it is defined in the program.
  - A call with arguments to an undefined, unprototyped function is an error:
    declare it with a prototype.
- **Static renaming uses the TU index** (`name.N`, `__sN_name`), and every
  colliding static is renamed. Names are then stable no matter the order of
  the other TUs' definitions.
- **Every declared-but-undefined function becomes an `Extern`**, even if
  nothing calls it.
- **Tentative definitions in several TUs merge.** The largest wins, and the
  storage is zero-initialised. Two initialised definitions are an error.
- **Constant local aggregates are copied from a template.** If every
  initialiser element is a constant, the object is over 4 bytes and there are
  over 2 elements, the frontend makes an internal const template global
  (`init.T.k`) and copies it with memcpy. Other aggregates are zero-filled with
  memset (only when the initialisers do not cover every byte) and then stored.
- **Plain `char` is unsigned.** A character constant is an `int` holding the
  char's value (0 to 255; -128 to 127 with `signed_char`).
- **Strings are not merged across TUs.**
- **System headers appear in `Output.files` as `"<name>"`.**
- **Debug types do not record `const` or `volatile`.**
- **The parser has nesting limits**, so no input can overflow the stack. A
  hostile input gets a clear error instead. The limits are:
  - 200 levels of expressions, declarators or initialisers;
  - 600 levels of statements (long `else if` chains);
  - 2000 binary operators in a row at one level.
- **Calls are located at the callee expression**, usually the function name,
  for diagnostics and debug locations.
