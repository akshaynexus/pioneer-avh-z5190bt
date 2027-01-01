// Validate the device API against the original 8.11 built-in driver tables.
mod callbacks;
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
    assert_eq!(&image[0x525800..0x52580e], b"aoa_accessory\0");
    assert_eq!(&image[0x525810..0x525817], b"aoahid\0");
    assert_eq!(&image[0x525818..0x525821], b"aoaHID%d\0");
    let word = |a: usize| u32::from_le_bytes(image[a..a + 4].try_into().unwrap());
    for (at, expected) in [
        (0x468bb0, 0xc026c4c8),
        (0x468bb4, 0xc026bcd0),
        (0x468bc4, 0xc026b918), // poll
        (0x468bd4, 0xc026c390), // open
        (0x468bd8, 0xc026ba74), // flush
        (0x468bdc, 0xc026bc4c), // release
        (0x468c98, 0xc026c8a0),
        (0x468cac, 0xc026cbbc),
        (0x468cb8, 0xc026c760), // HID open
        (0x468cbc, 0xc026c838), // HID flush
        (0x468cc0, 0xc026c6f8), // HID release
        (0x263984, 0x13a06045), // ACS poll, RX ready
        (0x263988, 0x03a06044), // ACS poll, idle
        (0x2639b8, 0x1381604c), // ACS poll, saved error
        (0x264868, 0xe5843038), // HID flush clears error
        (0x2648f0, 0xebf78cb7), // down_trylock
        (0x2648f8, 0x13e0000a), // -EAGAIN
        (0x26494c, 0xe2455002), // report bytes exclude ID
        (0x2649cc, 0xe3760020), // preserve -EPIPE
        (0x264ae8, 0xebffcaf3), // usb_anchor_urb
        (0x264af4, 0xebffcb85), // usb_submit_urb
        (0x264b44, 0xe1a00005), // return report length
        (0x264b84, 0xe5853038), // completion saves error
        (0x264bb8, 0xeaf78c64), // completion releases slot
        (0x264d58, 0xebfda7ce), // unregister uses __get_user_2
        (0x264f30, 0xe3a0c008), // eight report slots
        (0x264f50, 0xe584c00c),
        (0x2651a4, 0xe3e0301f), // post-reset sets -EPIPE
        (0x2651a8, 0xe5803038),
        (0x5dad18, 0xc026bb78), // suspend
        (0x5dad1c, 0xc026c324), // resume
        (0x5dad24, 0xc026ba44), // pre-reset
        (0x5dad28, 0xc026b9e0), // post-reset
        (0x5dad80, 0xc052d7f4), // USB class name
        (0x5dad88, 0xc0470ba8), // ACS file operations
        (0x5dad8c, 192),        // USB minor base
        (0x2640cc, 0xe0800100), // maxpacket + (maxpacket << 2)
        (0x2640d0, 0xe1a00080), // << 1, i.e. ten packets per read URB
        (0x2643ec, 0x0a000013), // only the first open takes the RX branch
        (0x264408, 0xe3a05000), // subsequent opens return success
        (0x264450, 0xebffff73), // open starts the first RX transfer
        (0x263e00, 0xe38cc040), // URB_ZERO_PACKET
        (0x264eb8, 0xe58d5004), // wIndex is the descriptor packet number
        (0x264ed8, 0xe2853001), // successor is previous index + 1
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
    callbacks::verify(&image);
    println!(
        "AVH-AOA stock USB IDs, class, file operations, transfer sizes and HID requests match"
    );
}
