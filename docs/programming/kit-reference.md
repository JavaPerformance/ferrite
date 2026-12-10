# Ferrite Game Kit reference

Use the name table to move between C, BASIC and assembly. The following sections cover module selection, register contracts, the frame lifecycle, sprite storage and input. For an individual assembly label, use the register directory in the Game Kit PDF or the register reference in the offline HTML guide.

## Which name should I call?

The Kit is Z80 assembly with machine-readable calling contracts. In a C or BASIC project, build the manifest and open `build/include/kit.h` or `kit.bas`. Those declarations describe the routines, variables, structures and constants available with **your** module selection. `asm.h` and `asm.bas` describe project assembly with its own annotated exports. `build/kit-steps.asm` gives the exact order of calls in the generated setup and frame routines.

| Task | C or BASIC spelling | Assembly spelling |
| --- | --- | --- |
| Wait for the next video frame | `kit_frame_sync` | `frame_sync` |
| Set up a classic sprite slot | `kit_spr_set` | `spr_set` |
| Set the restored colour of a background cell | `kit_bg_set_attr` | `bg_set_attr` |
| Read held controls | `kit_read_input` | `read_input` |
| Request a sound effect | `kit_sfx_play` | `sfx_play` |
| Start the selected modules together | `kit_setup` | `kit_setup` in a build with generated steps |

Find an assembly entry in the offline **Game Kit register reference** by its unprefixed name. There are exceptions to the prefix rule such as `kit_init`. The generated declarations settle the spelling. Search `KIT_IN_FIRE` for a constant and `kit_in_new` for the live variable used with it. A bare assembly project which includes its modules directly supplies its own startup and sequencing.

## Configure a compiled project

```toml
[compile]
opt = "speed"

[kit]
path = ".."
modules = ["core", "screen", "bg", "sprites", "input", "sound", "util"]
glyphs = 0xF800
```

This is the configuration for the harbour walkthrough copied inside the Kit folder. `path` is relative to the manifest. Module dependencies are included by the builder. Omitting the module list selects all available modules, which can make a substantial difference to RAM. Numeric keys such as `glyphs` configure named Kit facilities. The chosen address must agree with the location at which the game installs the glyph data.

At build time the Kit places reserved blocks, generates the binding files, and assembles the program and its chosen assets. The layout report identifies addresses and sizes. Some blocks need page alignment. Low contended RAM, fast RAM, the stack and a banked mirror have different uses. An increase in sprite slots can change the address of another reserve. Use the generated declaration or constant when referring to a table.

## Read a routine contract

```asm
;@ spr_set(A=slot:u8, B=x:u8, C=y:u8, HL=frame:ptr, D=and_mask:u8, E=or_mask:u8) -> IX=slot_ptr:ptr<sprite>
```

The left side names six inputs. A, B, C, D and E carry byte values. HL carries a 16-bit address. On return IX points at the sprite record. The C binding returns a `kit_sprite *`. If assembly needs a register across the call, look up **clobbers** and save any register the routine may change. A flag result such as `NZ=hit:bool` means that a nonzero condition is available directly after the call. Act on it before executing an instruction that changes the flags.

**Requires** records preconditions such as enabled interrupts or a nonzero length. **Stack** is the routine's documented stack requirement in bytes. Allow room for the surrounding call chain and interrupts too. **Cost** is measured in Z80 T-states. A range or a per-byte term means the cost depends on the data or path taken. Use actual frame measurements where contention, interrupts or input vary.

The first result is generally the function result in the generated language binding. Additional outputs appear as pointer parameters in C or reference arguments in BASIC. The binding marks outputs which may be omitted. For example, the demo calls `kit_rand()` to get a random byte without capturing the extra seed result. A declaration for a hand-written assembly routine that omits its register requirements can compile and still pass the wrong data.

## Frame and display lifecycle

| Call or value | When and why to use it |
| --- | --- |
| `kit_setup()` | Once at entry in the generated Kit startup environment. Initializes the selected services. The low-level `kit_init` contract requires interrupts off and a valid stack. |
| `kit_bg_draw_rows(first, count)` | Draw the initial map or a block of whole rows from the persistent tables. Full-screen redraws are costly during play. |
| `kit_start()` | After the first complete scene. The classic demo copies the screen and enables double buffering where supported. |
| `kit_frame_begin()` | Once per iteration in the classic loop. Synchronizes, flips or selects the drawing screen, applies pending background cells and draws sprites for that state. |
| `kit_frame_end()` | Completes the draw and, when input is present, supplies the held-control mask. Update the game state for the following pass. |
| `kit_frames`, `kit_overruns`, `kit_machine` | Count video interrupts, observe late waits and identify the Kit's 48K or 128K path. Read differences across a fixed workload. |
| `fr_update`, `fr_tasks`, `fr_task_add` | Use the optional frame and scheduler modules for elapsed-tick updates and callbacks with a period and phase. Choose this ownership of timing deliberately when adapting the classic loop. |

On the 128K, CPU bank selection and the ULA's displayed screen are separate settings. The draw phase can map bank 7 at `0xC000`. Code, stack, sprite frames and glyphs that the renderer needs must remain reachable. In the demo, `mirror.asm` puts the graphics at `MIRROR_START` and the glyphs at `GLYPHS`. On a 48K there is one physical screen. Workload, draw order and the beam position affect what is visible.

## Tiles, sprites and ownership

The standard display has 32 × 24 character cells and 256 × 192 pixels. `kit_bg_map[row][col]` holds a glyph number in C. `kit_bg_attr[row][col]` holds that cell's background colour. BASIC uses parentheses for the same array coordinates. Initial scene construction can fill both tables before drawing. During play call `kit_bg_set_glyph(glyph,col,row)` or `kit_bg_set_attr(colour,col,row)` to queue a change. Note the array's **row, column** order and the setter's **value, column, row** order.

A classic sprite is 16 × 16 pixels. Its frame starts with eight 16-bit pointers indexed by `x & 7`. A full pre-shifted variant has sixteen scan lines with three mask/data pairs per line. Each destination byte becomes `(background & mask) | data`. A transparent bit needs a one in the mask and a zero in the data. Eight distinct variants cost 8 × 16 × 6 + 16 = **784 bytes** before sharing. Four distinct variants with pairs of equal pointers use **400 bytes** and position the image in two-pixel steps.

`kit_spr_set(slot,x,y,frame,and_mask,or_mask)` makes the slot visible and returns its record. Keep a classic sprite within x = 0…239 and y = 0…176. The routine assumes the caller has kept it on screen. `kit_spr_hide(slot)` hides it. Move a visible slot by changing `x` and `y`. Use `kit_spr_paint` for a change of colour so the engine knows to repaint. The engine uses flag bits and private per-screen draw history in the record. Overwriting the whole record to make a visible sprite disappear can leave its old picture behind.

The colour operation is separate from the pixel operation. With `KIT_SPR_OWN_INK` as the attribute AND mask, the background keeps its paper while the sprite can supply ink in the OR mask. A full mask of 255 and an OR mask of zero take all colours from the cell. Test at a boundary between two different pieces of scenery. Each 8 × 8 cell still has one ink and one paper for all its pixels.

## Input, sound and game state

`KIT_IN_RIGHT`, `KIT_IN_LEFT`, `KIT_IN_DOWN`, `KIT_IN_UP` and `KIT_IN_FIRE` are independent bits. The classic input module brings keyboard or supported joystick controls into one layout. Use the held mask for continuous steering. Use `kit_in_new` for the transition into Fire. Read input once per logical sample. An extra poll can consume the edge you intended the game logic to see.

A classic `kit_sfx_step` has four bytes for duration in frames, period, signed sweep and flags. A zero duration ends the sequence. The sound module retains a pointer while it plays, so place effects in long-lived storage. Priority 1 can start an effect unless one with higher priority is playing. AY tone, noise and envelope on a 128K and the stock 48K beeper have different capabilities. Audition both machines if both appear on your release.

Keep game rules separate from visible slots when you need more objects than sprites. A room may contain twenty crates while only a few move this frame. The actor and collision modules provide pools and spatial tests. A game can also keep its own object list and update visible slots from it. Pick a single owner for each object's position so collision and drawing use the same state.

## Select modules by the job

| What you are building | Modules to inspect first |
| --- | --- |
| A fixed-screen arcade game | `core`, `screen`, `bg`, `sprites`, `input`, `sound`, `util`. Start with the classic demo. |
| More objects, clipping and collisions | `sprite_frames`, `actor`, `collide`. The frame module includes `sprites` automatically. Its frame header carries the size, hotspot and hitbox. Swarm shows how to use it. |
| A map, platformer or scroller | `map`, `plat`, `bankres`, `scroll`, `stamp`, `camera`, `script`. The camera transforms world positions into visible coordinates. |
| Titles, menus, scores and saving | `scene`, `front`, `ui`, `hiscore`, `replay`, `save`, `input2`. Establish when play pauses and which code advances the frame. |
| A vector, flight, isometric or driving view | `maths`, `pixel`, `wire`, `vecpic`, `iso`, `solid`, `cells`, `flight`, `world`, `panel`, `road`, `scale`. Each renderer has a specific data format and initialization order. |
| Hardware-specific work | `bank`, `guard`, `multi`, `mouse`, `ulaplus`, `ay48`, `beep2`, `b2slice`, `drums`, `tsound`. Confirm the machine model and peripheral before relying on them. |
| Frame scheduling | `frame`, `sched`. Use the elapsed result in movement when an update can span more than one interrupt. |

## Project assets and diagnosis

A project label connects an editable asset to a symbol after conversion. `.pt3` embeds a tune. A registered `.scr` embeds a standard 6912-byte picture. A `.bin` contributes its bytes directly. A graphics document can export multiple labels and frames. Inspect `build/assets/` and `build/include/assets.h` or `assets.bas` to see exactly what will be linked. If you already include a raw binary yourself, remove that duplicate inclusion when registering it. The tape loading-screen option is separate from an asset your game uses at runtime.

| Symptom | Inspect first |
| --- | --- |
| Unknown Kit routine or constant | Active project, selected modules and the generated header. Check for the correct language prefix. |
| A sprite leaves a coloured square | The background attribute table, ownership masks and whether the slot was hidden through the renderer. |
| A tile reverts every other frame on a 128K | A direct write reached only one screen. Queue the change through the background module. |
| Correct picture on a 48K, corruption during a 128K draw | Visibility of code and frame data while bank 7 is paged. Check mirror placement against the memory map. |
| Stack or map collisions after adding a feature | Reserve and stack sizes, selected modules, heap size, asset bytes and the build's layout report. |
| Fast on average, with occasional split sprites | Replay the busiest input sequence and examine beam timing and overruns separately. Record the model and workload with the result. |

In the offline Programmer's Guide and the printable Kit book, follow the register appendix to the module you chose. Use its routine name to locate the corresponding assembly header in `games/kit`. The header and the generated declaration together tell you how to call the routine on this build and what the routine expects the machine to be doing when it runs.
