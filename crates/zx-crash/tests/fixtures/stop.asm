; A program that stops itself after two seconds: DI, then HALT.
        org $8000
start:
        ei
        ld b,100
wait:
        halt
        djnz wait
        di
        halt
        end start
