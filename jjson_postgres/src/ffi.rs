use std::slice;

use crate::{committed_end, find_range, COMMIT_RECORD_SIZE};

#[no_mangle]
pub unsafe extern "C" fn jjson_committed_end(
    first: *const [u8; COMMIT_RECORD_SIZE],
    second: *const [u8; COMMIT_RECORD_SIZE],
    physical_size: u64,
) -> u64 {
    // The C wrapper reads exactly one record at each slot before this call.
    let records = unsafe { [first.read(), second.read()] };
    committed_end(&records, physical_size).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn jjson_find_key(
    directory: *const u8,
    directory_size: usize,
    data_start: u64,
    directory_offset: u64,
    key: *const u8,
    key_size: usize,
    value_offset: *mut u64,
    value_size: *mut u64,
) -> i32 {
    // The C wrapper supplies live PostgreSQL buffers and writable output pointers.
    let directory = unsafe { slice::from_raw_parts(directory, directory_size) };
    let key = unsafe { slice::from_raw_parts(key, key_size) };
    match find_range(directory, data_start, directory_offset, key) {
        Ok(Some((offset, length))) => {
            unsafe {
                value_offset.write(offset);
                value_size.write(length);
            }
            1
        }
        Ok(None) => 0,
        Err(_) => -1,
    }
}
