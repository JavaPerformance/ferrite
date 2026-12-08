' A 16x12 Mandelbrot set in 32-bit fixed point (12 fractional bits), at
' most 12 iterations a point: Long multiply, shifts, add, compare.
' expect: 47281
DIM img(11, 15) AS UByte
DIM px, py, it AS UByte
DIM ci, cr, zr, zi, zr2, zi2 AS Long
DIM sum AS UInteger
POKE 23728, 1
FOR py = 0 TO 11
    ci = -4096 + CAST(Long, py) * 682
    FOR px = 0 TO 15
        cr = -8192 + CAST(Long, px) * 768
        zr = 0
        zi = 0
        it = 0
        DO WHILE it < 12
            zr2 = (zr * zr) SHR 12
            zi2 = (zi * zi) SHR 12
            IF zr2 + zi2 > 16384 THEN EXIT DO
            zi = ((zr * zi) SHR 11) + ci
            zr = zr2 - zi2 + cr
            it = it + 1
        LOOP
        img(py, px) = it
    NEXT px
NEXT py
POKE 23728, 2
sum = 0
FOR py = 0 TO 11
    FOR px = 0 TO 15
        sum = sum * 3 + img(py, px)
    NEXT px
NEXT py
PRINT sum
