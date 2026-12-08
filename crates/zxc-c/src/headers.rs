//! The frontend's own freestanding headers (int = 16 bits, long = 32).
//! Library headers (string.h, stdlib.h, zx.h) come from zxc-rt through
//! the `include` callback.

pub const STDINT_H: &str = r#"#ifndef __ZXC_STDINT_H
#define __ZXC_STDINT_H
typedef signed char int8_t;
typedef unsigned char uint8_t;
typedef int int16_t;
typedef unsigned int uint16_t;
typedef long int32_t;
typedef unsigned long uint32_t;
typedef signed char int_least8_t;
typedef unsigned char uint_least8_t;
typedef int int_least16_t;
typedef unsigned int uint_least16_t;
typedef long int_least32_t;
typedef unsigned long uint_least32_t;
typedef signed char int_fast8_t;
typedef unsigned char uint_fast8_t;
typedef int int_fast16_t;
typedef unsigned int uint_fast16_t;
typedef long int_fast32_t;
typedef unsigned long uint_fast32_t;
typedef int intptr_t;
typedef unsigned int uintptr_t;
typedef long intmax_t;
typedef unsigned long uintmax_t;
#define INT8_MIN (-128)
#define INT8_MAX 127
#define UINT8_MAX 255
#define INT16_MIN (-32767-1)
#define INT16_MAX 32767
#define UINT16_MAX 65535U
#define INT32_MIN (-2147483647L-1)
#define INT32_MAX 2147483647L
#define UINT32_MAX 4294967295UL
#define INT_LEAST8_MIN INT8_MIN
#define INT_LEAST8_MAX INT8_MAX
#define UINT_LEAST8_MAX UINT8_MAX
#define INT_LEAST16_MIN INT16_MIN
#define INT_LEAST16_MAX INT16_MAX
#define UINT_LEAST16_MAX UINT16_MAX
#define INT_LEAST32_MIN INT32_MIN
#define INT_LEAST32_MAX INT32_MAX
#define UINT_LEAST32_MAX UINT32_MAX
#define INT_FAST8_MIN INT8_MIN
#define INT_FAST8_MAX INT8_MAX
#define UINT_FAST8_MAX UINT8_MAX
#define INT_FAST16_MIN INT16_MIN
#define INT_FAST16_MAX INT16_MAX
#define UINT_FAST16_MAX UINT16_MAX
#define INT_FAST32_MIN INT32_MIN
#define INT_FAST32_MAX INT32_MAX
#define UINT_FAST32_MAX UINT32_MAX
#define INTPTR_MIN INT16_MIN
#define INTPTR_MAX INT16_MAX
#define UINTPTR_MAX UINT16_MAX
#define INTMAX_MIN INT32_MIN
#define INTMAX_MAX INT32_MAX
#define UINTMAX_MAX UINT32_MAX
#define PTRDIFF_MIN INT16_MIN
#define PTRDIFF_MAX INT16_MAX
#define SIZE_MAX UINT16_MAX
#define INT8_C(x) x
#define INT16_C(x) x
#define INT32_C(x) x ## L
#define UINT8_C(x) x
#define UINT16_C(x) x ## U
#define UINT32_C(x) x ## UL
#define INTMAX_C(x) x ## L
#define UINTMAX_C(x) x ## UL
#endif
"#;

pub const STDBOOL_H: &str = r#"#ifndef __ZXC_STDBOOL_H
#define __ZXC_STDBOOL_H
#define bool _Bool
#define true 1
#define false 0
#define __bool_true_false_are_defined 1
#endif
"#;

pub const STDDEF_H: &str = r#"#ifndef __ZXC_STDDEF_H
#define __ZXC_STDDEF_H
typedef unsigned int size_t;
typedef int ptrdiff_t;
typedef unsigned char wchar_t;
#define NULL ((void *)0)
#define offsetof(type, member) ((size_t)&((type *)0)->member)
#endif
"#;

pub const LIMITS_H: &str = r#"#ifndef __ZXC_LIMITS_H
#define __ZXC_LIMITS_H
#define CHAR_BIT 8
#define SCHAR_MIN (-128)
#define SCHAR_MAX 127
#define UCHAR_MAX 255
#ifdef __CHAR_UNSIGNED__
#define CHAR_MIN 0
#define CHAR_MAX 255
#else
#define CHAR_MIN (-128)
#define CHAR_MAX 127
#endif
#define MB_LEN_MAX 1
#define SHRT_MIN (-32767-1)
#define SHRT_MAX 32767
#define USHRT_MAX 65535U
#define INT_MIN (-32767-1)
#define INT_MAX 32767
#define UINT_MAX 65535U
#define LONG_MIN (-2147483647L-1)
#define LONG_MAX 2147483647L
#define ULONG_MAX 4294967295UL
#endif
"#;

/// Variable arguments (M6): the caller stores the promoted variadic
/// arguments one after the other in memory and passes their address as a
/// hidden last argument; a `va_list` walks through them.
pub const STDARG_H: &str = r#"#ifndef __ZXC_STDARG_H
#define __ZXC_STDARG_H
typedef unsigned char *va_list;
typedef unsigned char *__gnuc_va_list;
#define va_start(ap, last) ((ap) = __builtin_va_start(last))
#define va_arg(ap, type) __builtin_va_arg(ap, type)
#define va_end(ap) ((void)(ap))
#define va_copy(dst, src) ((dst) = (src))
#define __va_copy(dst, src) ((dst) = (src))
#endif
"#;

/// A built-in header by name (`stdint.h`).
pub fn get(name: &str) -> Option<&'static str> {
    Some(match name {
        "stdint.h" => STDINT_H,
        "stdbool.h" => STDBOOL_H,
        "stddef.h" => STDDEF_H,
        "limits.h" => LIMITS_H,
        "stdarg.h" => STDARG_H,
        _ => return None,
    })
}
