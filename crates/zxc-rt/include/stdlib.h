/* <stdlib.h> for zxc (Ferrite's C compiler). */
#ifndef _STDLIB_H
#define _STDLIB_H
#include <stddef.h>

int abs(int a) __contract("__zxc_abs(HL=a:i16) -> HL=r:i16 clobbers AF");
/* Ends the program (back to BASIC with USR = status in the rom profile). */
void exit(int status) __contract("__zxc_exit(HL=status:u16) noreturn");

/* The heap: [compile] heap bytes (default 4768), first fit with
   coalescing. NULL when out of memory ([compile] checks: a report
   instead). Not interrupt-safe: do not allocate in interrupt code. */
void *malloc(size_t n) __contract("__zxc_malloc(HL=n:u16) -> HL=p:ptr clobbers AF BC DE");
void *calloc(size_t n, size_t size) __contract("__zxc_calloc(HL=n:u16, DE=size:u16) -> HL=p:ptr clobbers AF BC DE");
void *realloc(void *p, size_t n) __contract("__zxc_realloc(HL=p:ptr, DE=n:u16) -> HL=q:ptr clobbers AF BC DE");
void free(void *p) __contract("__zxc_free(HL=p:ptr) clobbers AF BC DE HL");

#endif
