## 70 programs both compiled: C function bytes zxc-rel 22750, sdcc-os-hi 16919 (ratio 1.34)

| class | zxc-rel B | % | sdcc-os-hi B | % | difference |
|---|---:|---:|---:|---:|---:|
| args+calls | 348 | 1.5 | 1047 | 6.2 | -699 |
| frame/local | 8997 | 39.5 | 6670 | 39.4 | +2327 |
| moves+push/pop | 2638 | 11.6 | 2152 | 12.7 | +486 |
| 16-bit arith | 1738 | 7.6 | 1562 | 9.2 | +176 |
| helper calls | 1188 | 5.2 | 276 | 1.6 | +912 |
| branches+compares | 2527 | 11.1 | 1276 | 7.5 | +1251 |
| constants | 2567 | 11.3 | 1820 | 10.8 | +747 |
| other: 8-bit ALU | 1843 | 8.1 | 1131 | 6.7 | +712 |
| other: global mem | 409 | 1.8 | 481 | 2.8 | -72 |
| other: pointer mem | 495 | 2.2 | 492 | 2.9 | +3 |
| other: misc | 0 | 0.0 | 12 | 0.1 | -12 |
| total | 22750 | | 16919 | | +5831 |

| program | zxc-rel B | sdcc-os-hi B | ratio |
|---|---:|---:|---:|
| 073_bitfields | 1505 | 62 | 24.27 |
| 004_arith32 | 1090 | 627 | 1.74 |
| 050_xorshift | 705 | 281 | 2.51 |
| 055_gcd_lcm | 602 | 237 | 2.54 |
| 056_matrix | 881 | 561 | 1.57 |
| 006_shifts | 533 | 236 | 2.26 |
| 038_recursion | 434 | 160 | 2.71 |
| 047_quicksort | 860 | 604 | 1.42 |
| 054_long_math | 918 | 675 | 1.36 |
| 005_bitwise | 359 | 142 | 2.53 |
| 076_varargs | 1444 | 1238 | 1.17 |
| 033_switch_dense | 278 | 73 | 3.81 |
| 068_div_mod_signs | 545 | 376 | 1.45 |
| 058_bits | 569 | 416 | 1.37 |
| 044_static_local | 274 | 125 | 2.19 |
| 049_crc16 | 269 | 127 | 2.12 |
| 008_divzero_ir_rules | 302 | 163 | 1.85 |
| 057_linked_list | 304 | 180 | 1.69 |
| 048_merge_sort | 818 | 699 | 1.17 |
| 022_array3d | 340 | 221 | 1.54 |
| 021_array2d | 397 | 278 | 1.43 |
| 002_arith16 | 392 | 296 | 1.32 |
| 039_mutual_recursion | 129 | 57 | 2.26 |
| 035_duff | 363 | 294 | 1.23 |
| 010_compare | 579 | 518 | 1.12 |
| 040_hanoi | 215 | 161 | 1.34 |
| 051_bresenham | 533 | 481 | 1.11 |
| 012_ternary | 149 | 104 | 1.43 |
| 024_string_funcs | 391 | 348 | 1.12 |
| 031_funcptr_table | 235 | 193 | 1.22 |
| 034_switch_sparse | 217 | 185 | 1.17 |
| 060_const | 158 | 129 | 1.22 |
| 018_pointers | 181 | 153 | 1.18 |
| 017_bool | 120 | 92 | 1.30 |
| 063_sizeof16 | 31 | 4 | 7.75 |
| 020_array1d | 158 | 131 | 1.21 |
| 023_strings | 108 | 85 | 1.27 |
| 072_life | 628 | 607 | 1.03 |
| 003_arith8 | 173 | 152 | 1.14 |
| 045_sieve | 120 | 105 | 1.14 |
| 046_bubble_sort | 337 | 330 | 1.02 |
| 070_ring_buffer | 360 | 354 | 1.02 |
| 065_signed_wrap16 | 4 | 4 | 1.00 |
| 064_unsigned_wrap16 | 4 | 4 | 1.00 |
| 062_char_signedness | 4 | 4 | 1.00 |
| 030_typedef | 128 | 128 | 1.00 |
| 016_casts | 4 | 4 | 1.00 |
| 014_compound_assign | 4 | 4 | 1.00 |
| 009_promotions16 | 4 | 4 | 1.00 |
| 001_return_const | 4 | 4 | 1.00 |
| 015_comma_sequence | 111 | 117 | 0.95 |
| 059_volatile | 113 | 120 | 0.94 |
| 037_loops | 145 | 153 | 0.95 |
| 026_struct_nested | 173 | 181 | 0.96 |
| 028_union | 119 | 131 | 0.91 |
| 071_itoa | 262 | 278 | 0.94 |
| 025_struct_basic | 126 | 147 | 0.86 |
| 029_enum | 48 | 78 | 0.62 |
| 036_goto | 223 | 257 | 0.87 |
| 053_many_params | 359 | 396 | 0.91 |
| 013_incdec | 43 | 90 | 0.48 |
| 032_funcptr_callback | 311 | 362 | 0.86 |
| 061_preprocessor | 28 | 83 | 0.34 |
| 027_struct_by_value | 513 | 578 | 0.89 |
| 011_logical | 195 | 261 | 0.75 |
| 007_shift_ir_rules | 121 | 188 | 0.64 |
| 019_ptr_to_ptr | 87 | 155 | 0.56 |
| 052_state_machine | 253 | 347 | 0.73 |
| 066_struct_ptr_chain | 98 | 205 | 0.48 |
| 042_init_local | 262 | 376 | 0.70 |

functions in both: 153; bytes only in zxc-rel: 0; only in sdcc-os-hi (inlined or removed by zxc-rel): 49

| function | zxc-rel B | sdcc-os-hi B | gap | biggest class differences |
|---|---:|---:|---:|---|
| 073_bitfields:main | 1463 | 14 | +1449 | other: 8-bit ALU +558, branches+compares +276, frame/local +224 |
| 004_arith32:main | 1090 | 627 | +463 | frame/local +397, helper calls +144, other: global mem -116 |
| 050_xorshift:main | 414 | 115 | +299 | frame/local +171, other: 8-bit ALU +68, moves+push/pop +27 |
| 006_shifts:main | 533 | 236 | +297 | frame/local +253, helper calls +27, constants +26 |
| 056_matrix:main | 548 | 289 | +259 | branches+compares +49, moves+push/pop +48, 16-bit arith +43 |
| 005_bitwise:main | 359 | 142 | +217 | frame/local +183, moves+push/pop +38, other: global mem -33 |
| 047_quicksort:qs | 625 | 414 | +211 | frame/local +133, other: 8-bit ALU +20, branches+compares +16 |
| 068_div_mod_signs:main | 545 | 376 | +169 | helper calls +84, constants +36, moves+push/pop +30 |
| 055_gcd_lcm:main | 241 | 72 | +169 | frame/local +105, helper calls +60, args+calls -8 |
| 044_static_local:main | 239 | 83 | +156 | frame/local +123, moves+push/pop +28, other: global mem +24 |
| 054_long_math:powmod | 344 | 190 | +154 | helper calls +90, frame/local +47, branches+compares +28 |
| 076_varargs:main | 502 | 352 | +150 | frame/local +183, branches+compares +73, args+calls -67 |
| ... | | | | |
| 007_shift_ir_rules:main | 4 | 131 | -127 | constants -54, args+calls -21, moves+push/pop -21 |
| 042_init_local:f | 237 | 354 | -117 | frame/local -167, constants +44, helper calls +18 |
| 053_many_params:main | 21 | 136 | -115 | constants -36, 16-bit arith -27, moves+push/pop -25 |
| 066_struct_ptr_chain:main | 98 | 205 | -107 | frame/local -74, 16-bit arith -20, constants +17 |
| 027_struct_by_value:main | 236 | 330 | -94 | args+calls -57, other: pointer mem -52, 16-bit arith -40 |
| 052_state_machine:sum_numbers | 247 | 341 | -94 | frame/local -165, constants +45, moves+push/pop +20 |
| 011_logical:main | 184 | 252 | -68 | moves+push/pop -35, constants -27, args+calls -25 |
| 019_ptr_to_ptr:main | 49 | 108 | -59 | frame/local -28, 16-bit arith -17, args+calls -11 |
| 013_incdec:main | 43 | 90 | -47 | frame/local -43, constants +6, other: pointer mem -6 |
| 029_enum:main | 4 | 49 | -45 | 16-bit arith -21, args+calls -11, moves+push/pop -8 |
| 032_funcptr_callback:main | 91 | 136 | -45 | frame/local -48, args+calls -8, constants +6 |
| 071_itoa:utoa | 100 | 136 | -36 | moves+push/pop -23, frame/local -19, args+calls -6 |

### 050_xorshift:main

```
zxc-rel (414 B)                             | sdcc-os-hi (115 B)
ld hl,36002                        3 const  | call ___sdcc_enter_ix              3 frame
ld (__f_main),hl                   3 frame  | push af                            1 arg
ld hl,37590                        3 const  | push af                            1 arg
ld (__f_main+2),hl                 3 frame  | ld de,0x0001                       3 const
ld hl,0                            3 const  | ld bc,0x0000                       3 const
ld (__f_main+4),hl                 3 frame  | ld iy,0x8ca2                       4 frame
ld de,1                            3 const  | ld hl,0x92d6                       3 const
ld bc,0                            3 const  | xor a,a                            1 alu
ex de,hl                           1 move   | ld (ix-2),a                        3 frame
ld d,h                             1 move   | ld (ix-1),a                        3 frame
ld e,l                             1 move   | push hl                            1 move
ld a,h                             1 move   | push bc                            1 move
rra                                1 alu    | push iy                            2 move
ld a,l                             1 move   | ex de,hl                           1 move
rra                                1 alu    | call _xs16                         3 arg
ld h,a                             1 move   | pop iy                             2 move
ld a,0                             2 const  | pop bc                             1 move
rra                                1 alu    | pop hl                             1 move
ld l,a                             1 move   | push bc                            1 arg
ex de,hl                           1 move   | push de                            1 arg
ld a,h                             1 move   | push iy                            2 arg
xor d                              1 alu    | pop de                             1 move
ld h,a                             1 move   | call _xs32                         3 arg
ld a,l                             1 move   | push de                            1 move
xor e                              1 alu    | pop iy                             2 move
ld l,a                             1 move   | pop de                             1 move
ex de,hl                           1 move   | pop bc                             1 move
ld h,d                             1 move   | ld a,c                             1 move
ld l,e                             1 move   | xor a,e                            1 alu
ld e,d                             1 move   | ld (ix-4),a                        3 frame
ld d,0                             2 const  | ld a,b                             1 move
srl e                              2 alu    | xor a,d                            1 alu
ld a,h                             1 move   | ld (ix-3),a                        3 frame
xor d                              1 alu    | push iy                            2 move
ld h,a                             1 move   | pop bc                             1 move
ld a,l                             1 move   | ld a,(ix-4)                        3 frame
xor e                              1 alu    | xor a,c                            1 alu
ld l,a                             1 move   | ld (ix-4),a                        3 frame
ex de,hl                           1 move   | ld a,(ix-3)                        3 frame
ld h,d                             1 move   | xor a,b                            1 alu
ld l,e                             1 move   | ld (ix-3),a                        3 frame
ld d,e                             1 move   | ld a,l                             1 move
ld e,0                             2 const  | ld b,h                             1 move
ld a,h                             1 move   | xor a,(ix-4)                       3 frame
xor d                              1 alu    | ld c,a                             1 move
ld h,a                             1 move   | ld a,b                             1 move
ld a,l                             1 move   | xor a,(ix-3)                       3 frame
xor e                              1 alu    | ld b,a                             1 move
ld l,a                             1 move   | inc (ix-2)                         3 frame
ld (__f_main+10),hl                3 frame  | jr nz,00121$                       2 br
ld hl,(__f_main)                   3 frame  | inc (ix-1)                         3 frame
ld de,(__f_main+2)                 4 frame  | ld a,(ix-2)                        3 frame
ld d,e                             1 move   | sub a,0xe8                         2 alu
ld e,h                             1 move   | ld a,(ix-1)                        3 frame
ld h,l                             1 move   | sbc a,0x03                         2 alu
ld l,0                             2 const  | jr c,00102$                        2 br
sla h                              2 alu    | ld e,c                             1 move
rl e                               2 alu    | ld d,b                             1 move
rl d                               2 alu    | ld sp,ix                           2 frame
sla h                              2 alu    | pop ix                             2 frame
rl e                               2 alu    | ret                                1 br
rl d                               2 alu    | 
sla h                              2 alu    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
sla h                              2 alu    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
sla h                              2 alu    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
ld (__f_main+6),hl                 3 frame  | 
ld (__f_main+8),de                 4 frame  | 
ld hl,__f_main+6                   3 frame  | 
ld a,(__f_main)                    3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+12),a                 3 frame  | 
ld hl,__f_main+7                   3 frame  | 
ld a,(__f_main+1)                  3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+13),a                 3 frame  | 
ld hl,__f_main+8                   3 frame  | 
ld a,(__f_main+2)                  3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+14),a                 3 frame  | 
ld hl,__f_main+9                   3 frame  | 
ld a,(__f_main+3)                  3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+15),a                 3 frame  | 
ld hl,(__f_main+12)                3 frame  | 
ld de,(__f_main+14)                4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
srl h                              2 alu    | 
rr l                               2 alu    | 
ld (__f_main+16),hl                3 frame  | 
ld (__f_main+18),de                4 frame  | 
ld hl,__f_main+16                  3 frame  | 
ld a,(__f_main+12)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+20),a                 3 frame  | 
ld hl,__f_main+17                  3 frame  | 
ld a,(__f_main+13)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+21),a                 3 frame  | 
ld hl,__f_main+18                  3 frame  | 
ld a,(__f_main+14)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+22),a                 3 frame  | 
ld hl,__f_main+19                  3 frame  | 
ld a,(__f_main+15)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+23),a                 3 frame  | 
ld hl,(__f_main+20)                3 frame  | 
ld de,(__f_main+22)                4 frame  | 
add hl,hl                          1 a16    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
add hl,hl                          1 a16    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
add hl,hl                          1 a16    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
add hl,hl                          1 a16    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
add hl,hl                          1 a16    | 
rl e                               2 alu    | 
rl d                               2 alu    | 
ld (__f_main+24),hl                3 frame  | 
ld (__f_main+26),de                4 frame  | 
ld hl,__f_main+24                  3 frame  | 
ld a,(__f_main+20)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+28),a                 3 frame  | 
ld hl,__f_main+25                  3 frame  | 
ld a,(__f_main+21)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+29),a                 3 frame  | 
ld hl,__f_main+26                  3 frame  | 
ld a,(__f_main+22)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+30),a                 3 frame  | 
ld hl,__f_main+27                  3 frame  | 
ld a,(__f_main+23)                 3 frame  | 
xor (hl)                           1 ptr    | 
ld (__f_main+31),a                 3 frame  | 
ld hl,(__f_main+28)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld (__f_main+32),de                4 frame  | 
ld de,(__f_main+10)                4 frame  | 
ld a,b                             1 move   | 
xor d                              1 alu    | 
ld h,a                             1 move   | 
ld a,c                             1 move   | 
xor e                              1 alu    | 
ld l,a                             1 move   | 
ld de,(__f_main+32)                4 frame  | 
ld a,h                             1 move   | 
xor d                              1 alu    | 
ld h,a                             1 move   | 
ld a,l                             1 move   | 
xor e                              1 alu    | 
ld l,a                             1 move   | 
ld (__f_main+38),hl                3 frame  | 
ld hl,(__f_main+28)                3 frame  | 
ld de,(__f_main+30)                4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+34),hl                3 frame  | 
ld (__f_main+36),de                4 frame  | 
ld hl,(__f_main+34)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+38)                3 frame  | 
ld a,h                             1 move   | 
xor d                              1 alu    | 
ld h,a                             1 move   | 
ld a,l                             1 move   | 
xor e                              1 alu    | 
ld l,a                             1 move   | 
ld de,(__f_main+4)                 4 frame  | 
inc de                             1 a16    | 
ld a,e                             1 move   | 
sub 232                            2 alu    | 
ld a,d                             1 move   | 
sbc a,3                            2 alu    | 
jp po,.s1                          3 br     | 
xor 128                            2 alu    | 
ld b,h                             1 move   | 
ld c,l                             1 move   | 
jp p,.b2                           3 br     | 
ld hl,(__f_main+28)                3 frame  | 
ld (__f_main),hl                   3 frame  | 
ld hl,(__f_main+30)                3 frame  | 
ld (__f_main+2),hl                 3 frame  | 
ld (__f_main+4),de                 4 frame  | 
ld de,(__f_main+10)                4 frame  | 
jp .b1                             3 br     | 
ld h,b                             1 move   | 
ld l,c                             1 move   | 
ret                                1 br     | 
```

### 047_quicksort:qs

```
zxc-rel (625 B)                             | sdcc-os-hi (414 B)
push ix                            2 arg    | push ix                            2 frame
ld ix,0                            4 frame  | ld ix,0                            4 frame
add ix,sp                          2 frame  | add ix,sp                          2 frame
push hl                            1 arg    | ld iy,-14                          4 frame
ld hl,-28                          3 frame  | add iy,sp                          2 frame
add hl,sp                          1 frame  | ld sp,iy                           2 frame
ld sp,hl                           1 frame  | ld (ix-4),l                        3 frame
ld l,(ix-2)                        3 frame  | ld (ix-3),h                        3 frame
ld h,(ix-1)                        3 frame  | ld (ix-6),e                        3 frame
ex de,hl                           1 move   | ld (ix-5),d                        3 frame
ld (ix-2),l                        3 frame  | ld a,(ix-6)                        3 frame
ld (ix-1),h                        3 frame  | ld (ix-2),a                        3 frame
add hl,bc                          1 a16    | ld a,(ix-5)                        3 frame
ld (ix-4),c                        3 frame  | ld (ix-1),a                        3 frame
ld (ix-3),b                        3 frame  | ld a,(ix+4)                        3 frame
ld (ix-6),e                        3 frame  | ld (ix-14),a                       3 frame
ld (ix-5),d                        3 frame  | ld a,(ix+5)                        3 frame
ld (ix-8),l                        3 frame  | ld (ix-13),a                       3 frame
ld (ix-7),h                        3 frame  | ld a,(ix-14)                       3 frame
ld de,2                            3 const  | add a,(ix-6)                       3 frame
call __zxc_sdiv16                  3 help   | ld c,a                             1 move
add hl,hl                          1 a16    | ld a,(ix-13)                       3 frame
ex de,hl                           1 move   | adc a,(ix-5)                       3 frame
ld l,(ix-6)                        3 frame  | ld b,a                             1 move
ld h,(ix-5)                        3 frame  | ld (ix-8),c                        3 frame
add hl,de                          1 a16    | ld (ix-7),b                        3 frame
ld a,(hl)                          1 ptr    | bit 7,b                            2 br
inc hl                             1 a16    | jr z,00116$                        2 br
ld h,(hl)                          1 ptr    | inc bc                             1 a16
ld d,h                             1 move   | ld (ix-8),c                        3 frame
ld l,(ix-2)                        3 frame  | ld (ix-7),b                        3 frame
ld h,(ix-1)                        3 frame  | sra (ix-7)                         4 frame
ld b,d                             1 move   | rr (ix-8)                          4 frame
ld c,a                             1 move   | ld a,(ix-8)                        3 frame
ld e,(ix-4)                        3 frame  | ld (ix-10),a                       3 frame
ld d,(ix-3)                        3 frame  | ld a,(ix-7)                        3 frame
ld a,l                             1 move   | ld (ix-9),a                        3 frame
sub e                              1 alu    | sla (ix-10)                        4 frame
ld a,h                             1 move   | rl (ix-9)                          4 frame
sbc a,d                            1 alu    | ld a,(ix-10)                       3 frame
jp po,.s1                          3 br     | add a,(ix-4)                       3 frame
xor 128                            2 alu    | ld (ix-8),a                        3 frame
ld (ix-10),c                       3 frame  | ld a,(ix-9)                        3 frame
ld (ix-9),b                        3 frame  | adc a,(ix-3)                       3 frame
ld c,(ix-6)                        3 frame  | ld (ix-7),a                        3 frame
ld b,(ix-5)                        3 frame  | ld l,(ix-8)                        3 frame
jp p,.b1                           3 br     | ld h,(ix-7)                        3 frame
ld (ix-12),l                       3 frame  | ld a,(hl)                          1 ptr
ld (ix-11),h                       3 frame  | ld (ix-12),a                       3 frame
ld (ix-14),l                       3 frame  | inc hl                             1 a16
ld (ix-13),h                       3 frame  | ld a,(hl)                          1 ptr
ld e,(ix-10)                       3 frame  | ld (ix-11),a                       3 frame
ld d,(ix-9)                        3 frame  | ld a,(ix-6)                        3 frame
ld l,(ix-4)                        3 frame  | sub a,(ix-14)                      3 frame
ld h,(ix-3)                        3 frame  | ld a,(ix-5)                        3 frame
ld (ix-10),e                       3 frame  | sbc a,(ix-13)                      3 frame
ld (ix-9),d                        3 frame  | jp po,00182$                       3 br
ld e,(ix-12)                       3 frame  | xor a,0x80                         2 alu
ld d,(ix-11)                       3 frame  | jp m,00111$                        3 br
ld a,l                             1 move   | jp 00114$                          3 br
sub e                              1 alu    | ld a,(ix-14)                       3 frame
ld a,h                             1 move   | sub a,(ix-2)                       3 frame
sbc a,d                            1 alu    | ld a,(ix-13)                       3 frame
jp po,.s2                          3 br     | sbc a,(ix-1)                       3 frame
xor 128                            2 alu    | jp po,00183$                       3 br
ld e,(ix-10)                       3 frame  | xor a,0x80                         2 alu
ld d,(ix-9)                        3 frame  | jp m,00113$                        3 br
jp m,.e3                           3 br     | ld e,(ix-2)                        3 frame
ld (ix-16),l                       3 frame  | ld d,(ix-1)                        3 frame
ld (ix-15),h                       3 frame  | ld l,e                             1 move
jr .b4                             2 br     | ld h,d                             1 move
ld (ix-16),l                       3 frame  | add hl,hl                          1 a16
ld (ix-15),h                       3 frame  | ld c,(ix-4)                        3 frame
ld a,(ix-12)                       3 frame  | ld b,(ix-3)                        3 frame
ld (ix-18),a                       3 frame  | add hl,bc                          1 a16
ld a,(ix-11)                       3 frame  | ld c,(hl)                          1 ptr
ld (ix-17),a                       3 frame  | inc hl                             1 a16
jp .b3                             3 br     | ld b,(hl)                          1 ptr
ld l,(ix-12)                       3 frame  | ld a,c                             1 move
ld h,(ix-11)                       3 frame  | sub a,(ix-12)                      3 frame
add hl,hl                          1 a16    | ld a,b                             1 move
ld (ix-20),l                       3 frame  | sbc a,(ix-11)                      3 frame
ld (ix-19),h                       3 frame  | jp po,00184$                       3 br
add hl,bc                          1 a16    | xor a,0x80                         2 alu
ld a,(hl)                          1 ptr    | jp p,00125$                        3 br
inc hl                             1 a16    | inc de                             1 a16
ld h,(hl)                          1 ptr    | jr 00103$                          2 br
ld l,a                             1 move   | ld (ix-2),e                        3 frame
ld a,l                             1 move   | ld (ix-1),d                        3 frame
sub e                              1 alu    | pop bc                             1 move
ld a,h                             1 move   | push bc                            1 move
sbc a,d                            1 alu    | ld l,c                             1 move
jp po,.s4                          3 br     | ld h,b                             1 move
xor 128                            2 alu    | add hl,hl                          1 a16
jp p,.b6                           3 br     | ld a,l                             1 move
ld l,(ix-12)                       3 frame  | add a,(ix-4)                       3 frame
ld h,(ix-11)                       3 frame  | ld (ix-10),a                       3 frame
inc hl                             1 a16    | ld a,h                             1 move
ld (ix-12),l                       3 frame  | adc a,(ix-3)                       3 frame
ld (ix-11),h                       3 frame  | ld (ix-9),a                        3 frame
add hl,hl                          1 a16    | ld l,(ix-10)                       3 frame
ld (ix-20),l                       3 frame  | ld h,(ix-9)                        3 frame
ld (ix-19),h                       3 frame  | ld e,(hl)                          1 ptr
add hl,bc                          1 a16    | inc hl                             1 a16
ld a,(hl)                          1 ptr    | ld d,(hl)                          1 ptr
inc hl                             1 a16    | ld a,c                             1 move
ld h,(hl)                          1 ptr    | add a,0xff                         2 alu
ld l,a                             1 move   | ld (ix-8),a                        3 frame
ld a,l                             1 move   | ld a,b                             1 move
sub e                              1 alu    | adc a,0xff                         2 alu
ld a,h                             1 move   | ld (ix-7),a                        3 frame
sbc a,d                            1 alu    | ld a,(ix-12)                       3 frame
jp po,.s5                          3 br     | sub a,e                            1 alu
xor 128                            2 alu    | ld a,(ix-11)                       3 frame
jp m,.b5                           3 br     | sbc a,d                            1 alu
ld l,(ix-16)                       3 frame  | jp po,00185$                       3 br
ld h,(ix-15)                       3 frame  | xor a,0x80                         2 alu
add hl,hl                          1 a16    | jp p,00126$                        3 br
ld (ix-22),l                       3 frame  | ld c,(ix-8)                        3 frame
ld (ix-21),h                       3 frame  | ld b,(ix-7)                        3 frame
add hl,bc                          1 a16    | jr 00106$                          2 br
ld a,(hl)                          1 ptr    | inc sp                             1 frame
inc hl                             1 a16    | inc sp                             1 frame
ld h,(hl)                          1 ptr    | push bc                            1 move
ld l,a                             1 move   | ld a,c                             1 move
ld a,e                             1 move   | sub a,(ix-2)                       3 frame
sub l                              1 alu    | ld a,b                             1 move
ld a,d                             1 move   | sbc a,(ix-1)                       3 frame
sbc a,h                            1 alu    | jp po,00186$                       3 br
jp po,.s6                          3 br     | xor a,0x80                         2 alu
xor 128                            2 alu    | jp m,00111$                        3 br
ld (ix-24),l                       3 frame  | ld l,(ix-2)                        3 frame
ld (ix-23),h                       3 frame  | ld h,(ix-1)                        3 frame
jp p,.b8                           3 br     | add hl,hl                          1 a16
ld l,(ix-16)                       3 frame  | ld c,(ix-4)                        3 frame
ld h,(ix-15)                       3 frame  | ld b,(ix-3)                        3 frame
dec hl                             1 a16    | add hl,bc                          1 a16
ld (ix-16),l                       3 frame  | ld c,(hl)                          1 ptr
ld (ix-15),h                       3 frame  | inc hl                             1 a16
add hl,hl                          1 a16    | ld b,(hl)                          1 ptr
ld (ix-22),l                       3 frame  | dec hl                             1 a16
ld (ix-21),h                       3 frame  | ld (hl),e                          1 ptr
add hl,bc                          1 a16    | inc hl                             1 a16
ld a,(hl)                          1 ptr    | ld (hl),d                          1 ptr
inc hl                             1 a16    | ld l,(ix-10)                       3 frame
ld h,(hl)                          1 ptr    | ld h,(ix-9)                        3 frame
ld l,a                             1 move   | ld (hl),c                          1 ptr
ld a,e                             1 move   | inc hl                             1 a16
sub l                              1 alu    | ld (hl),b                          1 ptr
ld a,d                             1 move   | inc (ix-2)                         3 frame
sbc a,h                            1 alu    | jr nz,00187$                       2 br
jp po,.s7                          3 br     | inc (ix-1)                         3 frame
xor 128                            2 alu    | ld a,(ix-8)                        3 frame
ld (ix-24),l                       3 frame  | ld (ix-14),a                       3 frame
ld (ix-23),h                       3 frame  | ld a,(ix-7)                        3 frame
jp m,.b7                           3 br     | ld (ix-13),a                       3 frame
ld l,(ix-16)                       3 frame  | jp 00111$                          3 br
ld h,(ix-15)                       3 frame  | pop hl                             1 move
ld (ix-10),e                       3 frame  | push hl                            1 arg
ld (ix-9),d                        3 frame  | push hl                            1 arg
ld e,(ix-12)                       3 frame  | ld e,(ix-6)                        3 frame
ld d,(ix-11)                       3 frame  | ld d,(ix-5)                        3 frame
ld a,l                             1 move   | ld l,(ix-4)                        3 frame
sub e                              1 alu    | ld h,(ix-3)                        3 frame
ld a,h                             1 move   | call _qs                           3 arg
sbc a,d                            1 alu    | ld l,(ix+4)                        3 frame
jp po,.s8                          3 br     | ld h,(ix+5)                        3 frame
xor 128                            2 alu    | push hl                            1 arg
ld e,(ix-10)                       3 frame  | ld e,(ix-2)                        3 frame
ld d,(ix-9)                        3 frame  | ld d,(ix-1)                        3 frame
jp m,.b10                          3 br     | ld l,(ix-4)                        3 frame
ld l,(ix-20)                       3 frame  | ld h,(ix-3)                        3 frame
ld h,(ix-19)                       3 frame  | call _qs                           3 arg
add hl,bc                          1 a16    | ld sp,ix                           2 frame
ld (ix-26),l                       3 frame  | pop ix                             2 frame
ld (ix-25),h                       3 frame  | pop hl                             1 move
ld a,(hl)                          1 ptr    | pop af                             1 move
inc hl                             1 a16    | jp (hl)                            1 br
ld h,(hl)                          1 ptr    | 
ld l,a                             1 move   | 
ld (ix-28),l                       3 frame  | 
ld (ix-27),h                       3 frame  | 
ld l,(ix-26)                       3 frame  | 
ld h,(ix-25)                       3 frame  | 
ld e,(ix-24)                       3 frame  | 
ld d,(ix-23)                       3 frame  | 
ld (hl),e                          1 ptr    | 
inc hl                             1 a16    | 
ld (hl),d                          1 ptr    | 
ld l,(ix-22)                       3 frame  | 
ld h,(ix-21)                       3 frame  | 
add hl,bc                          1 a16    | 
ld e,(ix-28)                       3 frame  | 
ld d,(ix-27)                       3 frame  | 
ld (hl),e                          1 ptr    | 
inc hl                             1 a16    | 
ld (hl),d                          1 ptr    | 
ld l,(ix-12)                       3 frame  | 
ld h,(ix-11)                       3 frame  | 
inc hl                             1 a16    | 
ld e,(ix-16)                       3 frame  | 
ld d,(ix-15)                       3 frame  | 
dec de                             1 a16    | 
ld (ix-12),l                       3 frame  | 
ld (ix-11),h                       3 frame  | 
ld (ix-16),e                       3 frame  | 
ld (ix-15),d                       3 frame  | 
ld e,(ix-10)                       3 frame  | 
ld d,(ix-9)                        3 frame  | 
ld l,(ix-16)                       3 frame  | 
ld h,(ix-15)                       3 frame  | 
ld e,(ix-12)                       3 frame  | 
ld d,(ix-11)                       3 frame  | 
ld a,l                             1 move   | 
sub e                              1 alu    | 
ld a,h                             1 move   | 
sbc a,d                            1 alu    | 
jp po,.s9                          3 br     | 
xor 128                            2 alu    | 
ld e,(ix-10)                       3 frame  | 
ld d,(ix-9)                        3 frame  | 
jp p,.b4                           3 br     | 
ld a,(ix-12)                       3 frame  | 
ld (ix-18),a                       3 frame  | 
ld a,(ix-11)                       3 frame  | 
ld (ix-17),a                       3 frame  | 
ld (ix-6),c                        3 frame  | 
ld (ix-5),b                        3 frame  | 
ld e,(ix-14)                       3 frame  | 
ld d,(ix-13)                       3 frame  | 
ld c,(ix-16)                       3 frame  | 
ld b,(ix-15)                       3 frame  | 
ld l,(ix-6)                        3 frame  | 
ld h,(ix-5)                        3 frame  | 
call _qs                           3 arg    | 
ld l,(ix-18)                       3 frame  | 
ld h,(ix-17)                       3 frame  | 
ld e,(ix-4)                        3 frame  | 
ld d,(ix-3)                        3 frame  | 
add hl,de                          1 a16    | 
ld (ix-30),l                       3 frame  | 
ld (ix-29),h                       3 frame  | 
ld de,2                            3 const  | 
call __zxc_sdiv16                  3 help   | 
add hl,hl                          1 a16    | 
ex de,hl                           1 move   | 
ld l,(ix-6)                        3 frame  | 
ld h,(ix-5)                        3 frame  | 
add hl,de                          1 a16    | 
ld a,(hl)                          1 ptr    | 
inc hl                             1 a16    | 
ld h,(hl)                          1 ptr    | 
ld d,h                             1 move   | 
ld l,(ix-18)                       3 frame  | 
ld h,(ix-17)                       3 frame  | 
ld b,d                             1 move   | 
ld c,a                             1 move   | 
ld e,(ix-4)                        3 frame  | 
ld d,(ix-3)                        3 frame  | 
ld a,l                             1 move   | 
sub e                              1 alu    | 
ld a,h                             1 move   | 
sbc a,d                            1 alu    | 
jp po,.s10                         3 br     | 
xor 128                            2 alu    | 
ld (ix-10),c                       3 frame  | 
ld (ix-9),b                        3 frame  | 
ld c,(ix-6)                        3 frame  | 
ld b,(ix-5)                        3 frame  | 
jp p,.b1                           3 br     | 
ld (ix-12),l                       3 frame  | 
ld (ix-11),h                       3 frame  | 
ld (ix-14),l                       3 frame  | 
ld (ix-13),h                       3 frame  | 
ld e,(ix-10)                       3 frame  | 
ld d,(ix-9)                        3 frame  | 
jp .b2                             3 br     | 
ld sp,ix                           2 frame  | 
pop ix                             2 frame  | 
ret                                1 br     | 
```

### 055_gcd_lcm:main

```
zxc-rel (241 B)                             | sdcc-os-hi (72 B)
ld hl,1                            3 const  | ld de,0x0001                       3 const
ld (__f_main),hl                   3 frame  | ld hl,0x0000                       3 const
ld hl,0                            3 const  | ld c,0x01                          2 const
ld (__f_main+2),hl                 3 frame  | ld a,c                             1 move
ld bc,1                            3 const  | ld b,0x00                          2 const
ld h,b                             1 move   | ld iy,0x0000                       4 frame
ld l,c                             1 move   | push bc                            1 move
ld (__f_main+4),hl                 3 frame  | push iy                            2 arg
ld a,b                             1 move   | push hl                            1 arg
rla                                1 alu    | ld l,a                             1 move
sbc a,a                            1 alu    | ld h,b                             1 move
ld l,a                             1 move   | ex (sp),hl                         1 move
ld h,a                             1 move   | call _lcm                          3 arg
ld (__f_main+6),hl                 3 frame  | pop af                             1 arg
ld (__f_main+8),bc                 4 frame  | pop af                             1 arg
ld hl,(__f_main+6)                 3 frame  | pop bc                             1 move
push hl                            1 arg    | inc c                              1 alu
ld hl,(__f_main+4)                 3 frame  | ld a,0x10                          2 const
push hl                            1 arg    | sub a,c                            1 alu
ld de,(__f_main+2)                 4 frame  | jr nc,00102$                       2 br
ld hl,(__f_main)                   3 frame  | ld bc,0x0000                       3 const
call _lgcd                         3 arg    | push bc                            1 arg
pop bc                             1 move   | ld bc,0x2717                       3 const
pop bc                             1 move   | push bc                            1 arg
ld (__f_main+10),hl                3 frame  | call __modslong                    3 help
ld (__f_main+12),de                4 frame  | pop af                             1 arg
ld hl,(__f_main)                   3 frame  | pop af                             1 arg
ld (__zxc_l),hl                    3 help   | push de                            1 arg
ld hl,(__f_main+2)                 3 frame  | ld de,0x01ce                       3 const
ld (__zxc_l+2),hl                  3 help   | ld hl,0x042f                       3 const
ld hl,(__f_main+10)                3 frame  | call _gcd                          3 arg
ld (__zxc_r),hl                    3 help   | ex de,hl                           1 move
ld hl,(__f_main+12)                3 frame  | pop de                             1 move
ld (__zxc_r+2),hl                  3 help   | ld c,l                             1 move
call __zxc_sdiv32                  3 help   | ld b,h                             1 move
ld hl,(__zxc_l)                    3 help   | add hl,hl                          1 a16
ld (__f_main+14),hl                3 frame  | add hl,bc                          1 a16
ld hl,(__zxc_l+2)                  3 help   | add hl,hl                          1 a16
ld (__f_main+16),hl                3 frame  | add hl,hl                          1 a16
ld hl,(__f_main+14)                3 frame  | add hl,hl                          1 a16
ld (__zxc_l),hl                    3 help   | add hl,bc                          1 a16
ld hl,(__f_main+16)                3 frame  | add hl,hl                          1 a16
ld (__zxc_l+2),hl                  3 help   | add hl,hl                          1 a16
ld hl,(__f_main+4)                 3 frame  | add hl,de                          1 a16
ld (__zxc_r),hl                    3 help   | ex de,hl                           1 move
ld hl,(__f_main+6)                 3 frame  | ret                                1 br
ld (__zxc_r+2),hl                  3 help   | 
call __zxc_mul32                   3 help   | 
ld hl,(__zxc_l)                    3 help   | 
ld (__f_main+18),hl                3 frame  | 
ld hl,(__zxc_l+2)                  3 help   | 
ld (__f_main+20),hl                3 frame  | 
ld bc,(__f_main+8)                 4 frame  | 
inc bc                             1 a16    | 
ld a,c                             1 move   | 
sub 17                             2 alu    | 
ld a,b                             1 move   | 
sbc a,0                            2 alu    | 
jp po,.s1                          3 br     | 
xor 128                            2 alu    | 
jp p,.b2                           3 br     | 
ld hl,(__f_main+18)                3 frame  | 
ld (__f_main),hl                   3 frame  | 
ld hl,(__f_main+20)                3 frame  | 
ld (__f_main+2),hl                 3 frame  | 
jp .b1                             3 br     | 
ld hl,(__f_main+18)                3 frame  | 
ld (__zxc_l),hl                    3 help   | 
ld hl,(__f_main+20)                3 frame  | 
ld (__zxc_l+2),hl                  3 help   | 
ld hl,10007                        3 const  | 
ld (__zxc_r),hl                    3 help   | 
ld hl,0                            3 const  | 
ld (__zxc_r+2),hl                  3 help   | 
call __zxc_sdiv32                  3 help   | 
ld hl,(__zxc_r)                    3 help   | 
ld (__f_main+22),hl                3 frame  | 
ld hl,(__zxc_r+2)                  3 help   | 
ld (__f_main+24),hl                3 frame  | 
ld hl,(__f_main+22)                3 frame  | 
ld (__f_main+26),hl                3 frame  | 
ld de,462                          3 const  | 
ld hl,1071                         3 const  | 
call _gcd                          3 arg    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,hl                          1 a16    | 
ex de,hl                           1 move   | 
ld hl,(__f_main+26)                3 frame  | 
add hl,de                          1 a16    | 
ret                                1 br     | 
```

### 044_static_local:main

```
zxc-rel (239 B)                             | sdcc-os-hi (83 B)
ld hl,(__s1_counter__n__1)         3 glob   | ld de,0x0000                       3 const
ld d,h                             1 move   | ld bc,0x0005                       3 const
ld e,l                             1 move   | push bc                            1 arg
ld hl,(__s1_fibs__a__1)            3 glob   | push de                            1 arg
ld b,h                             1 move   | call _counter                      3 arg
ld c,l                             1 move   | ex de,hl                           1 move
ld hl,(__s1_fibs__b__2)            3 glob   | pop de                             1 move
ex de,hl                           1 move   | pop bc                             1 move
ld (__f_main),hl                   3 frame  | add hl,de                          1 a16
inc hl                             1 a16    | ex de,hl                           1 move
ex de,hl                           1 move   | dec bc                             1 a16
ld (__f_main+2),hl                 3 frame  | ld a,b                             1 move
ld hl,(__f_main)                   3 frame  | or a,c                             1 alu
add hl,de                          1 a16    | jr nz,00105$                       2 br
inc de                             1 a16    | ld bc,0x000a                       3 const
add hl,de                          1 a16    | push bc                            1 arg
inc de                             1 a16    | push de                            1 arg
add hl,de                          1 a16    | call _fibs                         3 arg
inc de                             1 a16    | ex de,hl                           1 move
add hl,de                          1 a16    | pop de                             1 move
inc de                             1 a16    | pop bc                             1 move
ld (__f_main+4),hl                 3 frame  | add hl,de                          1 a16
ld hl,(__f_main+2)                 3 frame  | ex de,hl                           1 move
add hl,bc                          1 a16    | dec bc                             1 a16
ld (__f_main+6),hl                 3 frame  | ld a,b                             1 move
ld hl,(__f_main+4)                 3 frame  | or a,c                             1 alu
add hl,bc                          1 a16    | jr nz,00108$                       2 br
ld b,h                             1 move   | push de                            1 arg
ld c,l                             1 move   | call _cell                         3 arg
ld hl,(__f_main+2)                 3 frame  | ex de,hl                           1 move
ld (__f_main+8),de                 4 frame  | pop de                             1 move
ld de,(__f_main+6)                 4 frame  | ld (hl),0x07                       2 ptr
add hl,de                          1 a16    | inc hl                             1 a16
ld (__f_main+10),hl                3 frame  | ld (hl),0x00                       2 ptr
ld hl,(__f_main+2)                 3 frame  | push de                            1 arg
add hl,bc                          1 a16    | call _cell                         3 arg
ld b,h                             1 move   | ex de,hl                           1 move
ld c,l                             1 move   | pop de                             1 move
ld hl,(__f_main+10)                3 frame  | ld c,(hl)                          1 ptr
add hl,de                          1 a16    | inc hl                             1 a16
ld (__f_main+12),hl                3 frame  | ld b,(hl)                          1 ptr
ld h,b                             1 move   | dec hl                             1 a16
ld l,c                             1 move   | inc bc                             1 a16
add hl,de                          1 a16    | ld (hl),c                          1 ptr
ld d,h                             1 move   | inc hl                             1 a16
ld e,l                             1 move   | ld (hl),b                          1 ptr
ld hl,(__f_main+10)                3 frame  | ld l,e                             1 move
ld b,d                             1 move   | ld h,d                             1 move
ld c,e                             1 move   | add hl,hl                          1 a16
ld de,(__f_main+12)                4 frame  | add hl,hl                          1 a16
add hl,de                          1 a16    | add hl,de                          1 a16
ld (__f_main+14),hl                3 frame  | add hl,hl                          1 a16
ld hl,(__f_main+10)                3 frame  | push hl                            1 arg
add hl,bc                          1 a16    | call _cell                         3 arg
ld b,h                             1 move   | ex de,hl                           1 move
ld c,l                             1 move   | pop de                             1 move
ld hl,(__f_main+14)                3 frame  | ld a,(hl)                          1 ptr
add hl,de                          1 a16    | inc hl                             1 a16
ld (__f_main+16),hl                3 frame  | ld h,(hl)                          1 ptr
ld h,b                             1 move   | ld l,a                             1 move
ld l,c                             1 move   | add hl,de                          1 a16
add hl,de                          1 a16    | ex de,hl                           1 move
ld d,h                             1 move   | ret                                1 br
ld e,l                             1 move   | 
ld hl,(__f_main+14)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld de,(__f_main+16)                4 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+18),hl                3 frame  | 
ld hl,(__f_main+14)                3 frame  | 
add hl,bc                          1 a16    | 
ld b,h                             1 move   | 
ld c,l                             1 move   | 
ld hl,(__f_main+18)                3 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+20),hl                3 frame  | 
ld h,b                             1 move   | 
ld l,c                             1 move   | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+18)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld de,(__f_main+20)                4 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+22),hl                3 frame  | 
ld hl,(__f_main+18)                3 frame  | 
add hl,bc                          1 a16    | 
ld b,h                             1 move   | 
ld c,l                             1 move   | 
ld hl,(__f_main+22)                3 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+24),hl                3 frame  | 
ld h,b                             1 move   | 
ld l,c                             1 move   | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+22)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld de,(__f_main+24)                4 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+26),hl                3 frame  | 
ld hl,(__f_main+22)                3 frame  | 
add hl,bc                          1 a16    | 
ld b,h                             1 move   | 
ld c,l                             1 move   | 
ld hl,7                            3 const  | 
ld (__s1_cell__c__1),hl            3 glob   | 
ld hl,8                            3 const  | 
ld (__s1_cell__c__1),hl            3 glob   | 
ld h,b                             1 move   | 
ld l,c                             1 move   | 
ld d,b                             1 move   | 
ld e,c                             1 move   | 
add hl,hl                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+8)                 3 frame  | 
ld (__s1_counter__n__1),hl         3 glob   | 
ld hl,(__f_main+24)                3 frame  | 
ld (__s1_fibs__a__1),hl            3 glob   | 
ld hl,(__f_main+26)                3 frame  | 
ld (__s1_fibs__b__2),hl            3 glob   | 
ld hl,8                            3 const  | 
add hl,de                          1 a16    | 
ret                                1 br     | 
```

### 033_switch_dense:main

```
zxc-rel (153 B)                             | sdcc-os-hi (23 B)
ld bc,0                            3 const  | ld hl,0x0000                       3 const
ld de,0                            3 const  | ld b,h                             1 move
ld a,c                             1 move   | ld c,l                             1 move
cp 1                               2 br     | push hl                            1 move
jr nz,.n1                          2 br     | push bc                            1 move
ld a,b                             1 move   | ld l,c                             1 move
or b                               1 alu    | ld h,b                             1 move
jr z,.b5                           2 br     | call _days                         3 arg
ld a,c                             1 move   | pop bc                             1 move
cp 3                               2 br     | pop hl                             1 move
jr nz,.n2                          2 br     | add hl,de                          1 a16
ld a,b                             1 move   | inc bc                             1 a16
or b                               1 alu    | ld a,0x0d                          2 const
jr z,.b5                           2 br     | cp a,c                             1 br
ld a,c                             1 move   | jr nc,00102$                       2 br
cp 5                               2 br     | ex de,hl                           1 move
jr nz,.n3                          2 br     | ret                                1 br
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b5                           2 br     | 
ld a,c                             1 move   | 
cp 7                               2 br     | 
jr nz,.n4                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b5                           2 br     | 
ld a,c                             1 move   | 
cp 8                               2 br     | 
jr nz,.n5                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b5                           2 br     | 
ld a,c                             1 move   | 
cp 10                              2 br     | 
jr nz,.n6                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b5                           2 br     | 
ld a,c                             1 move   | 
cp 12                              2 br     | 
jr nz,.n7                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b5                           2 br     | 
ld a,c                             1 move   | 
cp 4                               2 br     | 
jr nz,.n8                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b6                           2 br     | 
ld a,c                             1 move   | 
cp 6                               2 br     | 
jr nz,.n9                          2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b6                           2 br     | 
ld a,c                             1 move   | 
cp 9                               2 br     | 
jr nz,.n10                         2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b6                           2 br     | 
ld a,c                             1 move   | 
cp 11                              2 br     | 
jr nz,.n11                         2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b6                           2 br     | 
ld a,c                             1 move   | 
cp 2                               2 br     | 
jr nz,.n12                         2 br     | 
ld a,b                             1 move   | 
or b                               1 alu    | 
jr z,.b7                           2 br     | 
ld l,0                             2 const  | 
jr .b3                             2 br     | 
ld l,28                            2 const  | 
jr .b3                             2 br     | 
ld l,30                            2 const  | 
jr .b3                             2 br     | 
ld l,31                            2 const  | 
ld a,l                             1 move   | 
ld (__f_main),a                    3 frame  | 
ld h,0                             2 const  | 
add hl,de                          1 a16    | 
inc bc                             1 a16    | 
ld a,c                             1 move   | 
sub 14                             2 alu    | 
ld a,b                             1 move   | 
sbc a,0                            2 alu    | 
jp po,.s13                         3 br     | 
xor 128                            2 alu    | 
ex de,hl                           1 move   | 
jp m,.b1                           3 br     | 
ex de,hl                           1 move   | 
ret                                1 br     | 
```

### 054_long_math:powmod

```
zxc-rel (344 B)                             | sdcc-os-hi (190 B)
push af                            1 arg    | push ix                            2 arg
push bc                            1 arg    | ld ix,0                            4 frame
push de                            1 arg    | add ix,sp                          2 frame
push hl                            1 arg    | push af                            1 move
ld hl,10                           3 frame  | push af                            1 move
add hl,sp                          1 frame  | ld (ix-4),0x01                     4 frame
ld de,__f_powmod                   3 frame  | xor a,a                            1 alu
ld bc,8                            3 const  | ld (ix-3),a                        3 frame
ldir                               2 ptr    | ld (ix-2),a                        3 frame
pop hl                             1 move   | ld (ix-1),a                        3 frame
pop de                             1 move   | ld c,(ix+10)                       3 frame
pop bc                             1 move   | ld b,(ix+11)                       3 frame
pop af                             1 move   | push bc                            1 arg
ld (__f_powmod+8),hl               3 frame  | ld c,(ix+8)                        3 frame
ld (__f_powmod+10),de              4 frame  | ld b,(ix+9)                        3 frame
ld hl,(__f_powmod+8)               3 frame  | push bc                            1 arg
ld (__zxc_l),hl                    3 help   | call __modulong                    3 help
ld hl,(__f_powmod+10)              3 frame  | pop af                             1 move
ld (__zxc_l+2),hl                  3 help   | pop af                             1 move
ld hl,(__f_powmod+4)               3 frame  | ld a,(ix+7)                        3 frame
ld (__zxc_r),hl                    3 help   | or a,(ix+6)                        3 frame
ld hl,(__f_powmod+6)               3 frame  | or a,(ix+5)                        3 frame
ld (__zxc_r+2),hl                  3 help   | or a,(ix+4)                        3 frame
call __zxc_udiv32                  3 help   | jr z,00105$                        2 br
ld hl,(__zxc_r)                    3 help   | bit 0,(ix+4)                       4 br
ld (__f_powmod+12),hl              3 frame  | jr z,00102$                        2 br
ld hl,(__zxc_r+2)                  3 help   | push hl                            1 arg
ld (__f_powmod+14),hl              3 frame  | push de                            1 arg
ld a,(__f_powmod)                  3 frame  | push hl                            1 arg
cp 0                               2 br     | push de                            1 arg
jr nz,.c1                          2 br     | ld e,(ix-4)                        3 frame
ld a,(__f_powmod+1)                3 frame  | ld d,(ix-3)                        3 frame
cp 0                               2 br     | ld l,(ix-2)                        3 frame
jr nz,.c1                          2 br     | ld h,(ix-1)                        3 frame
ld a,(__f_powmod+2)                3 frame  | call __mullong                     3 help
cp 0                               2 br     | pop af                             1 arg
jr nz,.c1                          2 br     | ex (sp),hl                         1 move
ld a,(__f_powmod+3)                3 frame  | pop iy                             2 move
or a                               1 br     | ld c,e                             1 move
jr z,.e2                           2 br     | ld b,d                             1 move
ld hl,1                            3 const  | pop de                             1 move
ld (__f_powmod+16),hl              3 frame  | pop hl                             1 move
ld hl,0                            3 const  | push hl                            1 arg
ld (__f_powmod+18),hl              3 frame  | push de                            1 arg
jr .b1                             2 br     | push hl                            1 arg
ld hl,1                            3 const  | ld l,(ix+10)                       3 frame
ld (__f_powmod+16),hl              3 frame  | ld h,(ix+11)                       3 frame
ld hl,0                            3 const  | ex (sp),hl                         1 move
ld (__f_powmod+18),hl              3 frame  | push hl                            1 arg
jp .b2                             3 br     | ld l,(ix+8)                        3 frame
ld a,(__f_powmod)                  3 frame  | ld h,(ix+9)                        3 frame
and 1                              2 alu    | ex (sp),hl                         1 move
jr z,.b4                           2 br     | push iy                            2 arg
ld hl,(__f_powmod+16)              3 frame  | pop hl                             1 move
ld (__zxc_l),hl                    3 help   | ld e,c                             1 move
ld hl,(__f_powmod+18)              3 frame  | ld d,b                             1 move
ld (__zxc_l+2),hl                  3 help   | call __modulong                    3 help
ld hl,(__f_powmod+12)              3 frame  | pop af                             1 arg
ld (__zxc_r),hl                    3 help   | pop af                             1 arg
ld hl,(__f_powmod+14)              3 frame  | ld (ix-4),e                        3 frame
ld (__zxc_r+2),hl                  3 help   | ld (ix-3),d                        3 frame
call __zxc_mul32                   3 help   | ld (ix-2),l                        3 frame
ld hl,(__zxc_l)                    3 help   | ld (ix-1),h                        3 frame
ld (__f_powmod+20),hl              3 frame  | pop de                             1 move
ld hl,(__zxc_l+2)                  3 help   | pop hl                             1 move
ld (__f_powmod+22),hl              3 frame  | push hl                            1 arg
ld hl,(__f_powmod+20)              3 frame  | push de                            1 arg
ld (__zxc_l),hl                    3 help   | call __mullong                     3 help
ld hl,(__f_powmod+22)              3 frame  | pop af                             1 arg
ld (__zxc_l+2),hl                  3 help   | pop af                             1 arg
ld hl,(__f_powmod+4)               3 frame  | ld c,(ix+10)                       3 frame
ld (__zxc_r),hl                    3 help   | ld b,(ix+11)                       3 frame
ld hl,(__f_powmod+6)               3 frame  | push bc                            1 arg
ld (__zxc_r+2),hl                  3 help   | ld c,(ix+8)                        3 frame
call __zxc_udiv32                  3 help   | ld b,(ix+9)                        3 frame
ld hl,(__zxc_r)                    3 help   | push bc                            1 arg
ld (__f_powmod+16),hl              3 frame  | call __modulong                    3 help
ld hl,(__zxc_r+2)                  3 help   | pop af                             1 arg
ld (__f_powmod+18),hl              3 frame  | pop af                             1 arg
ld hl,(__f_powmod+12)              3 frame  | srl (ix+7)                         4 frame
ld (__zxc_l),hl                    3 help   | rr (ix+6)                          4 frame
ld hl,(__f_powmod+14)              3 frame  | rr (ix+5)                          4 frame
ld (__zxc_l+2),hl                  3 help   | rr (ix+4)                          4 frame
ld hl,(__f_powmod+12)              3 frame  | jp 00103$                          3 br
ld (__zxc_r),hl                    3 help   | pop de                             1 move
ld hl,(__f_powmod+14)              3 frame  | push de                            1 move
ld (__zxc_r+2),hl                  3 help   | ld l,(ix-2)                        3 frame
call __zxc_mul32                   3 help   | ld h,(ix-1)                        3 frame
ld hl,(__zxc_l)                    3 help   | ld sp,ix                           2 frame
ld (__f_powmod+24),hl              3 frame  | pop ix                             2 frame
ld hl,(__zxc_l+2)                  3 help   | ret                                1 br
ld (__f_powmod+26),hl              3 frame  | 
ld hl,(__f_powmod+24)              3 frame  | 
ld (__zxc_l),hl                    3 help   | 
ld hl,(__f_powmod+26)              3 frame  | 
ld (__zxc_l+2),hl                  3 help   | 
ld hl,(__f_powmod+4)               3 frame  | 
ld (__zxc_r),hl                    3 help   | 
ld hl,(__f_powmod+6)               3 frame  | 
ld (__zxc_r+2),hl                  3 help   | 
call __zxc_udiv32                  3 help   | 
ld hl,(__zxc_r)                    3 help   | 
ld (__f_powmod+12),hl              3 frame  | 
ld hl,(__zxc_r+2)                  3 help   | 
ld (__f_powmod+14),hl              3 frame  | 
ld hl,(__f_powmod)                 3 frame  | 
ld de,(__f_powmod+2)               4 frame  | 
srl d                              2 alu    | 
rr e                               2 alu    | 
rr h                               2 alu    | 
rr l                               2 alu    | 
ld (__f_powmod),hl                 3 frame  | 
ld (__f_powmod+2),de               4 frame  | 
ld a,(__f_powmod)                  3 frame  | 
cp 0                               2 br     | 
jr nz,.c3                          2 br     | 
ld a,(__f_powmod+1)                3 frame  | 
cp 0                               2 br     | 
jr nz,.c3                          2 br     | 
ld a,(__f_powmod+2)                3 frame  | 
cp 0                               2 br     | 
jr nz,.c3                          2 br     | 
ld a,(__f_powmod+3)                3 frame  | 
cp 0                               2 br     | 
jp nz,.b1                          3 br     | 
ld de,(__f_powmod+18)              4 frame  | 
ld hl,(__f_powmod+16)              3 frame  | 
ret                                1 br     | 
```

### 006_shifts:main

```
zxc-rel (533 B)                             | sdcc-os-hi (236 B)
ld a,(_u8)                         3 glob   | call ___sdcc_enter_ix              3 frame
ld (__f_main),a                    3 frame  | dec sp                             1 frame
ld a,(_s8)                         3 glob   | ld hl,0x0000                       3 const
ld hl,(_u16)                       3 glob   | ld c,0x00                          2 const
ld (__f_main+1),hl                 3 frame  | ld e,l                             1 move
ld hl,(_s16)                       3 glob   | ld d,h                             1 move
ld (__f_main+7),hl                 3 frame  | add hl,hl                          1 a16
ld hl,(_u32)                       3 glob   | add hl,de                          1 a16
ld (__f_main+3),hl                 3 frame  | ld b,c                             1 move
ld hl,(_u32+2)                     3 glob   | ld a,(_u8)                         3 glob
ld (__f_main+5),hl                 3 frame  | inc b                              1 alu
ld hl,(_s32)                       3 glob   | jr 00158$                          2 br
ld (__f_main+9),hl                 3 frame  | add a,a                            1 alu
ld hl,(_s32+2)                     3 glob   | djnz 00157$                        2 br
ld (__f_main+11),hl                3 frame  | ld d,0x00                          2 const
ld (__f_main+13),a                 3 frame  | ld e,a                             1 move
ld hl,0                            3 const  | add hl,de                          1 a16
ld (__f_main+14),hl                3 frame  | ld b,c                             1 move
ld (__f_main+16),hl                3 frame  | ld a,(_u8)                         3 glob
ld hl,(__f_main)                   3 frame  | ld e,a                             1 move
ld h,0                             2 const  | inc b                              1 alu
ld (__f_main+18),hl                3 frame  | jr 00160$                          2 br
ld de,(__f_main+16)                4 frame  | srl e                              2 alu
ld a,d                             1 move   | djnz 00159$                        2 br
or d                               1 alu    | ld d,0x00                          2 const
ld a,e                             1 move   | add hl,de                          1 a16
jr z,.k1                           2 br     | ld e,l                             1 move
ld a,255                           2 const  | ld d,h                             1 move
call __zxc_shl16                   3 help   | add hl,hl                          1 a16
ld h,0                             2 const  | add hl,de                          1 a16
ld b,h                             1 move   | ld b,c                             1 move
ld c,l                             1 move   | ld a,(_s8)                         3 glob
ld hl,(__f_main+14)                3 frame  | ld e,a                             1 move
ld d,h                             1 move   | inc b                              1 alu
ld e,l                             1 move   | jr 00162$                          2 br
add hl,hl                          1 a16    | sra e                              2 alu
add hl,de                          1 a16    | djnz 00161$                        2 br
add hl,bc                          1 a16    | ld d,0x00                          2 const
ld (__f_main+20),hl                3 frame  | add hl,de                          1 a16
ld hl,(__f_main+18)                3 frame  | inc c                              1 alu
ld de,(__f_main+16)                4 frame  | ld a,c                             1 move
ld a,d                             1 move   | sub a,0x08                         2 alu
or d                               1 alu    | jr c,00104$                        2 br
ld a,e                             1 move   | ld c,0x00                          2 const
jr z,.k2                           2 br     | ld e,l                             1 move
ld a,255                           2 const  | ld d,h                             1 move
call __zxc_ashr16                  3 help   | add hl,hl                          1 a16
ld a,l                             1 move   | add hl,de                          1 a16
ld l,a                             1 move   | ex de,hl                           1 move
ld h,0                             2 const  | ld b,c                             1 move
ex de,hl                           1 move   | ld hl,(_u16)                       3 glob
ld hl,(__f_main+20)                3 frame  | inc b                              1 alu
add hl,de                          1 a16    | jr 00164$                          2 br
ld a,(__f_main+13)                 3 frame  | add hl,hl                          1 a16
ld d,h                             1 move   | djnz 00163$                        2 br
ld e,l                             1 move   | add hl,de                          1 a16
ld l,a                             1 move   | ex de,hl                           1 move
rla                                1 alu    | ld b,c                             1 move
sbc a,a                            1 alu    | ld hl,(_u16)                       3 glob
ld h,a                             1 move   | inc b                              1 alu
ld (__f_main+22),de                4 frame  | jr 00166$                          2 br
ld (__f_main+24),hl                3 frame  | srl h                              2 alu
ld de,(__f_main+16)                4 frame  | rr l                               2 alu
ld a,d                             1 move   | djnz 00165$                        2 br
or d                               1 alu    | add hl,de                          1 a16
ld a,e                             1 move   | ld e,l                             1 move
jr z,.k3                           2 br     | ld d,h                             1 move
ld a,255                           2 const  | add hl,hl                          1 a16
call __zxc_ashr16                  3 help   | add hl,de                          1 a16
ld h,0                             2 const  | ld b,c                             1 move
ld b,h                             1 move   | ld de,(_s16)                       4 glob
ld c,l                             1 move   | inc b                              1 alu
ld hl,(__f_main+22)                3 frame  | jr 00168$                          2 br
ld d,h                             1 move   | sra d                              2 alu
ld e,l                             1 move   | rr e                               2 alu
add hl,hl                          1 a16    | djnz 00167$                        2 br
add hl,de                          1 a16    | add hl,de                          1 a16
add hl,bc                          1 a16    | inc c                              1 alu
ld de,(__f_main+16)                4 frame  | ld a,c                             1 move
inc de                             1 a16    | sub a,0x10                         2 alu
ld a,e                             1 move   | jr c,00106$                        2 br
sub 8                              2 alu    | ld (ix-1),0x00                     4 frame
ld a,d                             1 move   | ld c,l                             1 move
sbc a,0                            2 alu    | ld b,h                             1 move
jp po,.s4                          3 br     | add hl,hl                          1 a16
xor 128                            2 alu    | add hl,bc                          1 a16
ld (__f_main+14),hl                3 frame  | ex de,hl                           1 move
ld (__f_main+16),de                4 frame  | ld hl,(_u32)                       3 glob
jp m,.b1                           3 br     | ld b,(ix-1)                        3 frame
ld hl,0                            3 const  | inc b                              1 alu
ld (__f_main+26),hl                3 frame  | jr 00170$                          2 br
ld hl,(__f_main+1)                 3 frame  | add hl,hl                          1 a16
ld de,(__f_main+26)                4 frame  | djnz 00169$                        2 br
ld a,d                             1 move   | add hl,de                          1 a16
or d                               1 alu    | ex de,hl                           1 move
ld a,e                             1 move   | ld a,(ix-1)                        3 frame
jr z,.k5                           2 br     | push af                            1 move
ld a,255                           2 const  | ld hl,(_u32)                       3 glob
call __zxc_shl16                   3 help   | ld bc,(_u32 + 2)                   4 glob
ld b,h                             1 move   | pop af                             1 move
ld c,l                             1 move   | inc a                              1 alu
ld hl,(__f_main+14)                3 frame  | jr 00172$                          2 br
ld d,h                             1 move   | srl b                              2 alu
ld e,l                             1 move   | rr c                               2 alu
add hl,hl                          1 a16    | rr h                               2 alu
add hl,de                          1 a16    | rr l                               2 alu
add hl,bc                          1 a16    | dec a                              1 alu
ld (__f_main+28),hl                3 frame  | jr nz,00171$                       2 br
ld hl,(__f_main+1)                 3 frame  | add hl,de                          1 a16
ld de,(__f_main+26)                4 frame  | ld c,l                             1 move
ld a,d                             1 move   | ld b,h                             1 move
or d                               1 alu    | add hl,hl                          1 a16
ld a,e                             1 move   | add hl,bc                          1 a16
jr z,.k6                           2 br     | ex de,hl                           1 move
ld a,255                           2 const  | ld a,(ix-1)                        3 frame
call __zxc_lshr16                  3 help   | push af                            1 move
ex de,hl                           1 move   | ld hl,(_s32)                       3 glob
ld hl,(__f_main+28)                3 frame  | ld bc,(_s32 + 2)                   4 glob
add hl,de                          1 a16    | pop af                             1 move
ld (__f_main+30),hl                3 frame  | inc a                              1 alu
ld hl,(__f_main+7)                 3 frame  | jr 00174$                          2 br
ld de,(__f_main+26)                4 frame  | sra b                              2 alu
ld a,d                             1 move   | rr c                               2 alu
or d                               1 alu    | rr h                               2 alu
ld a,e                             1 move   | rr l                               2 alu
jr z,.k7                           2 br     | dec a                              1 alu
ld a,255                           2 const  | jr nz,00173$                       2 br
call __zxc_ashr16                  3 help   | push hl                            1 move
ld b,h                             1 move   | pop iy                             2 move
ld c,l                             1 move   | add iy,de                          2 a16
ld hl,(__f_main+30)                3 frame  | push iy                            2 move
ld d,h                             1 move   | pop hl                             1 move
ld e,l                             1 move   | add hl,bc                          1 a16
add hl,hl                          1 a16    | inc (ix-1)                         3 frame
add hl,de                          1 a16    | inc (ix-1)                         3 frame
add hl,bc                          1 a16    | inc (ix-1)                         3 frame
ld de,(__f_main+26)                4 frame  | ld a,(ix-1)                        3 frame
inc de                             1 a16    | sub a,0x20                         2 alu
ld a,e                             1 move   | jr c,00108$                        2 br
sub 16                             2 alu    | ex de,hl                           1 move
ld a,d                             1 move   | inc sp                             1 frame
sbc a,0                            2 alu    | pop ix                             2 frame
jp po,.s8                          3 br     | ret                                1 br
xor 128                            2 alu    | 
ld (__f_main+14),hl                3 frame  | 
ld (__f_main+26),de                4 frame  | 
jp m,.b3                           3 br     | 
ld hl,0                            3 const  | 
ld (__f_main+32),hl                3 frame  | 
ld hl,(__f_main+32)                3 frame  | 
ld (__f_main+34),hl                3 frame  | 
ld a,h                             1 move   | 
rla                                1 alu    | 
sbc a,a                            1 alu    | 
ld l,a                             1 move   | 
ld h,a                             1 move   | 
ld (__f_main+36),hl                3 frame  | 
ld a,(__f_main+35)                 3 frame  | 
ld hl,__f_main+36                  3 frame  | 
or (hl)                            1 ptr    | 
ld hl,__f_main+37                  3 frame  | 
or (hl)                            1 ptr    | 
ld a,(__f_main+34)                 3 frame  | 
jr z,.k9                           2 br     | 
ld a,255                           2 const  | 
ld hl,(__f_main+3)                 3 frame  | 
ld de,(__f_main+5)                 4 frame  | 
call __zxc_shl32                   3 help   | 
ld (__f_main+38),hl                3 frame  | 
ld (__f_main+40),de                4 frame  | 
ld hl,(__f_main+38)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+14)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+46),hl                3 frame  | 
ld a,(__f_main+35)                 3 frame  | 
ld hl,__f_main+36                  3 frame  | 
or (hl)                            1 ptr    | 
ld hl,__f_main+37                  3 frame  | 
or (hl)                            1 ptr    | 
ld a,(__f_main+34)                 3 frame  | 
jr z,.k10                          2 br     | 
ld a,255                           2 const  | 
ld hl,(__f_main+3)                 3 frame  | 
ld de,(__f_main+5)                 4 frame  | 
call __zxc_lshr32                  3 help   | 
ld (__f_main+42),hl                3 frame  | 
ld (__f_main+44),de                4 frame  | 
ld hl,(__f_main+42)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+46)                3 frame  | 
add hl,de                          1 a16    | 
ld (__f_main+52),hl                3 frame  | 
ld a,(__f_main+35)                 3 frame  | 
ld hl,__f_main+36                  3 frame  | 
or (hl)                            1 ptr    | 
ld hl,__f_main+37                  3 frame  | 
or (hl)                            1 ptr    | 
ld a,(__f_main+34)                 3 frame  | 
jr z,.k11                          2 br     | 
ld a,255                           2 const  | 
ld hl,(__f_main+9)                 3 frame  | 
ld de,(__f_main+11)                4 frame  | 
call __zxc_ashr32                  3 help   | 
ld (__f_main+48),hl                3 frame  | 
ld (__f_main+50),de                4 frame  | 
ld hl,(__f_main+48)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+52)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+58),hl                3 frame  | 
ld hl,(__f_main+48)                3 frame  | 
ld de,(__f_main+50)                4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+54),hl                3 frame  | 
ld (__f_main+56),de                4 frame  | 
ld hl,(__f_main+54)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+58)                3 frame  | 
add hl,de                          1 a16    | 
ld de,(__f_main+32)                4 frame  | 
inc de                             1 a16    | 
inc de                             1 a16    | 
inc de                             1 a16    | 
ld a,e                             1 move   | 
sub 32                             2 alu    | 
ld a,d                             1 move   | 
sbc a,0                            2 alu    | 
jp po,.s12                         3 br     | 
xor 128                            2 alu    | 
ld (__f_main+14),hl                3 frame  | 
ld (__f_main+32),de                4 frame  | 
jp m,.b5                           3 br     | 
ld hl,(__f_main+14)                3 frame  | 
ret                                1 br     | 
```

### 004_arith32:main

```
zxc-rel (1090 B)                            | sdcc-os-hi (627 B)
ld hl,(_a)                         3 glob   | call ___sdcc_enter_ix              3 frame
ld (__f_main+52),hl                3 frame  | ld hl,-56                          3 arg
ld hl,(_a+2)                       3 glob   | add hl,sp                          1 arg
ld (__f_main+54),hl                3 frame  | ld sp,hl                           1 arg
ld hl,(_b)                         3 glob   | xor a,a                            1 alu
ld (__f_main+56),hl                3 frame  | ld (ix-4),a                        3 frame
ld hl,(_b+2)                       3 glob   | ld (ix-3),a                        3 frame
ld (__f_main+58),hl                3 frame  | ld hl,_b                           3 const
ld hl,(_ua)                        3 glob   | ld a,(_a+0)                        3 glob
ld (__f_main+60),hl                3 frame  | add a,(hl)                         1 ptr
ld hl,(_ua+2)                      3 glob   | inc hl                             1 a16
ld (__f_main+62),hl                3 frame  | ld c,a                             1 move
ld hl,(_ub)                        3 glob   | ld a,(_a+1)                        3 glob
ld (__f_main+64),hl                3 frame  | adc a,(hl)                         1 ptr
ld hl,(_ub+2)                      3 glob   | inc hl                             1 a16
ld (__f_main+66),hl                3 frame  | ld b,a                             1 move
ld hl,(__f_main+52)                3 frame  | ld a,(_a+2)                        3 glob
ld de,(__f_main+56)                4 frame  | adc a,(hl)                         1 ptr
add hl,de                          1 a16    | inc hl                             1 a16
ld (__f_main+68),hl                3 frame  | ld e,a                             1 move
ld hl,(__f_main+54)                3 frame  | ld a,(_a+3)                        3 glob
ld de,(__f_main+58)                4 frame  | adc a,(hl)                         1 ptr
adc hl,de                          2 a16    | ld d,a                             1 move
ld (__f_main+70),hl                3 frame  | inc sp                             1 frame
ld hl,(__f_main+68)                3 frame  | inc sp                             1 frame
ld (__f_main),hl                   3 frame  | push bc                            1 arg
ld hl,(__f_main+70)                3 frame  | ld (ix-54),e                       3 frame
ld (__f_main+2),hl                 3 frame  | ld (ix-53),d                       3 frame
ld hl,(__f_main+52)                3 frame  | ld hl,_b                           3 const
ld de,(__f_main+56)                4 frame  | ld a,(_a+0)                        3 glob
or a                               1 br     | sub a,(hl)                         1 ptr
sbc hl,de                          2 a16    | inc hl                             1 a16
ld (__f_main+72),hl                3 frame  | ld c,a                             1 move
ld hl,(__f_main+54)                3 frame  | ld a,(_a+1)                        3 glob
ld de,(__f_main+58)                4 frame  | sbc a,(hl)                         1 ptr
sbc hl,de                          2 a16    | inc hl                             1 a16
ld (__f_main+74),hl                3 frame  | ld b,a                             1 move
ld hl,(__f_main+72)                3 frame  | ld a,(_a+2)                        3 glob
ld (__f_main+4),hl                 3 frame  | sbc a,(hl)                         1 ptr
ld hl,(__f_main+74)                3 frame  | inc hl                             1 a16
ld (__f_main+6),hl                 3 frame  | ld e,a                             1 move
ld hl,(__f_main+52)                3 frame  | ld a,(_a+3)                        3 glob
ld (__zxc_l),hl                    3 help   | sbc a,(hl)                         1 ptr
ld hl,(__f_main+54)                3 frame  | ld d,a                             1 move
ld (__zxc_l+2),hl                  3 help   | ld (ix-52),c                       3 frame
ld hl,(__f_main+56)                3 frame  | ld (ix-51),b                       3 frame
ld (__zxc_r),hl                    3 help   | ld (ix-50),e                       3 frame
ld hl,(__f_main+58)                3 frame  | ld (ix-49),d                       3 frame
ld (__zxc_r+2),hl                  3 help   | ld hl,(_b + 2)                     3 glob
call __zxc_mul32                   3 help   | push hl                            1 arg
ld hl,(__zxc_l)                    3 help   | ld hl,(_b)                         3 glob
ld (__f_main+76),hl                3 frame  | push hl                            1 arg
ld hl,(__zxc_l+2)                  3 help   | ld de,(_a)                         4 glob
ld (__f_main+78),hl                3 frame  | ld hl,(_a + 2)                     3 glob
ld hl,(__f_main+76)                3 frame  | call __mullong                     3 help
ld (__f_main+8),hl                 3 frame  | pop af                             1 arg
ld hl,(__f_main+78)                3 frame  | pop af                             1 arg
ld (__f_main+10),hl                3 frame  | ld (ix-48),e                       3 frame
ld hl,(__f_main+52)                3 frame  | ld (ix-47),d                       3 frame
ld (__zxc_l),hl                    3 help   | ld (ix-46),l                       3 frame
ld hl,(__f_main+54)                3 frame  | ld (ix-45),h                       3 frame
ld (__zxc_l+2),hl                  3 help   | ld hl,(_b + 2)                     3 glob
ld hl,(__f_main+56)                3 frame  | push hl                            1 arg
ld (__zxc_r),hl                    3 help   | ld hl,(_b)                         3 glob
ld hl,(__f_main+58)                3 frame  | push hl                            1 arg
ld (__zxc_r+2),hl                  3 help   | ld de,(_a)                         4 glob
call __zxc_sdiv32                  3 help   | ld hl,(_a + 2)                     3 glob
ld hl,(__zxc_l)                    3 help   | call __divslong                    3 help
ld (__f_main+80),hl                3 frame  | pop af                             1 arg
ld hl,(__zxc_l+2)                  3 help   | pop af                             1 arg
ld (__f_main+82),hl                3 frame  | ld (ix-44),e                       3 frame
ld hl,(__f_main+80)                3 frame  | ld (ix-43),d                       3 frame
ld (__f_main+12),hl                3 frame  | ld (ix-42),l                       3 frame
ld hl,(__f_main+82)                3 frame  | ld (ix-41),h                       3 frame
ld (__f_main+14),hl                3 frame  | ld hl,(_b + 2)                     3 glob
ld hl,(__f_main+52)                3 frame  | push hl                            1 arg
ld (__zxc_l),hl                    3 help   | ld hl,(_b)                         3 glob
ld hl,(__f_main+54)                3 frame  | push hl                            1 arg
ld (__zxc_l+2),hl                  3 help   | ld de,(_a)                         4 glob
ld hl,(__f_main+56)                3 frame  | ld hl,(_a + 2)                     3 glob
ld (__zxc_r),hl                    3 help   | call __modslong                    3 help
ld hl,(__f_main+58)                3 frame  | pop af                             1 arg
ld (__zxc_r+2),hl                  3 help   | pop af                             1 arg
call __zxc_sdiv32                  3 help   | ld (ix-40),e                       3 frame
ld hl,(__zxc_r)                    3 help   | ld (ix-39),d                       3 frame
ld (__f_main+84),hl                3 frame  | ld (ix-38),l                       3 frame
ld hl,(__zxc_r+2)                  3 help   | ld (ix-37),h                       3 frame
ld (__f_main+86),hl                3 frame  | ld hl,0x0000                       3 const
ld hl,(__f_main+84)                3 frame  | push hl                            1 arg
ld (__f_main+16),hl                3 frame  | ld l,0x03                          2 const
ld hl,(__f_main+86)                3 frame  | push hl                            1 arg
ld (__f_main+18),hl                3 frame  | ld de,(_b)                         4 glob
ld hl,(__f_main+56)                3 frame  | ld hl,(_b + 2)                     3 glob
ld (__zxc_l),hl                    3 help   | call __divslong                    3 help
ld hl,(__f_main+58)                3 frame  | pop af                             1 arg
ld (__zxc_l+2),hl                  3 help   | pop af                             1 arg
ld hl,3                            3 const  | ld (ix-36),e                       3 frame
ld (__zxc_r),hl                    3 help   | ld (ix-35),d                       3 frame
ld hl,0                            3 const  | ld (ix-34),l                       3 frame
ld (__zxc_r+2),hl                  3 help   | ld (ix-33),h                       3 frame
call __zxc_sdiv32                  3 help   | ld hl,0x0000                       3 const
ld hl,(__zxc_l)                    3 help   | push hl                            1 arg
ld (__f_main+88),hl                3 frame  | ld l,0x03                          2 const
ld hl,(__zxc_l+2)                  3 help   | push hl                            1 arg
ld (__f_main+90),hl                3 frame  | ld de,(_b)                         4 glob
ld hl,(__f_main+88)                3 frame  | ld hl,(_b + 2)                     3 glob
ld (__f_main+20),hl                3 frame  | call __modslong                    3 help
ld hl,(__f_main+90)                3 frame  | pop af                             1 arg
ld (__f_main+22),hl                3 frame  | pop af                             1 arg
ld hl,(__f_main+56)                3 frame  | ld (ix-32),e                       3 frame
ld (__zxc_l),hl                    3 help   | ld (ix-31),d                       3 frame
ld hl,(__f_main+58)                3 frame  | ld (ix-30),l                       3 frame
ld (__zxc_l+2),hl                  3 help   | ld (ix-29),h                       3 frame
ld hl,3                            3 const  | ld hl,_a                           3 const
ld (__zxc_r),hl                    3 help   | xor a,a                            1 alu
ld hl,0                            3 const  | sub a,(hl)                         1 ptr
ld (__zxc_r+2),hl                  3 help   | inc hl                             1 a16
call __zxc_sdiv32                  3 help   | ld c,a                             1 move
ld hl,(__zxc_r)                    3 help   | ld a,0x00                          2 const
ld (__f_main+92),hl                3 frame  | sbc a,(hl)                         1 ptr
ld hl,(__zxc_r+2)                  3 help   | inc hl                             1 a16
ld (__f_main+94),hl                3 frame  | ld b,a                             1 move
ld hl,(__f_main+92)                3 frame  | ld a,0x00                          2 const
ld (__f_main+24),hl                3 frame  | sbc a,(hl)                         1 ptr
ld hl,(__f_main+94)                3 frame  | inc hl                             1 a16
ld (__f_main+26),hl                3 frame  | ld e,a                             1 move
ld hl,0                            3 const  | sbc a,a                            1 alu
ld de,(__f_main+52)                4 frame  | sub a,(hl)                         1 ptr
or a                               1 br     | ld d,a                             1 move
sbc hl,de                          2 a16    | ld (ix-28),c                       3 frame
ld (__f_main+96),hl                3 frame  | ld (ix-27),b                       3 frame
ld hl,0                            3 const  | ld (ix-26),e                       3 frame
ld de,(__f_main+54)                4 frame  | ld (ix-25),d                       3 frame
sbc hl,de                          2 a16    | ld hl,_ub                          3 const
ld (__f_main+98),hl                3 frame  | ld a,(_ua+0)                       3 glob
ld hl,(__f_main+96)                3 frame  | add a,(hl)                         1 ptr
ld (__f_main+28),hl                3 frame  | inc hl                             1 a16
ld hl,(__f_main+98)                3 frame  | ld c,a                             1 move
ld (__f_main+30),hl                3 frame  | ld a,(_ua+1)                       3 glob
ld hl,(__f_main+60)                3 frame  | adc a,(hl)                         1 ptr
ld de,(__f_main+64)                4 frame  | inc hl                             1 a16
add hl,de                          1 a16    | ld b,a                             1 move
ld (__f_main+100),hl               3 frame  | ld a,(_ua+2)                       3 glob
ld hl,(__f_main+62)                3 frame  | adc a,(hl)                         1 ptr
ld de,(__f_main+66)                4 frame  | inc hl                             1 a16
adc hl,de                          2 a16    | ld e,a                             1 move
ld (__f_main+102),hl               3 frame  | ld a,(_ua+3)                       3 glob
ld hl,(__f_main+100)               3 frame  | adc a,(hl)                         1 ptr
ld (__f_main+32),hl                3 frame  | ld d,a                             1 move
ld hl,(__f_main+102)               3 frame  | ld (ix-24),c                       3 frame
ld (__f_main+34),hl                3 frame  | ld (ix-23),b                       3 frame
ld hl,(__f_main+60)                3 frame  | ld (ix-22),e                       3 frame
ld de,(__f_main+64)                4 frame  | ld (ix-21),d                       3 frame
or a                               1 br     | ld hl,_ub                          3 const
sbc hl,de                          2 a16    | ld a,(_ua+0)                       3 glob
ld (__f_main+104),hl               3 frame  | sub a,(hl)                         1 ptr
ld hl,(__f_main+62)                3 frame  | inc hl                             1 a16
ld de,(__f_main+66)                4 frame  | ld c,a                             1 move
sbc hl,de                          2 a16    | ld a,(_ua+1)                       3 glob
ld (__f_main+106),hl               3 frame  | sbc a,(hl)                         1 ptr
ld hl,(__f_main+104)               3 frame  | inc hl                             1 a16
ld (__f_main+36),hl                3 frame  | ld b,a                             1 move
ld hl,(__f_main+106)               3 frame  | ld a,(_ua+2)                       3 glob
ld (__f_main+38),hl                3 frame  | sbc a,(hl)                         1 ptr
ld hl,(__f_main+60)                3 frame  | inc hl                             1 a16
ld (__zxc_l),hl                    3 help   | ld e,a                             1 move
ld hl,(__f_main+62)                3 frame  | ld a,(_ua+3)                       3 glob
ld (__zxc_l+2),hl                  3 help   | sbc a,(hl)                         1 ptr
ld hl,(__f_main+64)                3 frame  | ld d,a                             1 move
ld (__zxc_r),hl                    3 help   | ld (ix-20),c                       3 frame
ld hl,(__f_main+66)                3 frame  | ld (ix-19),b                       3 frame
ld (__zxc_r+2),hl                  3 help   | ld (ix-18),e                       3 frame
call __zxc_mul32                   3 help   | ld (ix-17),d                       3 frame
ld hl,(__zxc_l)                    3 help   | ld hl,(_ub + 2)                    3 glob
ld (__f_main+108),hl               3 frame  | push hl                            1 arg
ld hl,(__zxc_l+2)                  3 help   | ld hl,(_ub)                        3 glob
ld (__f_main+110),hl               3 frame  | push hl                            1 arg
ld hl,(__f_main+108)               3 frame  | ld de,(_ua)                        4 glob
ld (__f_main+40),hl                3 frame  | ld hl,(_ua + 2)                    3 glob
ld hl,(__f_main+110)               3 frame  | call __mullong                     3 help
ld (__f_main+42),hl                3 frame  | pop af                             1 arg
ld hl,(__f_main+60)                3 frame  | pop af                             1 arg
ld (__zxc_l),hl                    3 help   | ld (ix-16),e                       3 frame
ld hl,(__f_main+62)                3 frame  | ld (ix-15),d                       3 frame
ld (__zxc_l+2),hl                  3 help   | ld (ix-14),l                       3 frame
ld hl,(__f_main+64)                3 frame  | ld (ix-13),h                       3 frame
ld (__zxc_r),hl                    3 help   | ld hl,(_ub + 2)                    3 glob
ld hl,(__f_main+66)                3 frame  | push hl                            1 arg
ld (__zxc_r+2),hl                  3 help   | ld hl,(_ub)                        3 glob
call __zxc_udiv32                  3 help   | push hl                            1 arg
ld hl,(__zxc_l)                    3 help   | ld de,(_ua)                        4 glob
ld (__f_main+112),hl               3 frame  | ld hl,(_ua + 2)                    3 glob
ld hl,(__zxc_l+2)                  3 help   | call __divulong                    3 help
ld (__f_main+114),hl               3 frame  | pop af                             1 arg
ld hl,(__f_main+112)               3 frame  | pop af                             1 arg
ld (__f_main+44),hl                3 frame  | ld (ix-12),e                       3 frame
ld hl,(__f_main+114)               3 frame  | ld (ix-11),d                       3 frame
ld (__f_main+46),hl                3 frame  | ld (ix-10),l                       3 frame
ld hl,(__f_main+60)                3 frame  | ld (ix-9),h                        3 frame
ld (__zxc_l),hl                    3 help   | ld hl,(_ub + 2)                    3 glob
ld hl,(__f_main+62)                3 frame  | push hl                            1 arg
ld (__zxc_l+2),hl                  3 help   | ld hl,(_ub)                        3 glob
ld hl,(__f_main+64)                3 frame  | push hl                            1 arg
ld (__zxc_r),hl                    3 help   | ld de,(_ua)                        4 glob
ld hl,(__f_main+66)                3 frame  | ld hl,(_ua + 2)                    3 glob
ld (__zxc_r+2),hl                  3 help   | call __modulong                    3 help
call __zxc_udiv32                  3 help   | pop af                             1 arg
ld hl,(__zxc_r)                    3 help   | pop af                             1 arg
ld (__f_main+116),hl               3 frame  | ld (ix-8),e                        3 frame
ld hl,(__zxc_r+2)                  3 help   | ld (ix-7),d                        3 frame
ld (__f_main+118),hl               3 frame  | ld (ix-6),l                        3 frame
ld hl,(__f_main+116)               3 frame  | ld (ix-5),h                        3 frame
ld (__f_main+48),hl                3 frame  | xor a,a                            1 alu
ld hl,(__f_main+118)               3 frame  | ld (ix-2),a                        3 frame
ld (__f_main+50),hl                3 frame  | ld (ix-1),a                        3 frame
ld bc,0                            3 const  | ld c,(ix-4)                        3 frame
ld de,0                            3 const  | ld b,(ix-3)                        3 frame
ex de,hl                           1 move   | ld l,c                             1 move
ld d,h                             1 move   | ld h,b                             1 move
ld e,l                             1 move   | add hl,hl                          1 a16
add hl,hl                          1 a16    | add hl,bc                          1 a16
add hl,hl                          1 a16    | add hl,hl                          1 a16
ex de,hl                           1 move   | add hl,bc                          1 a16
ld (__f_main+120),hl               3 frame  | add hl,hl                          1 a16
ld hl,__f_main                     3 frame  | add hl,bc                          1 a16
add hl,de                          1 a16    | add hl,hl                          1 a16
ld (__f_main+126),de               4 frame  | add hl,bc                          1 a16
ld (__f_main+128),bc               4 frame  | ld c,l                             1 move
ld de,__f_main+122                 3 frame  | ld b,h                             1 move
ld bc,4                            3 const  | ld l,(ix-2)                        3 frame
ldi                                2 ptr    | ld h,0x00                          2 const
ldi                                2 ptr    | add hl,hl                          1 a16
ldi                                2 ptr    | add hl,hl                          1 a16
ldi                                2 ptr    | ex de,hl                           1 move
ld hl,(__f_main+122)               3 frame  | ld hl,0                            3 frame
ld d,h                             1 move   | add hl,sp                          1 frame
ld e,l                             1 move   | add hl,de                          1 a16
ld hl,(__f_main+128)               3 frame  | ld e,(hl)                          1 ptr
ld b,d                             1 move   | inc hl                             1 a16
ld c,e                             1 move   | ld d,(hl)                          1 ptr
ld d,h                             1 move   | inc hl                             1 a16
ld e,l                             1 move   | inc hl                             1 a16
add hl,hl                          1 a16    | ld a,(hl)                          1 ptr
add hl,de                          1 a16    | dec hl                             1 a16
add hl,hl                          1 a16    | ld l,(hl)                          1 ptr
add hl,de                          1 a16    | ld h,a                             1 move
add hl,hl                          1 a16    | ld (ix-4),e                        3 frame
add hl,de                          1 a16    | ld (ix-3),d                        3 frame
add hl,hl                          1 a16    | ld a,c                             1 move
add hl,de                          1 a16    | add a,(ix-4)                       3 frame
add hl,bc                          1 a16    | ld c,a                             1 move
ld d,h                             1 move   | ld a,b                             1 move
ld e,l                             1 move   | adc a,(ix-3)                       3 frame
ld hl,__f_main                     3 frame  | ld b,a                             1 move
ld b,d                             1 move   | add hl,bc                          1 a16
ld c,e                             1 move   | ld (ix-4),l                        3 frame
ld de,(__f_main+126)               4 frame  | ld (ix-3),h                        3 frame
add hl,de                          1 a16    | inc (ix-2)                         3 frame
ld (__f_main+134),bc               4 frame  | ld a,(ix-2)                        3 frame
ld de,__f_main+130                 3 frame  | sub a,0x08                         2 alu
ld bc,4                            3 const  | jr c,00103$                        2 br
ldi                                2 ptr    | ld bc,0x0000                       3 const
ldi                                2 ptr    | ld e,(ix-4)                        3 frame
ldi                                2 ptr    | ld d,(ix-3)                        3 frame
ldi                                2 ptr    | ld l,e                             1 move
ld hl,(__f_main+130)               3 frame  | ld h,d                             1 move
ld de,(__f_main+132)               4 frame  | add hl,hl                          1 a16
ex de,hl                           1 move   | add hl,de                          1 a16
ld d,0                             2 const  | add hl,hl                          1 a16
ld e,0                             2 const  | add hl,de                          1 a16
ld (__f_main+136),hl               3 frame  | add hl,hl                          1 a16
ld (__f_main+138),de               4 frame  | add hl,de                          1 a16
ld hl,(__f_main+136)               3 frame  | add hl,hl                          1 a16
ex de,hl                           1 move   | add hl,de                          1 a16
ld hl,(__f_main+134)               3 frame  | ex de,hl                           1 move
add hl,de                          1 a16    | ld l,c                             1 move
ld de,(__f_main+120)               4 frame  | ld h,b                             1 move
inc de                             1 a16    | add hl,hl                          1 a16
ld a,e                             1 move   | add hl,hl                          1 a16
sub 8                              2 alu    | ld iy,32                           4 frame
ld a,d                             1 move   | add iy,sp                          2 frame
sbc a,0                            2 alu    | push bc                            1 move
jp po,.s1                          3 br     | ld c,l                             1 move
xor 128                            2 alu    | ld b,h                             1 move
ld b,h                             1 move   | add iy,bc                          2 a16
ld c,l                             1 move   | pop bc                             1 move
jp m,.b1                           3 br     | ld a,(iy+0)                        3 frame
ld hl,(__f_main+32)                3 frame  | ld (ix-4),a                        3 frame
ld (__f_main+140),hl               3 frame  | ld a,(iy+1)                        3 frame
ld hl,(__f_main+34)                3 frame  | ld (ix-3),a                        3 frame
ld (__f_main+142),hl               3 frame  | ld a,(iy+2)                        3 frame
ld hl,(__f_main+140)               3 frame  | ld (ix-2),a                        3 frame
ld d,h                             1 move   | ld a,(iy+3)                        3 frame
ld e,l                             1 move   | ld (ix-1),a                        3 frame
ld h,b                             1 move   | ld l,(ix-4)                        3 frame
ld l,c                             1 move   | ld h,(ix-3)                        3 frame
ld (__f_main+144),de               4 frame  | add hl,de                          1 a16
ld d,b                             1 move   | ld e,(ix-2)                        3 frame
ld e,c                             1 move   | ld d,(ix-1)                        3 frame
add hl,hl                          1 a16    | add hl,de                          1 a16
add hl,de                          1 a16    | ld (ix-4),l                        3 frame
add hl,hl                          1 a16    | ld (ix-3),h                        3 frame
add hl,de                          1 a16    | inc bc                             1 a16
add hl,hl                          1 a16    | ld a,c                             1 move
add hl,de                          1 a16    | sub a,0x05                         2 alu
add hl,hl                          1 a16    | jr c,00105$                        2 br
add hl,de                          1 a16    | ld e,(ix-4)                        3 frame
ld de,(__f_main+144)               4 frame  | ld d,(ix-3)                        3 frame
add hl,de                          1 a16    | ld sp,ix                           2 frame
ld (__f_main+150),hl               3 frame  | pop ix                             2 frame
ld hl,(__f_main+140)               3 frame  | ret                                1 br
ld de,(__f_main+142)               4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+146),hl               3 frame  | 
ld (__f_main+148),de               4 frame  | 
ld hl,(__f_main+146)               3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+150)               3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+36)                3 frame  | 
ld (__f_main+152),hl               3 frame  | 
ld hl,(__f_main+38)                3 frame  | 
ld (__f_main+154),hl               3 frame  | 
ld hl,(__f_main+152)               3 frame  | 
ex de,hl                           1 move   | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+160),hl               3 frame  | 
ld hl,(__f_main+152)               3 frame  | 
ld de,(__f_main+154)               4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+156),hl               3 frame  | 
ld (__f_main+158),de               4 frame  | 
ld hl,(__f_main+156)               3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+160)               3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+40)                3 frame  | 
ld (__f_main+162),hl               3 frame  | 
ld hl,(__f_main+42)                3 frame  | 
ld (__f_main+164),hl               3 frame  | 
ld hl,(__f_main+162)               3 frame  | 
ex de,hl                           1 move   | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+170),hl               3 frame  | 
ld hl,(__f_main+162)               3 frame  | 
ld de,(__f_main+164)               4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+166),hl               3 frame  | 
ld (__f_main+168),de               4 frame  | 
ld hl,(__f_main+166)               3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+170)               3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+44)                3 frame  | 
ld (__f_main+172),hl               3 frame  | 
ld hl,(__f_main+46)                3 frame  | 
ld (__f_main+174),hl               3 frame  | 
ld hl,(__f_main+172)               3 frame  | 
ex de,hl                           1 move   | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+180),hl               3 frame  | 
ld hl,(__f_main+172)               3 frame  | 
ld de,(__f_main+174)               4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+176),hl               3 frame  | 
ld (__f_main+178),de               4 frame  | 
ld hl,(__f_main+176)               3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+180)               3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+48)                3 frame  | 
ld (__f_main+182),hl               3 frame  | 
ld hl,(__f_main+50)                3 frame  | 
ld (__f_main+184),hl               3 frame  | 
ld hl,(__f_main+182)               3 frame  | 
ex de,hl                           1 move   | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+190),hl               3 frame  | 
ld hl,(__f_main+182)               3 frame  | 
ld de,(__f_main+184)               4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+186),hl               3 frame  | 
ld (__f_main+188),de               4 frame  | 
ld hl,(__f_main+186)               3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+190)               3 frame  | 
add hl,de                          1 a16    | 
ret                                1 br     | 
```

### 005_bitwise:main

```
zxc-rel (359 B)                             | sdcc-os-hi (142 B)
ld a,(_b8)                         3 glob   | ld a,(_b8)                         3 glob
ld hl,(_b16)                       3 glob   | and a,0x0f                         2 alu
ld d,h                             1 move   | ld e,a                             1 move
ld e,l                             1 move   | ld a,(_b8)                         3 glob
ld hl,(_b32)                       3 glob   | or a,0x5a                          2 alu
ld (__f_main),hl                   3 frame  | ld b,0x00                          2 const
ld hl,(_b32+2)                     3 glob   | add a,a                            1 alu
ld (__f_main+2),hl                 3 frame  | rl b                               2 alu
ld b,a                             1 move   | xor a,e                            1 alu
and 15                             2 alu    | ld c,a                             1 move
ld l,a                             1 move   | ld a,(_b8+0)                       3 glob
ld h,0                             2 const  | cpl                                1 alu
ld (__f_main+4),hl                 3 frame  | ld l,a                             1 move
ld l,b                             1 move   | ld h,0x00                          2 const
ld a,b                             1 move   | add hl,hl                          1 a16
or 90                              2 alu    | add hl,hl                          1 a16
ld (__f_main+6),hl                 3 frame  | ld a,l                             1 move
ld l,a                             1 move   | xor a,c                            1 alu
add hl,hl                          1 a16    | ld c,a                             1 move
ex de,hl                           1 move   | ld a,h                             1 move
ld (__f_main+8),hl                 3 frame  | xor a,b                            1 alu
ld hl,(__f_main+4)                 3 frame  | ld b,a                             1 move
ld a,h                             1 move   | ld a,(_b8+0)                       3 glob
xor d                              1 alu    | cpl                                1 alu
ld h,a                             1 move   | ld e,0x00                          2 const
ld a,l                             1 move   | xor a,c                            1 alu
xor e                              1 alu    | ld c,a                             1 move
ld l,a                             1 move   | ld a,e                             1 move
ld a,b                             1 move   | xor a,b                            1 alu
cpl                                1 alu    | ld hl,(_b16)                       3 glob
ld d,h                             1 move   | ld d,h                             1 move
ld e,l                             1 move   | xor a,d                            1 alu
ld l,a                             1 move   | ld b,a                             1 move
ld h,0                             2 const  | ld a,l                             1 move
add hl,hl                          1 a16    | or a,0x01                          2 alu
add hl,hl                          1 a16    | ld d,a                             1 move
ex de,hl                           1 move   | ld a,h                             1 move
ld a,h                             1 move   | or a,0x80                          2 alu
xor d                              1 alu    | ld e,a                             1 move
ld h,a                             1 move   | ld a,d                             1 move
ld a,l                             1 move   | xor a,c                            1 alu
xor e                              1 alu    | ld c,a                             1 move
ld l,a                             1 move   | ld a,e                             1 move
ld d,h                             1 move   | xor a,b                            1 alu
ld e,a                             1 move   | ld b,a                             1 move
ld hl,(__f_main+6)                 3 frame  | ld a,l                             1 move
ld a,h                             1 move   | cpl                                1 alu
cpl                                1 alu    | ld l,a                             1 move
ld a,l                             1 move   | ld a,h                             1 move
cpl                                1 alu    | cpl                                1 alu
ld l,a                             1 move   | ld h,a                             1 move
ld a,l                             1 move   | add hl,bc                          1 a16
ld l,a                             1 move   | ld a,(_b16+0)                      3 glob
ld h,0                             2 const  | cpl                                1 alu
ex de,hl                           1 move   | ld c,a                             1 move
ld a,h                             1 move   | ld a,(_b16+1)                      3 glob
xor d                              1 alu    | cpl                                1 alu
ld h,a                             1 move   | ld b,a                             1 move
ld a,l                             1 move   | add hl,bc                          1 a16
xor e                              1 alu    | ex de,hl                           1 move
ld l,a                             1 move   | ld hl,(_b32 + 2)                   3 glob
ld de,(__f_main+8)                 4 frame  | add hl,de                          1 a16
ld e,0                             2 const  | ex de,hl                           1 move
ld a,h                             1 move   | ld hl,(_b32)                       3 glob
xor d                              1 alu    | ld a,l                             1 move
ld h,a                             1 move   | or a,0x11                          2 alu
ld a,l                             1 move   | ld l,a                             1 move
xor e                              1 alu    | add hl,de                          1 a16
ld l,a                             1 move   | ld a,(_b32+1)                      3 glob
ld de,(__f_main+8)                 4 frame  | xor a,0x56                         2 alu
ld a,d                             1 move   | ld d,a                             1 move
or 128                             2 alu    | ld a,(_b32+2)                      3 glob
ld d,a                             1 move   | xor a,0x34                         2 alu
ld a,e                             1 move   | ld b,a                             1 move
or 1                               2 alu    | ld c,d                             1 move
ld e,a                             1 move   | add hl,bc                          1 a16
ld a,h                             1 move   | ld a,(_b32+0)                      3 glob
xor d                              1 alu    | cpl                                1 alu
ld h,a                             1 move   | ld a,(_b32+1)                      3 glob
ld a,l                             1 move   | cpl                                1 alu
xor e                              1 alu    | ld a,(_b32+2)                      3 glob
ld l,a                             1 move   | cpl                                1 alu
ld de,(__f_main+8)                 4 frame  | ld c,a                             1 move
ld a,d                             1 move   | ld a,(_b32+3)                      3 glob
cpl                                1 alu    | cpl                                1 alu
ld d,a                             1 move   | ld b,a                             1 move
ld a,e                             1 move   | ld de,0x0000                       3 const
cpl                                1 alu    | ld a,0x04                          2 const
ld e,a                             1 move   | srl b                              2 alu
add hl,de                          1 a16    | rr c                               2 alu
ld d,h                             1 move   | dec a                              1 alu
ld e,l                             1 move   | jr nz,00104$                       2 br
ld hl,(__f_main+8)                 3 frame  | add hl,bc                          1 a16
ld a,h                             1 move   | ex de,hl                           1 move
cpl                                1 alu    | ret                                1 br
ld h,a                             1 move   | 
ld a,l                             1 move   | 
cpl                                1 alu    | 
ld l,a                             1 move   | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld a,(__f_main)                    3 frame  | 
and 0                              2 alu    | 
ld (__f_main+10),a                 3 frame  | 
ld a,(__f_main+1)                  3 frame  | 
and 0                              2 alu    | 
ld (__f_main+11),a                 3 frame  | 
ld a,(__f_main+2)                  3 frame  | 
and 255                            2 alu    | 
ld (__f_main+12),a                 3 frame  | 
ld a,(__f_main+3)                  3 frame  | 
and 255                            2 alu    | 
ld (__f_main+13),a                 3 frame  | 
ld (__f_main+18),de                4 frame  | 
ld hl,(__f_main+10)                3 frame  | 
ld de,(__f_main+12)                4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
ld (__f_main+14),hl                3 frame  | 
ld (__f_main+16),de                4 frame  | 
ld hl,(__f_main+14)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+18)                3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main)                   3 frame  | 
ld a,l                             1 move   | 
or 17                              2 alu    | 
ld l,a                             1 move   | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld a,(__f_main)                    3 frame  | 
xor 120                            2 alu    | 
ld (__f_main+20),a                 3 frame  | 
ld a,(__f_main+1)                  3 frame  | 
xor 86                             2 alu    | 
ld (__f_main+21),a                 3 frame  | 
ld a,(__f_main+2)                  3 frame  | 
xor 52                             2 alu    | 
ld (__f_main+22),a                 3 frame  | 
ld a,(__f_main+3)                  3 frame  | 
xor 18                             2 alu    | 
ld (__f_main+23),a                 3 frame  | 
ld (__f_main+28),de                4 frame  | 
ld hl,(__f_main+20)                3 frame  | 
ld de,(__f_main+22)                4 frame  | 
ld l,h                             1 move   | 
ld h,e                             1 move   | 
ld e,d                             1 move   | 
ld d,0                             2 const  | 
ld (__f_main+24),hl                3 frame  | 
ld (__f_main+26),de                4 frame  | 
ld hl,(__f_main+24)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+28)                3 frame  | 
add hl,de                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld a,(__f_main)                    3 frame  | 
cpl                                1 alu    | 
ld (__f_main+30),a                 3 frame  | 
ld a,(__f_main+1)                  3 frame  | 
cpl                                1 alu    | 
ld (__f_main+31),a                 3 frame  | 
ld a,(__f_main+2)                  3 frame  | 
cpl                                1 alu    | 
ld (__f_main+32),a                 3 frame  | 
ld a,(__f_main+3)                  3 frame  | 
cpl                                1 alu    | 
ld (__f_main+33),a                 3 frame  | 
ld (__f_main+38),de                4 frame  | 
ld hl,(__f_main+30)                3 frame  | 
ld de,(__f_main+32)                4 frame  | 
ex de,hl                           1 move   | 
ld d,0                             2 const  | 
ld e,0                             2 const  | 
srl h                              2 alu    | 
rr l                               2 alu    | 
srl h                              2 alu    | 
rr l                               2 alu    | 
srl h                              2 alu    | 
rr l                               2 alu    | 
srl h                              2 alu    | 
rr l                               2 alu    | 
ld (__f_main+34),hl                3 frame  | 
ld (__f_main+36),de                4 frame  | 
ld hl,(__f_main+34)                3 frame  | 
ex de,hl                           1 move   | 
ld hl,(__f_main+38)                3 frame  | 
add hl,de                          1 a16    | 
ret                                1 br     | 
```

### 068_div_mod_signs:main

```
zxc-rel (545 B)                             | sdcc-os-hi (376 B)
ld bc,8                            3 const  | call ___sdcc_enter_ix              3 frame
ld de,__init1_0                    3 const  | ld hl,-28                          3 arg
ld hl,__f_main                     3 frame  | add hl,sp                          1 arg
call __zxc_memcpy                  3 help   | ld sp,hl                           1 arg
ld bc,8                            3 const  | ld (ix-28),0x11                    4 frame
ld de,__init1_1                    3 const  | ld (ix-27),0                       4 frame
ld hl,__f_main+8                   3 frame  | ld (ix-26),0xef                    4 frame
call __zxc_memcpy                  3 help   | ld (ix-25),0xff                    4 frame
ld hl,31072                        3 const  | ld (ix-24),0x11                    4 frame
ld (__f_main+16),hl                3 frame  | ld (ix-23),0                       4 frame
ld hl,65534                        3 const  | ld (ix-22),0xef                    4 frame
ld (__f_main+18),hl                3 frame  | ld (ix-21),0xff                    4 frame
ld hl,34464                        3 const  | ld (ix-20),0x05                    4 frame
ld (__f_main+20),hl                3 frame  | ld (ix-19),0                       4 frame
ld hl,1                            3 const  | ld (ix-18),0x05                    4 frame
ld (__f_main+22),hl                3 frame  | xor a,a                            1 alu
ld bc,0                            3 const  | ld (ix-17),a                       3 frame
ld de,0                            3 const  | ld (ix-16),0xfb                    4 frame
ex de,hl                           1 move   | ld (ix-15),0xff                    4 frame
ld d,h                             1 move   | ld (ix-14),0xfb                    4 frame
ld e,l                             1 move   | ld (ix-13),0xff                    4 frame
add hl,hl                          1 a16    | ld (ix-12),0x60                    4 frame
ex de,hl                           1 move   | ld (ix-11),0x79                    4 frame
ld (__f_main+24),hl                3 frame  | ld (ix-10),0xfe                    4 frame
ld hl,__f_main                     3 frame  | ld (ix-9),0xff                     4 frame
add hl,de                          1 a16    | ld (ix-8),0xa0                     4 frame
ld a,(hl)                          1 ptr    | ld (ix-7),0x86                     4 frame
inc hl                             1 a16    | ld (ix-6),0x01                     4 frame
ld h,(hl)                          1 ptr    | ld (ix-5),0                        4 frame
ld l,a                             1 move   | ld hl,0x0000                       3 const
ld (__f_main+26),hl                3 frame  | xor a,a                            1 alu
ld hl,__f_main+8                   3 frame  | ld (ix-2),a                        3 frame
add hl,de                          1 a16    | ld (ix-1),a                        3 frame
ld a,(hl)                          1 ptr    | ld c,l                             1 move
inc hl                             1 a16    | ld b,h                             1 move
ld h,(hl)                          1 ptr    | add hl,hl                          1 a16
ld l,a                             1 move   | add hl,bc                          1 a16
ld (__f_main+28),hl                3 frame  | add hl,hl                          1 a16
ld (__f_main+30),bc                4 frame  | add hl,bc                          1 a16
ld (__f_main+32),de                4 frame  | add hl,hl                          1 a16
ex de,hl                           1 move   | add hl,bc                          1 a16
ld hl,(__f_main+26)                3 frame  | add hl,hl                          1 a16
call __zxc_sdiv16                  3 help   | add hl,bc                          1 a16
ld d,h                             1 move   | ld c,l                             1 move
ld e,l                             1 move   | ld b,h                             1 move
ld hl,(__f_main+30)                3 frame  | ld l,(ix-2)                        3 frame
ld b,d                             1 move   | ld h,0x00                          2 const
ld c,e                             1 move   | add hl,hl                          1 a16
ld d,h                             1 move   | ex de,hl                           1 move
ld e,l                             1 move   | ld iy,0                            4 frame
add hl,hl                          1 a16    | add iy,sp                          2 frame
add hl,de                          1 a16    | add iy,de                          2 a16
add hl,hl                          1 a16    | ld a,(iy+0)                        3 frame
add hl,de                          1 a16    | ld (ix-4),a                        3 frame
add hl,hl                          1 a16    | ld a,(iy+1)                        3 frame
add hl,de                          1 a16    | ld (ix-3),a                        3 frame
add hl,hl                          1 a16    | ld hl,8                            3 frame
add hl,de                          1 a16    | add hl,sp                          1 frame
add hl,bc                          1 a16    | add hl,de                          1 a16
ld d,h                             1 move   | ld e,(hl)                          1 ptr
ld e,l                             1 move   | inc hl                             1 a16
ld hl,__f_main                     3 frame  | ld d,(hl)                          1 ptr
ld b,d                             1 move   | push bc                            1 arg
ld c,e                             1 move   | push de                            1 arg
ld de,(__f_main+32)                4 frame  | ld l,(ix-4)                        3 frame
add hl,de                          1 a16    | ld h,(ix-3)                        3 frame
ld a,(hl)                          1 ptr    | call __divsint                     3 help
inc hl                             1 a16    | ex de,hl                           1 move
ld h,(hl)                          1 ptr    | pop de                             1 move
ld l,a                             1 move   | pop bc                             1 move
ld (__f_main+34),hl                3 frame  | add hl,bc                          1 a16
ld hl,__f_main+8                   3 frame  | ld c,l                             1 move
add hl,de                          1 a16    | ld b,h                             1 move
ld a,(hl)                          1 ptr    | add hl,hl                          1 a16
inc hl                             1 a16    | add hl,bc                          1 a16
ld h,(hl)                          1 ptr    | add hl,hl                          1 a16
ld l,a                             1 move   | add hl,bc                          1 a16
ld (__f_main+36),hl                3 frame  | add hl,hl                          1 a16
ld (__f_main+38),bc                4 frame  | add hl,bc                          1 a16
ex de,hl                           1 move   | add hl,hl                          1 a16
ld hl,(__f_main+34)                3 frame  | add hl,bc                          1 a16
call __zxc_sdiv16                  3 help   | push hl                            1 arg
ld hl,(__f_main+38)                3 frame  | push de                            1 arg
ld b,d                             1 move   | ld l,(ix-4)                        3 frame
ld c,e                             1 move   | ld h,(ix-3)                        3 frame
ld d,h                             1 move   | call __modsint                     3 help
ld e,l                             1 move   | ld c,e                             1 move
add hl,hl                          1 a16    | ld b,d                             1 move
add hl,de                          1 a16    | pop de                             1 move
add hl,hl                          1 a16    | pop hl                             1 move
add hl,de                          1 a16    | add hl,bc                          1 a16
add hl,hl                          1 a16    | ld c,l                             1 move
add hl,de                          1 a16    | ld b,h                             1 move
add hl,hl                          1 a16    | add hl,hl                          1 a16
add hl,de                          1 a16    | add hl,bc                          1 a16
add hl,bc                          1 a16    | add hl,hl                          1 a16
ld d,h                             1 move   | add hl,bc                          1 a16
ld e,l                             1 move   | add hl,hl                          1 a16
ld hl,__f_main                     3 frame  | add hl,bc                          1 a16
ld b,d                             1 move   | add hl,hl                          1 a16
ld c,e                             1 move   | add hl,bc                          1 a16
ld de,(__f_main+32)                4 frame  | ld c,l                             1 move
add hl,de                          1 a16    | ld b,h                             1 move
ld a,(hl)                          1 ptr    | ld a,(ix-4)                        3 frame
inc hl                             1 a16    | push bc                            1 move
ld l,a                             1 move   | ld l,e                             1 move
ld a,l                             1 move   | call __divschar                    3 help
ld hl,__f_main+8                   3 frame  | pop bc                             1 move
add hl,de                          1 a16    | ex de,hl                           1 move
ld d,a                             1 move   | add hl,bc                          1 a16
ld a,(hl)                          1 ptr    | inc (ix-2)                         3 frame
inc hl                             1 a16    | ld a,(ix-2)                        3 frame
ld l,a                             1 move   | sub a,0x04                         2 alu
ld a,l                             1 move   | jr c,00103$                        2 br
ld l,a                             1 move   | ld bc,0x0000                       3 const
rla                                1 alu    | ld e,l                             1 move
sbc a,a                            1 alu    | ld d,h                             1 move
ld h,a                             1 move   | add hl,hl                          1 a16
ld a,d                             1 move   | add hl,de                          1 a16
ld (__f_main+40),hl                3 frame  | add hl,hl                          1 a16
ld l,d                             1 move   | add hl,de                          1 a16
rla                                1 alu    | add hl,hl                          1 a16
sbc a,a                            1 alu    | add hl,de                          1 a16
ld h,a                             1 move   | add hl,hl                          1 a16
ld (__f_main+42),bc                4 frame  | add hl,de                          1 a16
ld (__f_main+44),hl                3 frame  | ex de,hl                           1 move
ld de,(__f_main+40)                4 frame  | ld l,c                             1 move
call __zxc_sdiv16                  3 help   | ld h,b                             1 move
ld d,h                             1 move   | add hl,hl                          1 a16
ld e,l                             1 move   | add hl,hl                          1 a16
ld hl,(__f_main+42)                3 frame  | ld iy,16                           4 frame
ld b,d                             1 move   | add iy,sp                          2 frame
ld c,e                             1 move   | push bc                            1 arg
ld d,h                             1 move   | ld c,l                             1 move
ld e,l                             1 move   | ld b,h                             1 move
add hl,hl                          1 a16    | add iy,bc                          2 a16
add hl,de                          1 a16    | pop bc                             1 move
add hl,hl                          1 a16    | ld a,(iy+0)                        3 frame
add hl,de                          1 a16    | ld (ix-4),a                        3 frame
add hl,hl                          1 a16    | ld a,(iy+1)                        3 frame
add hl,de                          1 a16    | ld (ix-3),a                        3 frame
add hl,hl                          1 a16    | ld a,(iy+2)                        3 frame
add hl,de                          1 a16    | ld (ix-2),a                        3 frame
add hl,bc                          1 a16    | ld a,(iy+3)                        3 frame
ld de,(__f_main+24)                4 frame  | ld (ix-1),a                        3 frame
inc de                             1 a16    | push bc                            1 arg
ld a,e                             1 move   | push de                            1 arg
sub 4                              2 alu    | ld hl,0xffff                       3 const
ld a,d                             1 move   | push hl                            1 arg
sbc a,0                            2 alu    | ld l,0xf9                          2 const
jp po,.s1                          3 br     | push hl                            1 arg
xor 128                            2 alu    | ld e,(ix-4)                        3 frame
ld b,h                             1 move   | ld d,(ix-3)                        3 frame
ld c,l                             1 move   | ld l,(ix-2)                        3 frame
jp m,.b1                           3 br     | ld h,(ix-1)                        3 frame
ld hl,(__f_main+16)                3 frame  | call __divslong                    3 help
ld (__f_main+46),hl                3 frame  | pop af                             1 arg
ld hl,(__f_main+18)                3 frame  | pop af                             1 arg
ld (__f_main+48),hl                3 frame  | push hl                            1 arg
ld (__f_main+30),bc                4 frame  | pop iy                             2 move
ld hl,(__f_main+46)                3 frame  | ex de,hl                           1 move
ld (__zxc_l),hl                    3 help   | pop de                             1 move
ld hl,(__f_main+48)                3 frame  | pop bc                             1 move
ld (__zxc_l+2),hl                  3 help   | add hl,de                          1 a16
ld hl,65529                        3 const  | ld e,l                             1 move
ld (__zxc_r),hl                    3 help   | ld d,h                             1 move
ld hl,65535                        3 const  | add hl,hl                          1 a16
ld (__zxc_r+2),hl                  3 help   | add hl,de                          1 a16
call __zxc_sdiv32                  3 help   | add hl,hl                          1 a16
ld hl,(__zxc_l)                    3 help   | add hl,de                          1 a16
ld (__f_main+50),hl                3 frame  | add hl,hl                          1 a16
ld hl,(__zxc_l+2)                  3 help   | add hl,de                          1 a16
ld (__f_main+52),hl                3 frame  | add hl,hl                          1 a16
ld hl,(__f_main+50)                3 frame  | add hl,de                          1 a16
ld d,h                             1 move   | push hl                            1 arg
ld e,l                             1 move   | push bc                            1 arg
ld hl,(__f_main+30)                3 frame  | ld de,0xffff                       3 const
ld b,d                             1 move   | push de                            1 arg
ld c,e                             1 move   | ld e,0xf9                          2 const
ld d,h                             1 move   | push de                            1 arg
ld e,l                             1 move   | ld e,(ix-4)                        3 frame
add hl,hl                          1 a16    | ld d,(ix-3)                        3 frame
add hl,de                          1 a16    | ld l,(ix-2)                        3 frame
add hl,hl                          1 a16    | ld h,(ix-1)                        3 frame
add hl,de                          1 a16    | call __modslong                    3 help
add hl,hl                          1 a16    | pop af                             1 arg
add hl,de                          1 a16    | ex (sp),hl                         1 move
add hl,hl                          1 a16    | pop iy                             2 move
add hl,de                          1 a16    | pop bc                             1 move
add hl,bc                          1 a16    | pop hl                             1 move
ld (__f_main+58),hl                3 frame  | add hl,de                          1 a16
ld hl,(__f_main+46)                3 frame  | inc bc                             1 a16
ld (__zxc_l),hl                    3 help   | ld a,c                             1 move
ld hl,(__f_main+48)                3 frame  | sub a,0x02                         2 alu
ld (__zxc_l+2),hl                  3 help   | jp c,00105$                        3 br
ld hl,65529                        3 const  | ex de,hl                           1 move
ld (__zxc_r),hl                    3 help   | ld sp,ix                           2 frame
ld hl,65535                        3 const  | pop ix                             2 frame
ld (__zxc_r+2),hl                  3 help   | ret                                1 br
call __zxc_sdiv32                  3 help   | 
ld hl,(__zxc_r)                    3 help   | 
ld (__f_main+54),hl                3 frame  | 
ld hl,(__zxc_r+2)                  3 help   | 
ld (__f_main+56),hl                3 frame  | 
ld hl,(__f_main+54)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+58)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+20)                3 frame  | 
ld (__f_main+60),hl                3 frame  | 
ld hl,(__f_main+22)                3 frame  | 
ld (__f_main+62),hl                3 frame  | 
ld (__f_main+68),de                4 frame  | 
ld hl,(__f_main+60)                3 frame  | 
ld (__zxc_l),hl                    3 help   | 
ld hl,(__f_main+62)                3 frame  | 
ld (__zxc_l+2),hl                  3 help   | 
ld hl,65529                        3 const  | 
ld (__zxc_r),hl                    3 help   | 
ld hl,65535                        3 const  | 
ld (__zxc_r+2),hl                  3 help   | 
call __zxc_sdiv32                  3 help   | 
ld hl,(__zxc_l)                    3 help   | 
ld (__f_main+64),hl                3 frame  | 
ld hl,(__zxc_l+2)                  3 help   | 
ld (__f_main+66),hl                3 frame  | 
ld hl,(__f_main+64)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+68)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ld (__f_main+74),hl                3 frame  | 
ld hl,(__f_main+60)                3 frame  | 
ld (__zxc_l),hl                    3 help   | 
ld hl,(__f_main+62)                3 frame  | 
ld (__zxc_l+2),hl                  3 help   | 
ld hl,65529                        3 const  | 
ld (__zxc_r),hl                    3 help   | 
ld hl,65535                        3 const  | 
ld (__zxc_r+2),hl                  3 help   | 
call __zxc_sdiv32                  3 help   | 
ld hl,(__zxc_r)                    3 help   | 
ld (__f_main+70),hl                3 frame  | 
ld hl,(__zxc_r+2)                  3 help   | 
ld (__f_main+72),hl                3 frame  | 
ld hl,(__f_main+70)                3 frame  | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
ld hl,(__f_main+74)                3 frame  | 
ld b,d                             1 move   | 
ld c,e                             1 move   | 
ld d,h                             1 move   | 
ld e,l                             1 move   | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,hl                          1 a16    | 
add hl,de                          1 a16    | 
add hl,bc                          1 a16    | 
ret                                1 br     | 
```

### 042_init_local:f

```
zxc-rel (237 B)                             | sdcc-os-hi (354 B)
ld (__f_f+62),hl                   3 frame  | push ix                            2 arg
ld bc,10                           3 const  | ld ix,0                            4 frame
ld e,0                             2 const  | add ix,sp                          2 frame
ld d,0                             2 const  | ld iy,-62                          4 frame
ld hl,__f_f                        3 frame  | add iy,sp                          2 frame
call __zxc_memset                  3 help   | ld sp,iy                           2 frame
ld hl,(__f_f+62)                   3 frame  | ld c,l                             1 move
ld (__f_f),hl                      3 frame  | ld b,h                             1 move
add hl,hl                          1 a16    | inc sp                             1 frame
ld (__f_f+2),hl                    3 frame  | inc sp                             1 frame
ld (__f_f+64),hl                   3 frame  | push bc                            1 arg
ld bc,9                            3 const  | ld l,c                             1 move
ld e,0                             2 const  | ld h,b                             1 move
ld d,0                             2 const  | add hl,hl                          1 a16
ld hl,__f_f+10                     3 frame  | ex de,hl                           1 move
call __zxc_memset                  3 help   | ld (ix-60),e                       3 frame
ld hl,(__f_f+62)                   3 frame  | ld (ix-59),d                       3 frame
inc hl                             1 a16    | xor a,a                            1 alu
ld (__f_f+10),hl                   3 frame  | ld (ix-58),a                       3 frame
ld a,120                           2 const  | ld (ix-57),a                       3 frame
ld (__f_f+12),a                    3 frame  | xor a,a                            1 alu
ld hl,7                            3 const  | ld (ix-56),a                       3 frame
ld (__f_f+13),hl                   3 frame  | ld (ix-55),a                       3 frame
ld bc,6                            3 const  | xor a,a                            1 alu
ld de,__init1_0                    3 const  | ld (ix-54),a                       3 frame
ld hl,__f_f+19                     3 frame  | ld (ix-53),a                       3 frame
call __zxc_memcpy                  3 help   | inc bc                             1 a16
ld bc,8                            3 const  | ld (ix-52),c                       3 frame
ld e,0                             2 const  | ld (ix-51),b                       3 frame
ld d,0                             2 const  | ld (ix-50),0x78                    4 frame
ld hl,__f_f+25                     3 frame  | ld (ix-49),0x07                    4 frame
call __zxc_memset                  3 help   | ld (ix-48),0                       4 frame
ld hl,0                            3 const  | xor a,a                            1 alu
ld (__f_f+25),hl                   3 frame  | ld (ix-47),a                       3 frame
ld bc,9                            3 const  | ld (ix-46),a                       3 frame
ld de,__f_f+10                     3 frame  | xor a,a                            1 alu
ld hl,__f_f+33                     3 frame  | ld (ix-45),a                       3 frame
call __zxc_memcpy                  3 help   | ld (ix-44),a                       3 frame
ld bc,20                           3 const  | ld (ix-43),0x6c                    4 frame
ld de,__init1_1                    3 const  | ld (ix-42),0x6f                    4 frame
ld hl,__f_f+42                     3 frame  | ld (ix-41),0x63                    4 frame
call __zxc_memcpy                  3 help   | ld (ix-40),0x61                    4 frame
ld hl,9                            3 const  | ld (ix-39),0x6c                    4 frame
ld (__f_f+40),hl                   3 frame  | ld (ix-38),0x00                    4 frame
ld hl,(__f_f)                      3 frame  | xor a,a                            1 alu
ld d,h                             1 move   | ld (ix-37),a                       3 frame
ld e,l                             1 move   | ld (ix-36),a                       3 frame
ld hl,(__f_f+2)                    3 frame  | xor a,a                            1 alu
add hl,de                          1 a16    | ld (ix-35),a                       3 frame
ld d,h                             1 move   | ld (ix-34),a                       3 frame
ld e,l                             1 move   | xor a,a                            1 alu
ld hl,(__f_f+8)                    3 frame  | ld (ix-33),a                       3 frame
add hl,de                          1 a16    | ld (ix-32),a                       3 frame
ld d,h                             1 move   | xor a,a                            1 alu
ld e,l                             1 move   | ld (ix-31),a                       3 frame
ld hl,(__f_f+10)                   3 frame  | ld (ix-30),a                       3 frame
add hl,de                          1 a16    | push de                            1 arg
ld a,(__f_f+12)                    3 frame  | ld hl,35                           3 frame
ld d,h                             1 move   | add hl,sp                          1 frame
ld e,l                             1 move   | ex de,hl                           1 move
ld l,a                             1 move   | ld hl,12                           3 frame
ld h,0                             2 const  | add hl,sp                          1 frame
add hl,de                          1 a16    | ld bc,0x0009                       3 const
ld d,h                             1 move   | ldir                               2 ptr
ld e,l                             1 move   | pop de                             1 move
ld hl,(__f_f+13)                   3 frame  | ld (ix-20),0x01                    4 frame
add hl,de                          1 a16    | ld (ix-19),0                       4 frame
ld d,h                             1 move   | ld (ix-18),0x02                    4 frame
ld e,l                             1 move   | ld (ix-17),0                       4 frame
ld hl,(__f_f+15)                   3 frame  | ld (ix-16),0x03                    4 frame
add hl,de                          1 a16    | ld (ix-15),0                       4 frame
ld a,(__f_f+23)                    3 frame  | ld (ix-14),0x04                    4 frame
ld d,h                             1 move   | ld (ix-13),0                       4 frame
ld e,l                             1 move   | ld (ix-12),0x05                    4 frame
ld h,0                             2 const  | ld (ix-11),0                       4 frame
ld b,h                             1 move   | ld (ix-10),0x06                    4 frame
ld c,a                             1 move   | ld (ix-9),0                        4 frame
ld hl,6                            3 const  | ld (ix-8),0x07                     4 frame
add hl,de                          1 a16    | ld (ix-7),0                        4 frame
add hl,bc                          1 a16    | ld (ix-6),0x08                     4 frame
ld d,h                             1 move   | ld (ix-5),0                        4 frame
ld e,l                             1 move   | ld (ix-4),0x09                     4 frame
ld hl,(__f_f+31)                   3 frame  | xor a,a                            1 alu
add hl,de                          1 a16    | ld (ix-3),a                        3 frame
ld d,h                             1 move   | ld (ix-2),0x0a                     4 frame
ld e,l                             1 move   | ld (ix-1),0                        4 frame
ld hl,(__f_f+17)                   3 frame  | ld (ix-22),0x09                    4 frame
ld b,h                             1 move   | ld (ix-21),0                       4 frame
ld c,l                             1 move   | pop bc                             1 move
ld hl,9                            3 const  | push bc                            1 arg
add hl,de                          1 a16    | ld l,(ix-60)                       3 frame
add hl,bc                          1 a16    | ld h,(ix-59)                       3 frame
ld d,h                             1 move   | add hl,bc                          1 a16
ld e,l                             1 move   | push hl                            1 move
ld hl,(__f_f+60)                   3 frame  | pop iy                             2 move
ld b,h                             1 move   | ld c,(ix-54)                       3 frame
ld c,l                             1 move   | ld b,(ix-53)                       3 frame
ld hl,__f_f+42                     3 frame  | add iy,bc                          2 a16
ld (__f_f+66),de                   4 frame  | ld c,(ix-52)                       3 frame
ld de,(__f_f+64)                   4 frame  | ld b,(ix-51)                       3 frame
add hl,de                          1 a16    | add iy,bc                          2 a16
ld a,(hl)                          1 ptr    | ld c,(ix-50)                       3 frame
inc hl                             1 a16    | ld b,0x00                          2 const
ld h,(hl)                          1 ptr    | add iy,bc                          2 a16
ld l,a                             1 move   | ld c,(ix-49)                       3 frame
ld (__f_f+68),hl                   3 frame  | ld b,(ix-48)                       3 frame
ld (__f_f+70),bc                   4 frame  | add iy,bc                          2 a16
ex de,hl                           1 move   | ld c,(ix-47)                       3 frame
ld h,b                             1 move   | ld b,(ix-46)                       3 frame
ld l,c                             1 move   | add iy,bc                          2 a16
call __zxc_mul16                   3 help   | ld bc,0x0006                       3 const
ex de,hl                           1 move   | add iy,bc                          2 a16
ld hl,(__f_f+66)                   3 frame  | ld c,(ix-39)                       3 frame
add hl,de                          1 a16    | ld b,0x00                          2 const
ret                                1 br     | add iy,bc                          2 a16
                                            | ld c,(ix-31)                       3 frame
                                            | ld b,(ix-30)                       3 frame
                                            | add iy,bc                          2 a16
                                            | ld bc,0x0009                       3 const
                                            | add iy,bc                          2 a16
                                            | ld c,(ix-45)                       3 frame
                                            | ld b,(ix-44)                       3 frame
                                            | add iy,bc                          2 a16
                                            | ld c,(ix-2)                        3 frame
                                            | ld b,(ix-1)                        3 frame
                                            | ld hl,42                           3 frame
                                            | add hl,sp                          1 frame
                                            | add hl,de                          1 a16
                                            | ld e,(hl)                          1 ptr
                                            | inc hl                             1 a16
                                            | ld d,(hl)                          1 ptr
                                            | push iy                            2 arg
                                            | ld l,c                             1 move
                                            | ld h,b                             1 move
                                            | call __mulint                      3 help
                                            | pop hl                             1 move
                                            | add hl,de                          1 a16
                                            | ex de,hl                           1 move
                                            | ld sp,ix                           2 frame
                                            | pop ix                             2 frame
                                            | ret                                1 br
```

### 066_struct_ptr_chain:main

```
zxc-rel (98 B)                              | sdcc-os-hi (205 B)
ld bc,8                            3 const  | call ___sdcc_enter_ix              3 frame
ld de,__init1_0                    3 const  | ld hl,-19                          3 arg
ld hl,__f_main                     3 frame  | add hl,sp                          1 arg
call __zxc_memcpy                  3 help   | ld sp,hl                           1 arg
ld a,1                             2 const  | ld hl,0                            3 frame
ld (__f_main+8),a                  3 frame  | add hl,sp                          1 frame
ld hl,1                            3 const  | ld e,l                             1 move
ld (__f_main+9),hl                 3 frame  | ld d,h                             1 move
ld hl,2                            3 const  | ld (hl),0x07                       2 ptr
ld (__f_main+11),hl                3 frame  | inc hl                             1 a16
ld hl,3                            3 const  | ld (hl),0x00                       2 ptr
ld (__f_main+13),hl                3 frame  | ld (ix-17),0x08                    4 frame
ld hl,__f_main+9                   3 frame  | ld (ix-16),0                       4 frame
ld (__f_main+15),hl                3 frame  | ld (ix-15),0x09                    4 frame
ld hl,__f_main                     3 frame  | ld (ix-14),0                       4 frame
ld (__f_main+17),hl                3 frame  | xor a,a                            1 alu
ld hl,__f_main                     3 frame  | ld (ix-13),a                       3 frame
ld (__f_main+6),hl                 3 frame  | ld (ix-12),a                       3 frame
ld hl,12                           3 const  | ld (ix-11),0x01                    4 frame
ld (__f_main+11),hl                3 frame  | ld (ix-10),0x01                    4 frame
ld hl,(__f_main+4)                 3 frame  | ld (ix-9),0                        4 frame
add hl,hl                          1 a16    | ld (ix-8),0x02                     4 frame
ld (__f_main+4),hl                 3 frame  | ld (ix-7),0                        4 frame
ld d,h                             1 move   | ld (ix-6),0x03                     4 frame
ld e,l                             1 move   | ld (ix-5),0                        4 frame
ld hl,(__f_main)                   3 frame  | ld hl,9                            3 frame
ld b,d                             1 move   | add hl,sp                          1 frame
ld c,e                             1 move   | ld (ix-4),l                        3 frame
ld d,h                             1 move   | ld (ix-3),h                        3 frame
ld e,l                             1 move   | ld (ix-2),e                        3 frame
add hl,hl                          1 a16    | ld (ix-1),d                        3 frame
add hl,de                          1 a16    | ld (ix-13),e                       3 frame
add hl,hl                          1 a16    | ld (ix-12),d                       3 frame
add hl,de                          1 a16    | ld l,(ix-4)                        3 frame
add hl,hl                          1 a16    | ld h,(ix-3)                        3 frame
add hl,de                          1 a16    | inc hl                             1 a16
add hl,hl                          1 a16    | inc hl                             1 a16
add hl,de                          1 a16    | ld a,(hl)                          1 ptr
add hl,hl                          1 a16    | inc hl                             1 a16
add hl,hl                          1 a16    | ld b,(hl)                          1 ptr
add hl,de                          1 a16    | dec hl                             1 a16
add hl,hl                          1 a16    | add a,0x0a                         2 alu
add hl,hl                          1 a16    | ld c,a                             1 move
add hl,hl                          1 a16    | ld a,b                             1 move
ld d,h                             1 move   | adc a,0x00                         2 alu
ld e,l                             1 move   | ld (hl),c                          1 ptr
ld hl,1200                         3 const  | inc hl                             1 a16
add hl,bc                          1 a16    | ld (hl),a                          1 ptr
inc hl                             1 a16    | ld c,(ix-2)                        3 frame
add hl,de                          1 a16    | ld b,(ix-1)                        3 frame
ret                                1 br     | ld hl,6                            3 const
                                            | add hl,bc                          1 a16
                                            | ld c,(hl)                          1 ptr
                                            | inc hl                             1 a16
                                            | ld b,(hl)                          1 ptr
                                            | ld hl,0x0004                       3 const
                                            | add hl,bc                          1 a16
                                            | ld a,(hl)                          1 ptr
                                            | inc hl                             1 a16
                                            | ld c,(hl)                          1 ptr
                                            | dec hl                             1 a16
                                            | add a,a                            1 alu
                                            | rl c                               2 alu
                                            | ld (hl),a                          1 ptr
                                            | inc hl                             1 a16
                                            | ld (hl),c                          1 ptr
                                            | ld c,(ix-8)                        3 frame
                                            | ld b,(ix-7)                        3 frame
                                            | ld l,c                             1 move
                                            | ld h,b                             1 move
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | ex de,hl                           1 move
                                            | ld l,(ix-15)                       3 frame
                                            | ld h,(ix-14)                       3 frame
                                            | add hl,de                          1 a16
                                            | ex de,hl                           1 move
                                            | ld l,(ix-10)                       3 frame
                                            | ld h,(ix-9)                        3 frame
                                            | add hl,de                          1 a16
                                            | ex de,hl                           1 move
                                            | ld l,(ix-2)                        3 frame
                                            | ld h,(ix-1)                        3 frame
                                            | ld c,(hl)                          1 ptr
                                            | inc hl                             1 a16
                                            | ld b,(hl)                          1 ptr
                                            | ld l,c                             1 move
                                            | ld h,b                             1 move
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,bc                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,hl                          1 a16
                                            | add hl,de                          1 a16
                                            | ex de,hl                           1 move
                                            | ld sp,ix                           2 frame
                                            | pop ix                             2 frame
                                            | ret                                1 br
```
