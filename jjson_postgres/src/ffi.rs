use std::slice;

use crate::find_range;

#[no_mangle]
pub unsafe extern "C" fn jjson_find_key(
    directory: *const u8,
    directory_size: usize,
    directory_offset: u64,
    key: *const u8,
    key_size: usize,
    value_offset: *mut u64,
    value_size: *mut u64,
) -> i32 {
    // The C wrapper supplies live PostgreSQL buffers and writable output pointers.
    let directory = unsafe { slice::from_raw_parts(directory, directory_size) };
    let key = unsafe { slice::from_raw_parts(key, key_size) };
    match find_range(directory, directory_offset, key) {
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
