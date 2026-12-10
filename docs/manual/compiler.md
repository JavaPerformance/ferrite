# Compiling C and BASIC

Ferrite BASIC is an independent Rust compiler for the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). It shares a Z80 backend with Ferrite C and supplies its own BASIC library and runtime. The optional upstream compiler, `zxbc`, is installed separately. Its version 1.19.0 carries the AGPL-3.0-or-later licence. [Boriel BASIC and its library licences](https://github.com/boriel-basic/zxbasic/blob/v1.19.0/README.md)

## Choose a build for the question

For a game with assets or multiple source languages, use the project manifest. It ties its model, Kit modules, entry point and added assembly files to the sources. The generated include files in the build directory reflect that exact module choice. Use the same manifest in the Studio and at the command line.

```
zxc build games/kit/demo-c
zxc build games/kit/demo-bas
```

For a small self-contained program, the compiler can generate a tape and source-level debugging information directly. The output base name, origin and requested file types can be made explicit. Keep the debug information with the tape produced by that build, especially when optimisations change addresses.

```
zxc main.c
zxc game.bas
zxc main.c sprites.asm -o game --emit tap --emit fdbg --emit asm
zxc main.c --emit ir -o -
```

Use a debug build to follow a variable around a short routine. A release build can keep it in a register or remove it when no later operation needs it. Measure the release build when estimating frame time. A source line can expand into several instructions; an empty line, declaration or constant may have no unique instruction.

## Write a small C routine

The Spectrum has an eight-bit CPU. Fixed-width integer types make signedness and storage choices visible at a function boundary. In particular, an eight-bit coordinate can wrap before a later comparison with a wider type. Test the move in a wider temporary and convert back only after dealing with both edges.

```c
#include <stdint.h>

uint8_t move_within(uint8_t position, int8_t step, uint8_t end)
{
    int next = (int)position + (int)step;
    if (next < 0) return 0;
    if (next > end) return end;
    return (uint8_t)next;
}
```

Start with three cases. Moving left from zero should return zero. Moving right from the final position should return that position. An ordinary step in the middle should change it by one. Put those cases into a routine test before comparing faster versions. Inspect the generated source or listing when a small computation costs more than the frame can afford.

## Use the Kit declarations

In C, include the generated kit.h. In BASIC, include kit.bas. A Kit routine can expect a pointer in HL and a count in a different register. Hand-declaring it as an ordinary C function can pass the same numerical values in different places. The generated declaration lets the compiler use the register contract recorded in the assembly.

An input range or pointer lifetime still belongs to the caller. For example, a sprite frame pointer must refer to valid graphics in the expected format when the renderer uses it. A generated declaration supplies type and calling information. It cannot make a short-lived buffer permanent or relocate banked data automatically.

## Write a BASIC routine

Give the argument and result explicit types when crossing a language boundary or checking overflow. A SUB performs an action and a FUNCTION returns a value. Keep per-frame state in variables that survive the end of the current update. A loop counter local to a routine and a room number retained for the next frame serve different purposes.

```basic
FUNCTION twice(x AS UInteger) AS UInteger
    RETURN x + x
END FUNCTION

DIM score AS UInteger
score = twice(21)
PRINT AT 0, 0; score
```

Build and run the snippet on the selected model and inspect the top left of the display. Try passing a variable instead of the literal 21. Keep the numerical example away from the type's upper limit until you deliberately test overflow. For a large imported BASIC program, run `zxc check --compat game.bas` to discover constructs that need attention in the compiler you are using.

## Cross a source-language boundary

A game can keep its state and rules in C or BASIC while a short assembly routine performs a display operation. The two halves must agree on the entry symbol, input registers, result registers, and registers the routine may change. Find that contract before writing the call. When the routine uses an index register or manipulates the stack, check what the caller expects to survive.

In a debugging build, stop immediately before the call. Check a known argument against the incoming register or stack position. Step into the routine and confirm that the physical code bank matches the intended entry. Step out and inspect the result and stack pointer. The first call in a new project is cheaper to diagnose in isolation than deep inside an interrupt handler.

## Plan memory and timing together

Use a map or listing to find the largest fixed allocations. A lookup table can move work out of an inner loop at the expense of RAM. Recompute a few cheap values first if memory is tight. On a banked machine, account for the cost and lifetime of the paging selection as well as the bytes saved in the main address space.

Use the same input sequence with two candidate builds. Record the program size, the target, the count of updates and the worst cost. Include any conversion, copy or bank switch required by the fast routine in the cost you compare. A routine that shifts work into the caller can appear cheaper while the whole update still misses its deadline.
