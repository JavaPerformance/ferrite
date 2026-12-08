' sinclair.bas: zxc's own sinclair library, written from zxbc's public
' documentation of its sinclair.bas and its observed behaviour: the
' includes a Sinclair BASIC program wants (attr.bas, point.bas,
' screen.bas, alloc.bas and input.bas with pos.bas and csrlin.bas). It
' changes no option (the array and string bases stay 0; --sinclair sets
' them). As zxbc's does, it gives the program 21 UDGs of its own (168
' bytes, blank at the start): UDG (23675) points at them.
#pragma once
#include once <attr.bas>
#include once <point.bas>
#include once <screen.bas>
#include once <alloc.bas>
#include once <input.bas>

DIM zxcSinclairUdg(0 TO 167) AS UByte
POKE UInteger 23675, @zxcSinclairUdg(0)
