//! Source-level debugging through the AI tools (milestone M5), as the
//! model uses them: build and load a BASIC project, stop on a BASIC line
//! with a BASIC condition, read a record field of the asm data by name,
//! step by line; a C project: a C condition, the call stack with
//! arguments, a variable watch, the mixed view and the frame budget by
//! function and line.

use std::path::PathBuf;

use ferrite_ai::Workspace;
use ferrite_ai::tools::Registry;
use serde_json::{Value, json};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn ok(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> String {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    assert!(!out.is_error, "{name} failed: {}", out.text_content());
    out.text_content()
}

const HERO_ASM: &str = "\
; The hero's record, read by the debugger as typed data.
;@ struct player 5
;@   field x:u8 @0
;@   field y:u8 @1
;@   field lives:u8 @2
;@   field score:u16 @3
;@ var hero:player
hero:   defb 10, 20, 3
        defw 1000

;@ bump()
;@   clobbers F HL
bump:
        ld hl,(hero+3)
        inc hl
        ld (hero+3),hl
        ret
";

const MAIN_BAS: &str = "\
#include \"asm.bas\"
DIM n AS UInteger
FOR n = 1 TO 50
    bump()
    BORDER n bAND 7
NEXT n
";

#[test]
fn ai_stops_on_a_basic_line_and_reads_a_record_field() {
    let r = Registry::new();
    let dir = tmp("basic-source");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(
        dir.join("ferrite-game.toml"),
        "name = \"hero\"\nsource = \"main.bas\"\nsources = [\"hero.asm\"]\nformats = [\"tap\"]\n\n[compile]\nopt = \"debug\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.bas"), MAIN_BAS).unwrap();
    std::fs::write(dir.join("hero.asm"), HERO_ASM).unwrap();
    let t = ok(&r, &mut ws, "run_build", json!({"frames_after": 0}));
    assert!(t.contains("reached after"), "{t}");

    // Stop on a BASIC line when a BASIC condition holds.
    let t = ok(&r, &mut ws, "debug_run", json!({"breakpoints": [{"address": "main.bas:5", "condition": "n = 7"}], "max_frames": 200}));
    assert!(t.contains("breakpoint main.bas:5 (condition n = 7)"), "{t}");
    assert!(t.contains("    5 | BORDER n bAND 7"), "{t}");
    assert!(t.contains("on this line: n = 7"), "{t}");
    // Read the record and one field by name.
    let t = ok(&r, &mut ws, "variables", json!({"names": ["hero.score", "hero", "n * 2"]}));
    assert!(t.contains("hero.score = 1007 (u16)"), "{t}");
    assert!(t.contains("hero = {x = 10, y = 20, lives = 3, score = 1007} (struct player)"), "{t}");
    assert!(t.contains("  lives = 3"), "{t}");
    assert!(t.contains("n * 2 = 14"), "{t}");
    // Step by line: the loop goes on.
    let t = ok(&r, &mut ws, "step", json!({"line": "over", "count": 3}));
    assert!(t.contains("lines: main.bas:6, main.bas:4, main.bas:5") || t.contains("lines: main.bas:6, main.bas:3"), "{t}");
    let t = ok(&r, &mut ws, "variables", json!({"names": ["hero.score"]}));
    assert!(t.contains("hero.score = 1008"), "{t}");
    // A data breakpoint on the field: the asm routine writing it.
    let t = ok(&r, &mut ws, "debug_run", json!({"watch": [{"kind": "write", "variable": "hero.score"}], "max_frames": 50}));
    assert!(t.contains("hero.score written by the instruction at"), "{t}");
    assert!(t.contains("in bump"), "{t}");
    // Errors name the problem.
    let out = r.call(&mut ws, "debug_run", &json!({"breakpoints": [{"address": "main.bas:5", "condition": "nope = 1"}]}));
    assert!(out.is_error && out.text_content().contains("no variable 'nope'"), "{}", out.text_content());
}

const FLOAT_BAS: &str = "\
TYPE point
    x AS UByte
    y AS Integer
END TYPE
TYPE thing
    pos AS point
    speed AS Float
    next AS thing PTR
END TYPE
DIM a AS thing
DIM p AS thing PTR
DIM w AS Float
DIM fx AS Fixed = 0.75
DIM s AS String
DIM n AS UByte
a.pos.x = 3
a.pos.y = -300
a.speed = 1.5
p = @a
s = \"hi\"
FOR n = 1 TO 40
    w = w + 0.25
    a.pos.x = a.pos.x + 1
    BORDER n bAND 7
NEXT n
";

/// M6: Float, Fixed, String, a TYPE record and a TYPE PTR through the
/// `variables` tool, and a breakpoint condition on a Float.
#[test]
fn ai_reads_floats_and_type_records() {
    let r = Registry::new();
    let dir = tmp("basic-float");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("ferrite-game.toml"), "name = \"flt\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n\n[compile]\nopt = \"debug\"\n").unwrap();
    std::fs::write(dir.join("main.bas"), FLOAT_BAS).unwrap();
    let t = ok(&r, &mut ws, "run_build", json!({"frames_after": 0}));
    assert!(t.contains("reached after"), "{t}");
    let t = ok(&r, &mut ws, "debug_run", json!({"breakpoints": [{"address": "main.bas:24", "condition": "w > 2.6"}], "max_frames": 200}));
    assert!(t.contains("breakpoint main.bas:24 (condition w > 2.6)"), "{t}");
    let t = ok(&r, &mut ws, "variables", json!({"names": ["w", "fx", "s", "a", "a.speed", "p.pos.y", "n"]}));
    assert!(t.contains("w = 2.75 (Float)"), "{t}");
    assert!(t.contains("fx = 0.75 (Fixed)"), "{t}");
    assert!(t.contains("s = \"hi\" (String)"), "{t}");
    assert!(t.contains("a = {pos = {x = 14, y = -300}, speed = 1.5, next = $0000}"), "{t}");
    assert!(t.contains("a.speed = 1.5"), "{t}");
    assert!(t.contains("p.pos.y = -300"), "{t}");
    assert!(t.contains("n = 11"), "{t}");
}

const GAME_C: &str = "\
struct pt { int x; int y; };
struct pt pts[4];
int total;

int add(int a, int b)
{
    int s = a + b;
    return s;
}

void move(struct pt *p, int dx)
{
    p->x = p->x + dx;
    p->y = add(p->y, 1);
}

int main(void)
{
    int i;
    for (i = 0; i < 4; i++) {
        pts[i].x = i * 10;
        pts[i].y = i;
    }
    for (;;) {
        for (i = 0; i < 40; i++) {
            move(&pts[i & 3], i);
            total = total + pts[i & 3].x;
        }
        __builtin_halt();
    }
    return total;
}
";

#[test]
fn c_source_debugging_and_the_budget_by_line() {
    let r = Registry::new();
    let dir = tmp("c-source");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("ferrite-game.toml"), "name = \"cgame\"\nsource = \"game.c\"\nformats = [\"tap\"]\n\n[compile]\nopt = \"debug\"\n").unwrap();
    std::fs::write(dir.join("game.c"), GAME_C).unwrap();
    let t = ok(&r, &mut ws, "run_build", json!({"frames_after": 0}));
    assert!(t.contains("reached after"), "{t}");
    let t = ok(&r, &mut ws, "debug_run", json!({"breakpoints": [{"address": "game.c:13", "condition": "dx == 5 && p->x > 10"}]}));
    assert!(t.contains("breakpoint game.c:13"), "{t}");
    assert!(t.contains("#0 move(p = $"), "{t}");
    assert!(t.contains("dx = 5)"), "{t}");
    assert!(t.contains("#1 main() at game.c:26"), "{t}");
    let t = ok(&r, &mut ws, "variables", json!({"names": ["p->x", "pts[2]"], "stack": false}));
    assert!(t.contains("p->x = 11 (int)"), "{t}");
    assert!(t.contains("pts[2] = {x = 22, y = 3} (struct pt)"), "{t}");
    let t = ok(&r, &mut ws, "variables", json!({"frame": 1}));
    assert!(t.contains("> #1 main()"), "{t}");
    assert!(t.contains("  i = 5 (int)"), "{t}");
    let t = ok(&r, &mut ws, "step", json!({"line": "into", "count": 2}));
    assert!(t.contains("at game.c:7 in add"), "{t}");
    assert!(t.contains("a = 2 (int)"), "{t}");
    let t = ok(&r, &mut ws, "step", json!({"line": "out"}));
    assert!(t.contains("at game.c:14 in move (inside the line)"), "{t}");
    let t = ok(&r, &mut ws, "disassemble", json!({"address": "game.c:7", "source": true, "count": 6}));
    assert!(t.contains("game.c:7:     int s = a + b;"), "{t}");
    // The budget by function and line (exact T-states).
    let t = ok(&r, &mut ws, "frame_budget", json!({"frames": 10, "by_source": true}));
    assert!(t.contains("by function (10 frames"), "{t}");
    assert!(t.lines().any(|l| l.trim_start().starts_with("move ") && l.contains("calls")), "{t}");
    assert!(t.contains("hottest lines"), "{t}");
    assert!(t.contains("game.c:"), "{t}");
}
