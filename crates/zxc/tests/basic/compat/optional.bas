' Optional parameters.
FUNCTION plus(a AS UByte, b AS UByte = 1) AS UByte
    RETURN a + b
END FUNCTION
PRINT plus(4); " "; plus(4, 3)
