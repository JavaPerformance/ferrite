//! zxbc `.dbg` import (clean room, from the format's description): a
//! hand-written file for a program with a SUB, a FUNCTION with an IX
//! frame, parameters (one by reference), globals of each kind, an array,
//! a split statement and call sites; read back through the same queries
//! and expressions the debugger uses.

use zxc_debug::expr::{self, Scope, Syntax};
use zxc_debug::{Addr, FrameReg, Location, Regs, zxbc};

const SRC: &str = "DIM score AS UInteger = 10\nDIM grid(1 TO 3) AS Byte\nFUNCTION twice(x AS Integer, BYREF t AS UByte) AS Integer\n    t = t + 1\n    RETURN x * 2\nEND FUNCTION\nscore = twice(score, grid(2))\nPRINT score\n";

const DBG: &str = r#"{
  "format": "zx-source-debug", "version": 1, "architecture": "z80",
  "binaryLength": 512, "binaryChecksum": 305419896,
  "sourceLevelDebug": {
    "language": "zxbasic",
    "files": [{"index": 0, "filename": "main.bas"}],
    "statements": [
      {"index": 0, "fileIndex": 0, "startLine": 4, "startColumn": 4, "endLine": 4, "endColumn": 13, "startAddress": 32780, "endAddress": 32790, "kind": "normal", "callableIndex": 1, "callTargets": []},
      {"index": 1, "fileIndex": 0, "startLine": 5, "startColumn": 4, "endLine": 5, "endColumn": 16, "startAddress": 32790, "endAddress": 32800, "kind": "normal", "callableIndex": 1, "callTargets": []},
      {"index": 2, "fileIndex": 0, "startLine": 7, "startColumn": 0, "endLine": 7, "endColumn": 30, "startAddress": 32820, "endAddress": 32835, "kind": "normal", "callableIndex": 0, "callTargets": [1]},
      {"index": 3, "fileIndex": 0, "startLine": 8, "startColumn": 0, "endLine": 8, "endColumn": 11, "startAddress": 32835, "endAddress": 32845, "kind": "normal", "callableIndex": 0, "callTargets": []}
    ],
    "callables": [
      {"index": 0, "name": "main", "kind": "entrypoint", "fileIndex": 0, "line": 1, "entryAddress": 32810, "exitAddresses": [32850]},
      {"index": 1, "name": "twice", "kind": "function", "fileIndex": 0, "line": 3, "entryAddress": 32768, "exitAddresses": [32808]}
    ],
    "addressToStatement": [[32780, 0], [32790, 1], [32800, 1], [32820, 2], [32835, 3]],
    "usesBanking": false,
    "partitionedAddressMap": [],
    "extensions": {
      "frames": [
        {"callableIndex": 1, "convention": "frame", "returnSlotOffset": 2, "argBytes": 4, "startAddress": 32768, "bodyStart": 32780, "epilogueStart": 32804, "endAddress": 32810, "returnType": "integer"}
      ],
      "mainBaselineSymbol": "__MAIN__",
      "callSites": [
        {"returnAddress": 32828, "statementIndex": 2, "callerIndex": 0, "calleeIndex": 1, "kind": "function", "order": 0, "moreCallsFollow": false}
      ],
      "variables": [
        {"name": "_score", "displayName": "score", "type": "uinteger", "kind": "global", "location": {"at": "absolute", "address": 36864}, "byRef": false, "scope": "global", "declaredAt": {"fileIndex": 0, "line": 1}},
        {"name": "_grid", "displayName": "grid", "type": "byte", "kind": "global", "location": {"at": "absolute", "address": 36870}, "byRef": false, "array": {"elementType": "byte", "dimensions": [[1, 3]]}, "scope": "global", "declaredAt": {"fileIndex": 0, "line": 2}},
        {"name": "x", "displayName": "x", "type": "integer", "kind": "parameter", "location": {"at": "frame", "ixOffset": 4}, "byRef": false, "scope": {"callableIndex": 1}, "declaredAt": {"fileIndex": 0, "line": 3}},
        {"name": "t", "displayName": "t", "type": "ubyte", "kind": "parameter", "location": {"at": "frame", "ixOffset": 6}, "byRef": true, "scope": {"callableIndex": 1}, "declaredAt": {"fileIndex": 0, "line": 3}},
        {"name": "w", "displayName": "w", "type": "hyperreal", "kind": "local", "location": {"at": "frame", "ixOffset": -2}, "byRef": false, "scope": {"callableIndex": 1}, "declaredAt": {"fileIndex": 0, "line": 4}}
      ]
    }
  }
}"#;

#[test]
fn imports_a_dbg_file() {
    let d = zxbc::import(DBG, &|p| (p == "main.bas").then(|| SRC.as_bytes().to_vec())).unwrap();
    assert_eq!(d.files.len(), 1);
    assert_eq!(d.files[0].hash, zxc_debug::fnv64(SRC.as_bytes()));
    // Lines: 1-based lines, columns 1-based here (0-based in the file).
    assert_eq!(d.breakpoints("main.bas", 4), vec![Addr::flat(32780)]);
    assert_eq!(d.breakpoints("main.bas", 7), vec![Addr::flat(32820)]);
    assert_eq!(d.line_at(Addr::flat(32802)).map(|r| (r.line, r.is_stmt())), Some((5, false)), "the split statement's second range");
    assert_eq!(d.line_at(Addr::flat(32780)).unwrap().col, 5);
    // Functions with frames and parameters (the unknown type is left out,
    // never guessed).
    let f = d.function("twice").unwrap();
    assert_eq!(f.prologue_end, Some(Addr::flat(32780)));
    assert_eq!(f.params.iter().map(|&p| d.variables[p as usize].name.as_str()).collect::<Vec<_>>(), ["x", "t"]);
    assert!(d.variable_at("w", Addr::flat(32785)).is_none());
    assert_eq!(d.function_at(Addr::flat(32790)).unwrap().name, "twice");
    assert_eq!(d.location(d.variable_at("x", Addr::flat(32785)).unwrap(), Addr::flat(32785)), Location::Frame(FrameReg::Ix, 4));
    assert_eq!(d.call_sites[0].callee, "twice");
    assert_eq!(d.call_sites[0].line, 7);

    // Memory: score = 10, grid = {5, -1, 7}; in twice: IX = $F000,
    // x = 10, t -> grid(2), return address $803C at IX + 2.
    let mut mem = vec![0u8; 65536];
    mem[36864] = 10;
    mem[36870..36873].copy_from_slice(&[5, 0xFF, 7]);
    let ix = 0xF000usize;
    mem[ix + 2..ix + 4].copy_from_slice(&32828u16.to_le_bytes());
    mem[ix + 4..ix + 6].copy_from_slice(&10u16.to_le_bytes());
    mem[ix + 6..ix + 8].copy_from_slice(&36871u16.to_le_bytes());
    let peek = |a: u16| mem[a as usize];
    let regs = Regs { pc: 32785, ix: 0xF000, sp: 0xEFF0, ..Default::default() };
    let scope = Scope { regs, mem: &peek, outer: false };
    let ev = |t: &str| expr::evaluate(&d, t, Syntax::Basic, &scope).value;
    assert_eq!(ev("x").as_deref(), Ok("10"));
    // A BYREF parameter reads through its address (BASIC has no pointers).
    assert_eq!(ev("t").as_deref(), Ok("255"));
    assert_eq!(ev("SCORE").as_deref(), Ok("10"));
    assert_eq!(ev("grid(3)").as_deref(), Ok("7"));
    assert_eq!(ev("grid").as_deref(), Ok("[5, -1, 7]"));
    let c = expr::compile(&d, "x * 2 = 20 AND grid(2) < 0", Syntax::Basic, Addr::flat(32785)).unwrap();
    assert!(c.eval(&regs, &peek).unwrap());
    // Unwinding: twice's frame returns into the main program at line 7.
    let st = d.unwind(&regs, &peek);
    assert_eq!(st[0].function.as_deref(), Some("twice"));
    assert_eq!((st[1].function.as_deref(), st[1].pc), (Some("main"), 32828));
    // Not a zx-source-debug file.
    assert!(zxbc::import("{\"format\": \"other\"}", &|_| None).is_err());
}
