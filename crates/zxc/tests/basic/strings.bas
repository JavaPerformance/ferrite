' Strings: concatenation, slicing, functions, comparison.
DIM a$ = "Hello"
DIM b AS String
b = " World"
DIM c$
c$ = a$ + b
PRINT c$; " "; LEN(c$)
PRINT c$(0 TO 4); "|"; c$(6 TO); "|"; c$(TO 2); "|"; c$(4); "|"; c$(8 TO 100)
PRINT CODE(a$); " "; CODE(""); " "; CHR$(72, 105); " "; STR$(-1234); STR$(65535)
DIM e$
PRINT a$ = "Hello"; a$ < "Help"; a$ > "Hell"; e$ < a$; a$ <> b; a$ = a$; e$ = e$
c$ = ""
FOR i = 1 TO 5
    c$ = c$ + CHR$(48 + i)
NEXT i
PRINT c$
c$ = c$(1 TO 3)
PRINT c$; LEN(c$)
