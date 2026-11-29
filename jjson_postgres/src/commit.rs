use std::io;

use crate::{invalid_data, FOOTER_SIZE};

pub const COMMIT_MAGIC: &[u8; 8] = b"JJSON2\r\n";
pub const COMMIT_RECORD_SIZE: usize = 20;
pub const COMMIT_SLOTS: [u64; 2] = [4096, 8192];
pub const VERSIONED_DATA_START: u64 = 12288;

pub fn encode_commit(generation: u64, size: u64) -> [u8; COMMIT_RECORD_SIZE] {
    let mut record = [0; COMMIT_RECORD_SIZE];
    record[..8].copy_from_slice(&generation.to_le_bytes());
    record[8..16].copy_from_slice(&size.to_le_bytes());
    let checksum = crc32(&record[..16]);
    record[16..].copy_from_slice(&checksum.to_le_bytes());
    record
}

pub fn committed_end(
    records: &[[u8; COMMIT_RECORD_SIZE]; 2],
    physical_size: u64,
) -> io::Result<u64> {
    let mut latest = (0, 0);
    for (slot, record) in records.iter().enumerate() {
        let generation = u64::from_le_bytes(record[..8].try_into().unwrap());
        let size = u64::from_le_bytes(record[8..16].try_into().unwrap());
        let checksum = u32::from_le_bytes(record[16..].try_into().unwrap());
        if generation > latest.0
            && (generation - 1) % 2 == slot as u64
            && crc32(&record[..16]) == checksum
        {
            latest = (generation, size);
        }
    }
    if latest.0 == 0 {
        return Err(invalid_data("no valid JJSON commit record"));
    }
    if latest.1 < VERSIONED_DATA_START + FOOTER_SIZE || latest.1 > physical_size {
        return Err(invalid_data("invalid committed JJSON file size"));
    }
    Ok(latest.1)
}

// The commit record uses the same IEEE CRC-32 as Go's hash/crc32 package.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb88320 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_after_a_torn_commit_record() {
        let size = VERSIONED_DATA_START + 512;
        let mut records = [encode_commit(1, size), encode_commit(2, size + 100)];
        assert_eq!(committed_end(&records, size + 100).unwrap(), size + 100);
        assert!(committed_end(&records, size).is_err());
        records[1][16] ^= 1;
        assert_eq!(committed_end(&records, size + 100).unwrap(), size);
    }

    #[test]
    fn matches_the_ieee_crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
    }
}
