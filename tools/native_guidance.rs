//! Drive the actual Material controls and the stock class 45 packet builder.
//! Only the final send is intercepted in guest memory.
use super::*;

const LEVEL: u32 = MODE_BASE + 0x475;
const MUTE: u32 = STS_BASE0 + 0x1c493;
const CARPLAY: u32 = MODE_BASE + 0x8d5;
const ANDROID: u32 = STS_BASE0 + 0x1c417;
const VIDEO: u32 = STS_BASE0 + 0x1c41a;
const APP_KIND: u32 = STS_BASE0 + 0x2bc;
const MIX: u32 = STS_BASE0 + 0x1c434;
const MIX_CONTEXT: u32 = 0xa008_4e75;
const PACKET: u32 = 0x2036_b270;

// The group-24 branch is special to Android Auto even when the USB
// status byte also looks like ordinary music. Only intercept final IPC.
pub(super) fn verify_android_level(image: &[u8], state: u32, avh: u32) {
    let b = board(image, state);
    let d = &b.d;
    let media = STS_BASE0 + 0x1c41e;
    let nav = STS_BASE0 + 0x1c41d;
    let db = STS_BASE0 + 0x1c4b2;
    d.write(STS_BASE0, &[16, 0, 0, 3]);
    d.write(ANDROID, &[2]);
    d.write(CARPLAY, &[3]);
    d.write(VIDEO, &[1]);
    d.write(media, &[1]);
    d.write(db, &[0xfe]);
    let messages = RefCell::new(Vec::new());
    let show = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    };
    let sample = |ms, level| {
        show();
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms);
        assert_eq!(t[124], level, "SLA at {ms} front {:?} focus {}", &t[101..106], t[298]);
        show();
        assert!(messages.borrow().is_empty());
    };
    let tap = |ms, x, y, sent: &[u8]| {
        show();
        b.touch(ms, 0, x, y);
        b.touch(ms + 60, 1, x, y);
        show();
        assert_eq!(messages.take(), sent, "SLA input {ms}");
    };
    return_byte(d, PACKET, 1);
    d.with_code_hook(
        PACKET,
        PACKET,
        |_| {
            let p = d.reg(R0);
            assert_eq!(d.bytes(p, 5), [0, 128, 46, 6, 1]);
            assert_eq!(d.bytes(p + 12, 1), [0]);
            messages.borrow_mut().push(d.bytes(d.get(p + 8), 1)[0]);
        },
        || {
            let scratch = 0xa068_fef0;
            assert_eq!(d.run(0x205d_9df0 - B, 0, &[scratch]), 0);
            assert_eq!(d.get(scratch), 24);
            assert_eq!(d.run(0x205d_a1b4 - B, 0, &[scratch]), 0);
            assert_eq!(d.get(scratch), (-2i32) as u32);
            d.write(scratch, &[0xff]);
            d.run(0x205d_a970 - B, 0x205d_a980 - B, &[0, 0, scratch]);
            let stock = messages.take();
            assert_eq!(stock, [0xff]);
            sample(3100, 0xfe);
            tap(3300, 44, 423, &[]);
            tap(3500, 284, 116, &[]);
            tap(3700, 644, 222, &[]);
            assert_eq!(b.s(DETAIL), 4);
            tap(3900, 706, 316, &[]); // ordinary USB row is locked
            tap(4100, 706, 180, &stock);
            assert_eq!(d.bytes(db, 1), [0xfe]); // no fabricated receiver echo
            d.write(db, &[0xff]);
            sample(5300, 0xff);
            let mut now = 5500;
            for (addr, changed, restored) in [
                (ANDROID, 0, 2), (media, 0, 1), (nav, 1, 0),
                (CARPLAY, 1, 3), (VIDEO, 2, 1), (BRAKE, 0, 1), (db, 1, 0xff),
                (MODE_BASE + 0x480, 3, 1), (STS_BASE0 + 0x1c41f, 1, 0),
                (STS_BASE0 + 0x1c9d2, 2, 0),
            ] {
                b.touch(now, 0, 706, 180);
                d.write(addr, &[changed]);
                b.tick(now + 30);
                d.write(addr, &[restored]);
                b.touch(now + 60, 1, 706, 180);
                assert!(messages.take().is_empty(), "SLA hold crossed {addr:#x}");
                sample(now + 1200, 0xff);
                now += 1400;
            }
            tap(now, 706, 180, &[0]); // valid re-entry
            d.write(nav, &[1]);
            sample(now + 1200, 127);
            tap(now + 1400, 706, 180, &[]);
            d.write(nav, &[0]);
            d.write(ANDROID, &[0]);
            assert_eq!(d.run(0x205d_9df0 - B, 0, &[scratch]), 0);
            assert!(matches!(d.get(scratch), 13 | 14));
            sample(now + 2600, 0xff);
            tap(now + 2800, 706, 180, &[]); // Android Auto disconnected
            // A USB press interrupted by Android Auto cannot be replayed
            // after a quick return to the original USB source.
            b.touch(now + 3000, 0, 706, 316);
            d.write(ANDROID, &[2]);
            b.tick(now + 3030);
            d.write(ANDROID, &[0]);
            b.touch(now + 3060, 1, 706, 316);
            assert!(messages.take().is_empty());
            tap(now + 3200, 706, 316, &[0]);
            b.check_stack();
        },
    );
}

pub(super) fn verify(image: &[u8], state: u32, avh: u32) {
    verify_android_level(image, state, avh);
    let b = board(image, state);
    let d = &b.d;
    d.write(STS_BASE0, &[2]);
    d.write(CARPLAY, &[1]);
    d.write(LEVEL, &[16]);
    d.write(MUTE, &[1]);
    let messages = RefCell::new(Vec::new());
    let present = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    };
    let sample = |ms, expected: [u8; 3], active| {
        present();
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms);
        assert_eq!(
            &t[436..439],
            &expected,
            "guidance at {ms}, route {:?}",
            &t[101..106]
        );
        assert_eq!(t[439] != 0, active, "controls at {ms}");
        present();
        assert!(messages.borrow().is_empty());
    };
    let touch = |ms, x, y, expected: &[u8]| {
        present();
        b.touch(ms, 0, x, y);
        b.touch(ms + 60, 1, x, y);
        present();
        assert_eq!(messages.take(), expected, "tap ({x}, {y}) at {ms}");
    };
    // Execute the stock volume menu's own projection dispatch blocks,
    // stopping after each call and before any OSD rendering.
    let stock = || {
        for (begin, end, expected) in [
            (0x2052_c8b0, 0x2052_c8d4, 78),
            (0x2052_c9bc, 0x2052_c9d8, 79),
            (0x2052_c320, 0x2052_c338, 6),
        ] {
            d.run(begin - B, end - B, &[]);
            assert_eq!(messages.take(), [expected]);
        }
    };
    let check = || {
        sample(3100, [16, 1, 3], true);
        stock();
        touch(3300, 44, 423, &[]); // Settings
        touch(3500, 284, 270, &[]); // Phone & Bluetooth
        touch(3700, 644, 414, &[]); // Phone & guidance audio
        assert_eq!(b.s(DETAIL), 36);
        touch(3900, 753, 195, &[78]);
        assert_eq!(d.bytes(LEVEL, 1), [16]);
        sample(4100, [16, 1, 3], false);
        touch(4300, 753, 195, &[]); // no repeated step before echo
        d.write(LEVEL, &[17]);
        sample(4600, [17, 1, 3], true);
        touch(4800, 167, 195, &[79]);
        d.write(LEVEL, &[16]);
        sample(5100, [16, 1, 3], true);
        touch(5300, 673, 272, &[6]);
        d.write(MUTE, &[2]);
        sample(5600, [16, 2, 3], true);
        touch(5800, 673, 272, &[6]);
        d.write(MUTE, &[1]);
        sample(6100, [16, 1, 3], true);

        // The route changes twice while ordinary telemetry is paused.
        b.touch(6300, 0, 753, 195);
        d.write(CARPLAY, &[0]);
        b.tick(6330);
        d.write(CARPLAY, &[1]);
        b.touch(6360, 1, 753, 195);
        assert!(messages.borrow().is_empty());
        d.write(LEVEL, &[31]);
        sample(7600, [31, 1, 3], true);
        touch(7800, 753, 195, &[]);
        d.write(LEVEL, &[32]);
        sample(8900, [0; 3], false);
        d.write(LEVEL, &[0]);
        d.write(MUTE, &[3]);
        sample(10100, [0; 3], false);
        d.write(MUTE, &[1]);
        d.write(ANDROID, &[2]);
        sample(11300, [0; 3], false); // both platforms
        d.write(CARPLAY, &[3]);
        d.write(VIDEO, &[2]);
        sample(12500, [0; 3], false); // projection owns video
        d.write(VIDEO, &[1]);
        sample(13700, [0, 1, 4], true);
        stock();
        touch(13900, 167, 195, &[]);
        touch(14100, 753, 195, &[78]);
        sample(15900, [0, 1, 4], true); // timeout cannot replay a request
        d.write(ANDROID, &[0]);
        sample(17100, [0; 3], false);
        touch(17300, 753, 195, &[]);

        // AppRadio has its own route and mix state. Compare the original
        // channel classifier and all three stock sends with Material.
        d.write(CARPLAY, &[0]);
        d.write(LEVEL, &[14]);
        d.write(APP_KIND, &[1]);
        d.write(MIX_CONTEXT, &[0]); // the stock selector permits an app mix
        d.write(MIX, &[1]);
        sample(18500, [0; 3], false); // master selected
        touch(18700, 753, 195, &[]);
        d.write(MIX, &[2]);
        sample(19900, [14, 1, 5], true);
        stock();
        touch(20100, 753, 195, &[78]);
        d.write(LEVEL, &[15]);
        sample(20400, [15, 1, 5], true);
        touch(20600, 167, 195, &[79]);
        d.write(LEVEL, &[14]);
        sample(20900, [14, 1, 5], true);
        touch(21100, 673, 272, &[6]);
        d.write(MUTE, &[2]);
        sample(21400, [14, 2, 5], true);
        b.touch(21600, 0, 673, 272);
        d.write(MIX, &[1]);
        b.tick(21630);
        d.write(MIX, &[2]);
        b.touch(21660, 1, 673, 272);
        assert!(messages.borrow().is_empty());
        d.write(0xa05b_bca0, &[4, 2]);
        d.write(APP_KIND, &[2]);
        d.write(CFG + 61, &[1]); // phone output
        sample(22900, [0; 3], false);
        d.write(CFG + 61, &[0]); // head unit output
        d.put(0xa040_3758, 0);
        sample(24100, [0; 3], false); // missing bank also returns zero
        d.put(0xa040_3758, CFG);
        sample(25300, [14, 2, 6], true);
        stock();
        touch(25500, 673, 272, &[6]);
        d.write(MUTE, &[1]);
        sample(25800, [14, 1, 6], true);
        b.touch(26000, 0, 753, 195);
        d.write(APP_KIND, &[1]);
        b.touch(26060, 1, 753, 195);
        assert!(messages.borrow().is_empty());
        d.write(MIX_CONTEXT, &[4]);
        sample(27300, [0; 3], false);
        touch(27500, 753, 195, &[]);
        d.write(MIX_CONTEXT, &[0]);
        d.write(APP_KIND, &[3]);
        sample(28500, [0; 3], false);
        d.write(APP_KIND, &[1]);
        d.write(STS_BASE0, &[30]);
        sample(29700, [0; 3], false);
        b.check_stack();
    };
    return_byte(d, PACKET, 1);
    d.with_code_hook(
        PACKET,
        PACKET,
        |_| {
            let p = d.reg(R0);
            let header = d.bytes(p + 2, 3);
            assert_eq!((header[0], header[2], d.get(p + 8)), (45, 0, 0));
            assert_eq!(d.bytes(p + 12, 1), [0]);
            messages.borrow_mut().push(header[1]);
        },
        check,
    );
}
