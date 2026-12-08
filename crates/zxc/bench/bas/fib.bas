' Recursion: fib(16) and Ackermann(2, 4) as recursive FUNCTIONs (stack
' frames, calls).
' expect: 998
DIM r AS UInteger

FUNCTION fib(ByVal n AS UInteger) AS UInteger
    IF n < 2 THEN RETURN n
    RETURN fib(n - 1) + fib(n - 2)
END FUNCTION

FUNCTION ack(ByVal m AS UInteger, ByVal n AS UInteger) AS UInteger
    IF m = 0 THEN RETURN n + 1
    IF n = 0 THEN RETURN ack(m - 1, 1)
    RETURN ack(m - 1, ack(m, n - 1))
END FUNCTION

POKE 23728, 1
r = fib(16) + ack(2, 4)
POKE 23728, 2
PRINT r
