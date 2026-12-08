/* <zx.h>: ZX Spectrum helpers for zxc (Ferrite's C compiler). */
#ifndef _ZX_H
#define _ZX_H
#include <stdint.h>

#define ZX_SCREEN   ((uint8_t *)0x4000)
#define ZX_ATTRS    ((uint8_t *)0x5800)
#define ZX_ATTR(col, row) (ZX_ATTRS[(row) * 32 + (col)])

/* Port I/O and CPU control. */
#define zx_in(port)        __builtin_in(port)
#define zx_out(port, v)    __builtin_out((port), (v))
#define zx_halt()          __builtin_halt()
#define zx_di()            __builtin_di()
#define zx_ei()            __builtin_ei()

/* Border colour 0-7 (also sets the beeper and MIC bits to 0). */
#define zx_border(c)       __builtin_out(0xFE, (c) & 7)

/* Keyboard half-row: bits 0-4 are 0 while a key is down.
   Rows: 0xFEFE CAPS..V, 0xFDFE A..G, 0xFBFE Q..T, 0xF7FE 1..5,
   0xEFFE 0..6, 0xDFFE P..Y, 0xBFFE ENTER..H, 0x7FFE SPACE..B. */
#define zx_keys(row)       (__builtin_in(row) & 0x1F)

/* Address of the byte holding pixel row y (0-191), column byte x (0-31). */
#define ZX_PIXEL_ADDR(x, y) ((uint8_t *)(0x4000 | (((y) & 0xC0) << 5) | (((y) & 7) << 8) | (((y) & 0x38) << 2) | (x)))

#endif
