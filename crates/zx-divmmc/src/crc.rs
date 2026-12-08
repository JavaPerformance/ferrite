//! The two checksums of the SD protocol.

/// CRC7 (x^7 + x^3 + 1) over `data`, MSB first: the command checksum. The
/// last byte of a command is `crc7(first five bytes) << 1 | 1`.
pub fn crc7(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        for i in (0..8).rev() {
            let feedback = ((byte >> i) ^ (crc >> 6)) & 1;
            crc = (crc << 1) & 0x7F;
            if feedback != 0 {
                crc ^= 0x09;
            }
        }
    }
    crc
}

/// CRC16-CCITT (x^16 + x^12 + x^5 + 1, initial value 0): the data block
/// checksum, sent high byte first after the data.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        // The two command CRCs every driver hard-codes.
        assert_eq!(crc7(&[0x40, 0, 0, 0, 0]) << 1 | 1, 0x95);
        assert_eq!(crc7(&[0x48, 0, 0, 0x01, 0xAA]) << 1 | 1, 0x87);
        // CMD17 argument 0 (from the SD specification's examples).
        assert_eq!(crc7(&[0x51, 0, 0, 0, 0]) << 1 | 1, 0x55);
        // The specification's data example: 512 bytes of 0xFF.
        assert_eq!(crc16(&[0xFF; 512]), 0x7FA1);
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }
}
