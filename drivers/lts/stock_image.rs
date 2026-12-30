use std::{ffi::c_void, ptr};
#[link(name = "lzo2")]
extern "C" {
    fn lzo1x_decompress_safe(
        src: *const u8,
        len: usize,
        dest: *mut u8,
        size: *mut usize,
        work: *mut c_void,
    ) -> i32;
}
// check.sh pins the complete 8.11 input before reaching this code.
pub fn uncompress(avh: &[u8]) -> Vec<u8> {
    let read = |i| u32::from_be_bytes(avh[i..i + 4].try_into().unwrap()) as usize;
    let mut pos = 0x1f04614 + 38;
    let mut image = Vec::new();
    while read(pos) != 0 {
        let (bytes, packed) = (read(pos), read(pos + 4));
        assert!(packed > 0 && packed <= bytes && bytes <= 262144);
        pos += 12;
        let src = &avh[pos..pos + packed];
        if bytes == packed {
            image.extend_from_slice(src);
        } else {
            let mut block = vec![0; bytes];
            let mut count = bytes;
            // SAFETY: both buffers are distinct, live and explicitly bounded.
            assert_eq!(
                unsafe {
                    lzo1x_decompress_safe(
                        src.as_ptr(),
                        packed,
                        block.as_mut_ptr(),
                        &mut count,
                        ptr::null_mut(),
                    )
                },
                0
            );
            assert_eq!(count, bytes);
            image.extend_from_slice(&block);
        }
        pos += packed;
    }
    assert_eq!(image.len(), 6225768);
    image
}
