//! New game projects: the manifest, a design document outline and the
//! starting source, either on the Ferrite Game Kit (copied into the
//! project's `kit/` directory) or a small self-contained template.

use std::fmt::Write as _;
use std::path::Path;

/// Files of a new project (project-relative path, contents).
pub struct Template {
    pub files: Vec<(String, Vec<u8>)>,
    /// "kit" or "minimal".
    pub kind: &'static str,
}

/// Project settings from `new_project`.
pub struct NewProject {
    /// Tape program name (up to 10 characters).
    pub name: String,
    pub title: String,
    pub author: String,
    /// "48k" or "128k".
    pub model: String,
    pub year: u32,
}

pub fn manifest(p: &NewProject, source: &str) -> String {
    format!(
        "# Ferrite game manifest (zx-pack). Build with the `build` tool.\n\
         name     = \"{}\"\n\
         title    = \"{}\"\n\
         author   = \"{}\"\n\
         year     = {}\n\
         model    = \"{}\"\n\
         source   = \"{source}\"\n\
         formats  = [\"tap\", \"tzx\"]\n\
         turbo    = \"off\"\n\
         compress = true\n\
         border   = 0\n\
         paper    = 0\n\
         ink      = 7\n\
         entry    = \"start\"\n\
         \n\
         # What the player presses: Ferrite's Controls panel shows this.\n\
         # Keep it up to date when the controls change.\n\
         [controls]\n\
         move     = \"Q up, A down, O left, P right\"\n\
         fire     = \"SPACE\"\n",
        esc(&p.name),
        esc(&p.title),
        esc(&p.author),
        p.year,
        p.model
    )
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn design_doc(p: &NewProject) -> String {
    format!(
        "# {title}: design\n\n\
         Target: ZX Spectrum {model}. Status: concept.\n\n\
         ## Pitch\n\nOne or two sentences: what the player does and why it is fun.\n\n\
         ## Controls\n\nKeys (default Q A O P + SPACE) and joysticks (Kempston, Sinclair).\n\n\
         ## Rules\n\nGoal, scoring, lives, how a level ends, difficulty curve.\n\n\
         ## Screens\n\nTitle, play area (which character rows), HUD, game over.\n\n\
         ## Graphics\n\nSprites (size, frames), tiles, colours per area (attribute clash plan).\n\n\
         ## Sound\n\nBeeper effects / AY music (128K).\n\n\
         ## Technical plan\n\nMemory map, frame budget per frame (50 Hz), what is drawn each frame.\n\n\
         ## Play-test log\n\nWhat was tried, what was seen (screenshots, frame budget), what changed.\n",
        title = p.title,
        model = p.model.to_uppercase()
    )
}

/// The self-contained template: a title, a player moved with Q A O P,
/// frame-synchronised with HALT under the ROM's IM 1 interrupt. It uses
/// no kit, prints with its own routine using the ROM font, and keeps
/// BASIC's IY so the ROM interrupt works.
pub fn minimal_game(p: &NewProject) -> String {
    let title: String = p.title.to_uppercase().chars().filter(|c| c.is_ascii() && !c.is_ascii_control() && *c != '"').take(32).collect();
    let col = (32 - title.len()) / 2;
    let mut s = String::new();
    let _ = write!(
        s,
        r#"; =====================================================================
; {title}
; Ferrite game project (self-contained template: no kit).
; A player character moved with Q A O P, synchronised to the 50 Hz
; interrupt with HALT (the ROM's IM 1 handler stays on; IY is kept).
; =====================================================================

        org $8000

start:
        xor a
        out ($fe),a             ; black border
        call cls
        ld a,$46                ; bright yellow on black
        ld c,0
        call fill_attr_row
        ld b,{col}
        ld c,0
        ld hl,title_text
        call print_at
        ld b,7
        ld c,23
        ld hl,help_text
        call print_at
        call draw_player

main_loop:
        halt                    ; wait for the next frame (50 Hz)
        call read_keys
        ld a,(frames)
        and 3                   ; move every 4th frame
        jr nz,.wait
        ld a,(keys)
        or a
        jr z,.wait
        call erase_player
        call move_player
        call draw_player
.wait:  ld hl,(frames)
        inc hl
        ld (frames),hl
        jr main_loop

; ---------------------------------------------------------------------
; read_keys: keys = bits 0 right (P), 1 left (O), 2 down (A), 3 up (Q).
; ---------------------------------------------------------------------
read_keys:
        ld c,0
        ld a,$df                ; row P O I U Y
        in a,($fe)
        rra
        jr c,.no_p
        set 0,c
.no_p:  rra
        jr c,.no_o
        set 1,c
.no_o:  ld a,$fd                ; row A S D F G
        in a,($fe)
        rra
        jr c,.no_a
        set 2,c
.no_a:  ld a,$fb                ; row Q W E R T
        in a,($fe)
        rra
        jr c,.no_q
        set 3,c
.no_q:  ld a,c
        ld (keys),a
        ret

; move_player: apply keys to px (0-31), py (2-22).
move_player:
        ld a,(keys)
        ld b,a
        ld hl,px
        bit 0,b
        jr z,.left
        ld a,(hl)
        cp 31
        jr nc,.left
        inc (hl)
.left:  bit 1,b
        jr z,.down
        ld a,(hl)
        or a
        jr z,.down
        dec (hl)
.down:  ld hl,py
        bit 2,b
        jr z,.up
        ld a,(hl)
        cp 22
        jr nc,.up
        inc (hl)
.up:    bit 3,b
        ret z
        ld a,(hl)
        cp 3
        ret c
        dec (hl)
        ret

; draw_player / erase_player: the 8x8 graphic at cell (px, py).
draw_player:
        call player_cell
        ld de,player_gfx
        ld b,8
.line:  ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .line
        ld a,$45                ; bright cyan on black
        jr player_attr

erase_player:
        call player_cell
        ld b,8
        xor a
.line:  ld (hl),a
        inc h
        djnz .line
        ld a,$07                ; white on black
player_attr:
        push af
        ld a,(px)
        ld b,a
        ld a,(py)
        ld c,a
        call cell_attr
        pop af
        ld (hl),a
        ret

player_cell:
        ld a,(px)
        ld b,a
        ld a,(py)
        ld c,a
        jp cell_addr

; ---------------------------------------------------------------------
; Screen helpers. B = column (0-31), C = row (0-23).
; ---------------------------------------------------------------------
; cell_addr: HL = screen address of the cell's top pixel line. Clobbers A.
cell_addr:
        ld a,c
        and $18
        or $40
        ld h,a
        ld a,c
        and 7
        rrca
        rrca
        rrca
        or b
        ld l,a
        ret

; cell_attr: HL = attribute address of the cell. Clobbers A.
cell_attr:
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        or $58
        ld h,a
        ld a,l
        and $e0
        or b
        ld l,a
        ret

; fill_attr_row: attribute A for all 32 cells of row C.
fill_attr_row:
        push af
        ld b,0
        call cell_attr
        pop af
        ld b,32
.fill:  ld (hl),a
        inc hl
        djnz .fill
        ret

; print_at: print the 0-terminated text at HL from cell (B, C) with the
; ROM font (characters 32-127).
print_at:
.next:  ld a,(hl)
        or a
        ret z
        inc hl
        push hl
        push bc
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,$3c00             ; ROM font: character c at $3C00 + 8*c
        add hl,de
        ex de,hl
        call cell_addr
        ld b,8
.line:  ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .line
        pop bc
        pop hl
        inc b
        jr .next

; cls: clear the bitmap, attributes white on black.
cls:
        ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),$07
        ldir
        ret

; ---------------------------------------------------------------------
; Data
; ---------------------------------------------------------------------
title_text:
        db "{title}",0
help_text:
        db "Q A O P TO MOVE",0

player_gfx:
        db 00111100b
        db 01111110b
        db 11011011b
        db 11111111b
        db 10111101b
        db 11000011b
        db 01111110b
        db 00111100b

px:     db 15
py:     db 12
keys:   db 0
frames: dw 0

        end start
"#
    );
    s
}

/// The minimal template's files.
pub fn minimal(p: &NewProject) -> Template {
    Template {
        kind: "minimal",
        files: vec![
            ("ferrite-game.toml".into(), manifest(p, "game.asm").into_bytes()),
            ("game.asm".into(), minimal_game(p).into_bytes()),
            ("DESIGN.md".into(), design_doc(p).into_bytes()),
        ],
    }
}

/// The kit template: the kit's sources copied into `kit/`, plus a game
/// that includes them. `None` when the kit directory has no sources.
fn kit_sources(kit_dir: &Path) -> Option<(Vec<(String, Vec<u8>)>, Vec<String>)> {
    let mut files = Vec::new();
    let mut names = Vec::new();
    let rd = std::fs::read_dir(kit_dir).ok()?;
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "asm") && path.is_file() {
            let name = path.file_name()?.to_string_lossy().into_owned();
            files.push((format!("kit/{name}"), std::fs::read(&path).ok()?));
            names.push(name);
        }
    }
    for doc in ["README.md", "KIT.md"] {
        if let Ok(d) = std::fs::read(kit_dir.join(doc)) {
            files.push((format!("kit/{doc}"), d));
        }
    }
    // Unit tests of the kit's routines (run_tests).
    if let Ok(d) = std::fs::read(kit_dir.join("tests/kit.toml")) {
        files.push(("tests/kit.toml".into(), d));
    }
    names.sort();
    if !names.iter().any(|n| n == "core.asm") {
        return None;
    }
    Some((files, names))
}

pub fn kit(p: &NewProject, kit_dir: &Path) -> Option<Template> {
    let (mut files, names) = kit_sources(kit_dir)?;
    let game = kit_game(p, &names);
    files.push(("ferrite-game.toml".into(), manifest(p, "game.asm").into_bytes()));
    files.push(("game.asm".into(), game.into_bytes()));
    files.push(("gfx/font.asm".into(), kit_font_asm().into_bytes()));
    files.push(("DESIGN.md".into(), design_doc(p).into_bytes()));
    Some(Template { kind: "kit", files })
}

/// Use the Studio's editable ship game and asset generator for compiled Kit
/// projects. The standalone BASIC starter is the Studio's plain BASIC game.
pub fn compiled(p: &NewProject, basic: bool, kit: Option<&Path>) -> Result<Template, String> {
    use ferrite_games::template_assets::Assets;
    let source = if basic { "main.bas" } else { "main.c" };
    let mut files = Vec::new();
    let (manifest_text, code) = if let Some(dir) = kit {
        files = kit_sources(dir).ok_or("Game Kit sources unavailable")?.0;
        // Generic Kit unit tests expect the assembly demo's link layout.
        files.retain(|(path, _)| path.starts_with("kit/"));
        macro_rules! empty {
            ($path:literal) => {
                include_str!(concat!("../../ferrite/templates/empty/", $path))
            };
        }
        let (manifest, code, data, mirror) = if basic {
            (
                empty!("basic/ferrite-game.toml"),
                empty!("basic/main.bas"),
                empty!("basic/data.asm"),
                empty!("basic/mirror.asm"),
            )
        } else {
            (empty!("c/ferrite-game.toml"), empty!("c/main.c"), empty!("c/data.asm"), empty!("c/mirror.asm"))
        };
        let art = empty!("common/gfx/sprites.art").as_bytes();
        files.push(("gfx/sprites.art".into(), art.to_vec()));
        files.push(("data.asm".into(), data.as_bytes().to_vec()));
        files.push(("mirror.asm".into(), mirror.as_bytes().to_vec()));
        let meta = toml::from_str::<toml::Table>(empty!("template.toml")).map_err(|e| e.to_string())?;
        files.extend(
            Assets::parse(meta.get("assets"))?.generate(&|path| (path == "gfx/sprites.art").then(|| art.to_vec()))?,
        );
        (manifest, code)
    } else if basic {
        (
            include_str!("../../ferrite/templates/basic/basic/ferrite-game.toml"),
            include_str!("../../ferrite/templates/basic/basic/main.bas"),
        )
    } else {
        ("source = \"main.c\"\nformats = [\"tap\", \"tzx\"]\n", include_str!("minimal.c"))
    };
    // Keep the template's comments and hexadecimal addresses readable. The
    // Ferrite manifest reader accepts one assignment per line.
    let mut settings = format!(
        "name = \"{}\"\ntitle = \"{}\"\nauthor = \"{}\"\nyear = {}\nmodel = \"{}\"\n",
        esc(&p.name),
        esc(&p.title),
        esc(&p.author),
        p.year,
        p.model
    );
    let mut section = false;
    for line in manifest_text.lines() {
        section |= line.trim_start().starts_with('[');
        if !section
            && line
                .split_once('=')
                .is_some_and(|(k, _)| matches!(k.trim(), "name" | "title" | "author" | "year" | "model"))
        {
            continue;
        }
        writeln!(settings, "{line}").unwrap();
    }
    let controls = if kit.is_some() { "O/P left/right, Q/A up/down, Space for sound" } else { "O/P left/right" };
    writeln!(settings, "\n[controls]\nmove = \"{controls}\"").unwrap();
    files.push(("ferrite-game.toml".into(), settings.into_bytes()));
    files.push((source.into(), code.as_bytes().to_vec()));
    files.push(("DESIGN.md".into(), design_doc(p).into_bytes()));
    Ok(Template { files, kind: if kit.is_some() { "kit" } else { "minimal" } })
}

/// The ROM font as kit glyph planes: line n of glyph g at
/// GLYPHS + n*256 + g (codes 32-127; the rest zero, for tiles 128-255).
pub fn kit_font_asm() -> String {
    let font = crate::ocr::rom_font();
    let mut s = String::from(
        "; The ROM font as Ferrite Game Kit glyph planes (generated by new_project):\n\
         ; line n of glyph g is the byte at GLYPHS + n*256 + g. Codes 32-127 are\n\
         ; the font; 128-255 are free for the game's tiles (make_graphics with\n\
         ; kind=\"kit_glyphs\" writes tiles in this layout).\n",
    );
    for line in 0..8 {
        let _ = writeln!(s, "; plane {line}");
        let mut plane = [0u8; 256];
        for code in 32..128usize {
            plane[code] = font[(code - 32) * 8 + line];
        }
        for chunk in plane.chunks(16) {
            let v: Vec<String> = chunk.iter().map(|b| format!("${b:02X}")).collect();
            let _ = writeln!(s, "        db {}", v.join(","));
        }
    }
    s
}

/// A starting game on the kit. Uses only the kit's documented core
/// routines (kit_init, frame_sync, cls, print_str, input_init/read_input)
/// so that it keeps working while the kit grows; new_project checks that
/// it assembles and falls back to the minimal template if not.
pub fn kit_game(p: &NewProject, kit_files: &[String]) -> String {
    let title: String = p.title.to_uppercase().chars().filter(|c| c.is_ascii() && !c.is_ascii_control() && *c != '"').take(32).collect();
    let col = (32 - title.len()) / 2;
    // The modules this game uses; the others are listed, commented out,
    // for when the game needs them (their headers name the EQUs they need).
    const USED: [&str; 4] = ["core.asm", "screen.asm", "input.asm", "util.asm"];
    let mut includes = String::new();
    for f in USED.iter().filter(|f| kit_files.iter().any(|k| k == *f)) {
        includes += &format!("        include \"kit/{f}\"\n");
    }
    for f in kit_files.iter().filter(|f| !USED.contains(&f.as_str())) {
        includes += &format!(";       include \"kit/{f}\"     ; see its header first\n");
    }
    format!(
        r#"; =====================================================================
; {title}
; Ferrite game project on the Ferrite Game Kit (sources in kit/; read
; their headers for the routines and the memory model).
; =====================================================================

; ---- memory map (see kit/core.asm) ------------------------------------
KIT_VARS    equ $5B00           ; 256 bytes of kit variables
SPR_TAB     equ $5C00           ; sprite slots (16 bytes each)
SPR_SLOTS   equ 8
TILEMAP     equ $6000           ; 768: glyph per cell
ATTRBG      equ $6300           ; 768: background attributes
BGQ         equ $6600           ; 512: change queues
MIRROR_BUF  equ $6800           ; 1 KB buffer for kit_mirror
IM2_PAGE    equ $BE             ; IM2 table $BE00-$BF00
STACK_TOP   equ $BE00
MIRROR_START equ $DB00
GLYPHS      equ $F800           ; 2 KB glyph planes (font + tiles)
VARS        equ $5D00           ; the game's own variables
px          equ VARS            ; player column
py          equ VARS+1          ; player row

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init
        call input_init
        ld a,$07                ; white on black
        call cls
        ld hl,title
        ld b,{col}
        ld c,0
        ld e,$46                ; bright yellow
        call print_str
        ld hl,help
        ld b,7
        ld c,23
        ld e,$07
        call print_str
        ld a,15
        ld (px),a
        ld a,12
        ld (py),a
        call draw_player

main:   call frame_sync         ; 50 Hz
        call read_input         ; in_now / in_new: IN_RIGHT, IN_LEFT...
        ld hl,(frames)
        ld a,l
        and 3                   ; move every 4th frame
        jr nz,main
        ld a,(in_now)
        and IN_RIGHT|IN_LEFT|IN_DOWN|IN_UP
        jr z,main
        call erase_player
        call move_player
        call draw_player
        jr main

move_player:
        ld a,(in_now)
        ld d,a
        ld hl,px
        bit 0,d                 ; IN_RIGHT
        jr z,.l
        ld a,(hl)
        cp 31
        jr nc,.l
        inc (hl)
.l:     bit 1,d                 ; IN_LEFT
        jr z,.d
        ld a,(hl)
        or a
        jr z,.d
        dec (hl)
.d:     ld hl,py
        bit 2,d                 ; IN_DOWN
        jr z,.u
        ld a,(hl)
        cp 22
        jr nc,.u
        inc (hl)
.u:     bit 3,d                 ; IN_UP
        ret z
        ld a,(hl)
        cp 3
        ret c
        dec (hl)
        ret

draw_player:
        ld a,'@'
        ld e,$45                ; bright cyan
        jr player_glyph
erase_player:
        ld a,' '
        ld e,$07
player_glyph:
        push af
        ld a,(px)
        ld b,a
        ld a,(py)
        ld c,a
        pop af
        jp print_glyph

title:  db "{title}",0
help:   db "Q A O P TO MOVE",0

{includes}code_end:
        assert code_end <= STACK_TOP-256

        org GLYPHS
        include "gfx/font.asm"

        end start
"#
    )
}
