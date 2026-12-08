; Vector's build settings (ferrite_games::vector::SHADOW, which must
; match): SHADOW (draw into a 4 KB buffer, copy it to the screen) for
; any Spectrum. ferrite_games::vector::project_with replaces this file
; for other builds, e.g. the 128K's CLEAR (W3_ERASE 0, double buffered).
W3_ERASE    equ 3
RATE        equ 4               ; frames per update: 12.5 fps
NSHIPS      equ 2               ; ships flying (1-3)
RATES       equ 1               ; per-object update rates (K2.5) on
EXTRAS      equ 0               ; no mothership or planet
