# Writing games with the Ferrite Game Kit in C and BASIC: an ergonomics review

Review and design only (2026-12-07). Nothing in the tree was changed to
write it. The subject is how pleasant it is to write a game in C and,
above all, in BASIC on top of the Game Kit as zxc compiles it today. It
covers:

- the bindings as generated today: `crates/zxc-contract/src/bind.rs`
  writes them and `crates/zxc/src/kit.rs` selects the modules and lays out
  memory. Both Kit 1 (`core screen bg sprites input sound util`) and the
  Kit 2 modules present (`maths pixel frame sched bank wire`) were
  generated;
- the two Kit demos `games/kit/demo-c` and `games/kit/demo-bas` (with
  `games/kit/demo` in asm as the reference), and `games/dodge` as a
  plain-BASIC comparison;
- zxc's diagnostics for the mistakes a game programmer actually makes,
  set against zxbc 1.19.0 (the oracle in `target/zxbc-venv`);
- the generated code, read from the listings.

Method: both demos and about forty deliberately wrong programs were
built through the project build (`zxc::project::build_project_with`, the
path `ferrite-games` takes). Then `build/include/kit.h`, `kit.bas`,
`asm.h`, `asm.bas`, `build/kit.asm` and the listings were read. The same
mistakes went through zxbc where it can build them. Messages are quoted
verbatim. T-states are uncontended.

Two things are already decided for M6 and are refined here rather than
proposed again: (1) `;@ struct` records generated as BASIC `TYPE`s, so
that `s.x = s.x + 2` replaces field `PEEK`/`POKE`; (2) `String` arguments
accepted by text parameters, replacing `PEEK(UInteger, @title) + 2`. The
refinements are in F8 and F9.

Terms used below:

- **zxc-only**: a construct zxbc has no equivalent for. M6 requires
  `zxc check --compat` to report it (F17).
- **Cost**: S is a day or less, M is two to five days, L is more than a
  week. This is design and implementation time, not run time.
- **Contracts**: the `;@` lines and `EQU`s in `games/kit/*.asm`.
  Comment-only changes and new `EQU`s add no bytes, so Kit 1 stays
  bit-identical (Kit 2 PLAN §3, principle 9).
- **Generator**: `bind.rs` and `kit.rs`.
- **BG task**: a small standalone binding-generator task outside the
  milestones. Several findings below fit into one such task of about a
  week.

## 1. Summary: the ten most valuable changes

Ranked by benefit to a game programmer per unit of cost. Numbers 1–3
remove silent wrong behaviour or a crash, or boilerplate found in almost
every program, at small cost. Numbers 4–7 let a programmer find, read and
fix things without opening the Kit's asm. Numbers 8–10 are the larger
structural improvements; two of them refine M6.

| # | Change | What the game programmer gets | Cost | Run time | Milestone |
|---|---|---|---|---|---|
| 1 | **Extra outputs become optional** (F1). Also fix the internal compiler error on a runtime out-pointer and split packed outputs. | `kit_rand()` and `kit_print_str(text, 0, 0, attr)` in both languages; no dummy `DIM seed`/`cursor`/`attr`. Out-pointers that are parameters or array elements work instead of crashing the compiler. | S–M | BASIC saves 51 T and 8 bytes per `kit_rand` call and 89 T and 14 bytes per `kit_print_str` call; C unchanged | BG task (the bug fix first) |
| 2 | **Catch the missing `@`** (F2). Address parameters reject 8-bit values; whole arrays and asm data pass as addresses; C pointers are typed and `const`. | `kit_spr_set(0, 10, 20, gfx_ball, ...)` stops building a garbage sprite in silence; `kit_sfx_play(sfxZap, 1)` just works; demo-c's two warnings go away | S | 0 T | BG task + M6 |
| 3 | **Warn when logical `AND`/`OR`/`NOT` meets a bit constant** in BASIC (`IF k AND KIT_IN_RIGHT`), and when C's `&`/`\|` meets `==` without parentheses (F3) | The most likely BASIC input bug (any key moves right) is caught at compile time | S | 0 T | M6 (BASIC), BG task (C) |
| 4 | **Hide the Kit's internals** with `;@ internal` (F4) | About 35 of the 96 Kit 1 routines (`kit_isr`, `kit_spr_blit`, `kit_fwd_copy`…) leave the completion list and can no longer be called by accident | S | 0 T | BG task |
| 5 | **A name for every magic number** (F5): ink/paper/bright/flash, sprite colour masks, text codes, `gx` modes, sfx flags, wireframe erase modes | `KIT_BRIGHT + KIT_INK_RED` instead of `$42`, `KIT_SPR_OWN_INK` instead of `$F8` | S | 0 T (folded constants; no Kit bytes change) | BG task + every K-stage |
| 6 | **Documentation where the programmer looks** (F6): a `;@ doc` line in parameter words, correct extraction, comments in `kit.bas` too, cost and `requires` in plain text, studio hover | Every routine explains itself in the editor; no wrong one-liners (`mus_stop: mus_play: HL = song: start it.`) | M | 0 T | BG task + M5 (hover) |
| 7 | **Diagnostics that name the fix** (F7, §3): module not selected, did-you-mean, signature in arity errors, callback shape, constant `requires` checked, internal errors as `file:line` | `kit_spr_set is in Kit module 'sprites', which ferrite-game.toml does not select` instead of `variable KIT_IN_FIRE is not declared (declare it with DIM, or assign it first)` | M | 0 T | BG task + M6 |
| 8 | **Kit tables as typed arrays** (F8): `kit_spr(i).x` / `kit_spr[i].x`, `kit_bg_map(row, col)`. Includes correct `TYPE` padding and a reference rule for `ptr<record>` results. Refines M6 (1). | BASIC sprite code without `PEEK`, `POKE` or a pointer variable; the latent `TYPE` offset bug is fixed before it can bite | M (inside M6's `TYPE` work) | Faster: constant slot 13 T per field read; variable slot 23 T to address the record, against 89 T for `kit_spr_slot` + IX shuffle today | M6 |
| 9 | **Text without tricks** (F9): literals and `String`s to text parameters with the 0 terminator guaranteed, `KIT_TXT_*` codes, `const char *` in C. Refines M6 (2). | `kit_print_str("SCORE" + CHR$(KIT_TXT_NL) + "HI", 0, 0, attr)` | M (inside M6) | literal: `ld hl,lit` 10 T, no heap; `String` variable 28 T, as today's trick | M6 |
| 10 | **`kit_setup()`, `kit_start()`, `kit_frame_begin()`, `kit_frame_end()`** (F10), generated from `;@ setup` / `;@ frame` lines for the selected modules | Eight Kit set-up calls and seven frame calls, in an exact order, become four calls that cannot be put in the wrong order | S–M | +17 T per wrapper (one CALL; the last step is a JP): 34 T per frame | K5, or a BG task before K3 |

Close behind (F11–F21): split packed coordinates in the Kit 2 contracts
before K3 freezes them; make `check --compat` report the Kit's zxc-only
constructs, as M6 already requires (today it reports none); typed hex
`CONST`s; read-only Kit variables and fields; parameter names that are not
BASIC words; `zxc build DIR`; typed sound-effect data; and M7 code
generation notes.

### Outright bugs found (fix regardless of the proposals)

1. **Internal compiler error when an extra output goes through a runtime
   pointer** (C and BASIC). Repro and analysis in F1. Any `kit_rand(p)`
   where `p` is a pointer variable, a parameter or a BYREF argument that is
   itself a BYREF parameter or an array element fails with
   `main: internal: value %2 has no location at Loc { file: 0, line: 7, col: 9 }`.
2. **`TYPE` blocks in `kit.bas` leave out padding**. `bind.rs` writes
   `user(15) AS UByte ' +16` right after `key` at +7, so a real `TYPE` puts
   `user` at +8. `kit_fr_task.budget` comes out at +7 instead of +8. This
   is latent today because zxc skips `TYPE`; it becomes wrong addresses on
   the day M6 implements `TYPE` (F8).
3. **The doc line in `kit.h` comes from the wrong routine** when routines
   share a comment block, and is cut at "e.g. ". Examples:
   `mus_stop: mus_play: HL = song: start it.`,
   `ay_silence: AY output.`,
   `isr_hook: The hooks are a JP (or a RET) in the variables.`,
   `mus_external: HL = a player's per-frame routine (it writes the AY itself, e.g.`,
   and in Kit 2 `bk_dzx0: The last offset is kept negated...` (F6).
4. **`zxc check --compat` passes a Kit program that zxbc cannot build**.
   It prints `zxc: no unsupported features` for demo-bas with its generated
   `kit.bas`, while zxbc stops at the first `TYPE` with
   `Syntax Error. Unexpected token 'AS'` and also rejects `DECLARE EXTERN`
   and `CONTRACT` (F17).
5. **README drift**. `games/kit/README.md` (lines 49–50) says register C
   outputs "are written as the pair `BC`". The parser in
   `crates/zxc-contract/src/lib.rs` (line 1080) and DESIGN §4 say a non-bool
   output `C` is register C. The README rule is what forces packed outputs
   such as `print_str -> BC=cursor:u16` (F1, F21).
6. **demo-c does not build cleanly**. It emits
   `main.c:81:22: warning: argument passing discards 'const' from the pointed-to type`
   and the same warning at `main.c:96:19`, because every Kit pointer
   parameter is `void *` (F2).

## 2. Findings

Each finding has the same parts: what happens today; the proposal; a
before and after; the effect on generated code and speed; the effect on
zxbc compatibility; where the change lives; and the milestone.

---

### F1. Extra outputs: optional, split, and working through any pointer

**Today.** Every output after the first becomes a pointer parameter in C
and a BYREF parameter in BASIC (`bind.rs` `prototype()`; `isel.rs` around
line 3641 stores each extra output through it). C may pass `0`, which
skips the store. BASIC cannot pass a constant (`BYREF seed needs a
variable`), so every BASIC program declares variables only to throw
values away:

```basic
DIM seed AS UInteger                ' kit_rand's new seed (not needed)
...
DIM cursor AS UInteger
DIM attr AS UByte
kit_print_str(PEEK(UInteger, @title) + 2, 0, 0, $46, cursor, attr)
x = (kit_rand(seed) bAND 127) + 40
```

Each such call also does the store. This is from the demo-bas listing for
`kit_rand(seed)` at `main.bas:44`:

```
        ld (rnd_seed),hl      ; (inside the inlined rand)
        ld a,l
        push hl               ; 11  the unwanted output
        pop de                ; 10
        ld hl,_seed           ; 10
        ld (hl),e             ;  7
        inc hl                ;  6
        ld (hl),d             ;  7  = 51 T, 8 bytes per call
```

`kit_print_str(..., cursor, attr)` adds 89 T and 14 bytes
(`push de / push bc / pop de / ld hl,_cursor / ... / ld hl,_attr / ld (hl),e`).

Some outputs are packed because the README says register C cannot be an
output. Examples are `print_str -> BC=cursor:u16` (B = column, C = row) and
`spr_rect(B=x, C=y) -> BC=cell:u16, DE=size:u16`. The caller has to unpack
them with `cursor >> 8` and `cursor bAND 255`.

**Bug (reproduced).** An extra output whose pointer is a runtime value
crashes instruction selection. Only a constant address (`&global`, or
the address of a local in the static frame) works.

```c
/* r.c */
#include <stdint.h>
uint8_t r2(uint16_t *seed) __contract("r2() -> A=value:u8, HL=seed:u16 clobbers F");
uint16_t s;
uint8_t v;
int main(void) { v = r2(s); return v; }
```
```
; r.asm
r2:     ld hl,$1234
        ld a,7
        ret
```

- `zxc r.c r.asm` (debug and `--release`) gives
  `main: internal: value %2 has no location at Loc { file: 0, line: 7, col: 9 }`.
- With the cast `r2((uint16_t *)s)` the error is the same.
- With a pointer variable `uint16_t *ps = &s; v = r2(ps);` it gives
  `main: internal: value %1 has no location at Loc { file: 0, line: 8, col: 9 }`.
- Through a parameter, `static void get(uint16_t *out) { v = r2(out); }`
  gives `get: internal: value %0 has no location ...` (release) or `%3`
  (debug).
- `r2(&s)` works (the result is 4667 = $1234 + 7).

In BASIC, `SUB roll(BYREF s AS UInteger): v = kit_rand(s): END SUB` gives
`roll: internal: value %0 has no location at Loc { file: 0, line: 5, col: 5 }`.
Also `v = kit_rand(seeds(i))` inside a `FOR` gives
`main: internal: value %13 has no location at Loc { file: 0, line: 7, col: 5 }`.

The message comes from `isel.rs` lines 1460/1559. The out-pointer operands
(`out_ptrs` in the contract-call lowering around line 3641) are used after
the call without having been given a location before it. The pointer
values need to be live across the call: in a register the contract keeps,
or spilled. An internal error should also never reach a user without
`file:line:col`.

**Proposal.**

1. *Kit side (contracts, comment-only).* Make incidental register values
   clobbers, not outputs. `rand() -> A=value:u8, HL=seed:u16` becomes
   `rand() -> A=value:u8 clobbers HL F`. The seed is also in the variable
   `rnd_seed`, and nobody needs it. This alone gives `kit_rand()` in both
   languages with no compiler change.
2. *Kit side.* Split packed outputs into bytes, which the parser already
   accepts: `print_str(...) -> HL=end:ptr, B=col:u8, C=row:u8, E=attr:u8`
   and `spr_rect(...) -> B=col:u8, C=row:u8, D=w:u8, E=h:u8`. Fix the
   README sentence (F21).
3. *Frontends.* Trailing extra-output arguments of a contract function may
   be left out, which has the effect of passing `0`. In C this applies only
   to `__contract` prototypes. `kit.h` marks them:
   `uint16_t *cursor /* optional out */`. A call with fewer arguments than
   the prototype is a constraint violation in standard C. That is
   acceptable here because `kit.h` already depends on `__contract`. Do not
   generate a second `_out` name per routine: it doubles what completion
   shows.
4. *isel.* Fix the bug above. When an output is wanted, store it with
   `ld (nn),hl` / `ld (nn),bc` / `ld (nn),a` for a global target (16–20 T)
   rather than `push`/`pop`/`ld hl,nn`/byte stores (51 T); see F20.

**Before → after.**

```c
/* before */                                  /* after */
x = (kit_rand(0) & 127) + 40;                 x = (kit_rand() & 127) + 40;
kit_print_str(title, 0, 0, 0x46, 0, 0);       kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);
uint16_t c; kit_print_str(t, 0, 0, a, &c, 0); uint8_t col, row; kit_print_str(t, 0, 0, a, &col, &row);
```
```basic
' before
DIM seed AS UInteger
DIM cursor AS UInteger
DIM attr AS UByte
IF kit_rand(seed) bAND 1 THEN RETURN 1
kit_print_str(PEEK(UInteger, @title) + 2, 0, 0, $46, cursor, attr)
' after
IF kit_rand() bAND 1 THEN RETURN 1
kit_print_str(title, 0, 0, KIT_BRIGHT + KIT_INK_YELLOW)
```

**Code and speed.** C is unchanged, since passing `0` already skips the
store. BASIC saves 51 T and 8 bytes for every `kit_rand` call, which
matters because games call `kit_rand` in the frame loop. It saves 89 T and
14 bytes for every `kit_print_str`, including HUD updates every frame. The
Kit itself is unchanged; its bytes are identical.

**zxbc.** Leaving out a BYREF argument is zxc-only. Boriel has optional
parameters only for ByVal parameters with a default (`b AS UByte = 1`,
which is zxc B0124 for M6). But it can only occur in calls to `DECLARE ...
CONTRACT` routines, which are zxc-only anyway, so `check --compat` reports
it under the same entry (F17).

**Where.** Contracts (rand, print_str, spr_rect, key_bits and others; see
the style guide §4 rule 8); the arity checks in `zxc-c` and `zxc-basic`
for contract callees; `bind.rs` (the `optional` marker); `zxc-z80/src/isel.rs`
(the bug and the stores). **Milestone:** BG task. Fix the bug now: it is
small and blocks any helper SUB that passes a Kit output through.

---

### F2. Addresses: the missing `@`, arrays and asm data, typed pointers

**Today (BASIC).** Address parameters are plain `UInteger`. Anything
numeric is accepted, and an 8-bit value is quietly widened:

| Call | Result today |
|---|---|
| `kit_spr_set(0, 10, 20, gfx_ball, $F8, $42)` | builds without a message; passes the graphic's **first byte** as the frame address, giving a garbage sprite |
| `kit_sfx_play(sfxZap(0), 1)` | builds without a message; passes **12** (the first byte) as the effect address, so the Kit plays ROM bytes as a sound |
| `kit_sfx_play(sfxZap, 1)` | `main.bas:4:14: sfxZap is an array: give the element`, a hint that leads straight to the silent mistake above |
| `kit_sfx_play(@sfxZap(0), 1)` | correct (the demo's form) |

`asm.bas` declares the demo's graphics as single bytes:
`DECLARE EXTERN gfx_ball AS UByte AT "gfx_ball"`. That is why `gfx_ball`
without `@` type-checks. `asm.h` gets it right: `extern uint8_t gfx_ball[];`.
Kit variables that are arrays become scalars in `kit.bas` too:
`DECLARE EXTERN kit_gx_view AS UByte AT "gx_view"` for `gx_view:u8[4]`.

**Today (C).** Every `ptr` parameter is `void *`:
`void *kit_print_str(void *text, ...)`, `void kit_sfx_play(void *effect, ...)`,
`kit_sprite *kit_spr_set(..., void *frame, ...)`. Even where a record
exists, the parameter is untyped: `void kit_w3_turn(void *inst, uint8_t axis, int8_t angle)`
next to `kit_w3_inst`, `void kit_gx_rect(void *box)`. As a result:

- `const` data warns. demo-c's two warnings come from `sfx_zap` and
  `title`.
- passing the wrong record compiles silently.
- an integer gives only a warning:
  `argument passing makes a pointer from an integer without a cast`.

**Proposal.**

1. *BASIC.* For a parameter whose contract type is `ptr`/`ptr<T>`/`str`:
   - a `UByte`/`Byte` expression is an **error** that names the fix:
     `kit_spr_set: frame is an address, and gfx_ball is a UByte (its first byte); write @gfx_ball`;
   - the **name of an array** (BASIC array or asm data) passes its first
     element's address, as Boriel already does when an array is passed to
     an array parameter;
   - `UInteger` expressions are still accepted, because computed addresses
     are legitimate.
2. *asm.bas / kit.bas.* Declare `u8[]` and `T[N]` variables as arrays:
   `DECLARE EXTERN gfx_ball() AS UByte AT "gfx_ball"` and
   `DECLARE EXTERN kit_gx_view(3) AS UByte AT "gx_view"`. Then
   `gfx_ball(3)` reads the fourth byte and `gfx_ball` is the data.
3. *C.* Use typed pointers, `const` where the routine only reads:
   `const char *text`, `const uint8_t *frame`, `const kit_sfx_step *effect`
   (F16), `kit_w3_inst *inst`, `const kit_gx_box *box`. This needs two
   contract additions:
   - `str` for 0-terminated Kit text, mapped to `const char *` in C and
     `String`-accepting in BASIC (F9);
   - a read-only marker for pointers, `ptr<const T>`.

   For contract callees, make int-to-pointer an error rather than a
   warning (GCC 14 did the same for C in general). The message names the
   parameter: `kit_spr_set argument 4 (frame): an integer where a pointer is expected; cast it if you mean an address`.

**Before → after.**

```basic
' before                                   ' after
kit_sfx_play(@sfxZap(0), 1)               kit_sfx_play(sfxZap, 1)
kit_spr_set(s, x, y, @gfx_ball, $F8, $42) kit_spr_set(s, x, y, gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_RED)
kit_spr_set(s, x, y, gfx_ball, ...)       ' error: frame is an address, and gfx_ball is a UByte ... (before: silent)
```
```c
/* kit.h before */  void kit_sfx_play(void *effect, uint8_t priority);
/* kit.h after  */  void kit_sfx_play(const kit_sfx_step *effect, uint8_t priority);
```

**Code and speed.** None. These are types and checks only; the address
loads are the same `ld hl,nn` (10 T).

**zxbc.** The new error fires only on Kit/contract parameters, so it does
not change what plain Boriel programs accept. Passing an array name to a
`ptr` parameter, and the `AT "label"` array declarations, are zxc-only.
They live in generated or contract-bound code that `check --compat`
already reports (F17).

**Where.** `zxc-contract` (`str` type, `ptr<const T>`); `bind.rs`
(`c_type`, `basic_type`, the array forms of `DECLARE EXTERN`); `zxc-basic`
(argument check for address parameters); `zxc-c` (error level for contract
callees); contracts (type the Kit 2 pointers: `w3_turn(IX=inst:ptr<w3_inst>, ...)`).
**Milestone:** BG task for C and the generated declarations; M6 for the
BASIC address rule (it shares code with M6's `String`-to-text rule).

---

### F3. Bit tests: logical `AND`/`OR` in BASIC, precedence in C

**Today.** In Boriel BASIC, `AND`/`OR`/`NOT` are logical and give 0 or 1;
`bAND`/`bOR`/`bNOT` are bitwise. The demo does it right:
`IF (k bAND KIT_IN_RIGHT) AND PEEK(s + KIT_S_X) < 238 THEN ...`. The
natural mistake is `IF k AND KIT_IN_RIGHT THEN`, written by anyone who
knows QBasic or C. It compiles silently in zxc and in zxbc, and is true
whenever **any** key is down. Both compilers were checked: `k AND 16` is 1
for `k = 2`. In BASIC, `bAND` binds tighter than `=`: `k bAND 1 = 0` is
`(k bAND 1) = 0` in both zxc and zxbc (checked with `k = 2`, result 1), so
there is no precedence trap on that side.

C has the opposite trap. `if (k & KIT_IN_FIRE == 0)` is
`k & (KIT_IN_FIRE == 0)`, which is always 0, and `k == KIT_IN_LEFT | KIT_IN_FIRE`
has the same problem. zxc gives no warning for either (checked).

**Proposal.**

- *BASIC.* Warn when an operand of a logical `AND`/`OR`/`NOT` in a
  condition is a constant that names a bit. "Names a bit" means a Kit
  `;@ const` marked `flag` (style guide §4 rule 3), or any constant power
  of two ≥ 2, provided the other operand is neither a comparison nor a 0/1
  value. The warning:
  `main.bas:5:4: warning: AND is logical in BASIC: k AND KIT_IN_RIGHT is true for any key. For the bit write (k bAND KIT_IN_RIGHT)`.
  `games/dodge/main.bas` (`(k bAND 2) = 0 AND x > 0`) and the demo stay
  silent, because both operands of their logical `AND` are comparisons.
- *C.* The `-Wparentheses` classic:
  `warning: '==' binds tighter than '&': this is k & (KIT_IN_FIRE == 0); write (k & KIT_IN_FIRE) == 0`.

**Before → after.**

```basic
IF k AND KIT_IN_RIGHT THEN x = x + 2        ' before: silent, moves on any key
IF k AND KIT_IN_RIGHT THEN x = x + 2        ' after: the warning above
IF k bAND KIT_IN_RIGHT THEN x = x + 2       ' the fix it names
```

**Code and speed.** None; this is a diagnostic only.

**zxbc.** Unaffected. It is a warning about standard Boriel semantics, and
the semantics stay the same.

**Where.** `zxc-basic` (and `zxc-c`) semantic warnings; contracts gain a
`flag` marker on `;@ const` lines (`IN_*`, `FT_*`, `SPR_SHOW`, `SFX_*`).
**Milestone:** M6 for BASIC, next to the B2 operator work; BG task for C.

---

### F4. The Kit's internals are in the bindings

**Today.** `bind.rs` `callable()` skips only routines whose registers
cannot be expressed (IXH, AEDCB). Everything else lands in `kit.h` and
`kit.bas`: 96 routines for Kit 1, of which about 35 are Kit internals.
These are the candidates; each module's owner decides:

- core: `kit_isr_hook`, `kit_idle_hook`, `kit_idle_halt`, `kit_detect`,
  `kit_isr`, `kit_page_out`;
- memory helpers: `kit_fwd_copy`, `kit_fwd_zero`, `kit_bwd_copy`,
  `kit_bwd_zero`;
- sprites: `kit_spr_still`, `kit_spr_sort`, `kit_spr_old`,
  `kit_spr_erase`, `kit_spr_fixup`, `kit_spr_draw`, `kit_spr_unblit`,
  `kit_spr_ownpage`, `kit_spr_unpaint`, `kit_spr_cell_attr`,
  `kit_spr_blit`;
- sound: `kit_sfx_step`, `kit_snd_isr`, `kit_mus_xhook`, `kit_sfx_frame`,
  `kit_sfx_ay`, `kit_beeper_idle`, `kit_ay_out`, `kit_mus_frame`,
  `kit_mus_chan`, `kit_mus_start_ins`, `kit_mus_events`;
- background: `kit_bg_draw_list`, `kit_bg_draw_cell`,
  `kit_bg_refresh_attrs`;
- Kit 2: `kit_fr_next`, `kit_fr_isr`.

They fill completion lists. `kit_isr(); kit_fwd_copy(0, 0);` compiles
without a word and crashes the game.

**Proposal.** Add a contract flag `;@ internal`. Internal routines stay in
the contracts, because the checker, zx-unit tests, the debugger and the AI
use them. The generator writes them into a guarded section,
`#ifdef KIT_INTERNAL` in `kit.h` and the same in `kit.bas` (Boriel's
preprocessor has `#ifdef`). The Kit's own tests (`kit_c.rs`,
`kit_basic.rs`) define `KIT_INTERNAL`; games do not. Calling one without
it gives
`kit_isr is internal to the Kit (its interrupt handler); games don't call it`.

**Code and speed.** None.
**zxbc.** None.
**Where.** `zxc-contract` (flag), `bind.rs`, and the contracts (one comment
line per routine). **Milestone:** BG task now; every K-stage marks its own
internals from the start.

---

### F5. A name for every magic number

**Today.** The demos are full of numbers that only a Spectrum veteran
reads at sight:

- `0x46`, `0x47`, `$42`: attributes (bright yellow, bright white, bright
  red);
- `0xF8`: the sprite AND mask, "the sprite brings its own ink";
- `0xF0`, `0xA1`: sfx step flags, volume in bits 4–7 and bit 0 for noise;
- `"\x01\x00\x01"` / `CHR$(3)`: print_str codes, where 1 is "move to
  col, row" and 3 is newline.

Kit 2 adds more: `gx_set_mode(A=mode:u8)` (0 OR, 1 XOR, 2 clear), the
wireframe erase modes `W3_ERASE` 0–3 (config numbers without names), and
bit 0 of the sprite `flags` field ("shown"). Some already have names
(`KIT_IN_*`, `KIT_FT_*`, `KIT_CTRL_*`). z88dk's `spectrum.h` gives C
programmers `INK_RED`, `PAPER_BLUE`, `BRIGHT` and `FLASH`, so they expect
the same.

**Proposal.** Add `EQU`s with `;@ const` lines in the owning module. They
produce no bytes, so Kit 1 stays bit-identical:

| Module | Names (asm; the bindings add `KIT_`) |
|---|---|
| screen | `INK_BLACK`..`INK_WHITE` (0–7), `PAPER_BLACK`..`PAPER_WHITE` (0–56 step 8), `BRIGHT` $40, `FLASH` $80; `TXT_END` 0, `TXT_AT` 1, `TXT_ATTR` 2, `TXT_NL` 3 |
| sprites | `SPR_OWN_INK` $F8 (AND mask: the sprite's ink, the cell's paper/bright/flash), `SPR_OWN_ATTR` 0 (the whole attribute is the sprite's), `SPR_CELL` $FF (the cell's colours; OR 0); `SPR_SHOW` 1 (flags) |
| sound | `SFX_NOISE` 1, `SFX_LOW` 2 (low octave), `SFX_HOLD` 4 (no decay), `SFX_VOL` 16 (volume unit: `15 * KIT_SFX_VOL`), `SFX_END` 0 |
| pixel | `GX_OR` 0, `GX_XOR` 1, `GX_CLEAR` 2 |
| wire | names for the four `W3_ERASE` values; config keys should accept the names (`w3_erase = "xor"`) |
| core | names for the `machine` values |

None of these names collide with an asm symbol in `games/` today. The
only near hit is `showcase/light.asm`'s `FLASH_ATTR`. C can also get a
string form of each text code for literal concatenation:
`#define KIT_TXT_NL_S "\x03"`. That avoids the hex-escape trap, where
`"\x03" "48K"` must stay split because `"\x0348K"` reads `\x0348`.

**Before → after.**

```c
kit_spr_set(slot, x, y, gfx_ball, 0xF8, 0x42); /* own ink, bright red */             /* before */
kit_spr_set(slot, x, y, gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_RED);        /* after */
```
```basic
kit_print_str(t, 0, 0, $46)                                 ' before
kit_print_str(t, 0, 0, KIT_BRIGHT + KIT_INK_YELLOW)         ' after (+ folds like bOR here)
```

**Code and speed.** None; the constants fold.
**zxbc.** Typed `CONST`s are standard Boriel (F12).
**Where.** Contracts. A `flag` marker (F3) and an optional `;@ enum`/group
let the debugger show `kit_in_now = RIGHT|FIRE` (M5) and let C get an
`enum` where useful. **Milestone:** BG task for Kit 1; each K-stage names
its own values from the start (style guide §4 rule 2).

---

### F6. Documentation where the programmer looks

**Today.** `bind.rs` `doc()` walks up from the routine's first `;@` line
over the asm comment, joins the prose, and truncates it at the first ". "
or at 100 characters. That gives four problems:

- *Wrong routine.* Contract blocks that share one comment block get the
  first routine's prose:
  `/* ../sound.asm:472  mus_stop: mus_play: HL = song: start it. */`,
  `/* ../sound.asm:379  ay_silence: AY output. */`,
  `/* ../core.asm:55  isr_hook: The hooks are a JP (or a RET) in the variables. */`.
  Kit 2 has `bk_dzx0: The last offset is kept negated...`,
  `w3_draw: (the shifts are entered part-way...)` and
  `w3_stars: (the chains...)`.
- *Cut mid-sentence*: at "e.g. ", at the ". " inside `C .. C+E-1`, or
  at 100 characters:
  `mus_external: HL = a player's per-frame routine (it writes the AY itself, e.g.`;
  `bg_draw_rows: draw map rows C ..` (the source says `C .. C+E-1`);
  `fr_task_add: ... it first runs after ...`.
- *Register-speak.* `spr_slot: A = slot -> IX.` is right for asm but
  meaningless to a C or BASIC programmer. `print_str: print text.` drops
  the control codes, which the caller must know.
- *Nothing in BASIC.* `kit.bas` has a one-line header and no comment on
  any of its 96 declarations. Cost, stack and `requires` exist only inside
  the `__contract("...")` / `CONTRACT "..."` string.

**Proposal.**

1. Add a `;@ doc` line: one or two sentences in parameter names, with
   units. Example:
   `;@ doc Show sprite slot at pixel x, y with graphic frame and colours (attr AND and_mask) OR or_mask; returns the slot's record.`
   The generator prefers it. As a fallback it takes prose only from the
   routine's own lines (stop at the previous `;@` line or separator), and
   does not split at "e.g."/"i.e.".
2. Emit the same block in both languages, as `/* */` and `'` comments:

   ```basic
   ' kit_spr_set: show sprite slot at pixel x, y with graphic frame and
   '   colours (attr AND and_mask) OR or_mask; returns the slot's record.
   '   225..312 T. Module sprites, sprites.asm:135.
   DECLARE FUNCTION kit_spr_set(slot AS UByte, x AS UByte, y AS UByte, frame AS UInteger, _
       and_mask AS UByte, or_mask AS UByte) AS UInteger CONTRACT "..."
   ```

   The C block: `/* ... 225..312 T; requires 1 <= period <= 127; optional out: cursor, attr */`.
3. Studio (M5): hover on a Kit name shows
   - the signature in the file's language;
   - the doc, cost, `requires`, the module and `file:line`;
   - for records, the layout and the live value.

   Completion offers only public routines of the selected modules (F4,
   F7). Go-to-definition opens the asm.

**Code and speed.** None.
**zxbc.** None; these are comments.
**Where.** Contracts (`;@ doc`, about 60 lines for Kit 1's public
routines), `bind.rs` `doc()`, studio. **Milestone:** BG task for the
generator and the extraction fix; M5 for hover and completion (the
debugger's hover is M5 work in progress); K-stages write `;@ doc` from the
start.

---

### F7. Diagnostics that name the fix

The full table is in §3. The changes cluster as follows.

1. **Module not selected.** `kit.rs` knows every module's routines and
   constants even when unselected. Today, if `sprites` is not selected,
   `kit_spr_set` is `unknown SUB kit_spr_set` and `KIT_IN_FIRE` is
   `variable KIT_IN_FIRE is not declared (declare it with DIM, or assign it first)`.
   The `DIM` advice is wrong for every `kit_`/`KIT_` name. Instead say
   `kit_spr_set is in Kit module 'sprites', which ferrite-game.toml does not select: add "sprites" to [kit] modules`.
2. **Did you mean.** Compare the name against the Kit's names and the
   program's (edit distance ≤ 2, or a case-only difference):
   `unknown SUB kit_spr_sett: did you mean kit_spr_set?`.
   For `KIT_INIT`, say "Kit routines are lower case".
3. **Arity with the signature.**
   - BASIC: `kit_spr_set takes 6 arguments, 5 given: kit_spr_set(slot, x, y, frame, and_mask, or_mask)`.
     Also fix "1 arguments".
   - C: `main.c:6:5: wrong number of arguments: 5 given, 6 expected` names
     neither the function nor the prototype. Make it
     `kit_spr_set: 5 arguments given, 6 expected` plus a note with the
     prototype and `kit.h:line`.
4. **Constant `requires`.** Contracts carry checkable preconditions
   (`fr_task_add ... requires 1 <= period <= 127`).
   `kit_fr_task_add(@fast, 0, 1)` and `(@fast, 200, 1)` build without a
   message today. Check the constant cases at compile time:
   `kit_fr_task_add requires 1 <= period <= 127; period is 0`.
5. **Range.** Today `kit_cls(300)` and `kit_print_glyph(65, -1, 3, $47)`
   are silent in both languages; zxbc gives `W120` for the 300. Add
   `warning: 300 does not fit attr (UByte, 0-255): it becomes 44`.
6. **Callback shape** (F15) and **the missing `@` on a callback**: today
   it is `fast takes 1 arguments, 0 given`. Make it
   `kit_fr_task_add: routine wants the address of a SUB: write @fast`.
7. **Internal errors.** Print them as `file:line:col: internal error (please report): ...`,
   never `Loc { file: 0, ... }`.
8. **Cascades.** Report B0108 (`TYPE records is not supported yet (planned: M6, BASIC B2)`)
   first and alone, not after `expected an expression, found '.'` on the
   next line. In C, suppress `called object of type 'int' is not a function`
   after an implicit declaration of a `kit_` name.

**Code and speed.** None. **zxbc.** Unaffected; these are diagnostics
only. **Where.** `zxc-basic`, `zxc-c` (semantic errors), `kit.rs` (pass
the unselected modules' symbol table to the frontends), `isel.rs` (error
location). **Milestone:** BG task for items 1–4 and 7; M6 for the rest of
BASIC.

---

### F8. Kit tables and records in BASIC (refines M6 (1))

**Today.** C has typed records:
`kit_sprite *s = kit_spr_slot(i); s->x += 2;`. BASIC uses offsets:
`PEEK(s + KIT_S_X)`, `POKE s + KIT_S_X, x`. The Kit 2 test
`kit_basic.rs::basic_subs_as_scheduled_tasks` writes
`POKE t + 4, KIT_FT_ON  ' the flags field (+4)`, a magic offset that has
no constant at all. Both languages reach the sprite table only through
`kit_spr_slot(i)`, and the compiled code pays for it in both, because the
pointer lands in IX:

```
        push ix               ; 15  save the compiler's IX
        ld a,(i)
        rrca                  ;     inlined spr_slot: 35 T
        rrca
        rrca
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        push ix               ; 15  move IX to HL
        pop hl                ; 10
        pop ix                ; 14  = 54 T around 35 T of work, per use
```

There is a hidden bug in the M6 path. `kit.bas` already contains `TYPE`s
(zxc skips them today), and `bind.rs` writes them **without padding**,
unlike C (`uint8_t _pad8[8];`):

```basic
TYPE kit_sprite
    ...
    key AS UByte ' +7
    user(15) AS UByte ' +16      <- a real TYPE puts this at +8
END TYPE
TYPE kit_fr_task
    ...
    overruns AS UByte ' +6
    budget AS UInteger ' +8      <- lands at +7
END TYPE
```

**Proposal.**

1. **Fix the padding.** Emit `pad8(7) AS UByte` (or whatever the
   M6 `TYPE` grammar allows for anonymous filler). Add a test that
   compares every generated `TYPE`'s field offsets with the `;@ struct`
   offsets, in both languages.
2. **Tables as typed arrays.** Contracts declare the Kit's tables as
   arrays of records or bytes, comment-only, at existing `EQU`s:

   ```
   ;@ var spr:sprite[SPR_SLOTS] at SPR_TAB
   ;@ var bg_map:u8[24][32] at TILEMAP          ; README: index row*32+col
   ;@ var bg_attr:u8[24][32] at ATTRBG
   ;@ var fr_task_tab:fr_task[FR_TASKS] at FR_TASK_TAB
   ```

   Bindings: C `extern kit_sprite kit_spr[KIT_SPR_SLOTS];`,
   `extern uint8_t kit_bg_map[24][32];`; BASIC
   `DECLARE EXTERN kit_spr(7) AS kit_sprite AT "SPR_TAB"`,
   `DECLARE EXTERN kit_bg_map(23, 31) AS UByte AT "TILEMAP"`. BASIC arrays
   are row-major in both compilers (checked: `@a(1,0) - @a(0,0) = 32`), so
   the layout matches the Kit's. The names differ from the address
   constants (`KIT_TILEMAP`), so no name can clash, even if a reader
   assumes BASIC is case-insensitive.
3. **Reference, not copy.** In Boriel, a `TYPE` variable is a value.
   `DIM s AS kit_sprite: s = kit_spr_slot(i): s.x = s.x + 2` would copy
   the record, change the copy, and move nothing, silently. M6 must not
   allow that. The recommendation:
   - the everyday form is the array, `kit_spr(i).x = kit_spr(i).x + 2`;
   - to name one record, pass it to a SUB: `SUB moveShip(BYREF s AS kit_sprite)`
     called as `moveShip(kit_spr(SHIP))`. Boriel passes records by
     reference, so this is standard syntax;
   - assigning a `ptr<record>` result to a record variable is an error:
     `s = kit_spr_slot(i) would copy the sprite; write kit_spr(i).x, or pass kit_spr(i) to a SUB with BYREF s AS kit_sprite`.

   If M6 still wants a named handle, make it visibly different from a
   value, e.g. `DIM s AS REF kit_sprite` (zxc-only).
4. **Kit-maintained fields are read-only** (F13). `and_mask`/`or_mask` must
   be set through `kit_spr_set`/`kit_spr_paint` so that the Kit repaints
   (README). Writing them directly is a stale-colour bug.
   `;@ field and_mask:u8 readonly` makes the field `const uint8_t` in C
   and an error in BASIC: `and_mask is set by kit_spr_paint (the Kit repaints the cells)`.
5. Typed results: `kit_fr_task_add` returns `ptr<fr_task>`, which is
   `UInteger` in `kit.bas` today. Give it the record type, so that
   `kit_fr_task_tab(n).flags = KIT_FT_ON` and passing it on BYREF work.

**Before → after.**

```basic
' before
s = kit_spr_slot(i)
x = PEEK(s + KIT_S_X) + balls(i, 0)
POKE s + KIT_S_X, x
' after
x = kit_spr(i).x + balls(i, 0)
kit_spr(i).x = x
```
```c
kit_sprite *s = kit_spr_slot(i);   /* before (still valid) */
kit_sprite *s = &kit_spr[i];       /* after: same meaning, cheaper code */
```

**Code and speed.**

- A constant slot, `kit_spr(SHIP).x`, is an absolute address:
  `ld a,(SPR_TAB+161)`, 13 T per read, against 89 T to fetch the pointer
  plus `ld a,(hl)` today.
- A variable slot uses the declared bound (8 slots × 32 bytes) and the
  constant, 256-aligned table address (`KIT_SPR_TAB` = $BA00).
  `i * 32 + SPR_TAB` becomes `rrca ×3 / ld l,a / ld h,SPR_TAB/256`: 23 T
  against today's 89 T (35 T inline routine plus the 54 T IX shuffle),
  which saves 66 T per sprite per frame.
- Reusing the record address across the loop body (CSE) is ordinary
  optimiser work. Without it, each field access recomputes the 23 T.
- `kit_bg_map(row, col)` with variables costs about 50–70 T per access
  (row × 32 + col). It belongs in set-up code; demo-c's pointer walk
  stays the fast way.
- The M6 acceptance ("same frame cost within 1%") is met with margin: the
  demo's ball and ship code gets faster.

**zxbc.** `TYPE`, arrays of `TYPE` and record fields are documented
Boriel syntax (<https://zxbasic.readthedocs.io/en/latest/type/>). But
zxbc 1.19.0, the pinned oracle, does not build `TYPE`: it gives
`Syntax Error. Unexpected token 'AS'`. So every program that uses Kit
records is, in practice, zxc-only against the oracle, and `check --compat`
must say so (F17). `DECLARE EXTERN ... AT "label"` arrays are zxc-only.

**Where.** Contracts (`;@ var ... at`, `readonly`); `zxc-contract` (`at`,
2-D arrays, `readonly` fields); `bind.rs` (padding, arrays, typed
results); `zxc-basic` (`TYPE` in M6, the copy rule); `zxc-z80` (bounded
index multiply). **Milestone:** M6. The padding fix and its test can go
into the BG task right away.

---

### F9. Text arguments (refines M6 (2))

**Today.**

```basic
title = "FERRITE GAME KIT DEMO" + CHR$(3) + "48K: BEAM RACE  128K: DOUBLE BUF" + CHR$(0)
kit_print_str(PEEK(UInteger, @title) + 2, 0, 0, $46, cursor, attr)
```

The text needs the terminator appended by hand, the address arithmetic
on the String layout, and two dummy outputs. In C, the `title` string
warns because of `const` (F2), and the control codes have to be written
as hex escapes split across literals.

**Proposal** (beyond "accept a String"):

1. **The terminator is the binding's job.** Boriel strings are
   length-prefixed and have no 0. Two ways to handle it:
   - (a) the zxc runtime always keeps a 0 after the characters (1 byte
     per string; concatenation writes it). Then a `String` costs
     `ld hl,(var) / inc hl / inc hl` (16 + 6 + 6 = 28 T), which is exactly
     today's trick;
   - (b) copy into a buffer per call. That is slower and needs space.

   Take (a). If the runtime represents the empty string as handle 0, the
   binding must pass a static `""` for it (about 20 T for the test), or
   the runtime must never use 0.
2. **Literals and constant expressions become static data.**
   `kit_print_str("GAME OVER", 10, 12, attr)` becomes `ld hl,lit` (10 T,
   no heap, 0-terminated). Concatenations of literals and `CHR$(constant)`
   fold into one literal.
3. **Control codes have names** (F5): `CHR$(KIT_TXT_NL)`, and in C
   `KIT_TXT_NL_S`.
4. **C.** `str` parameters are `const char *` (F2).
5. **Mutable text buffers** (`print_bcd`, a high-score name) remain plain
   `ptr<u8>` arrays: `kit_print_str(nameBuf, ...)` with the F2 array-name
   rule.

**Before → after.**

```basic
' before: 3 lines + DIM title, cursor, attr
' after:
kit_print_str("FERRITE GAME KIT DEMO" + CHR$(KIT_TXT_NL) + "48K: BEAM RACE  128K: DOUBLE BUF", 0, 0, KIT_BRIGHT + KIT_INK_YELLOW)
```
```c
static const char title[] = "FERRITE GAME KIT DEMO" KIT_TXT_NL_S "48K: BEAM RACE  128K: DOUBLE BUF";
kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);
```

**Code and speed.** A literal is 10 T (today: heap concatenation at run
time, then 28 T). A `String` variable is 28 T, as now. The runtime gains
1 byte per live string.

**zxbc.** `String` to a `CONTRACT` text parameter is zxc-only. The
literal folding is invisible.

**Where.** `zxc-basic` (argument conversion, literal folding), `zxc-rt`
(terminator), `zxc-contract` (`str`), `bind.rs`. **Milestone:** M6.

---

### F10. Set-up and the frame: `kit_setup`, `kit_frame_begin`, `kit_frame_end`

**Today.** Every Kit game repeats this sequence in the right order:

1. eight set-up calls: `kit_init`, `kit_mirror`, `kit_input_init`,
   `kit_snd_init`, `kit_bg_init`, `kit_spr_clear`, …, `kit_copy_screen`,
   `kit_db_enable(1)`;
2. seven frame calls: `kit_frame_sync`, `kit_db_flip`, `kit_db_begin`,
   `kit_bg_apply`, `kit_spr_render`, `kit_db_end`, `kit_read_input`.

The order matters, and the symptoms of getting it wrong show up mostly
on the 128K, as flicker or a stale buffer:

- `kit_bg_apply` before `kit_db_begin`;
- `kit_db_enable` before `kit_copy_screen`;
- forgetting `kit_mirror` when graphics live above `MIRROR_START`.

In demo-bas these are 15 lines that carry no game logic.

**Proposal.**

- Add contract lines `;@ setup N` (on `init`, `mirror`, `input_init`,
  `snd_init`, `bg_init`, `spr_clear`, and each K-stage module's init) and
  `;@ frame begin N` / `;@ frame end N` (on the seven frame routines).
- `kit.rs` generates three asm routines in `build/kit.asm`, containing
  only the selected modules' steps, in the declared order:
  - `kit_setup()`;
  - `kit_frame_begin()`: sync, flip, db_begin, bg_apply, spr_render;
  - `kit_frame_end() -> A=bits:u8`: db_end, read_input; it returns the
    input bits as `read_input` already does.
- Optionally add `kit_start()` (copy_screen, db_enable(1)): "the first
  frame is drawn; go".
- These stay explicit, because they are game decisions:
  - where the logic runs: after `kit_frame_end`, or between begin and end
    for direct drawing on the draw screen;
  - HUD and `bg_queue` updates;
  - the frame rate (`kit_wait_frames`);
  - pause and overrun handling.
- The README and the studio templates show the skeleton. The fifteen
  individual calls stay public for games that need a different order.

**Before → after.** See the north-star demos in §5 (`kit_setup()` …
`kit_start()`; `kit_frame_begin()` / `k = kit_frame_end()`).

**Code and speed.** Each wrapper is `call a / call b / ... / jp last`,
which adds 17 T per wrapper per frame (its CALL; the last step's RET
returns to the game): 34 T a frame for both, under 0.1% of the demo's
frame work. The compiler's `push ix`/`pop ix` around `spr_render`
(29 T, the only frame step that clobbers IX) moves to the
`kit_frame_begin` call unchanged. Set-up costs once.

**zxbc.** zxc-only, like all of `kit.bas`.
**Where.** Contracts (`;@ setup`, `;@ frame`), `kit.rs` (generation),
`bind.rs`, README, studio templates. **Milestone:** K5 (framework). If
K3 games are to start with it, it can be a small BG task before K3.

---

### F11. Packed coordinates and untyped records in the Kit 2 contracts

**Today.**

- `;@ gx_line(HL=p0:u16, DE=p1:u16)`, where H = x0 and L = y0, becomes
  `void kit_gx_line(uint16_t p0, uint16_t p1)`. A C caller writes
  `kit_gx_line((x0 << 8) | y0, (x1 << 8) | y1)` and a BASIC caller
  `kit_gx_line(x0 * 256 + y0, x1 * 256 + y1)`.
- `gx_circle(HL=centre:u16, A=r:u8)` has the same problem.
- Records passed as bare `ptr`: `gx_rect(HL=box:ptr)`,
  `gx_line_clip(HL=line:ptr)`, `w3_camera`, `w3_draw`, and
  `w3_turn(IX=inst:ptr, ...)`, even though `w3_inst` is a `;@ struct`.
- `bk_dzx0` returns its end through `void **dst_end`.

**Proposal** (comment-only):

- `gx_line(H=x0:u8, L=y0:u8, D=x1:u8, E=y1:u8)`, which becomes
  `kit_gx_line(x0, y0, x1, y1)`;
- `gx_circle(H=x:u8, L=y:u8, A=r:u8)`;
- `ptr<gx_box>`, `ptr<gx_segment>`, `ptr<w3_inst>`, `ptr<w3_camera>` with
  `;@ struct`s for each (F2).

**Code and speed.** Faster. The compiler loads H, L, D, E straight from
byte values (4–13 T each), instead of computing `(x0 << 8) | y0`. Even
when that is recognised, it costs an extra 16-bit temporary; when it is
not, it costs a shift sequence.

**zxbc.** None. **Where.** Contracts (pixel, wire, bank).
**Milestone:** the K-stage that next touches those modules, and before
K3 freezes the Kit 2 conventions. It is cheap now and expensive once games
exist.

---

### F12. `kit.bas` constants and names

**Today.**

- `CONST KIT_TILEMAP = 46848` and `CONST KIT_IN_RIGHT = 1` are untyped
  and decimal. zxbc warns `W100` for every untyped `CONST`, and the asm
  writes `$B700`.
- The Kit 2 variable `FR_TASK_TAB` becomes `kit_FR_TASK_TAB`, half upper
  case.
- Zero-size reserves come out as constants: `KIT_W3_VC 0xAA00`,
  `KIT_W3_LOG 0xAA00`, … several names for one address.

**Proposal.**

- Write typed constants in the asm's radix: `CONST KIT_IN_RIGHT AS UByte = $01`,
  `CONST KIT_TILEMAP AS UInteger = $B700`. The type comes from the value
  range, or from `;@ const NAME:u8`.
- Use lower-case binding names for variables and tables (`kit_fr_task_tab`).
- Leave zero-size reserves out of the bindings.

**Code and speed.** None. **zxbc.** Better: typed `CONST` is standard and
silences `W100`. **Where.** `bind.rs`, contracts. **Milestone:** BG task.

---

### F13. Read-only Kit variables and fields

**Today.** `kit_frames = 0` and `kit_in_now = 5` compile in both
languages. Writing `in_now` breaks `in_new`'s edge detection, and writing
`frames` breaks the ISR's timing. (`kit_frames` is correctly `volatile`
in C: a busy-wait `while (kit_frames == f) {}` reloads it each pass,
checked in the listing.) Only constants are protected:
`main.bas:3:1: KIT_IN_FIRE is a constant`.

**Proposal.** `;@ var in_now:u8 readonly` makes it `extern const uint8_t kit_in_now;`
in C, and in BASIC an error:
`kit_in_now is set by kit_read_input; games read it`. `readonly` is the
default for Kit-maintained state (`frames`, `overruns`, `machine`,
`in_now`, `in_new`); variables a game is meant to write (perhaps
`border`, `in_mode`, `in_force`) say so. The same applies to fields (F8 item 4).

**Code and speed.** None. **zxbc.** Diagnostic only, on zxc-only
declarations. **Where.** `zxc-contract`, `bind.rs`, `zxc-basic`.
**Milestone:** BG task (C); M6 (BASIC).

---

### F14. Parameter names that are BASIC words

**Today.** The generated declarations use Boriel reserved words and
library names as parameter names:

- `kit_sfx_step(step AS UInteger)`;
- `kit_db_enable(on AS UByte)`;
- `kit_key_bits(code AS UByte, BYREF mask AS UByte)`;
- `kit_cls(attr AS UByte)`, `kit_show_screen(screen AS UByte)`;
- `kit_bg_lines(col AS UByte, line AS UByte, ...)`;
- `kit_spr_old(..., BYREF pos AS UInteger)`;
- Kit 2 repeats `on`, `line` and `screen`.

zxc accepts them. zxbc rejects reserved words as identifiers. In hover
and docs, `kit_db_enable(on AS UByte)` reads like syntax. `attr`,
`screen` and `pos` shadow the library functions of the same names once
`attr.bas` etc. are included (M6). `c_ident` renames C keywords, but
nothing does the same for BASIC.

**Proposal.** Rename in the contracts, since names show in docs and
hover: `on` → `enable`, `code` → `key`, `step` → `step_ptr`, `line` →
`y` (a pixel line), `attr` → `colour`, `pos` → `xy`, `screen` → `which`. The generator also refuses (in a
Kit test) any parameter name in a BASIC/C reserved list, rather than
renaming it silently. **Code, zxbc:** none / better.
**Where.** Contracts, `bind.rs` (the check). **Milestone:** BG task.

---

### F15. Callbacks from BASIC

**Today.** `kit_fr_task_add(routine AS UInteger, ...)` accepts anything.
All of these build without a message:

- `@slow` where `SUB slow(a AS UInteger, b AS UInteger)`;
- `@f` where `f` is a FUNCTION;
- a bare `1234`.

C does better:
`warning: incompatible pointer types in argument passing: 'void (*)(uint16_t, uint16_t)' to 'kit_task_fn'`.
Forgetting `@` gives a misleading message: `fast takes 1 arguments, 0 given`.

**Proposal.**

- When a `CONTRACT` parameter has type `fn<task_fn>`, the BASIC frontend
  checks `@name` against the `;@ callback task_fn(A=elapsed:u8)` shape:
  `kit_fr_task_add: routine is called as task_fn(elapsed AS UByte); slow takes (a AS UInteger, b AS UInteger)`.
- A bare SUB name gets `write @fast`.
- Following Kit 2 PLAN principle 3, callbacks that receive an object pass
  it in HL and IX. A BASIC `SUB onHit(BYREF a AS kit_actor)` then
  receives it naturally, and the generator should emit that SUB shape in
  the callback's doc.

**Code, zxbc:** none / diagnostic only. **Where.** `zxc-basic`,
`bind.rs`. **Milestone:** M6 (with `TYPE`, since object callbacks need
records); BG task for the message.

---

### F16. Sound-effect data

**Today.** Steps are raw bytes. Writing them correctly needs the
README's bit layout and, in BASIC, two's complement by hand:

```c
static const uint8_t sfx_zap[] = {12, 40, 6, 0xF0, 6, 120, (uint8_t)-10, 0xA1, 0};
```
```basic
DIM sfxZap(8) AS UByte => {12, 40, 6, $F0, 6, 120, 246, $A1, 0}
```

**Proposal.**

- Add `;@ struct sfx_step 4` (`frames:u8, period:u8, sweep:i8, flags:u8`)
  and the `SFX_*` names (F5).
- In C, write `static const kit_sfx_step sfx_zap[] = {{12, 40, 6, 15 * KIT_SFX_VOL}, {6, 120, -10, 10 * KIT_SFX_VOL | KIT_SFX_NOISE}, {KIT_SFX_END}};`.
  The terminator becomes 4 bytes instead of 1. If that matters, write a
  trailing `KIT_SFX_END` byte array, or make `sfx_play` stop on
  `frames = 0`, which it already does.
- In BASIC, after M6, use an array of `TYPE` if Boriel initialisers for
  record arrays are supported. Otherwise use named constants in the byte
  table, or keep effects as asset files that the build turns into `db`
  lines (the route music already takes, through `ferrite_games::music`).
- A studio sfx preview is a natural M5+/K-stage tool.

**Code and speed.** None; it is the same bytes. **zxbc.** Standard where
it is `TYPE` (with the `TYPE` caveat in F8). **Where.** Contracts (sound),
asset tools. **Milestone:** a K-stage (sound is Kit 1, so the BG task can
add the struct and names).

---

### F17. `zxc check --compat` must see the Kit

**Today.** `zxc check --compat demo.bas`, run with the generated
`kit.bas`/`asm.bas` next to it, prints `zxc: no unsupported features`. On
the same files zxbc 1.19.0 fails at the first `TYPE`
(`Syntax Error. Unexpected token 'AS'`) and also rejects `DECLARE EXTERN`
and `CONTRACT`. DESIGN §4 plans a `kit_zxbc.bas` of FASTCALL wrappers as a
zxbc fallback; nothing generates it yet.

**Proposal.** Have `--compat` report zxc-only constructs with codes (an X
series next to the B series):

- one summary line for generated files: `kit.bas (generated): 96 DECLARE ... CONTRACT, 13 DECLARE EXTERN, 1 TYPE: zxc-only; zxbc cannot build this program`;
- then each use in the game's own source:
  - omitted outputs (F1);
  - array names or `String`s to address and text parameters (F2, F9);
  - `kit_spr(i)` extern arrays (F8);
  - record references (F8);
- `TYPE` listed as "documented Boriel, but not built by the pinned zxbc
  1.19.0".

Either drop the `kit_zxbc.bas` idea from DESIGN or schedule it. Without
it, the honest statement is that Kit games are zxc programs.

**Where.** `zxc` (check), `zxc-basic`. **Milestone:** M6 (already in
M6's text: "anything zxbc has no equivalent for is a marked zxc extension
that `zxc check --compat` reports").

---

### F18. Building a Kit program from the command line

**Today.** `zxc k.bas` on a file that includes `kit.bas` gives
`k.bas:1:1: error: cannot find include file "kit.bas"` and then
`k.bas:2:1: error: unknown SUB kit_init`. C gives
`cannot find include file 'kit.h'`,
`implicit declaration of function 'kit_init'` and
`called object of type 'int' is not a function`. The project build
generates the bindings, but the CLI has no project command (`compile`,
`run`, `check --compat`, `differ`, `oracle`). DESIGN promises
`zxc build [dir]`, `zxc bindings` and `zxc contracts --check`.

**Proposal.**

- Add `zxc build DIR` (the project build), and `zxc bindings DIR` to
  write `build/include/*` for external editors.
- The include error for `kit.bas`/`kit.h`/`asm.*` should say:
  `kit.bas is generated by the project build: run zxc build on the folder with ferrite-game.toml`.

**Where.** `zxc` CLI. **Milestone:** BG task.

---

### F19. Naming: what to keep

Keep the `kit_` prefix and the asm names with their module prefixes
(`kit_spr_set`). One name then works across asm, C, BASIC, debugger,
docs and AI, and the prefix keeps the Kit out of the game's namespace.
Two styles were considered and rejected for the bindings:

- Boriel's library style, PascalCase without a prefix (`GetKey`,
  `MultiKeys` in `keys.bas`): mirroring it would double the names and
  break that correspondence.
- z88dk's long positional argument lists (`sp1_*`).

For M8 (`MODULE`/`USE`), `kit.bas` can become `MODULE Kit` so that `USE Kit`
works, but the prefixed names should stay valid.

---

### F20. Code generation notes for M7

Seen in the demo listings; none of them is a binding problem.

- **Stores to globals** go through `push hl / pop de / ld hl,nn / ld (hl),e / inc hl / ld (hl),d`
  (51 T). `ld (nn),hl` costs 16 T and `ld (nn),bc` 20 T; for print_str's
  outputs that is 37 T instead of 89 T.
- **A dead result move.** `call spr_set / push ix / pop hl / pop ix`
  happens even when the result is unused: 25 T of dead `push ix / pop hl`.
- **Record pointers in IX.** Today the pointer `kit_spr_slot` returns is
  always moved to HL and IX is restored (54 T). Keeping it in IX and using
  `(ix+d)` is M7's "IX/IY as variable homes". F8's arrays avoid the
  question for the common case.
- Use the declared array bound for the index multiply (F8).

---

### F21. Doc drift

`games/kit/README.md` line 49 ("an output named `C` is the carry flag,
so register C outputs are written as the pair `BC`") contradicts the
parser and DESIGN §4 ("An output `C` is the carry flag for a `bool` and
register C otherwise"). Fix the README, then split the packed outputs
(F1).

## 3. Diagnostics: today and proposed

Every message under "Today" was produced in this review, by a Kit
project build of the stated module selection or by `zxc` on a single
file. zxbc's message is given where it helps.

| # | Mistake | Today (verbatim) | Proposed |
|---|---|---|---|
| 1 | C: extra output through a runtime pointer, `v = r2(s)` / `r2(ps)` / `r2(out)` | `main: internal: value %2 has no location at Loc { file: 0, line: 7, col: 9 }` | compile it (F1). While any internal error remains: `r.c:7:9: internal error (please report): ...` |
| 2 | BASIC: Kit output into a BYREF parameter or array element, `kit_rand(s)` in a SUB, `kit_rand(seeds(i))` | `roll: internal: value %0 has no location at Loc { file: 0, line: 5, col: 5 }`; `main: internal: value %13 has no location at Loc { file: 0, line: 7, col: 5 }` | compile it |
| 3 | BASIC: asm data without `@`, `kit_spr_set(0, 10, 20, gfx_ball, $F8, $42)` | none; builds a garbage sprite | accept `gfx_ball` as the data's address (array, F2); for a UByte scalar: `kit_spr_set: frame is an address, and gfx_ball is a UByte (its first byte); write @gfx_ball` |
| 4 | BASIC: element value as address, `kit_sfx_play(sfxZap(0), 1)` | none; plays the bytes at address 12 | `kit_sfx_play: effect is an address, and sfxZap(0) is a UByte value; write sfxZap or @sfxZap(0)` |
| 5 | BASIC: whole array as address, `kit_sfx_play(sfxZap, 1)` | `main.bas:4:14: sfxZap is an array: give the element` (leads to #4) | accept it (F2) |
| 6 | BASIC: logical `AND` on a flag, `IF k AND KIT_IN_RIGHT` | none (zxbc: none) | `warning: AND is logical in BASIC: k AND KIT_IN_RIGHT is true for any key. For the bit write (k bAND KIT_IN_RIGHT)` |
| 7 | C: `k & KIT_IN_FIRE == 0`, `k == KIT_IN_LEFT \| KIT_IN_FIRE` | none | `warning: '==' binds tighter than '&': this is k & (KIT_IN_FIRE == 0); write (k & KIT_IN_FIRE) == 0` |
| 8 | Module not selected (BASIC) | `main.bas:3:1: unknown SUB kit_spr_set`; `main.bas:4:5: variable kit_in_now is not declared (declare it with DIM, or assign it first)`; `main.bas:5:11: variable KIT_IN_FIRE is not declared (declare it with DIM, or assign it first)` | `kit_spr_set is in Kit module 'sprites', which ferrite-game.toml does not select: add "sprites" to [kit] modules` (once per module, not per name) |
| 9 | Module not selected (C) | `implicit declaration of function 'kit_spr_set'`, `called object of type 'int' is not a function`, `'kit_in_new' undeclared`, `'KIT_IN_FIRE' undeclared` | as #8 |
| 10 | BASIC: wrong argument count | `main.bas:4:1: kit_spr_set takes 6 arguments, 5 given`; `main.bas:3:1: kit_cls takes 1 arguments, 0 given` | `kit_spr_set takes 6 arguments, 5 given: kit_spr_set(slot, x, y, frame, and_mask, or_mask)`; "1 argument" (zxbc: `Function 'foo' takes 2 parameters, not 1`) |
| 11 | C: wrong argument count | `main.c:6:5: wrong number of arguments: 5 given, 6 expected` | `main.c:6:5: kit_spr_set: 5 arguments given, 6 expected` + `note: kit_sprite *kit_spr_set(uint8_t slot, uint8_t x, uint8_t y, const uint8_t *frame, uint8_t and_mask, uint8_t or_mask) (kit.h:181)` |
| 12 | BASIC: `kit_rand()` | `main.bas:4:5: kit_rand takes 1 arguments, 0 given` | accepted (F1) |
| 13 | BASIC: `kit_rand(0)` | `main.bas:4:14: BYREF seed needs a variable` (zxbc: `Expected a variable name, not an expression (parameter By Reference)`) | after F1: `seed is an output: leave it out, or give a UInteger variable` |
| 14 | BASIC: BYREF output of the wrong type | `main.bas:5:14: BYREF seed: s is UByte, not UInteger` | keep (good); add "leave it out if you don't need it" |
| 15 | C: `kit_rand()` | `main.c:9:9: wrong number of arguments: 0 given, 1 expected` | accepted (F1) |
| 16 | Misspelt routine (BASIC) | `main.bas:3:1: unknown SUB kit_spr_sett` | `unknown SUB kit_spr_sett: did you mean kit_spr_set?` |
| 17 | Misspelt routine (C) | `implicit declaration of function 'kit_spr_sett'` + `called object of type 'int' is not a function` | one error: `'kit_spr_sett' undeclared: did you mean kit_spr_set (kit.h)?` |
| 18 | Misspelt variable (BASIC) | `main.bas:4:5: variable kit_in_nw is not declared (declare it with DIM, or assign it first)` | `variable kit_in_nw is not declared: did you mean kit_in_now?` (never suggest DIM for `kit_` names) |
| 19 | Wrong case | `main.bas:2:1: unknown SUB KIT_INIT`; `main.bas:3:1: unknown SUB Kit_Cls` | `unknown SUB KIT_INIT: Kit routines are lower case: kit_init` |
| 20 | Value out of range for UByte, `kit_cls(300)`, `kit_print_glyph(65, -1, 3, $47)` | none in BASIC or C (zxbc: `warning: [W120] Conversion may lose significant digits` for 300) | `warning: 300 does not fit attr (UByte, 0-255): it becomes 44`; `-1 becomes 255` |
| 21 | Constant breaks a contract `requires`, `kit_fr_task_add(@fast, 0, 1)` | none | `error: kit_fr_task_add requires 1 <= period <= 127; period is 0` |
| 22 | BASIC callback of the wrong shape, `@slow` (two params), `@f` (FUNCTION), `1234` | none | `kit_fr_task_add: routine is called as task_fn(elapsed AS UByte); slow takes (a AS UInteger, b AS UInteger)` |
| 23 | C callback of the wrong shape | `warning: incompatible pointer types in argument passing: 'void (*)(uint16_t, uint16_t)' to 'kit_task_fn'` | keep (good); name the parameter |
| 24 | BASIC callback without `@`, `kit_fr_task_add(fast, 4, 1)` | `main.bas:7:21: fast takes 1 arguments, 0 given` | `kit_fr_task_add: routine wants the address of a SUB: write @fast` |
| 25 | Writing a Kit variable, `kit_in_now = 5`, `kit_frames = 0` | none | `kit_in_now is set by kit_read_input; games read it` (F13) |
| 26 | Writing a Kit constant | BASIC `main.bas:3:1: KIT_IN_FIRE is a constant`; C `expression is not assignable` | keep; C: name it, `KIT_IN_FIRE is a constant` |
| 27 | String to an address parameter (before M6) | `main.bas:7:15: a String where a number (UInteger) is expected` (zxbc: `Cannot convert string to a value. Use VAL() function`) | after M6: accepted for `str` parameters; for other `ptr`: `kit_sfx_play: effect is an address, not text` |
| 28 | String to a UByte parameter | `main.bas:3:9: a String where a number (UByte) is expected` | keep (good); name the parameter |
| 29 | C: `const` data to a Kit routine | `main.c:81:22: warning: argument passing discards 'const' from the pointed-to type` | none: typed `const` parameters (F2) |
| 30 | C: integer to a pointer parameter / pointer to an integer parameter | `warning: argument passing makes a pointer from an integer without a cast` / `... makes an integer from a pointer without a cast` | error for contract callees, naming the parameter (F2) |
| 31 | C: forgot `#include "asm.h"` | `main.c:5:28: 'gfx_ball' undeclared` | `'gfx_ball' undeclared: it is in asm.h (generated from mirror.asm); add #include "asm.h"` |
| 32 | Calling a Kit internal, `kit_isr()`, `kit_fwd_copy(0, 0)` | none; builds and crashes at run time | `kit_isr is internal to the Kit (its interrupt handler); games don't call it` (F4) |
| 33 | `TYPE` in a user program (today) | `ty.bas:6:2: error: expected an expression, found '.'` … then `ty.bas:5:1: error[B0108]: TYPE records is not supported yet (planned: M6, BASIC B2)` + a note suggesting the zxbc fallback (which cannot build `TYPE` either) | B0108 first and alone; drop the zxbc suggestion for `TYPE` |
| 34 | Single-file `zxc` on a Kit program | `k.bas:1:1: error: cannot find include file "kit.bas"` + `k.bas:2:1: error: unknown SUB kit_init` (C: `cannot find include file 'kit.h'` + implicit-declaration cascade) | `kit.bas is generated by the project build: run zxc build on the folder with ferrite-game.toml` and stop (F18) |
| 35 | `zxc check --compat` on a Kit program | `zxc: no unsupported features` | the F17 report |
| 36 | `TYPE` record assigned from a `ptr<record>` function (after M6) | (not reachable yet) | `s = kit_spr_slot(i) would copy the sprite; write kit_spr(i).x, or pass kit_spr(i) to a SUB with BYREF s AS kit_sprite` |
| 37 | Writing a Kit-maintained field, `kit_spr(i).and_mask = $F8` (after M6) | (today the `POKE` is silent and the colour goes stale) | `and_mask is set by kit_spr_paint (the Kit repaints the cells)` |

**Done in M6.5 (2026-12-07).** Every row has a test, named `row_NN_...`, in
`crates/zxc/tests/diag_c.rs` (rows 1, 7, 9, 11, 15, 17, 20, 21, 23, 25,
26, 29-32, 34, 37) and `diag_basic.rs` (rows 2-6, 8, 10, 12-14, 16,
18-22, 24-28, 32-37). Where the shipped wording differs from the
proposal:

- #6: `AND is logical in BASIC: k AND KIT_IN_RIGHT is true whenever k is not 0, as KIT_IN_RIGHT (1) is a single bit. For the bit, write (k bAND KIT_IN_RIGHT)`.
- #11: the note reads `note: kit.h:181: kit_sprite *kit_spr_set(...)`.
- #18: `kit_in_nw` is one edit from two names, and both are given:
  `did you mean kit_in_now or kit_in_new?`. A `kit_` name with no close
  match gets `variable kit_zork is not declared, and the Kit has no kit_zork`.
- #20: the parameter is `colour` (F14's rename of `attr`).
- #30: an error naming the parameter and its type:
  `kit_sfx_play: effect is an address (const kit_sfx_step *), and 12 is an integer`.
- #32: `kit_isr is internal to the Kit; games don't call it` (the
  hints carry no description, so no "(its interrupt handler)").
- #36: M6's message stays: `s = kit_spr_slot(i) would copy the kit_sprite record it points to, and changes to s would not reach it: declare s AS kit_sprite PTR to use the record itself, or pass it to a SUB with BYREF s AS kit_sprite`.
- #25 and #37 share one wording: `and_mask is set by kit_spr_paint; games read it`.

**The three worst today:**

1. **#1/#2, the internal error.** A legitimate helper
   (`SUB roll(BYREF s AS UInteger): v = kit_rand(s)`) crashes the
   compiler with `roll: internal: value %0 has no location at Loc { file: 0, line: 5, col: 5 }`.
   It has no file name, no hint and no workaround short of copying through
   a global.
2. **#3/#4, the silent missing `@`.** `kit_spr_set(0, 10, 20, gfx_ball, $F8, $42)`
   builds and draws garbage. The one related message, #5's `give the element`,
   steers the programmer straight into #4.
3. **#8, module not selected.** `variable KIT_IN_FIRE is not declared (declare it with DIM, or assign it first)`
   advises the one thing that makes it worse: a fresh zero variable named
   like a Kit constant.

## 4. Style guide for Kit modules (K3–K17)

The goal is bindings that are pleasant in C and BASIC with no
hand-written wrappers and no cost in the hot path. Each rule says what to
write in the contract.

1. **Names.**
   - Routines are `module_verb[_object]`, lower case, with the module's
     planned prefix (`spr_`, `anim_`, `pt_`, `col_`, `act_`, `map_`,
     `room_`, `scl_`, `scn_`, `ui_`, `hs_`, `rec_`, `sav_`, `iso_`, `sd_`,
     `fl_`, `road_`). Put the verb first after the prefix: `spr_set`,
     `map_draw_row`, `act_spawn`.
   - The bindings add `kit_`/`KIT_` and nothing else, so one name works in
     asm, C, BASIC, the debugger and the docs.
   - No PascalCase and no unprefixed globals.
2. **Constants.**
   - Every value a caller passes, compares or tests gets an `EQU` +
     `;@ const` in UPPER_CASE with the module prefix: modes, enum values,
     bit masks, text/control codes, sizes, limits, colours. Examples:
     `ACT_DEAD`, `MAP_SOLID`, `UI_CENTRE`.
   - Name masks (`1 << n`), not bit numbers.
   - Mark flag constants `flag` (F3) and group related ones by prefix.
   - Config values (`;@ config`) accept the names too.
3. **Variables and tables.**
   - Names are lower case (`fr_task_tab`, not `FR_TASK_TAB`).
   - Kit-maintained state is `readonly`. Anything an ISR changes is
     `volatile`.
   - Tables the game indexes are typed arrays at their `EQU`:
     `;@ var act:actor[ACT_SLOTS] at ACT_TAB`, and 2-D maps
     `u8[rows][cols]` in row-major order.
   - Zero-size reserves stay out of the bindings.
4. **Argument order.**
   1. The object (slot, actor or record pointer).
   2. The position: x, y, always x first. Pixels are `x`/`y`; character
      cells are `col`/`row`; never mix the two in one routine.
   3. The size (`w`, `h`).
   4. The appearance (graphic/frame, colours: AND then OR).
   5. Options/flags.
   6. Priority.

   The same kind of argument sits in the same place in every module.
5. **Registers.**
   - Put the first three inputs where the default ABI has them (A/HL,
     E/DE, C/BC). Every other placement costs the caller a move or two
     (4–8 T each; acceptable when the routine needs it).
   - Never pack two values into one 16-bit parameter (`HL=p0:u16` with
     H = x, L = y). Write `H=x:u8, L=y:u8`. This applies to outputs too:
     a non-bool output `C` is register C.
6. **More than four inputs** go through a pointer to a `;@ struct`
   record, typed `ptr<rec>` (`gx_line_clip(HL=seg:ptr<gx_segment>)`),
   never a bare `ptr`. The record gets an asset/initialiser story in both
   languages.
7. **Pointer types.**
   - `str` for 0-terminated Kit text.
   - `ptr<const T>` for data the routine only reads (graphics, effects,
     tables).
   - `ptr<T>` for records it changes.
   - `fn<name>` with a `;@ callback` shape for code.
8. **Outputs.**
   - The first output is the value callers want most; it becomes the
     return value.
   - Add further outputs only when callers need them. They are optional
     (F1) and named for what they mean (`col`, `row`, not `cursor`).
   - Incidental register contents (an advanced pointer, a seed, a scratch
     value) are clobbers, not outputs.
   - Bool results are flags (`NZ=hit:bool`). A routine that returns
     several unrelated values probably wants to be two routines, or to
     fill a record.
9. **Docs.**
   - Write a `;@ doc` sentence in parameter names with units ("period in
     frames, 1-127").
   - Put costs in T in `cost`, preconditions in `requires` (checked for
     constants, F7), and the stack in `stack`.
   - Give each routine its own comment block (F6).
10. **Internals** are `;@ internal` from the first commit (F4).
11. **Callbacks** use the default ABI. The object goes in HL **and** IX
    (Kit 2 principle 3), so the C callback is `void f(kit_actor *a)` and
    the BASIC one is `SUB f(BYREF a AS kit_actor)`. The `;@ callback` line
    documents that shape.
12. **Parameter names** avoid C keywords and BASIC reserved and library
    words (`code`, `on`, `step`, `line`, `attr`, `pos`, `screen`, `point`,
    `len`, `at`, `to`, `ink`, `paper`, `border`, `data`, `read`, `print`,
    `val`, `string`, `byte`; F14).
13. **Records.**
    - Fields carry exact types: `i8` for signed, `ptr<T>`, arrays.
    - Kit-maintained fields are `readonly`.
    - Padding is explicit.
    - Offsets stay ≤ 127 so that `(ix+d)` reaches them.
    - Records that games write as data (steps, waves, room headers) get
      typed initialisers in C and an asset route for BASIC.
14. **Set-up and frame.** Module init routines carry `;@ setup N`, and
    per-frame steps carry `;@ frame begin|end N` (F10). A module that
    needs the game's attention every frame says so in its doc.
15. **No hot-path wrappers.**
    - Bindings call the routine directly. Small routines are `;@ inline`,
      and side-effect-free ones `pure`.
    - Convenience entry points are asm (or `;@ inline` asm), never
      compiled shims. DESIGN's `spr_move(slot, x, y)` example is an
      entry point in the Kit, not a C wrapper.
16. **Tests and examples.**
    - `kit_c.rs`/`kit_basic.rs` call every public routine from the
      generated bindings.
    - Each module's README section shows one call in C **and** in BASIC,
      written against the bindings (not register prose).
    - A K-stage's game (Skerry Post K7, Glimmerwood 2 K18) is written in
      both languages, as already planned. Note there every place where the
      BASIC version needed a PEEK/POKE or a dummy variable: each one is a
      binding defect.

## 5. North star: the demos rewritten

These are the demos as they could read once the proposals are in. They
do the same thing as today and draw the same frames: the order of
`kit_rand` calls and sprite slots is kept, and so are the colours, map
and sound. In the comments, `Fn` refers to the finding each line relies
on.

### 5.1 C: before (today's `games/kit/demo-c/main.c`)

```c
/* Ferrite Game Kit demo in C: ../demo/main.asm ported. A tile map, text,
   five bouncing sprites over it and one you move (keys O P Q A, SPACE: a
   sound), all at 50 fps; double buffered on the 128K, racing the beam on
   the 48K. Every call goes straight to the Kit routine in the registers
   its contract names (kit.h is generated from the Kit's ;@ lines). */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define NBALLS 5

static int8_t balls[NBALLS][2]; /* dx, dy */
uint16_t ticks;                 /* main loop iterations (read by the tests) */

static const uint8_t sfx_zap[] = {
    12, 40, 6, 0xF0,            /* 12 frames, period 40 rising, AY volume 15 */
    6, 120, (uint8_t)-10, 0xA1, /* noisy tail */
    0,
};

static const char title[] = "FERRITE GAME KIT DEMO\x01\x00\x01"
                            "48K: BEAM RACE  128K: DOUBLE BUF";

static void draw_map(void)
{
    uint8_t *map = (uint8_t *)KIT_TILEMAP;
    uint8_t *attr = (uint8_t *)KIT_ATTRBG;
    for (uint8_t row = 0; row < 24; row++) {
        for (uint8_t col = 0; col < 32; col++) {
            if (row < 2) {
                /* the HUD: blank */
                *map++ = 0;
                *attr++ = 0x47;
            } else {
                *map++ = ((col ^ row) & 3) + 128; /* tiles 128-131 */
                uint8_t ink = row & 7;
                *attr++ = ink ? ink : 1;
            }
        }
    }
}

static int8_t random_dir(void)
{
    return (kit_rand(0) & 1) ? 1 : -1;
}

static void move_balls(void)
{
    for (uint8_t i = 0; i < NBALLS; i++) {
        kit_sprite *s = kit_spr_slot(i);
        int8_t *d = balls[i];
        uint8_t x = s->x + d[0];
        if (x >= 238) {
            d[0] = -d[0];
            x = s->x + d[0];
        }
        s->x = x;
        uint8_t y = s->y + d[1];
        if (y < 16 || y >= 176) {
            d[1] = -d[1];
            y = s->y + d[1];
        }
        s->y = y;
    }
}

static void move_ship(void)
{
    kit_sprite *s = kit_spr_slot(NBALLS);
    uint8_t k = kit_in_now;
    if ((k & KIT_IN_RIGHT) && s->x < 238)
        s->x += 2;
    if ((k & KIT_IN_LEFT) && s->x >= 2)
        s->x -= 2;
    if ((k & KIT_IN_DOWN) && s->y < 175)
        s->y += 2;
    if ((k & KIT_IN_UP) && s->y >= 18)
        s->y -= 2;
    if (kit_in_new & KIT_IN_FIRE)
        kit_sfx_play(sfx_zap, 1);
}

int main(void)
{
    kit_init();
    kit_mirror();
    kit_input_init();
    kit_snd_init();
    kit_bg_init();
    kit_spr_clear();
    kit_srand(0x1234);
    draw_map();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    kit_print_str(title, 0, 0, 0x46, 0, 0);
    kit_copy_screen();
    kit_db_enable(1);
    for (uint8_t b = NBALLS; b > 0; b--) {
        uint8_t slot = b - 1;
        uint8_t x = (kit_rand(0) & 127) + 40;
        uint8_t y = (kit_rand(0) & 127) + 20;
        kit_spr_set(slot, x, y, gfx_ball, 0xF8, 0x42); /* own ink, bright red */
        balls[slot][0] = random_dir();
        balls[slot][1] = random_dir();
    }
    kit_spr_set(NBALLS, 120, 100, gfx_ship, 0xF8, 0x47);
    for (;;) {
        kit_frame_sync();
        kit_db_flip();
        kit_db_begin();
        kit_bg_apply();
        kit_spr_render();
        kit_db_end();
        kit_read_input();
        move_balls();
        move_ship();
        ticks++;
    }
}
```

### 5.2 C: after

```c
/* Ferrite Game Kit demo in C: ../demo/main.asm ported. A tile map, text,
   five bouncing sprites over it and one you move (keys O P Q A, SPACE: a
   sound), all at 50 fps; double buffered on the 128K, racing the beam on
   the 48K. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define NBALLS 5
#define SHIP   NBALLS           /* the ship's sprite slot */

static int8_t balls[NBALLS][2]; /* dx, dy */
uint16_t ticks;                 /* main loop iterations (read by the tests) */

static const kit_sfx_step sfx_zap[] = {                       /* F16 */
    {12, 40, 6, 15 * KIT_SFX_VOL},                 /* rising tone */
    {6, 120, -10, 10 * KIT_SFX_VOL | KIT_SFX_NOISE},           /* noisy tail */
    {KIT_SFX_END},
};

static const char title[] = "FERRITE GAME KIT DEMO" KIT_TXT_NL_S   /* F5, F9 */
                            "48K: BEAM RACE  128K: DOUBLE BUF";

static void draw_map(void)
{
    uint8_t *map = &kit_bg_map[0][0];                          /* F8 */
    uint8_t *attr = &kit_bg_attr[0][0];
    for (uint8_t row = 0; row < 24; row++) {
        for (uint8_t col = 0; col < 32; col++) {
            if (row < 2) {                       /* the HUD: blank */
                *map++ = 0;
                *attr++ = KIT_BRIGHT | KIT_INK_WHITE;          /* F5 */
            } else {
                *map++ = ((col ^ row) & 3) + 128; /* tiles 128-131 */
                uint8_t ink = row & 7;
                *attr++ = ink ? ink : KIT_INK_BLUE;
            }
        }
    }
}

static int8_t random_dir(void)
{
    return (kit_rand() & 1) ? 1 : -1;                          /* F1 */
}

static void move_balls(void)
{
    for (uint8_t i = 0; i < NBALLS; i++) {
        kit_sprite *s = &kit_spr[i];                           /* F8 */
        int8_t *d = balls[i];
        uint8_t x = s->x + d[0];
        if (x >= 238) {
            d[0] = -d[0];
            x = s->x + d[0];
        }
        s->x = x;
        uint8_t y = s->y + d[1];
        if (y < 16 || y >= 176) {
            d[1] = -d[1];
            y = s->y + d[1];
        }
        s->y = y;
    }
}

static void move_ship(uint8_t k)
{
    kit_sprite *s = &kit_spr[SHIP];
    if ((k & KIT_IN_RIGHT) && s->x < 238)
        s->x += 2;
    if ((k & KIT_IN_LEFT) && s->x >= 2)
        s->x -= 2;
    if ((k & KIT_IN_DOWN) && s->y < 175)
        s->y += 2;
    if ((k & KIT_IN_UP) && s->y >= 18)
        s->y -= 2;
    if (kit_in_new & KIT_IN_FIRE)
        kit_sfx_play(sfx_zap, 1);                    /* F2: no const warning */
}

int main(void)
{
    kit_setup();                    /* F10: init, mirror, input, sound, bg, sprites */
    kit_srand(0x1234);
    draw_map();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);   /* F1, F5, F9 */
    kit_start();                    /* F10: copy the screen, double buffering on */
    for (uint8_t b = NBALLS; b > 0; b--) {
        uint8_t slot = b - 1;
        uint8_t x = (kit_rand() & 127) + 40;  /* separate statements: C leaves */
        uint8_t y = (kit_rand() & 127) + 20;  /* argument order unspecified */
        kit_spr_set(slot, x, y, gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_RED);
        balls[slot][0] = random_dir();
        balls[slot][1] = random_dir();
    }
    kit_spr_set(SHIP, 120, 100, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_WHITE);
    for (;;) {
        kit_frame_begin();          /* F10: wait, flip, restore, draw sprites */
        uint8_t k = kit_frame_end();   /* F10: finish the screen, read keys */
        move_balls();
        move_ship(k);
        ticks++;
    }
}
```

What the C version relies on:

- F1: `kit_rand()` and `kit_print_str` without outputs. In C this is
  equally possible today by passing `0`.
- F2: typed `const` parameters.
- F5: colour, mask, text and sfx names.
- F8: `kit_spr[]` and `kit_bg_map`/`kit_bg_attr`.
- F9: `KIT_TXT_NL_S`.
- F10: `kit_setup`, `kit_start`, `kit_frame_begin`, `kit_frame_end`.
- F16: `kit_sfx_step`.

C was already pleasant. The gains are the names, no warnings, the
frame skeleton, and 66 T per `kit_spr[i]` against `kit_spr_slot(i)`.

### 5.3 BASIC: before (today's `games/kit/demo-bas/main.bas`)

```basic
' Ferrite Game Kit demo in BASIC: ../demo/main.asm (and ../demo-c/main.c)
' ported. A tile map, text, five bouncing sprites over it and one you move
' (keys O P Q A, SPACE: a sound), all at 50 fps; double buffered on the
' 128K, racing the beam on the 48K. Every call goes straight to the Kit
' routine in the registers its contract names (kit.bas is generated from
' the Kit's ;@ lines).
#include "kit.bas"
#include "asm.bas"

CONST NBALLS = 5

DIM balls(NBALLS - 1, 1) AS Byte    ' dx, dy of each ball
DIM ticks AS UInteger               ' main loop iterations (read by the tests)
DIM seed AS UInteger                ' kit_rand's new seed (not needed)

' The sound of SPACE: 12 frames of a rising tone, then a noisy tail.
DIM sfxZap(8) AS UByte => {12, 40, 6, $F0, 6, 120, 246, $A1, 0}

SUB drawMap
    DIM map AS UInteger = KIT_TILEMAP
    DIM attr AS UInteger = KIT_ATTRBG
    DIM row AS UByte
    DIM col AS UByte
    DIM c AS UByte
    FOR row = 0 TO 23
        FOR col = 0 TO 31
            IF row < 2 THEN
                ' the HUD: blank
                POKE map, 0
                POKE attr, $47
            ELSE
                POKE map, ((col bXOR row) bAND 3) + 128  ' tiles 128-131
                c = row bAND 7                         ' the ink
                IF c = 0 THEN c = 1
                POKE attr, c
            END IF
            map = map + 1
            attr = attr + 1
        NEXT col
    NEXT row
END SUB

FUNCTION randomDir() AS Byte
    IF kit_rand(seed) bAND 1 THEN RETURN 1
    RETURN -1
END FUNCTION

SUB moveBalls
    DIM i AS UByte
    DIM s AS UInteger
    DIM x AS UByte
    DIM y AS UByte
    FOR i = 0 TO NBALLS - 1
        s = kit_spr_slot(i)
        x = PEEK(s + KIT_S_X) + balls(i, 0)
        IF x >= 238 THEN
            balls(i, 0) = -balls(i, 0)
            x = PEEK(s + KIT_S_X) + balls(i, 0)
        END IF
        POKE s + KIT_S_X, x
        y = PEEK(s + KIT_S_Y) + balls(i, 1)
        IF y < 16 OR y >= 176 THEN
            balls(i, 1) = -balls(i, 1)
            y = PEEK(s + KIT_S_Y) + balls(i, 1)
        END IF
        POKE s + KIT_S_Y, y
    NEXT i
END SUB

SUB moveShip
    DIM s AS UInteger
    DIM k AS UByte
    s = kit_spr_slot(NBALLS)
    k = kit_in_now
    IF (k bAND KIT_IN_RIGHT) AND PEEK(s + KIT_S_X) < 238 THEN POKE s + KIT_S_X, PEEK(s + KIT_S_X) + 2
    IF (k bAND KIT_IN_LEFT) AND PEEK(s + KIT_S_X) >= 2 THEN POKE s + KIT_S_X, PEEK(s + KIT_S_X) - 2
    IF (k bAND KIT_IN_DOWN) AND PEEK(s + KIT_S_Y) < 175 THEN POKE s + KIT_S_Y, PEEK(s + KIT_S_Y) + 2
    IF (k bAND KIT_IN_UP) AND PEEK(s + KIT_S_Y) >= 18 THEN POKE s + KIT_S_Y, PEEK(s + KIT_S_Y) - 2
    IF kit_in_new bAND KIT_IN_FIRE THEN kit_sfx_play(@sfxZap(0), 1)
END SUB

DIM title AS String
DIM cursor AS UInteger
DIM attr AS UByte
DIM b AS UByte
DIM slot AS UByte

kit_init()
kit_mirror()
kit_input_init()
kit_snd_init()
kit_bg_init()
kit_spr_clear()
kit_srand($1234)
drawMap()
kit_cls(0)
kit_bg_draw_rows(0, 24)
' Code 3 starts the next row; 0 ends the text. A String points at its
' length, then its characters.
title = "FERRITE GAME KIT DEMO" + CHR$(3) + "48K: BEAM RACE  128K: DOUBLE BUF" + CHR$(0)
kit_print_str(PEEK(UInteger, @title) + 2, 0, 0, $46, cursor, attr)
kit_copy_screen()
kit_db_enable(1)
FOR b = NBALLS TO 1 STEP -1
    slot = b - 1
    kit_spr_set(slot, (kit_rand(seed) bAND 127) + 40, (kit_rand(seed) bAND 127) + 20, @gfx_ball, $F8, $42)  ' own ink, bright red
    balls(slot, 0) = randomDir()
    balls(slot, 1) = randomDir()
NEXT b
kit_spr_set(NBALLS, 120, 100, @gfx_ship, $F8, $47)
DO
    kit_frame_sync()
    kit_db_flip()
    kit_db_begin()
    kit_bg_apply()
    kit_spr_render()
    kit_db_end()
    kit_read_input()
    moveBalls()
    moveShip()
    ticks = ticks + 1
LOOP
```

### 5.4 BASIC: after

```basic
' Ferrite Game Kit demo in BASIC: ../demo/main.asm (and ../demo-c/main.c)
' ported. A tile map, text, five bouncing sprites over it and one you move
' (keys O P Q A, SPACE: a sound), all at 50 fps; double buffered on the
' 128K, racing the beam on the 48K.
#include "kit.bas"
#include "asm.bas"

CONST NBALLS AS UByte = 5
CONST SHIP AS UByte = NBALLS              ' the ship's sprite slot

DIM balls(NBALLS - 1, 1) AS Byte          ' dx, dy of each ball
DIM ticks AS UInteger                     ' main loop iterations (read by the tests)

' The sound of SPACE: 12 frames of a rising tone, then a noisy tail.
' Each step: frames, period, sweep (246 = -10), flags.         (F5, F16)
DIM sfxZap(8) AS UByte => {12, 40, 6, 15 * KIT_SFX_VOL, _
                           6, 120, 246, 10 * KIT_SFX_VOL + KIT_SFX_NOISE, _
                           KIT_SFX_END}

SUB drawMap
    DIM row, col, pen AS UByte                ' (INK is a BASIC word)
    FOR row = 0 TO 23
        FOR col = 0 TO 31
            IF row < 2 THEN
                ' the HUD: blank
                kit_bg_map(row, col) = 0                              ' F8
                kit_bg_attr(row, col) = KIT_BRIGHT + KIT_INK_WHITE    ' F5
            ELSE
                kit_bg_map(row, col) = ((col bXOR row) bAND 3) + 128  ' tiles 128-131
                pen = row bAND 7
                IF pen = 0 THEN pen = KIT_INK_BLUE
                kit_bg_attr(row, col) = pen
            END IF
        NEXT col
    NEXT row
END SUB

FUNCTION randomDir() AS Byte
    IF kit_rand() bAND 1 THEN RETURN 1                                ' F1
    RETURN -1
END FUNCTION

SUB moveBalls
    DIM i, x, y AS UByte
    FOR i = 0 TO NBALLS - 1
        x = kit_spr(i).x + balls(i, 0)                                ' F8
        IF x >= 238 THEN
            balls(i, 0) = -balls(i, 0)
            x = kit_spr(i).x + balls(i, 0)
        END IF
        kit_spr(i).x = x
        y = kit_spr(i).y + balls(i, 1)
        IF y < 16 OR y >= 176 THEN
            balls(i, 1) = -balls(i, 1)
            y = kit_spr(i).y + balls(i, 1)
        END IF
        kit_spr(i).y = y
    NEXT i
END SUB

SUB moveShip(BYREF s AS kit_sprite, k AS UByte)                       ' F8
    IF (k bAND KIT_IN_RIGHT) AND s.x < 238 THEN s.x = s.x + 2
    IF (k bAND KIT_IN_LEFT) AND s.x >= 2 THEN s.x = s.x - 2
    IF (k bAND KIT_IN_DOWN) AND s.y < 175 THEN s.y = s.y + 2
    IF (k bAND KIT_IN_UP) AND s.y >= 18 THEN s.y = s.y - 2
    IF kit_in_new bAND KIT_IN_FIRE THEN kit_sfx_play(sfxZap, 1)       ' F2
END SUB

DIM b, slot, k AS UByte

kit_setup()                                                           ' F10
kit_srand($1234)
drawMap()
kit_cls(0)
kit_bg_draw_rows(0, 24)
kit_print_str("FERRITE GAME KIT DEMO" + CHR$(KIT_TXT_NL) + "48K: BEAM RACE  128K: DOUBLE BUF", _
              0, 0, KIT_BRIGHT + KIT_INK_YELLOW)                      ' F1, F5, F9
kit_start()                                                           ' F10
FOR b = NBALLS TO 1 STEP -1
    slot = b - 1
    kit_spr_set(slot, (kit_rand() bAND 127) + 40, (kit_rand() bAND 127) + 20, _
                gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_RED)  ' F1, F2, F5
    balls(slot, 0) = randomDir()
    balls(slot, 1) = randomDir()
NEXT b
kit_spr_set(SHIP, 120, 100, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_WHITE)
DO
    kit_frame_begin()                                                 ' F10
    k = kit_frame_end()
    moveBalls()
    moveShip(kit_spr(SHIP), k)
    ticks = ticks + 1
LOOP
```

What the BASIC version relies on:

- F1: `kit_rand()`; `kit_print_str` without `cursor`/`attr`.
- F2: `gfx_ball`, `gfx_ship` and `sfxZap` passed by name.
- F5: colour, mask, text and sfx names.
- F8: `kit_spr(i).x`, `kit_bg_map(row, col)`, and `BYREF s AS kit_sprite`
  for the ship. This is M6's (1), with the reference rule.
- F9: a literal with `CHR$(KIT_TXT_NL)` straight to `kit_print_str`,
  without the trailing `CHR$(0)`. This is M6's (2).
- F10: `kit_setup`, `kit_start`, `kit_frame_begin`/`kit_frame_end`.
- F12: typed `CONST`.
- F16: the sfx names.

Standard Boriel that the demo already allows: `DIM b, slot, k AS UByte`
(as in `games/dodge`).

Gone from the program:

- three dummy variables (`seed`, `cursor`, `attr`) and a `String`
  variable;
- 18 `PEEK`/`POKE`s with field offsets, 4 `POKE`s into the map with
  their pointer arithmetic, and the `PEEK(UInteger, @title) + 2` trick;
- 7 colour and mask numbers;
- 6 set-up and 5 frame calls (the wrappers replace them).

What it still has: `246` for a sweep of −10, until an M6 `TYPE`-array
initialiser or an sfx asset route takes over (F16).

Frame cost against M6's acceptance (the same frame cost within 1%):

- `moveBalls` saves about 66 T per ball (F8), provided the record address
  is reused across the loop body; the ship's BYREF access costs what
  today's pointer costs.
- `kit_rand()` calls no longer store into `seed`; they are in set-up
  here.
- The frame wrappers add at most 34 T (F10).

The net is a saving of roughly 300 T per frame, against 1% of a frame's
work, about 480 T.

## Sources

- Repository:
  - `docs/compilers/DESIGN.md` (§4 bindings, §9 M5–M8);
  - `docs/kit2/PLAN.md` (§3 principles, K-stages);
  - `docs/compilers/PROGRESS.md`;
  - `games/kit/README.md` and `games/kit/*.asm`;
  - `crates/zxc-contract/src/{bind.rs,lib.rs}`, `crates/zxc/src/kit.rs`,
    `crates/zxc-z80/src/isel.rs`;
  - the Kit tests in `crates/ferrite-games/tests/` and
    `crates/zxc/tests/`.
- Boriel ZX Basic documentation:
  - <https://zxbasic.readthedocs.io/en/latest/type/>
  - <https://zxbasic.readthedocs.io/en/latest/dim/>
  - <https://zxbasic.readthedocs.io/en/latest/operators/>
  - <https://zxbasic.readthedocs.io/en/latest/bitwiselogic/>
  - <https://zxbasic.readthedocs.io/en/latest/function/>
  - <https://zxbasic.readthedocs.io/en/latest/byref/>
  - <https://zxbasic.readthedocs.io/en/latest/identifier/>
  - <https://zxbasic.readthedocs.io/en/latest/library/keys.bas/>
- Boriel forum on `bAND` precedence:
  <https://www.boriel.com/forum/printthread.php?tid=467>. zxc and zxbc
  1.19.0 were checked directly and agree.
- z88dk Spectrum constants (`INK_*`, `PAPER_*`, `BRIGHT`, `FLASH`), from a
  secondary tutorial: <https://docs.retrogamecoders.com/c/z88dk/>. SDCC
  calling conventions: <https://sdcc.sourceforge.net/doc/sdccman.pdf>.
