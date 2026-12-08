; zxc runtime: run-time error reports (checked builds, [compile] checks).
;
; __zxc_report stops the program: the code goes to __zxc_report_code (1 =
; out of memory, 2 = free/realloc of something not allocated), the
; border turns red and the CPU loops at __zxc_report.stop with interrupts
; off, where a debugger or a test sees it.

; ---------------------------------------------------------------------
;@ __zxc_report(A=code:u8)
;@   noreturn
; ---------------------------------------------------------------------
__zxc_report:
        di
        ld (__zxc_report_code),a
        ld a,2
        out ($FE),a
.stop:  jr .stop
