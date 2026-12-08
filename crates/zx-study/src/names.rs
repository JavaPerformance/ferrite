//! Names the listing gives without being told: the 48K ROM's best-known
//! entry points and the system variables. These are facts about the
//! machine (addresses and their customary names), not anybody's code.

/// Well-known 48K ROM entry points (also the 128K's 48K BASIC ROM).
pub const ROM: &[(u16, &str)] = &[
    (0x0000, "ROM_START"),
    (0x0008, "ROM_ERROR_1"),
    (0x0010, "ROM_PRINT_A"),
    (0x0018, "ROM_GET_CHAR"),
    (0x0020, "ROM_NEXT_CHAR"),
    (0x0028, "ROM_FP_CALC"),
    (0x0030, "ROM_BC_SPACES"),
    (0x0038, "ROM_MASK_INT"),
    (0x0066, "ROM_NMI"),
    (0x028E, "ROM_KEY_SCAN"),
    (0x02BF, "ROM_KEYBOARD"),
    (0x03B5, "ROM_BEEPER"),
    (0x03F8, "ROM_BEEP"),
    (0x04C2, "SA_BYTES"),
    (0x0556, "LD_BYTES"),
    (0x09F4, "ROM_PRINT_OUT"),
    (0x0C0A, "ROM_PO_MSG"),
    (0x0D6B, "ROM_CLS"),
    (0x0DAF, "ROM_CL_ALL"),
    (0x0E9B, "ROM_CL_ADDR"),
    (0x15D4, "ROM_WAIT_KEY"),
    (0x1601, "ROM_CHAN_OPEN"),
    (0x1F54, "ROM_BREAK_KEY"),
    (0x203C, "ROM_PR_STRING"),
    (0x22AA, "ROM_PIXEL_ADD"),
    (0x22E5, "ROM_PLOT_SUB"),
    (0x2BF1, "ROM_STK_FETCH"),
    (0x2D28, "ROM_STACK_A"),
    (0x2D2B, "ROM_STACK_BC"),
    (0x2DA2, "ROM_FP_TO_BC"),
    (0x3D00, "ROM_CHARSET"),
];

/// The system variables: (address, name, size in bytes).
pub const SYSVARS: &[(u16, &str, u16)] = &[
    (0x5C00, "KSTATE", 8),
    (0x5C08, "LAST_K", 1),
    (0x5C09, "REPDEL", 1),
    (0x5C0A, "REPPER", 1),
    (0x5C0B, "DEFADD", 2),
    (0x5C0D, "K_DATA", 1),
    (0x5C0E, "TVDATA", 2),
    (0x5C10, "STRMS", 38),
    (0x5C36, "CHARS", 2),
    (0x5C38, "RASP", 1),
    (0x5C39, "PIP", 1),
    (0x5C3A, "ERR_NR", 1),
    (0x5C3B, "FLAGS", 1),
    (0x5C3C, "TV_FLAG", 1),
    (0x5C3D, "ERR_SP", 2),
    (0x5C3F, "LIST_SP", 2),
    (0x5C41, "MODE", 1),
    (0x5C42, "NEWPPC", 2),
    (0x5C44, "NSPPC", 1),
    (0x5C45, "PPC", 2),
    (0x5C47, "SUBPPC", 1),
    (0x5C48, "BORDCR", 1),
    (0x5C49, "E_PPC", 2),
    (0x5C4B, "VARS", 2),
    (0x5C4D, "DEST", 2),
    (0x5C4F, "CHANS", 2),
    (0x5C51, "CURCHL", 2),
    (0x5C53, "PROG", 2),
    (0x5C55, "NXTLIN", 2),
    (0x5C57, "DATADD", 2),
    (0x5C59, "E_LINE", 2),
    (0x5C5B, "K_CUR", 2),
    (0x5C5D, "CH_ADD", 2),
    (0x5C5F, "X_PTR", 2),
    (0x5C61, "WORKSP", 2),
    (0x5C63, "STKBOT", 2),
    (0x5C65, "STKEND", 2),
    (0x5C67, "BREG", 1),
    (0x5C68, "MEM", 2),
    (0x5C6A, "FLAGS2", 1),
    (0x5C6B, "DF_SZ", 1),
    (0x5C6C, "S_TOP", 2),
    (0x5C6E, "OLDPPC", 2),
    (0x5C70, "OSPPC", 1),
    (0x5C71, "FLAGX", 1),
    (0x5C72, "STRLEN", 2),
    (0x5C74, "T_ADDR", 2),
    (0x5C76, "SEED", 2),
    (0x5C78, "FRAMES", 3),
    (0x5C7B, "UDG", 2),
    (0x5C7D, "COORDS", 2),
    (0x5C7F, "P_POSN", 1),
    (0x5C80, "PR_CC", 2),
    (0x5C82, "ECHO_E", 2),
    (0x5C84, "DF_CC", 2),
    (0x5C86, "DF_CCL", 2),
    (0x5C88, "S_POSN", 2),
    (0x5C8A, "S_POSNL", 2),
    (0x5C8C, "SCR_CT", 1),
    (0x5C8D, "ATTR_P", 1),
    (0x5C8E, "MASK_P", 1),
    (0x5C8F, "ATTR_T", 1),
    (0x5C90, "MASK_T", 1),
    (0x5C91, "P_FLAG", 1),
    (0x5C92, "MEMBOT", 30),
    (0x5CB0, "NMIADD", 2),
    (0x5CB2, "RAMTOP", 2),
    (0x5CB4, "P_RAMT", 2),
];

/// The ROM entry point at `addr`.
pub fn rom_name(addr: u16) -> Option<&'static str> {
    ROM.iter().find(|(a, _)| *a == addr).map(|(_, n)| *n)
}

/// The system variable at exactly `addr`.
pub fn sysvar_at(addr: u16) -> Option<(&'static str, u16)> {
    SYSVARS.iter().find(|(a, _, _)| *a == addr).map(|(_, n, s)| (*n, *s))
}

/// The system variable `addr` falls in: (name, its start).
pub fn sysvar_of(addr: u16) -> Option<(&'static str, u16)> {
    SYSVARS.iter().find(|(a, _, s)| addr >= *a && addr < a + s).map(|(a, n, _)| (*n, *a))
}

/// The keyboard half-row read with high byte `hi` (one bit clear).
pub fn key_row(hi: u8) -> Option<&'static str> {
    Some(match hi {
        0xFE => "CAPS SHIFT-V",
        0xFD => "A-G",
        0xFB => "Q-T",
        0xF7 => "1-5",
        0xEF => "0-6",
        0xDF => "P-Y",
        0xBF => "ENTER-H",
        0x7F => "SPACE-B",
        0x00 => "all rows",
        _ => return None,
    })
}
