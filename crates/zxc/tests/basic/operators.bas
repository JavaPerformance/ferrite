' Arithmetic, comparison, logic and bit operators on typed values.
DIM x AS Integer = 1234
DIM y AS Integer = -56
DIM u AS UByte = 200
DIM v AS UByte = 7
PRINT x + y; " "; x - y; " "; x * y; " "; x / y; " "; x MOD y
PRINT u + v; " "; u - v; " "; u * v; " "; u / v; " "; u MOD v
PRINT x = y; " "; x <> y; " "; x < y; " "; x > y; " "; x <= y; " "; x >= y
PRINT u AND v; " "; u OR 0; " "; NOT u; " "; u XOR v; " "; NOT 0
PRINT u bAND v; " "; u bOR v; " "; u bXOR v; " "; bNOT u; " "; bNOT x
PRINT x SHL 2; " "; x SHR 3; " "; u SHL 1; " "; u SHR 2; " "; y SHR 1
PRINT -x; " "; -u; " "; -(-y)
DIM r AS Long
r = x * 1000
PRINT r; " "; r / 7; " "; r MOD 7
