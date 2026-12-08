//! The memory budget for the designer (S6, docs/studio/MEMORY.md):
//! `memory_map` builds the project and tells what every byte of the 64K
//! (and of each 128K bank) is, the totals per kind and per bank, the
//! free space and the largest free block; with `move`, what moving
//! functions or variables into a bank would save and cost, and whether
//! the banking rules allow it (`zxc::memmap`). Read only: nothing is
//! written, the machine is not touched.

use std::fmt::Write as _;

use serde_json::json;

use super::build::build_project;
use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![Tool::new(
        "memory_map",
        "The project's memory budget, from a build (nothing is written): what every byte of the 64K is (ROM, screen, \
         attributes, system variables, the BASIC area, compiled code by function, Kit modules, runtime routines, \
         hand-written code, data by symbol, far-call stubs, stack, heap, free), the totals per kind and, on 128K \
         projects, per bank, with the free space and the largest free block. With `move` (function or variable \
         names) and `to` (a bank): what moving them there would free in main memory, the far-call stubs and \
         trampoline it costs, the calls that become far (and their T-states), contention on the 128K/+2 and the \
         +2A/+3, and whether the banking rules allow it (callbacks, banked data, interrupt code, the Kit's paging). \
         `move: [\"hot1\"]` takes bank 1's hot code (the bank map's contention hint).",
        Effect::ReadOnly,
        object(
            json!({
                "detail": {"type": "boolean", "description": "List every region (address, size, kind, name, source line). Default: totals only."},
                "move": {"type": "array", "items": {"type": "string"}, "description": "Functions and/or variables to move (or \"hotN\": bank N's hot code)."},
                "to": {"type": "integer", "minimum": 0, "maximum": 7, "description": "The bank to move them to (default 4)."},
                "with_data": {"type": "boolean", "description": "Also move the banked variables the functions use (default true)."}
            }),
            &[],
        ),
        memory_map,
    )]
}

fn memory_map(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (pb, manifest) = build_project(ws)?;
    let is128 = manifest.model == zx_pack::Target::Spectrum128k || manifest.models.iter().any(|m| m.is_128k_family());
    let map = zxc::memmap::of_project(&pb, is128, None);
    let mut s = map.text(a.bool_or("detail", false));
    if !map.functions.is_empty() {
        let mut big: Vec<&zxc::memmap::FunctionBytes> = map.functions.iter().collect();
        big.sort_by(|x, y| y.bytes.cmp(&x.bytes));
        let list: Vec<String> = big.iter().take(12).map(|f| format!("{} {}{}", f.name, f.bytes, f.bank.map_or(String::new(), |b| format!(" (bank {b})")))).collect();
        let _ = writeln!(s, "largest functions: {}", list.join(", "));
    }
    if let Some(h) = pb.build.bank_map.as_ref().and_then(|m| m.contention_hint()) {
        let _ = writeln!(s, "{h}");
    }
    let names = a.strings("move");
    if !names.is_empty() {
        let to = a.int("to").unwrap_or(4).clamp(0, 7) as u8;
        let mut list: Vec<String> = Vec::new();
        for n in names {
            match n.strip_prefix("hot").and_then(|b| b.parse::<u8>().ok()) {
                Some(b) => list.extend(zxc::memmap::hot_in_bank(&pb.build, b)),
                None => list.push(n),
            }
        }
        if a.bool_or("with_data", true) {
            for g in zxc::memmap::banked_data_of(&pb.build, &list) {
                if !list.contains(&g) {
                    list.push(g);
                }
            }
        }
        let r = zxc::memmap::analyse_move(&pb.build, &list, to, is128, None);
        let _ = writeln!(s, "\nmove {}:\n{}", list.join(", "), r.text());
    }
    Ok(ToolOutput::text(s))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::workspace::Workspace;

    #[test]
    fn map_and_move_of_a_banked_project() {
        let root = std::env::temp_dir().join(format!("ferrite-ai-s6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ferrite-game.toml"), "name = \"mm\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n").unwrap();
        std::fs::write(
            root.join("main.c"),
            "unsigned char cell;\nvoid (*hook)(unsigned char *);\n__attribute__((noinline)) void mark(unsigned char *p) { *p = 7; }\n\
             __attribute__((noinline)) void step(void) __bank(1) { cell++; }\n\
             __attribute__((noinline)) void tally(void) { for (unsigned char i = 0; i < 9; i++) cell += i; }\n\
             int main(void) { hook = mark; hook(&cell); for (unsigned char i = 0; i < 9; i++) step(); tally(); return cell; }\n",
        )
        .unwrap();
        let mut ws = Workspace::new(&root).unwrap();
        let r = super::super::Registry::new();
        let out = r.call(&mut ws, "memory_map", &json!({}));
        assert!(!out.is_error, "{}", out.text_content());
        let t = out.text_content();
        assert!(t.contains("64K (65536 bytes at $0000):") && t.contains("bank 1 (16384 bytes at $C000):"), "{t}");
        assert!(t.contains("largest functions:"), "{t}");
        let out = r.call(&mut ws, "memory_map", &json!({"move": ["tally"], "to": 4}));
        let t = out.text_content();
        assert!(t.contains("tally (") && t.contains("to bank 4: allowed"), "{t}");
        let out = r.call(&mut ws, "memory_map", &json!({"move": ["mark"], "to": 4, "detail": true}));
        let t = out.text_content();
        assert!(t.contains("mark (") && t.contains("not allowed"), "{t}");
        assert!(t.contains(" code     main  main.c:"), "the regions: {t}");
        assert!(!root.join("build").exists(), "nothing written");
        let _ = std::fs::remove_dir_all(&root);
    }
}
