//! Wrap Kbuild's uncompressed ARM Image for the VExpress QEMU loader.
//! These RAM addresses refer only to the virtual machine's memory map.
use std::{env, fs, io, io::Write};

fn crc32(bytes: &[u8]) -> u32 {
    let mut value = !0u32;
    for &byte in bytes {
        value ^= byte as u32;
        for _ in 0..8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
        }
    }
    !value
}

fn header(image: &[u8]) -> [u8; 64] {
    // U-Boot legacy image, big endian. Keep the timestamp reproducible.
    let mut bytes = [0; 64];
    let address = 0x6000_8000;
    let words = [
        0x2705_1956,
        0,
        0,
        image.len().try_into().unwrap(),
        address,
        address,
        crc32(image),
        0x0502_0200, // Linux, ARM, kernel, uncompressed
    ];
    for (dst, value) in bytes.chunks_exact_mut(4).zip(words) {
        dst.copy_from_slice(&value.to_be_bytes());
    }
    let name = b"AVH VExpress VM only";
    bytes[32..32 + name.len()].copy_from_slice(name);
    let crc = crc32(&bytes);
    bytes[4..8].copy_from_slice(&crc.to_be_bytes());
    bytes
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let image = fs::read(args.next().expect("ARM Image"))?;
    let dst = args.next().expect("Output path");
    // Reserve the space below the VM's initrd.
    if args.next().is_some() || !(1..=0x03ff_8000).contains(&image.len()) {
        return Err(io::Error::other("Invalid VExpress kernel input"));
    }
    let mut file = fs::File::create_new(dst)?;
    file.write_all(&header(&image))?;
    file.write_all(&image)
}

#[test]
fn uboot_checksums_and_load_address() {
    let data = b"123456789";
    let mut h = header(data);
    let sum = u32::from_be_bytes(h[4..8].try_into().unwrap());
    h[4..8].fill(0);
    assert_eq!(sum, crc32(&h));
    assert_eq!(&h[24..28], &0xcbf43926_u32.to_be_bytes());
    assert_eq!(&h[12..16], &9_u32.to_be_bytes());
    assert_eq!(&h[16..20], &0x60008000_u32.to_be_bytes());
    assert_eq!(&h[20..24], &h[16..20]);
}
