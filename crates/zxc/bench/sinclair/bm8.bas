10 REM BM8: square, LN and SIN of the loop variable, 100 times
20 POKE 23728,1
30 FOR k=1 TO 100
40 LET a=k^2
50 LET b=LN k
60 LET c=SIN k
70 NEXT k
80 POKE 23728,2
90 PRINT a;" ";b;" ";c
