# Ferrite C reference

Use this reference when writing or porting C for the Z80. The type and arithmetic sections explain what fits in a Spectrum word. The header table lists the supplied library, and the worked examples show how to format a score and call an assembly routine.

## Build commands and output files

| Task | Command or setting |
| --- | --- |
| Build and run a finite C test | `zxc run main.c` runs a headless 48K and reports the result and T-states. `--max-tstates N` sets the limit for ending the test. |
| Make a tape with source debugging | `zxc main.c -o beacon` produces `beacon.tap` and `beacon.fdbg`. |
| Inspect a compiler decision | `zxc main.c --release --emit asm -o -` writes assembly to standard output. Choose a single output for `-o -`. `--emit ir` shows intermediate code, `lst` the listing, `bin` the machine image. |
| Build sources, bank placement and assets together | `zxc build DIR` reads `DIR/ferrite-game.toml`. Use the same manifest for **Build & Run**. |
| Set build policy | `[compile] opt` accepts `"debug"`, `"balanced"`, `"speed"` or `"size"`. For loose files use `--debug`, `--release` or `-Os`. |
| Choose an origin or include path | `--org 0x8000` sets the code origin. `-I DIR` adds an include directory. `-D NAME=VALUE` defines a macro. The usual standalone C origin is 32768. |
| Measure a workload | `zxc run --release --profile-out run.prof main.c` records a profile. Rebuild with `--profile-use run.prof` or project `[compile] profile`. A sample collected before a major source change may no longer represent the game. |

A TAP contains a loader. A flat BIN needs an origin and a way to transfer control to the entry point. An assembly listing lets you inspect expansion without loading either. Keep the FDBG from the exact build under investigation.

## Types, ranges and memory layout

| C type | Spectrum representation |
| --- | --- |
| `char`, `unsigned char`, `uint8_t` | One byte. Plain `char` defaults to unsigned. `--signed-char` or project `[c] signed_char = true` changes plain `char`. |
| `signed char`, `int8_t` | One byte, −128 to 127. A step or temperature difference is a useful example. |
| `short`, `int`, `int16_t` | Two bytes, −32768 to 32767 for signed values. |
| `unsigned int`, `uint16_t`, `size_t` | Two bytes, 0 to 65535. A 256 by 192 area of 49152 fits in an unsigned word. |
| `long`, `unsigned long`, 32-bit fixed-width integers | Four bytes. Useful for accumulated distances and products of two words. |
| Ordinary data and function pointers | Two bytes. A pointer records an address within the current Z80 address space. |
| `_Bool` | One byte. Converting a nonzero value produces true. |

Multibyte scalar values use little-endian order. Structure members are packed. Ordinary arrays store their elements consecutively and the rightmost subscript changes fastest. A union overlays its members. Use `sizeof` and `offsetof` when sharing layouts with assembly. For disk, tape or exported assets, specify the byte order and field sizes explicitly so a host tool can produce the same bytes.

The compiler supports structures, unions, enums, typedefs, nested and designated initializers, fixed-size arrays, function pointers, and bit-fields. Bit-fields are useful for flags in your own records. Use byte masks for an external format whose bit layout must stay identical across compilers. Separate `static` file-scope definitions can have the same spelling in different source files. Put a shared definition in one file and an `extern` declaration in a header.

## Integer arithmetic and control flow

Byte operands normally promote to 16-bit `int`. The type of a calculation is settled while the expression is evaluated. Storing the answer in a `long` afterwards cannot recover bits lost in an earlier 16-bit multiplication. In `(uint32_t)width * height`, the cast makes the widening happen in time. Compare signed differences to zero before assigning to an unsigned position. Use `U` and `L` suffixes when the constant's type matters.

`&`, `|`, `^` and `~` operate on bits. `&&` and `||` short-circuit. `if ((keys & FIRE) && ammo)` tests an individual input bit and a second condition. Put the parentheses around the mask, particularly beside `==`. Use unsigned values for masks and shifts, and keep shift counts inside the operand width. Integer division discards the fractional part. To keep sixteenths of a pixel, hold the coordinate in a wider integer and divide by 16 when drawing it.

The ordinary C forms of `if`, `switch`, `while`, `do`, `for`, `break`, `continue`, `goto` and `return` are available. A definition may call itself. Every active call and each automatic object needs stack space. In two successive calls to a random-number routine, store the first sample in a variable before taking the second if their order matters. C leaves function argument evaluation order unspecified.

## Headers and callable services

| Include | Services and conventions |
| --- | --- |
| `<stdint.h>`, `<limits.h>`, `<stdbool.h>`, `<stddef.h>` | Exact sizes and limits, Booleans, `NULL`, `size_t`, `ptrdiff_t` and `offsetof`. |
| `<string.h>` | `memcpy`, `memmove`, `memset`, `memcmp`, `strlen`, `strcpy`, `strcat`, `strcmp`, `strchr`. Use `memmove` if the source and destination overlap. String operations expect a terminating zero. |
| `<stdlib.h>` | `abs`, `exit`, `malloc`, `calloc`, `realloc`, `free`. Keep the original pointer until a resizing allocation succeeds. |
| `<stdio.h>`, `<stdarg.h>` | `putchar`, `puts`, `printf`, `sprintf`, `snprintf` and their formatted `v` variants. User-defined variadic functions can read arguments with `va_list`. |
| `<zx.h>` | `ZX_ATTR(col,row)`, `ZX_PIXEL_ADDR(byte_col,y)`, `zx_keys(port)`, `zx_in`, `zx_out`, `zx_border`, `zx_halt`, `zx_di`, `zx_ei`. |
| `"kit.h"`, `"asm.h"`, `"assets.h"` | Project-generated declarations for selected Kit modules, annotated assembly, and registered game assets respectively. Inspect the files in `build/include/` after building. |

The formatter handles signed and unsigned integers, hex, octal, characters, strings, pointers and literal percent signs. For a decimal word use `%u` with an `unsigned int`. For a signed 32-bit value use `%ld` with a `long`. `snprintf` takes the destination capacity including space for the terminator. Its result is the length the output required, excluding that terminator. A result at least as large as the capacity signals truncation. Avoid calling the formatter or heap allocator inside an interrupt handler.

## Screen, ports and lifetime

The standard bitmap occupies 6144 bytes from `0x4000`, with 768 colour attributes from `0x5800`. Attribute bits 0–2 select ink, 3–5 select paper, bit 6 bright and bit 7 flash. The bitmap has interleaved scan lines. `ZX_PIXEL_ADDR(x >> 3, y)` gives the byte containing pixel `(x,y)`. The leftmost pixel in the byte uses mask `0x80`. These helpers address the standard screen. In a Kit double-buffered renderer, use the Kit's current draw screen.

A local array disappears when its function returns. Sprite frames, song data, callbacks and any other object retained by the game need storage that survives until their last use. `volatile` makes individual accesses visible to the compiler for values that can change outside normal code. An interrupt can still occur between the two byte accesses of a shared word. Use a synchronization scheme if you need a consistent sample.

## Functions, assembly and 128K banks

C files share declarations through headers. A callable BASIC routine needs a matching C prototype and must appear in the project's source list. An ordinary C function named `score` has assembler symbol `_score`. For assembly with a register-specific interface, put a `;@` contract beside the routine and include the generated `asm.h`. The result register, additional outputs and registers modified by the routine all matter. Assembly owning the entry must run the compiled runtime initialization before calling compiled code.

With a banked project, the address range from `0xC000` through `0xFFFF` changes when the 128K pages another bank. Inspect the bank map in the build output. A normal pointer into that region identifies a byte only while the intended bank is selected. Keep interrupt code and code that changes its own visible bank in resident memory. A level can be copied to resident storage before a draw pass that pages in a hidden screen.

## Worked examples of two common calls

A score display needs enough room for its digits and its terminator. This complete program keeps the sign and digits in a local buffer and returns the number of printable characters. Run it with `zxc run score.c` and expect 5. The tape displays `00127`. Change the array capacity from six to four. The formatter still reports five characters required, while only three digits fit before the terminator.

```c
#include <stdio.h>

int main(void)
{
    char digits[6];
    int needed = snprintf(digits, sizeof digits, "%05u", 127U);
    puts(digits);
    return needed;
}
```

For a register-level example, put the following routine in `twice.asm` beside a C project. Add `sources = ["twice.asm"]` at the top of the manifest. The contract says that the argument and result share HL. The Z80 addition changes flags. Its implementation uses no temporary memory.

```asm
;@ twice_word(HL=value:u16) -> HL=result:u16
;@   clobbers F
twice_word:
        add hl,hl
        ret
```

Use the name from the generated `asm.h` in the caller. This is a full replacement for `main.c` in this exercise.

```c
#include "asm.h"
#include <stdio.h>

int main(void)
{
    unsigned answer = twice_word(21);
    printf("%u", answer);
    return answer;
}
```

Build the project to generate the header and link the assembly label. The screen should read 42. The Z80 has a `CALL` and a `RET` here as well as its addition unless the compiler can inline the routine. In a short routine the calling convention can cost as much as the arithmetic. Inspect the release listing before choosing assembly purely for speed.

## Includes and conditional code

The preprocessor accepts object-like and function-like macros, `#if`, `#ifdef`, `#ifndef`, `#elif`, `#else`, `#endif`, `#undef`, `#error` and `#pragma once`. Use quoted includes for game headers beside the source and angle brackets for the supplied library. Names such as `__ZXC__` and `__Z80__` let a shared header select target-specific code. Each separately compiled C file has its own preprocessor state. Put shared switches in a common header or define them consistently for the build.

## Buffer, string and heap calls

Choose the operation by the unit you are moving. A sprite mask is a counted block of bytes and may contain zeros. A player's name is a sequence of characters followed by a zero. Passing the mask to a string routine can stop on its first transparent byte or read into the next asset.

| Call | What it reads and writes |
| --- | --- |
| `memcpy(dst, src, n)`, `memmove(dst, src, n)` | Both copy exactly `n` bytes and return `dst`. Use `memmove` to scroll a row within an array when the old and new ranges overlap. |
| `memset(dst, c, n)` | Sets each of the next `n` bytes to the low byte of `c`. Setting a word array this way to 1 gives each word the value 257. A loop assigning 1 to each element gives the intended word value. |
| `memcmp(a, b, n)`, `strcmp(a, b)` | Zero means equal. A negative or positive result orders the first differing bytes. The former takes a byte count. The latter stops at a string terminator. |
| `strlen(s)`, `strchr(s, ch)` | The length excludes the terminator. The search returns a pointer to the first matching character, or `NULL` if absent. Test the pointer before dereferencing it. |
| `strcpy(dst, src)`, `strcat(dst, src)` | Copy or append through the terminator. For an append, reserve the sum of both lengths plus one. The routines take no destination capacity. |
| `malloc(n)`, `calloc(count, size)` | Reserve heap storage and return its address. The second allocates space for the elements and clears it. Check for allocation failure before using the block. |
| `realloc(p, n)`, `free(p)` | Resize an allocation or release it. On a successful resize, use the returned pointer. Any saved pointer into the old block may have become stale. |
| `putchar(c)`, `puts(s)`, `printf(fmt, ...)` | Send a character, a string followed by a newline, or formatted output to the Spectrum display. A formatted score field can use `%05u` to keep five digits on screen. |
| `sprintf(dst, fmt, ...)`, `snprintf(dst, n, fmt, ...)` | Format into a buffer. The bounded call fits at most `n - 1` printable characters when `n` is positive. The matching `v` forms accept a `va_list`. |
| `abs(a)`, `exit(status)` | Take the absolute value of an int or end the program. The magnitude of −32768 exceeds a signed 16-bit int. With the ROM startup profile, exit returns the status through USR. |

The first-fit heap can have several small gaps even when the total free space looks adequate. Make long-lived allocations during setup, and use fixed-size slots for objects that appear and disappear frequently. Inspect the project's heap reservation together with the code, graphics, globals and stack when fitting a 48K build.

## Keyboard port lookup

`zx_keys(port)` takes the full 16-bit address. It returns the low five bits. A pressed key clears its bit. The table lists the keys in bit order from 0 to 4, so `(zx_keys(0xDFFE) & 2) == 0` means O is down. Reading once into a local variable gives all five tests the same sample.

| Port | Bit 0, bit 1, bit 2, bit 3, bit 4 |
| --- | --- |
| `0xFEFE` | Caps Shift, Z, X, C, V |
| `0xFDFE` | A, S, D, F, G |
| `0xFBFE` | Q, W, E, R, T |
| `0xF7FE` | 1, 2, 3, 4, 5 |
| `0xEFFE` | 0, 9, 8, 7, 6 |
| `0xDFFE` | P, O, I, U, Y |
| `0xBFFE` | Enter, L, K, J, H |
| `0x7FFE` | Space, Symbol Shift, M, N, B |

`zx_border(colour)` sends the low three colour bits to port 254 and clears the beeper and MIC output bits. If an audio routine also writes that port, give one routine ownership of the complete value. For a game that accepts joysticks, the Kit can combine the supported controls into a single held-key mask.

## Porting checklist

Start with the language and library assumptions most likely to change your result. Ferrite C has 16-bit `int`, a 32-bit maximum integer width and a freestanding runtime. The C frontend diagnoses `float`, `double` and `long long`. For fractional movement pick an integer scale, record it beside the declaration and widen before multiplying. BASIC also offers real-number types. Standard desktop file streams and operating-system calls need a Spectrum-specific design. For a hardware-specific routine, make a small finite test before transplanting an entire game loop.
