' zxc: DRAW dx, dy, angle - an arc from COORDS to COORDS + (dx, dy),
' turning left by angle radians (right if negative) - as short lines on
' the Kit's pixels, keeping the statement's colours. (--sinclair draws
' arcs with the ROM's own routine.) Linked when a program draws one.
' The sines are zxc's own (Fixed, a polynomial): the ROM's calculator
' would cost more than the drawing.

DECLARE SUB zxcArcLine(dx AS Integer, dy AS Integer) CONTRACT "__zxc_gdraw(BC=dx:i16, DE=dy:i16) clobbers AF BC DE HL"

' sin x for a Fixed angle (radians), to about 1/10000.
FUNCTION zxcSin(x AS Fixed) AS Fixed
    DIM pi AS Fixed = 3.14159265
    DIM twopi AS Fixed = 6.28318531
    DIM halfpi AS Fixed = 1.57079633
    DIM k7 AS Fixed = -0.000198413
    DIM k5 AS Fixed = 0.00833333
    DIM k3 AS Fixed = -0.16666667
    DIM one AS Fixed = 1
    DIM z AS Fixed
    DIM p AS Fixed
    WHILE x > pi
        x = x - twopi
    WEND
    WHILE x < -pi
        x = x + twopi
    WEND
    IF x > halfpi THEN x = pi - x
    IF x < -halfpi THEN x = -pi - x
    z = x * x
    p = k7 * z
    p = (p + k5) * z
    p = (p + k3) * z
    RETURN (p + one) * x
END FUNCTION

SUB zxcArc(dx AS Float, dy AS Float, a AS Float)
    DIM n AS UInteger
    DIM i AS UInteger
    DIM t AS Float
    DIM fa AS Fixed
    DIM fdx AS Fixed
    DIM fdy AS Fixed
    DIM h AS Fixed
    DIM q AS Fixed
    DIM k AS Fixed
    DIM st AS Fixed
    DIM ct AS Fixed
    DIM c AS Fixed
    DIM s AS Fixed
    DIM vx AS Fixed
    DIM vy AS Fixed
    DIM w AS Fixed
    DIM x AS Fixed
    DIM y AS Fixed
    DIM f AS Fixed
    DIM halfpi AS Fixed = 1.57079633
    DIM half AS Fixed = 0.5
    DIM tiny AS Fixed = 0.001
    DIM ix AS Integer
    DIM iy AS Integer
    DIM jx AS Integer
    DIM jy AS Integer
    DIM ex AS Integer
    DIM ey AS Integer
    DIM lx AS Integer
    DIM ly AS Integer
    ' All in Fixed (16.16) but the line count: the ROM's calculator
    ' would cost more than the drawing.
    t = a
    IF t > 30000 THEN t = 30000
    IF t < -30000 THEN t = -30000
    fa = t
    fdx = dx
    fdy = dy
    ex = fdx + half
    ey = fdy + half
    h = ABS(fa)
    f = h * half
    q = zxcSin(f)
    IF q < tiny OR (ex = 0 AND ey = 0) THEN
        zxcArcLine(ex, ey)
        RETURN
    END IF
    ' About one line per 3 pixels of arc (arc = chord * h / 2 / q; the
    ' chord within 12% as the larger distance plus half the smaller).
    lx = ABS(ex)
    ly = ABS(ey)
    IF lx < ly THEN
        i = lx
        lx = ly
        ly = i
    END IF
    t = h
    t = t * (lx + ly / 2) / (6 * q)
    n = 4
    IF t > 4 THEN n = INT(t)
    IF n > 252 THEN n = 252
    ' The first line: the chord turned back by (a - a / n) / 2, scaled to
    ' a line's length; each next one turned by a / n.
    ' (Two divisions: a Fixed division costs about ten multiplications.)
    w = fa / n
    f = ABS(w) * half
    k = zxcSin(f)
    k = k / q
    f = (w - fa) * half
    st = zxcSin(f)
    f = f + halfpi
    ct = zxcSin(f)
    vx = k * (fdx * ct - fdy * st)
    vy = k * (fdx * st + fdy * ct)
    f = w
    s = zxcSin(f)
    f = f + halfpi
    c = zxcSin(f)
    FOR i = 2 TO n
        x = x + vx
        y = y + vy
        ' Nearest pixel (an Integer takes the floor).
        jx = x + half
        jy = y + half
        zxcArcLine(jx - ix, jy - iy)
        ix = jx
        iy = jy
        w = vx * c - vy * s
        vy = vx * s + vy * c
        vx = w
    NEXT i
    zxcArcLine(ex - ix, ey - iy)
END SUB
