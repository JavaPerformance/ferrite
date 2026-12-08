#pragma array_base = 1
#pragma string_base = 1
DIM a(3) AS UByte => {7, 8, 9}
DIM s$ = "abcdef"
PRINT a(1); a(3); " "; s$(1 TO 3); " "; s$(2)
