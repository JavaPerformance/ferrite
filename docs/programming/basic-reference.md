# Ferrite BASIC reference

Look up how Ferrite stores numbers and strings, passes arguments, reads DATA and addresses the screen. The examples of a record and a DATA table are complete programs. Use the final section when a listing depends on Boriel or Sinclair conventions.

Ferrite implements the Boriel ZX BASIC dialect in its own compiler, runtime and BASIC include files. The language and upstream `zxbc` compiler are the work of José Manuel Rodríguez de la Rosa (“Boriel”) and contributors. Upstream `zxbc` 1.19.0 is licensed under AGPL-3.0-or-later. A project that invokes the external fallback uses upstream library code under its applicable file licences. Desktop packages carry the full notice in [`licenses/boriel/README.md`](../../licenses/boriel/README.md). [Upstream library terms](https://github.com/boriel-basic/zxbasic/blob/v1.19.0/README.md)

## Source units and build modes

A `.bas` main program executes its top-level statements. `SUB` and `FUNCTION` bodies run when called. A project with a C or assembly entry can add BASIC routines in `sources`; place initialization that the game needs inside a routine the entry explicitly calls. `#include "file"` includes source text. A generated `kit.bas`, `asm.bas` or `assets.bas` is supplied by a project build when the corresponding feature is in use.

| Question | Operation |
| --- | --- |
| What will a small program display? | `zxc run main.bas` compiles and runs it on the headless 48K. Use the Studio's screen for graphics and keyboard-driven programs. |
| How do I make a tape? | `zxc main.bas -o game` writes a tape and FDBG. `zxc build DIR` uses the project manifest, source list, assets and options. |
| Which features affect Boriel compatibility? | `zxc check --compat main.bas` reports diagnostics and Ferrite extensions. Read the feature and location on each line. |
| How do I reproduce a Sinclair listing? | `--sinclair` selects one-based string and array defaults, case-insensitive names and the Sinclair graphics conventions. Check your listing's assumptions before changing the project. |
| How can I compare two compilers? | With a compatible `zxbc` installed, `zxc differ main.bas` runs both builds and compares observable results. `zxc oracle main.bas` shows the Boriel build's result. |

A project using the optional zxbc fallback must be BASIC-only and have only eligible unsupported-feature errors. Check `build/compat-gaps.log` if a fallback build succeeded. Ordinary syntax and type errors still need fixing. Set `[basic] fallback = "none"` when the delivered program must build with Ferrite alone.

## Types and declarations

| Declaration type | Storage or meaning |
| --- | --- |
| `Byte`, `UByte` | Signed −128 to 127 or unsigned 0 to 255. Useful for velocities, cells and colours. |
| `Integer`, `UInteger` | Signed or unsigned 16-bit. Unsigned covers every address in the Z80 address space. |
| `Long`, `ULong` | Signed or unsigned 32-bit for totals and wider intermediate values. |
| `Fixed` | Signed 16.16 fixed point. A 32-bit value stores an integer scaled by 65536. It retains fractional motion between frames. |
| `Float` | Five-byte Spectrum floating-point representation. Useful for fractional calculations and maths functions. Benchmark repeated real-number work on the target. |
| `String` or a name ending in `$` | A length-bearing sequence of characters. The BASIC runtime manages string storage. Use `LEN` for its length. |
| `TYPE … END TYPE`, `name AS Thing PTR` | A record groups fields. A typed pointer can refer to a record. `p = @item` obtains its address and `p.x` selects its x field. |

Use `DIM score AS UInteger = 0` for changing state and `CONST LIMIT AS UByte = 9` for a fixed value. `CAST(UInteger, value)` makes a conversion explicit. A wider destination cannot fix a calculation that has already wrapped. Widen an operand before the calculation when its range matters. Keep signed and unsigned operands consistent in comparisons.

`DIM tile(0 TO 31, 0 TO 23) AS UByte` stores 32 × 24 entries. BASIC bounds are inclusive. `DIM tile(31,23)` depends on the lower-bound setting. Array subscripts follow the order of dimensions in the declaration. `LBOUND` and `UBOUND` provide bounds. `REDIM` and `ERASE` also exist for dynamic arrays. A fixed-size game table gives predictable storage and avoids resizing during a frame.

## Expressions, strings and flow control

| Form | Use |
| --- | --- |
| `=`, `<>`, `<`, `<=`, `>`, `>=` | Comparisons. In an assignment statement `=` sets the left-hand variable. |
| `AND`, `OR`, `XOR`, `NOT` | Logical operations. To test a hardware bit use a bitwise mask, for example `IF keys bAND KIT_IN_FIRE THEN …`. |
| `bAND`, `bOR`, `bXOR`, `bNOT`, `SHL`, `SHR` | Bitwise logic and shifts for flags, hardware fields and packed data. Parenthesise mixed expressions to show which operands form the mask. |
| `+`, `-`, `*`, `/`, `MOD` | Numeric arithmetic and remainder. `+` also joins strings. |
| `FOR i = first TO last STEP n` … `NEXT i` | Counted loop. A signed counter is a good choice for a descending range through zero. |
| `WHILE` … `WEND`, `DO` … `LOOP` | Condition-controlled or repeated work. Put `WHILE` or `UNTIL` at the end to perform the body at least once. |
| `IF` … `ELSEIF` … `ELSE` … `END IF` | Branch on a condition. Single-line `IF … THEN …` is useful for an early return. |
| `GOTO`, `GOSUB`, `RETURN` | Jump to a label, or call a labelled block and return. Line numbers are accepted. Use named routines when parameter types and ownership matter. |

String slices include both endpoints. With zero-based strings, `"HARBOUR"` stored in `s$` gives `"HAR"` for `s$(0 TO 2)`. `CHR$` creates characters, `CODE` reads a character code, `STR$` converts a number to text, and `VAL` reads a number from text. Operations that concatenate or slice can allocate a result. Rebuilding a long status string each frame is worth measuring. A variable-length BASIC string and a zero-terminated C string have different layouts. Use a documented text parameter or an explicitly constructed buffer at the boundary.

## Procedures, assembly and shared state

A `SUB` performs an action. A `FUNCTION` has a declared result type and can exit with `RETURN value`. Scalar `BYVAL` parameters are copies. A `BYREF` parameter refers to caller-owned storage and can change it. Pass a variable of the declared type. A local scalar declared inside a routine belongs to that invocation. Put long-lived game state at module scope or pass it in explicitly.

`DECLARE FUNCTION` describes a function provided elsewhere. Match its parameter widths, signedness and result to the definition. For assembly, use `DECLARE … CONTRACT` through a generated include whenever possible. Ordinary parameters, a `FASTCALL` declaration and an assembly routine expecting its own registers can describe different calling conventions. The contract records which registers to load. `ASM` … `END ASM` embeds assembly directly. Preserve the registers and stack that the caller relies on.

## Screen, sound and Spectrum input

| Operation | Coordinates, units or effect |
| --- | --- |
| `PRINT AT row, col; value`, `TAB`, `CLS` | Character cells. `AT 0,0` is the upper left. `INK`, `PAPER`, `BRIGHT` and `FLASH` control attributes. Pixels in an 8 × 8 cell share colour. |
| `PLOT x,y`, `DRAW dx,dy`, `CIRCLE x,y,r` | Pixel coordinates with y increasing upwards. Default mode uses 192 lines, Sinclair mode 176. `DRAW` is relative to the current point. |
| `INKEY$`, `PAUSE`, `INPUT` | Poll a key, wait or read input. Use `INKEY$` or Kit input in a moving game. A blocking prompt is suitable for a name or menu. |
| `BEEP duration,pitch` | Duration in seconds, pitch in semitones relative to middle C. A blocking beep can dominate a frame. The Kit provides effects designed to advance during play. |
| `PEEK(address)`, `POKE address,value` | Byte memory access. Typed forms include `PEEK(UInteger, address)` and `POKE UInteger address, value`. Check the build's memory map before choosing a location. |
| `IN port`, `OUT port,value` | Read or write a hardware port. Keyboard half-row key bits are active low. Prefer Kit input if the game should also accept joysticks or redefined keys. |
| `DATA`, `READ`, `RESTORE` | Store a sequence of values in source and consume it in order. Reset the read position with `RESTORE` when repeating a sequence. |

## A record and a pointer in use

Save this as `buoy.bas` and run `zxc run buoy.bas`. It prints `7 9`. The array has two records, the first buoy at index zero and the second at one. Once `chosen` is assigned the second record's address, changing its field changes that record in the array.

```basic
TYPE Buoy
    light AS UByte
    depth AS Integer
END TYPE

DIM harbour(0 TO 1) AS Buoy
DIM chosen AS Buoy PTR
harbour(0).light = 7
chosen = @harbour(1)
chosen.light = 9
PRINT harbour(0).light; " "; harbour(1).light
```

A record's address is useful for an actor slot or a selected object. Set the pointer to a real record before dereferencing it. A pointer to a routine's local variable goes stale when that invocation returns. The global array in this example stays in place for the whole game. The compatibility checker can identify this use of Ferrite records and pointers when you also target Boriel.

## DATA, READ and the read position

```basic
DIM first AS UByte
DIM second AS UByte
DATA 3, 7, 9
READ first, second
PRINT first; " "; second
RESTORE
READ second
PRINT second
```

The first line of output is `3 7` and the second is `3`. `READ` advances a shared position in the program's data. If two routines assume that the next item is theirs, the second routine can read a perfectly valid value from the wrong table. Put the table and its initialization together, or restore to a named data label when switching tables.

## Library includes by task

Add a library at the top of the source, for example `#include <hex.bas>`. Its functions become available during compilation. `PRINT hex8(15)` displays `0F`; `PRINT hex16(15)` displays `000F`. A fixed-width field makes it easier to spot a changed byte in a row of hardware values.

| Include | Names to look up and a typical use |
| --- | --- |
| `hex.bas`, `string.bas` | `hex8`, `hex16` and `hex` give two, four and eight hexadecimal digits. The string library includes `left`, `mid`, `right`, `trim`, `UCase` and `LCase`. Its positional helpers count from zero regardless of the program's string base. |
| `keys.bas`, `input.bas` | `MultiKeys(KEYP)` tests the P key and supports a held control. `input(maxLen)` reads an edited line at the print position for a name or prompt. |
| `memcopy.bas` | `MemCopy(source, dest, length)` copies upwards. `MemMove(source, dest, length)` handles overlapping regions. The source address comes first. `MemSet(dest, value, length)` fills a counted block. |
| `alloc.bas` | `allocate(n)` returns the address of a block or zero on failure; `callocate(n)` clears it. Release a block with `deallocate(address)`. `memavail()` gives total free bytes and `maxavail()` the largest free block. |
| `attr.bas`, `point.bas`, `screen.bas` | Inspect a cell attribute, a plotted pixel or a screen character. `attraddr(row, col)` gives the attribute address. Check bounds before using `setattr(row, col, value)`. |
| `putchars.bas`, `puttile.bas` | `putChars(x, y, width, height, dataAddress)` draws character-sized graphics from memory. `putTile(x, y, graphicsAddr)` draws a two-by-two tile. The x and y arguments are cell positions. |
| `scroll.bas`, `winscroll.bas` | `ScrollLeft(x1, y1, x2, y2)` moves the pixels inside inclusive pixel corners by one pixel. Attributes stay in place. `WinScrollLeft(row, col, width, height)` moves a window of character cells one cell. |
| `pos.bas`, `csrlin.bas`, `print42.bas`, `print64.bas` | Read the text cursor column or row, or choose a denser font. For 42-column output use `printat42(row, col)` and `print42(text)`. Its column range is 0 through 41. |
| `fastplot.bas`, `random.bas` | `fastPlotXOR(x, y)` toggles a pixel, useful for a cursor on an unchanged background. `randInt()` returns a 32-bit sample. Store the sample when two decisions need the same draw. |

## Numeric functions and repeatable tests

| Expression | Meaning and a way to check it |
| --- | --- |
| `ABS(x)`, `SGN(x)` | Magnitude and sign. For a signed steering difference of −6, the results are 6 and −1. When two positions are equal, the sign is zero. |
| `INT(x)`, `SQR(x)` | Integer floor and square root. For a boundary test use `INT(-1.5)` and expect −2. Use 9 as a first test of `SQR` and expect 3. |
| `SIN(a)`, `COS(a)`, `TAN(a)` | Angles use radians. Start an oscillator at zero to see sine start near zero and cosine near one. Use a tolerance for real-valued results. |
| `ASN(x)`, `ACS(x)`, `ATN(x)` | Inverse trigonometric functions return angles. Sine and cosine inputs for inversion must be between −1 and 1. |
| `LN(x)`, `EXP(x)` | Natural logarithm and exponential. Use a positive input for `LN`. `LN(1)` gives zero and `EXP(0)` gives one. |
| `RANDOMIZE seed`, `RND` | Seed the sequence once. A fixed seed and the same number of draws let you reproduce a round in a test. Seeding repeatedly during a game can repeat the opening draws. |

For an integer score, declare an integer and compare its exact printed value. For a wave or a distance computed in real arithmetic, compare against a range. For a moving object whose speed is a fraction of a pixel, keep the fraction in the position variable and convert only at the drawing step.

## Dialect and runtime settings

The normal defaults for `array_base` and `string_base` are zero. `ignore_case`, `explicit` and `strict` default to false. A `#pragma` can also change applicable source options. Keep a library's assumptions near its declarations. `#include once`, named constants and library includes such as `<keys.bas>`, `<hex.bas>` and `<memcopy.bas>` help organize reusable code. Check the supplied declarations for parameter order before calling a library routine.

The compiler provides `Float`, `Fixed`, graphics, records, and integer and floating-point maths. The project's `[compile] float` setting selects `"rom"` or `"own"` arithmetic. A ROM-based tape or printer operation requires a runtime environment with the appropriate ROM services. A Kit game takes control of interrupts and screen state. Choose the Kit's input, drawing, sound and save interfaces when your game owns those resources. For differences that affect redistribution of source to Boriel users, run the compatibility check on the actual files you intend to share.
