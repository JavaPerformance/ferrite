' ASM blocks no statement reaches (after GOTO and END): a routine and a
' table, kept, at labels whose addresses @ gives.
DIM i AS UByte
DIM s AS UInteger
FOR i = 0 TO 4
    s = s + PEEK(@table + i)
NEXT i
PRINT s; " "; USR @twice
GOTO done
twice:
ASM
    ld bc,1234
    ret
END ASM
done:
PRINT PEEK(@table + 2)
END
table:
ASM
    defb 10, 20, 30, 40, 50
END ASM
