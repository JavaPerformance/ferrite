' INKEY with no key pressed, IN and OUT.
DIM k$ = INKEY$
PRINT LEN(k$); "["; k$; "]"
PRINT IN(65278) bOR 224
OUT 254, 3
