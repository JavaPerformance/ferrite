# zxc-basic

Ferrite BASIC is Ferrite’s independent Rust implementation of the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). The `zxc` driver compiles BASIC through the same IR, backend, runtime and debug information as C. [Boriel BASIC documentation](https://zxbasic.readthedocs.io/en/latest/) · [Attribution and licences](../../licenses/boriel/README.md)

A BASIC program can be the main program of a project or a source beside
C and asm (each calls the other's functions); the Game Kit's routines
come through the generated `kit.bas`.

```basic
#include "kit.bas"

DIM score AS UInteger
DIM name AS String = "Ann"

FUNCTION FASTCALL twice(x AS UInteger) AS UInteger
    ASM
        add hl,hl
    END ASM
END FUNCTION

SUB showScore
    PRINT AT 0, 0; INK 6; name; ": "; score
END SUB

score = twice(21)
showScore
```

| Stage | Module |
|---|---|
| Preprocessor: `#include "file"` / `<file>` / `once`, `#pragma once`, `#define` (with parameters), `#ifdef` / `#ifndef` / `#if` / `#else` / `#endif`, `#pragma` options | `pp` |
| Lexer (keywords, `$` names, numbers in every notation, `_` continuation, `REM` / `'`) and `ASM ... END ASM` capture | `lex` |
| Parser (precedence settled by experiment; Sinclair-style `LEN a$`, `PEEK 23672`) | `parse` |
| Types, constants (folded as zxbc does), lowering to zxc-ir with full debug info (lines, variables, Strings, arrays, scopes) | `lower` |
| Inline assembler adapter (zxbasm syntax to z80-asm; `PROC` / `LOCAL`) | `asm` |
| Features of later milestones: an error with a code, the milestone and the fallback | `unsupported` |
| Generator of typed programs for the differential tests | `fuzz` |

B1: Byte, UByte, Integer, UInteger, Long, ULong and String; `DIM`
(scalars, arrays, `=> {...}` initialisers, `AT`), `CONST`, implicit
types from the first value; every integer operator (`bAND bOR bXOR bNOT
SHL SHR MOD`); `IF` / `ELSEIF`, `FOR` / `STEP`, `WHILE`, `DO ... LOOP`
(`WHILE` / `UNTIL` either end), `EXIT` / `CONTINUE`, `GOTO` / `GOSUB` /
`RETURN`, labels and line numbers; `SUB` / `FUNCTION` with `ByVal` /
`ByRef`, recursion, `FASTCALL` / `STDCALL`, `DECLARE` (with a
`CONTRACT` for asm routines); `@` (variables, array elements, SUBs,
labels), `PEEK` / `POKE` (typed too), `IN` / `OUT`, `USR`, `CAST`;
inline `ASM` (also after `END`: data and routines are kept);
`PRINT` (`AT`, `TAB`, `;` `,` `'`, colours, embedded control codes),
`CLS`, `BORDER`, `INK` ... `OVER`, `PAUSE`, `BEEP` (a constant BEEP is
worked out at compile time, bit-exact with the ROM), `INKEY$`, `CHR$`,
`CODE`, `LEN`, `STR$`, slicing, `RANDOMIZE` / `RND * n`, `END` / `STOP`.

Later releases also implement Float, Fixed, graphics, DATA/READ/RESTORE, records, dynamic arrays, INPUT and library includes. The [BASIC user guide](../../docs/programming/basic-user.md) teaches the language through a tide gauge. The [BASIC reference](../../docs/programming/basic-reference.md) covers the current dialect, build options and Spectrum services.

Use `zxc check --compat game.bas` to see diagnostics for the actual source, including Ferrite extensions. In an eligible BASIC-only project a separately installed zxbc can build the program when its only errors are unsupported features. See the reference for the fallback settings and gap log.

Options (`zxc_basic::Options`, the manifest's `[basic]`): `array_base`,
`string_base`, `ignore_case`, `explicit`, `strict` (zxbc's options), and
whether the program is the main program. Their `#pragma`s hold from
their line on (a SUB is compiled with the bases where it stands), and
`#pragma push(name)` / `pop(name)` save and restore one; `case_insensitive`
is the whole program's (its value at the end), but SUBs and FUNCTIONs
declared where it holds answer to any spelling (zxc's libraries).

## Clean room

Designed from Boriel's public documentation and zxbc's observable
behaviour only: zxbc (the development oracle, 1.19.0, installed by
`tools/zxbc-oracle.sh` into `target/zxbc-venv`) is run, never read. Every
rule the documentation leaves open is an experiment kept as a named test
in `crates/zxc/tests/basic_oracle.rs`.

## Tests

`cargo test -p zxc-basic` (the preprocessor, the asm adapter, 200
generated programs compiling); the end-to-end tests are in `crates/zxc`
(`basic_corpus`, `basic_oracle`, `basic_project`, `basic_debug`,
`basic_beep`), `crates/ferrite-games` (`kit_basic`: the Kit demo in
BASIC, every Kit routine from BASIC; `dodge`: the small BASIC game in
`games/dodge`), `crates/zx-unit` and `crates/ferrite-ai` (BASIC SUBs and
FUNCTIONs called by name).
