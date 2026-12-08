/* <string.h> for zxc (Ferrite's C compiler). The functions are Z80
   routines in the zxc runtime; their contracts tell the compiler exactly
   which registers they use. */
#ifndef _STRING_H
#define _STRING_H
#include <stddef.h>

void *memcpy(void *dst, const void *src, size_t n)
    __contract("__zxc_memcpy(HL=dst:ptr, DE=src:ptr, BC=n:u16) -> HL=r:ptr clobbers AF BC DE");
void *memmove(void *dst, const void *src, size_t n)
    __contract("__zxc_memmove(HL=dst:ptr, DE=src:ptr, BC=n:u16) -> HL=r:ptr clobbers AF BC DE");
void *memset(void *dst, int c, size_t n)
    __contract("__zxc_memset(HL=dst:ptr, DE=c:i16, BC=n:u16) -> HL=r:ptr clobbers AF BC DE");
int memcmp(const void *a, const void *b, size_t n)
    __contract("__zxc_memcmp(HL=a:ptr, DE=b:ptr, BC=n:u16) -> HL=r:i16 clobbers AF BC DE");
size_t strlen(const char *s)
    __contract("__zxc_strlen(HL=s:ptr) -> HL=n:u16 clobbers AF BC");
char *strcpy(char *dst, const char *src)
    __contract("__zxc_strcpy(HL=dst:ptr, DE=src:ptr) -> HL=r:ptr clobbers AF DE");
char *strcat(char *dst, const char *src)
    __contract("__zxc_strcat(HL=dst:ptr, DE=src:ptr) -> HL=r:ptr clobbers AF BC DE");
int strcmp(const char *a, const char *b)
    __contract("__zxc_strcmp(HL=a:ptr, DE=b:ptr) -> HL=r:i16 clobbers AF DE");
char *strchr(const char *s, int c)
    __contract("__zxc_strchr(HL=s:ptr, DE=c:i16) -> HL=r:ptr clobbers AF");

#endif
