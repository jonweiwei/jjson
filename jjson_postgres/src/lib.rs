use std::io::{self, Read};

mod commit;
mod ffi;

pub use commit::{
    committed_end, encode_commit, COMMIT_MAGIC, COMMIT_RECORD_SIZE, COMMIT_SLOTS,
    VERSIONED_DATA_START,
};

pub const FOOTER_SIZE: u64 = 8;

pub fn find_range(
    mut directory: &[u8],
    data_start: u64,
    directory_offset: u64,
    requested_key: &[u8],
) -> io::Result<Option<(u64, u64)>> {
    let mut range = None;
    while !directory.is_empty() {
        let key_length = usize::try_from(read_u64(&mut directory)?)
            .map_err(|_| invalid_data("invalid JJSON key length"))?;
        let offset = read_u64(&mut directory)?;
        let length = read_u64(&mut directory)?;
        let (key, next) = directory
            .split_at_checked(key_length)
            .ok_or_else(|| invalid_data("invalid JJSON key length"))?;
        if offset < data_start
            || offset > directory_offset
            || length == 0
            || length > directory_offset - offset
        {
            return Err(invalid_data("invalid JJSON value range"));
        }
        if key == requested_key {
            range = Some((offset, length));
        }
        directory = next;
    }
    Ok(range)
}

pub fn read_u64(reader: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

pub fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
