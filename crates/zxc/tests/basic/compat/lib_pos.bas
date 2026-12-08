' Library includes: pos.bas and csrlin.bas (the print position; after a
' newline or a full line zxbc stays at column 32 of that line).
#include <pos.bas>
#include <csrlin.bas>
DIM a, b, c, d, e, f AS UByte
DIM r(9) AS UByte
CLS
a = pos()
b = csrlin()
PRINT AT 5, 7; "x";
c = pos()
d = csrlin()
PRINT
e = pos()
f = csrlin()
PRINT AT 7, 5; "0123456789012345678901234567";
r(0) = pos(): r(1) = csrlin()
PRINT AT 10, 20; "abc", "d";
r(2) = pos(): r(3) = csrlin()
PRINT AT 12, 3; TAB 9;
r(4) = pos(): r(5) = csrlin()
PRINT AT 13, 31; "z";
r(6) = pos(): r(7) = csrlin()
PRINT "q";
r(8) = pos(): r(9) = csrlin()
PRINT AT 15, 0; a; " "; b; " "; c; " "; d; " "; e; " "; f
PRINT r(0); " "; r(1); " "; r(2); " "; r(3); " "; r(4)
PRINT r(5); " "; r(6); " "; r(7); " "; r(8); " "; r(9)
