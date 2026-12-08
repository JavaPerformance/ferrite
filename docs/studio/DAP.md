# The Debug Adapter: `ferrite --dap` (U7.6)

`ferrite --dap` serves the [Debug Adapter Protocol](https://microsoft.github.io/debug-adapter-protocol/)
on stdin and stdout, so that VS Code, Neovim (nvim-dap), Zed and other
DAP clients can debug a Spectrum program at source level in asm, C and
BASIC. It launches a game project (and builds it, as the studio does),
or a tape or snapshot with its `.fdbg`, on a headless machine.

The debugging is M5's engine, the one behind the studio's Source tab and
the AI's `debug_run`: `zxdb` (breakpoints by `file:line` with conditions
in the source language lowered to the emulator, data breakpoints,
stepping by line, the call stack with arguments, typed variables) over
`zxc-debug`'s line maps, location lists and unwinder (including far
returns of 128K banked code). The adapter is `crates/ferrite/src/dap/`.

* stdout carries the protocol only; logs go to stderr (`RUST_LOG`,
  warnings by default).
* The adapter exits at `disconnect`, and when stdin closes (an editor
  that went away): no process is left behind.
* One adapter debugs one program. There is one thread, `Z80` (id 1).

## Launch options

`launch` arguments (the debugger type is `ferrite`):

| option | default | meaning |
|---|---|---|
| `program` | (required) | A game project folder (or its `ferrite-game.toml`): built, its tapes and `.fdbg` written to `build/` as the studio does. Or a `.tap`, `.tzx`, `.z80`, `.sna` or `.szx` with its `.fdbg` next to it (same name). Relative paths are from `cwd`. |
| `machine` | the project's `model`; for a file the `.fdbg`'s model; else 48k | `48k`, `128k`, `+2`, `+2A`, `+3`, `pentagon` (also `16k`, `tc2048`) |
| `stopOnEntry` | false | Stop at the program's start: the first statement of user code reached from the entry point (an asm program's entry label; C's and BASIC's `main`), reason `entry`. |
| `pacing` | `realtime` | `realtime`: 50 frames a second, as on the machine. `fast`: as fast as the host goes (tests, long loads). |
| `fdbg` | next to the file | The debug info of a tape or snapshot. |
| `sourceRoot` | the project folder; for a `.fdbg` in `build/`, its parent; else the `.fdbg`'s folder | Where the debug info's project-relative paths are. |
| `entry` | the project's entry; a snapshot's PC | For a tape: the address or symbol where the program starts (run to there before anything else). Without it the program runs to its first statement of user code. |
| `noWrite` | false | Build a project without writing `build/`. |
| `noDebug` | false | Run without breakpoints (VS Code's "Run Without Debugging"). |
| `window` | false | Not available yet: the machine always runs headless (the adapter says so in the Debug Console). Open the project in the studio to see it. |
| `cwd` | | The folder relative paths start from. |

Before `configurationDone` the program is built (or read), loaded from
its tape with the ROM traps (as the studio's fast load) and run to its
start; then the adapter sends `initialized`, the client sets its
breakpoints, and `configurationDone` either stops (`stopOnEntry`) or runs.
Breakpoints sent before `launch` are kept and resolved once the program is
built (a `breakpoint` event each).

A project that does not build fails `launch`: every error goes to the
Debug Console as `path:line:column: message` (category `stderr`), and the
response carries the summary.

## Requests

| request | what it does |
|---|---|
| `initialize` | Capabilities (below); `linesStartAt1`/`columnsStartAt1` honoured. |
| `launch` | Above. `attach` is refused (the adapter owns its machine). |
| `setBreakpoints` | By source line in asm, C and BASIC, checked against the line maps: a line without code moves to the next line with code (up to 50 lines on; the response says "line N has no code: moved to line M"), else the breakpoint is unverified with the reason ("no code at main.c:500 or below", "x.c is not part of the program's debug info"). `condition` in the file's language (`p->x > 100`, `lives = 0 AND x > 10`), lowered to the emulator's condition language and tested at full speed; Float and string conditions are tested by the engine (the message says so). |
| `breakpointLocations` | The lines with code in a range. |
| `setFunctionBreakpoints` | A C or BASIC function (stops past its prologue, with the parameters in their homes) or an asm label; `condition` in the source language. |
| `setInstructionBreakpoints` | An address (`instructionReference` + `offset`, or a symbol); `condition` in the emulator's language first (`A == 3 && (HL) > 2`), else the source language at that address. |
| `setExceptionBreakpoints` | Filters `halt` (DI then HALT: the program can never go on) and `reset` (a jump to address 0: a reset or a crash), both on by default. `reset` is armed once the program is at its start (a tape with neither an entry nor debug info never arms it: the ROM's loader may jump to 0 itself). |
| `dataBreakpointInfo`, `setDataBreakpoints` | A variable or any lvalue (`ticks`, `grid[3][4]`, `kit_spr(0).x`, a field opened in Variables): memory watchpoints on its bytes for `write`, `read` or `readWrite`. The stop says `old -> new`. Resolved in the frame the machine is stopped in (a local watches the address it had then). |
| `configurationDone` | Run, or stop at the entry. |
| `continue`, `pause` | Pause stops between frames (`pause` reason). |
| `next`, `stepIn`, `stepOut` | C and BASIC: by source line (over stays in the frame or returns; into goes into calls; out returns to the caller, mid-line). The runtime's and the Kit's code is stepped over. Interrupt routines run through. Asm: by instruction (a line is an instruction there): `next` runs a CALL, RST, DJNZ or block instruction to its end, `stepIn` executes one instruction, `stepOut` returns. `granularity: "instruction"` steps by instruction anywhere. Without debug info, by instruction. |
| `threads` | One: `Z80`. |
| `stackTrace` | The unwinder: through C and BASIC frames, inlined routines (`[inlined]`), and banked calls (frame 0 says `[bank N]` on a 128K when it runs at $C000; a far call's return entry is stepped over to the caller's line). Hand-written asm, which has no unwind table: the return address of a CALL or RST at a source line, found on the stack (inexact). Each frame has its `instructionPointerReference`. |
| `scopes` | Parameters, Locals, Registers, Globals, Kit (the Kit modules' typed state, when the build has any). |
| `variables` | Values as the Source tab shows them; records (`;@ struct`, C structs, BASIC TYPEs), arrays (up to 256 elements a level) and pointers expand; `evaluateName` and `memoryReference` where they are in memory. Registers: A, F (its flags expand: S Z Y H X P/V N C), BC DE HL IX IY SP PC, B C D E H L, the alternate set, I R IM IFF1 IFF2, the T-state in the frame, the frame count, and the paging on 128K machines. |
| `setVariable` | Registers and flags (a number: `42`, `$2A`, `0x2A`, `#2A`, `%101`, `'A'`, or an expression); whole-number variables and fields in memory (`char`, `int`, `UByte`, `UInteger`, pointers, enums...). Float, Fixed, strings and register-held locals are refused with a reason (use `writeMemory`). |
| `evaluate` | In order: `(addr)` with a number, a register pair or a symbol (the byte and word there); an expression in the frame's language (variables, fields, indexes, arithmetic: what the Source tab's watches take); a register; a symbol alone (its address, the byte and word there); the emulator's expressions (`HL + 2`, `peek(SP)`, `wpeek($5C4B)`, symbols replaced by their addresses). `context: "hover"` answers "not available" quietly when nothing fits. Expandable results have a `variablesReference`. |
| `readMemory`, `writeMemory` | The 64K the CPU sees now (the paged bank at $C000); base64; a `memoryReference` is an address (`0x8000`, `$8000`, `32768`) or a symbol; past $FFFF is unreadable. |
| `disassemble` | From a `memoryReference` with `offset`, `instructionOffset` (negative too: Z80 code is decoded back to a start that lands on the reference) and `instructionCount`; each instruction with its bytes, its symbol (a label or function at its address) and its source `location` and `line`. |
| `loadedSources`, `source` | The build's files (the project's and the Kit's); `source` reads a file. |
| `terminate`, `disconnect` | `exited` (code 0) and `terminated`; `disconnect` ends the adapter. |

Capabilities: configurationDone, function, conditional, instruction and
data breakpoints, breakpoint locations, exception filters, hover
evaluation, setVariable, loaded sources, terminate, read/write memory,
disassemble, stepping granularity. Not: hit-count conditions, step back,
restart, goto targets, completions, value formatting.

## Events

| event | when |
|---|---|
| `initialized` | After `launch` (the program built, loaded and at its start). |
| `process` | After `launch`: the program's name. |
| `output` | `console`: what was built, written and loaded, where the program started, notes (a step that fell back to instructions). `stderr`: build errors with their file, line and column, the launch failure. |
| `loadedSource` | Each file of the build, after `launch`. |
| `breakpoint` | A breakpoint set before `launch`, resolved. |
| `stopped` | Reasons `entry`, `breakpoint`, `function breakpoint`, `instruction breakpoint`, `data breakpoint`, `step`, `pause`, and `exception` for DI then HALT ("DI, HALT at $8006 (main.asm:6): the program stopped with interrupts off"; the stack shows the HALT's line) and for a jump to address 0 ("Reset: the program jumped to address 0"). `hitBreakpointIds` and a description with the line. |
| `invalidated` | After `setVariable` and `writeMemory` (variables). |
| `exited`, `terminated` | At `terminate` (or `disconnect` of a running program). |

Not sent: the program's printed text (Spectrum programs print to the
screen through their own routines; catching RST 16 would cover only the
ROM's printing).

## Editors

### VS Code

The `ferrite` debugger type is declared by Ferrite's VS Code extension
(`editors/`, U7.5), which runs `ferrite --dap` (the `ferrite` on `PATH`,
or its setting for the path). `.vscode/launch.json`:

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "ferrite",
      "request": "launch",
      "name": "Ferrite: debug the game",
      "program": "${workspaceFolder}",
      "machine": "48k",
      "stopOnEntry": true
    },
    {
      "type": "ferrite",
      "request": "launch",
      "name": "Ferrite: debug on the 128K",
      "program": "${workspaceFolder}",
      "machine": "128k"
    },
    {
      "type": "ferrite",
      "request": "launch",
      "name": "Ferrite: debug a tape with its .fdbg",
      "program": "${workspaceFolder}/build/mygame.tap",
      "fdbg": "${workspaceFolder}/build/mygame.fdbg"
    }
  ]
}
```

Breakpoints in `.asm`, `.c`, `.h` and `.bas` files need the extension's
`breakpoints` contribution for those languages (VS Code only allows
breakpoints in languages a debugger declares). The Disassembly view,
Memory view (the hex editor on a variable's memory reference), data
breakpoints (Variables: "Break on Value Change") and the exception
filters (Breakpoints view) all work through the requests above.

### Neovim (nvim-dap)

```lua
local dap = require('dap')
dap.adapters.ferrite = {
  type = 'executable',
  command = 'ferrite',          -- or the full path to the binary
  args = { '--dap' },
}
local ferrite = {
  {
    type = 'ferrite',
    request = 'launch',
    name = 'Ferrite: debug the project',
    program = '${workspaceFolder}',
    machine = '48k',
    stopOnEntry = true,
  },
  {
    type = 'ferrite',
    request = 'launch',
    name = 'Ferrite: debug a tape',
    program = function() return vim.fn.input('Tape: ', vim.fn.getcwd() .. '/build/', 'file') end,
  },
}
dap.configurations.c = ferrite
dap.configurations.asm = ferrite
dap.configurations.basic = ferrite   -- the filetype your .bas files get
```

`require('dap.ui.widgets')` scopes, frames and hover, and nvim-dap-ui's
memory and disassembly views use the same requests. nvim-dap sends
`configurationDone` after the breakpoints, so `stopOnEntry` is not needed
to stop at the first breakpoint.

### Zed

Zed's debugger runs adapters that an extension declares. **Ferrite has no
Zed extension yet** (`docs/studio/EDITORS.md` has a sketch; building it
needs crates.io and a WebAssembly target). Once one declares the
`ferrite` adapter with the command `ferrite --dap`, this goes in
`.zed/debug.json` in the project:

```json
[
  {
    "label": "Ferrite: debug the game",
    "adapter": "ferrite",
    "request": "launch",
    "program": "$ZED_WORKTREE_ROOT",
    "machine": "48k",
    "stopOnEntry": true
  }
]
```

(Zed's adapter-extension API and `debug.json` fields were taken from
Zed's documentation and not tried here; the adapter's side is the same
for every client.)

### Any other client

Start `ferrite --dap` with stdin and stdout as pipes; send `initialize`,
`launch` with the options above, wait for `initialized`, set the
breakpoints, send `configurationDone`.

## Limits

* No window: the machine runs headless (the studio shows the game).
* Banked code has flat addresses in the debug info (M8.1, zxc): a
  breakpoint at $C000 or above stops whichever bank is paged in there;
  the stack's `[bank N]` is the bank paged in at frame 0.
* Asm call stacks above the first asm routine are found by a heuristic
  (marked inexact); asm-only builds have no call sites.
* Data breakpoints resolve in frame 0; a local's watches the address it
  had then (M5's rule).
* `setVariable` writes whole numbers only; Float, Fixed and strings go
  through `writeMemory`.
* No step back (the studio's history does it), no hit-count conditions,
  no printed-text output.

## Tests

`crates/ferrite/src/dap/tests.rs` (`cd crates/ferrite && cargo test --bins
dap::`): scripted sessions through the adapter in process, on copies of
the Kit's demos (`games/kit/demo`, `demo-c`, `demo-bas`; C and BASIC
built with the debug profile):

* `c_demo_session`: a breakpoint on `main.c:105` (and one on line 9,
  moved to draw_map's first line; unverified ones past the end and in a
  file not built), the entry stop in `main`, the stack (draw_map <- main,
  move_balls <- main), step into `move_balls`, next to line 54 and the
  local `i` = 0, step out, next over `move_ship(k)`, a register write
  (DE), `readMemory` of `ticks` against its value, the next hit with
  `ticks` + 1, a function breakpoint on `move_ship`, a data breakpoint on
  `ticks` (stops after `ticks++`, line 107), terminate and disconnect;
* `basic_demo_session`: `main.bas:93`, step into the SUB `moveBalls`
  (line 48, two frames), the local `i` = 0, the Kit scope's `kit_spr`
  records expanded and `x` set through `setVariable`, step out, next over
  `moveShip(...)`, a register write (BC), `readMemory` of `@ticks`, the
  next hit;
* `asm_demo_session`: the entry stop at `start:`, `main.asm:142`, step
  into `move_balls` (the caller's frame at line 142), next over `call
  spr_slot`, A = 0 after `ld a,0`, step out, a register write (IY),
  `writeMemory`/`readMemory` and `(addr)`, the next hit with `ticks` + 1,
  an instruction breakpoint on `move_ship`, `disassemble` with a negative
  instruction offset (symbols, source lines), pause, loaded sources;
* `banked_call_frames_on_the_128k`: the C demo on the 128K with
  `move_balls` in bank 3: a breakpoint at $C000 or above, the stack
  `move_balls [bank 3]` <- `main` at the call's line (105), a local, step
  out back to main;
* `exceptions_and_build_errors`: DI then HALT stops with `exception` at
  the HALT's line; a jump to 0 stops with `exception`; a project with an
  assembler error fails `launch` with `main.asm:2:...` in the output;
* `serve_ends_at_disconnect_and_at_eof`: the serve loop over pipes
  answers, returns at `disconnect` with input still following, and at the
  end of the input with a program running.

The binary itself was driven over stdio by a script (initialize, launch
of a Kit demo copy in real time, a breakpoint hit, the stack, continue):
it exits with code 0 at once on `disconnect` with stdin still open, and
when stdin closes; no process is left.
