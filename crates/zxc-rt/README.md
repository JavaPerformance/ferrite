# zxc-rt

The runtime library of the Ferrite compilers: Z80 assembler modules with
`;@` contracts, the C library headers, and the table of which module
defines which routine (only the modules a program uses are assembled,
`closure` adds their dependencies).

## Linking by routine (M12a)

Of the modules `closure` picks, the driver (`crates/zxc/src/strip.rs`)
links only the routines the program reaches: a routine is the text from
its `;@` contract to the next contract (helpers and tables without a
contract go with the routine before them), and it stays when kept code
names any of its labels (calls, jumps into its tail, `dw` tables, EQU
expressions), or when the routine before it falls through into it. The
rest is commented out in the listing (`; (unused)`); a module of which
nothing is reached is not linked at all, and a zeroed variable (`BSS`)
is placed only when kept code names it. So, when writing a module:

* give every entry point a contract (a label without one is part of the
  routine above it, and is linked only with it);
* a routine that runs into the next one needs no marking: the last
  instruction decides (anything but an unconditional `jp`, `jr` or `ret`
  keeps the next routine);
* labelled data and EQUs before the first contract are linked only when
  named; `;@` lines are declarations, not uses;
* `IF`/`IFDEF` ... `ENDIF` may sit inside routines (both branches' names
  count as uses); keep each conditional within one module.

`--fno-rt-strip` (or `ZXC_OFF=rt-strip`) links whole modules as before.

| module | routines |
|---|---|
| `start` | `__zxc_start` (keeps IY, HL', SP for BASIC, zeroes BSS, calls `main`, returns its value in BC), `__zxc_exit` |
| `init` | `__zxc_init` (zeroes BSS; for asm-main projects that call C) |
| `mul` | `__zxc_mul16`, `__zxc_umul16x32`, `__zxc_mul32` |
| `div` | `__zxc_udiv16`, `__zxc_sdiv16`, `__zxc_neg_hl`, `__zxc_udiv32`, `__zxc_sdiv32`, `__zxc_neg32` |
| `shift` | `__zxc_shl16`, `__zxc_lshr16`, `__zxc_ashr16`, `__zxc_shl32`, `__zxc_lshr32`, `__zxc_ashr32` |
| `scratch` | `__zxc_l`, `__zxc_r` (the 32-bit helpers' operands) |
| `string` | `memcpy`, `memmove`, `memset`, `memcmp`, `strlen`, `strcpy`, `strcat`, `strcmp`, `strchr` |
| `stdlib` | `abs` (and `exit` from `start`) |
| `heap` | `__zxc_malloc`, `__zxc_free`, `__zxc_realloc`, `__zxc_calloc` (C `malloc` ... in `<stdlib.h>`; M2's strings) |
| `report` | `__zxc_report` (checked builds: stop with a code and a red border) |
| `kitstart` | `__zxc_start`, `__zxc_exit` for the Kit profile (`Runtime::Kit`: SP = `STACK_TOP`, no return to BASIC) |
| `bnum` | `__zxc_utoa`, `__zxc_div10`, `__zxc_neg_dehl` (BASIC: numbers as decimal text) |
| `bstr` | BASIC Strings on the heap: `__zxc_str_new`, `_dup`, `_concat`, `_append`, `_slice`, `_cmp`, `_len`, `_chr`, `_code`, `_u32`, `_i32` (STR$), `_free_n` |
| `bprint` | BASIC PRINT on the ROM's screen and colour variables: `__zxc_pr_begin`, `_char`, `_str`, `_u16`, `_i16`, `_u32`, `_i32`, `_perm`, `__zxc_cls`, `__zxc_scroll` |
| `bsys` | BASIC statements through the ROM: `__zxc_border`, `__zxc_pause`, `__zxc_beep` / `_beep_fp` (ROM BEEP) and `__zxc_beeper` (a constant BEEP: BEEPER with what the compiler worked out), `__zxc_inkey`, `__zxc_randomize`, `__zxc_rnd`, `__zxc_usr`, `__zxc_str_fu32` / `_fi32` (STR$ of a 32-bit value past 99999999: the ROM's PRINT-FP) |

The heap is a fixed region (`__zxc_heap` .. `__zxc_heap_end`, placed by
the driver; `[compile] heap`, default 4768 bytes) managed as an
address-ordered first-fit free list with coalescing; 2-byte headers,
blocks of at least 4 bytes. With `[compile] checks` (`__ZXC_CHECKS`)
running out of memory and freeing something that is not an allocated
block stop the program with a report (`__zxc_report_code` 1 or 2);
without, malloc returns NULL. Not interrupt-safe: allocate and free in
the main program only.

BASIC Strings (`rom` profile) are heap blocks `[length:u16][bytes]` held
by a 2-byte handle (0 is ""); the compiler frees a statement's temporary
strings at its end, and a variable's old value when it is assigned. PRINT
follows Sinclair BASIC's control codes (comma, AT, TAB, INK ... OVER, 8 =
keep) with zxbc's observed rules: the 32nd character moves to the next
line at once, AT outside rows 0-23 or columns 0-32 is ignored.

Division and shifts implement the IR's defined semantics (division by zero,
`MIN / -1`, counts beyond the width). Headers: `<string.h>`, `<stdlib.h>`,
`<zx.h>` (screen addresses, ports, border, keyboard rows); the freestanding
ones (`<stdint.h>` ...) come with `zxc-c`.

## Tests

`cargo test -p zxc-rt` assembles every module with z80-asm and runs each
routine on the Z80 core against `zxc_ir::eval_bin` (edge cases and random
operands), checks every contract with `zxc_contract::check` (registers
changed versus declared), and checks the `cost` claims against measured
T-states. The heap runs 4 seeds x 3000 random malloc/calloc/realloc/free
against a Rust model of the same allocator (addresses, contents, the free
list after every step) and the checked mode's reports.
