//! The library includes zxc provides (`#include <name>`): zxc's own
//! modules, written from the Boriel ZX BASIC documentation and the observed
//! behaviour of zxbc. See `licenses/boriel/README.md` for upstream attribution. Each is
//! BASIC (with inline ASM where needed) compiled with the program; a
//! `#pragma zxc_library = "..."` line in one enables the built-ins it
//! stands for (`point`, `attr`, `screen`).

/// (include name, BASIC text).
pub const LIBRARY: &[(&str, &str)] = &[
    ("point.bas", include_str!("../lib/point.bas")),
    ("attr.bas", include_str!("../lib/attr.bas")),
    ("screen.bas", include_str!("../lib/screen.bas")),
    ("keys.bas", include_str!("../lib/keys.bas")),
    ("string.bas", include_str!("../lib/string.bas")),
    ("hex.bas", include_str!("../lib/hex.bas")),
    ("pos.bas", include_str!("../lib/pos.bas")),
    ("csrlin.bas", include_str!("../lib/csrlin.bas")),
    ("memcopy.bas", include_str!("../lib/memcopy.bas")),
    ("print42.bas", include_str!("../lib/print42.bas")),
    ("print64.bas", include_str!("../lib/print64.bas")),
    ("input.bas", include_str!("../lib/input.bas")),
    ("putchars.bas", include_str!("../lib/putchars.bas")),
    ("lcase.bas", include_str!("../lib/lcase.bas")),
    ("ucase.bas", include_str!("../lib/ucase.bas")),
    ("random.bas", include_str!("../lib/random.bas")),
    ("alloc.bas", include_str!("../lib/alloc.bas")),
    ("scroll.bas", include_str!("../lib/scroll.bas")),
    ("winscroll.bas", include_str!("../lib/winscroll.bas")),
    ("puttile.bas", include_str!("../lib/puttile.bas")),
    ("fastplot.bas", include_str!("../lib/fastplot.bas")),
    ("sinclair.bas", include_str!("../lib/sinclair.bas")),
];
