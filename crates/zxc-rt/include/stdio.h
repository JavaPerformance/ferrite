/* <stdio.h> for zxc (Ferrite's C compiler): console output through
   BASIC's PRINT runtime (the screen, the ROM font, the print position;
   '\n' is a new line, codes 16-23 are Sinclair BASIC's colour, AT and TAB
   codes), and formatting into memory.

   printf conversions: %d %i %u %x %X %o %c %s %p %%, flags - 0 + space #,
   width and precision (numbers or *), lengths h hh l (long is 32 bits).
   No floating point. Not reentrant (not in interrupt code). */
#ifndef _STDIO_H
#define _STDIO_H
#include <stddef.h>
#include <stdarg.h>

#ifndef EOF
#define EOF (-1)
#endif

int printf(const char *fmt, ...) __contract("__zxc_printf(HL=fmt:ptr, DE=va:ptr) -> HL=n:i16 clobbers AF BC DE");
int vprintf(const char *fmt, va_list va) __contract("__zxc_printf(HL=fmt:ptr, DE=va:ptr) -> HL=n:i16 clobbers AF BC DE");
int sprintf(char *buf, const char *fmt, ...) __contract("__zxc_sprintf(HL=buf:ptr, DE=fmt:ptr, BC=va:ptr) -> HL=n:i16 clobbers AF BC DE");
int vsprintf(char *buf, const char *fmt, va_list va) __contract("__zxc_sprintf(HL=buf:ptr, DE=fmt:ptr, BC=va:ptr) -> HL=n:i16 clobbers AF BC DE");
int snprintf(char *buf, size_t n, const char *fmt, ...) __contract("__zxc_snprintf(HL=buf:ptr, DE=n:u16, BC=fmt:ptr, stack=va:ptr) -> HL=r:i16 clobbers AF BC DE");
int vsnprintf(char *buf, size_t n, const char *fmt, va_list va) __contract("__zxc_snprintf(HL=buf:ptr, DE=n:u16, BC=fmt:ptr, stack=va:ptr) -> HL=r:i16 clobbers AF BC DE");
int putchar(int c) __contract("__zxc_putchar(HL=c:i16) -> HL=r:i16 clobbers AF BC DE");
int puts(const char *s) __contract("__zxc_puts(HL=s:ptr) -> HL=r:i16 clobbers AF BC DE");

#endif
