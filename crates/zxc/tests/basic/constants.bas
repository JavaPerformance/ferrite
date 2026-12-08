' Constant folding (exact, then converted).
CONST W = 32
CONST H = W / 2
CONST NAME$ = "Ferrite"
DIM a AS UInteger = W * 24
DIM b AS UByte = H
PRINT W; " "; H; " "; a; " "; b; " "; NAME$
PRINT 7 / 2; " "; -7 MOD 3; " "; 2 ^ 10; " "; 5 AND 3; " "; 0 OR 9
PRINT $FF; " "; 0xFF; " "; 0FFh; " "; %1010; " "; 1010b
