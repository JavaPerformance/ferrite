; colours.asm: Swarm's colour plan (Ferrite's clash studio, U5.2).
; The game assembles this file and reads these names; the clash
; studio's plan page edits the values in place (other lines are kept).
; Sprites: plan_paint(slot, CP_OWN_x, CP_INK_x, the game's own ink):
; kit_spr_paint with the AND mask CP_OWN_x and the INK CP_INK_x, where
; $FF as an INK keeps the game's own (the divers' hive row colours).
; These are Swarm's own colours, as its main.c chose them.
;@ const CP_HUD_TOP
CP_HUD_TOP       equ 1      ; rows 0 to CP_HUD_TOP-1 are the top HUD (0: none)
;@ const CP_HUD_BOTTOM
CP_HUD_BOTTOM    equ 24     ; rows CP_HUD_BOTTOM to 23 are the bottom HUD (24: none)
;@ const CP_HUD
CP_HUD           equ $07    ; the HUD's attribute: white on black
;@ const CP_FIELD_PAPER
CP_FIELD_PAPER   equ 0      ; the playfield's PAPER (0-7)
;@ const CP_FIELD_INK
CP_FIELD_INK     equ $FF    ; one INK (+64 BRIGHT) for the whole playfield; $FF: the game's own
;@ const CP_INK_KEEPER
CP_INK_KEEPER    equ $47    ; sprite keeper: INK (+64 BRIGHT); $FF: the game's own
;@ const CP_OWN_KEEPER
CP_OWN_KEEPER    equ $F8    ; sprite keeper: $F8 colours its INK, $00 the whole cell, $FF never
;@ const CP_INK_MITE
CP_INK_MITE      equ $FF    ; sprite mite: its hive row's colour
;@ const CP_OWN_MITE
CP_OWN_MITE      equ $F8
;@ const CP_INK_HORNET
CP_INK_HORNET    equ $FF    ; sprite hornet: its hive row's colour
;@ const CP_OWN_HORNET
CP_OWN_HORNET    equ $F8
;@ const CP_INK_WARDEN
CP_INK_WARDEN    equ $42    ; sprite warden: bright red
;@ const CP_OWN_WARDEN
CP_OWN_WARDEN    equ $F8
;@ var cp_locks:u8[] readonly
cp_locks:               ; locked cells: column, row, attribute; $FF ends
        db $FF
