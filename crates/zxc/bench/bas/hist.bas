' 16-bit xorshift (7, 9, 8) feeding a histogram of the top four bits:
' shifts, bXOR, array increments.
' expect: 55361
DIM hist(15) AS UInteger
DIM seed AS UInteger = 1
DIM i, sum AS UInteger
POKE 23728, 1
FOR i = 1 TO 3000
    seed = seed bXOR (seed SHL 7)
    seed = seed bXOR (seed SHR 9)
    seed = seed bXOR (seed SHL 8)
    hist(seed SHR 12) = hist(seed SHR 12) + 1
NEXT i
POKE 23728, 2
sum = 0
FOR i = 0 TO 15
    sum = sum + hist(i) * (i + 1)
NEXT i
PRINT sum bXOR seed
