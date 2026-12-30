// Validate the device API against the original 8.11 built-in driver tables.
#[path = "../stock_image.rs"]
mod stock_image;

fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let image = stock_image::uncompress(&bytes);
    for (i, product) in [0x2d00u16, 0x2d01, 0x2d04, 0x2d05].into_iter().enumerate() {
        let at = 0x468c14 + 24 * i;
        assert_eq!(&image[at..at + 4], &[0x83, 3, 0xd1, 0x18]);
        assert_eq!(image[at + 4..at + 6], product.to_le_bytes());
        assert_eq!(&image[at + 13..at + 16], &[0xff, 0xff, 0]);
    }
    assert_eq!(&image[0x5257f4..0x5257fd], b"aoaACS%d\0");
    assert_eq!(&image[0x525818..0x525821], b"aoaHID%d\0");
    let word = |a: usize| u32::from_le_bytes(image[a..a + 4].try_into().unwrap());
    for (at, expected) in [
        (0x468bb0, 0xc026c4c8),
        (0x468bb4, 0xc026bcd0),
        (0x468c98, 0xc026c8a0),
        (0x468cac, 0xc026cbbc),
    ] {
        assert_eq!(word(at), expected);
    }
    // MOV r2, #request in the HID write and ioctl handlers.
    for (start, end, request) in [
        (0x2648a0, 0x264b50, 57),
        (0x264bbc, 0x264ef8, 54),
        (0x264bbc, 0x264ef8, 55),
        (0x264bbc, 0x264ef8, 56),
    ] {
        assert!((start..end)
            .step_by(4)
            .any(|i| word(i) == 0xe3a02000 | request));
    }
    println!("AVH-AOA stock USB IDs, character devices and HID requests match");
}
