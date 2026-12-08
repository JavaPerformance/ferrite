' zxc's <attr.bas>: ATTR(row, column), the attribute byte of a character
' cell. Built into zxc (zxbc keeps it in this library); --sinclair has it
' without the include. And, written from zxbc's documentation and its
' observed behaviour (clean room): attraddr(row, column), the cell's
' attribute address, and setattr(row, column, value). As zxbc's, they do
' not check the row and column (row 24 is past the attributes).
#pragma once
#pragma zxc_library = "attr"
#pragma push(case_insensitive)
#pragma case_insensitive = true

' The address of a cell's attribute: 22528 + 32 * row + column.
FUNCTION attraddr(row AS UByte, col AS UByte) AS UInteger
    DIM a AS UInteger = row
    RETURN 22528 + a * 32 + col
END FUNCTION

' Set a cell's attribute (the screen's byte; ATTR_T is not changed).
SUB setattr(row AS UByte, col AS UByte, value AS UByte)
    POKE attraddr(row, col), value
END SUB

#pragma pop(case_insensitive)
