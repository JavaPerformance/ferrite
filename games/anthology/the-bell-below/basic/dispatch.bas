' Both dispatchers take the same tickets in the same order.
FUNCTION bell_dispatch(waiting AS UByte, second AS UByte, occupied AS UByte) AS UByte
    IF occupied <> 0 THEN RETURN 0
    IF waiting = 0 THEN RETURN 0
    IF second <> 0 AND second < waiting THEN RETURN second
    RETURN waiting
END FUNCTION
