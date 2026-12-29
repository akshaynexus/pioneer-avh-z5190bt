use super::*;

extern "C" {
    fn window_open(test: i32);
    fn window_frame(rgba: *const u8);
    fn window_input(x: *mut i32, y: *mut i32) -> i32;
    fn window_close();
    fn window_test_events();
}

fn show(b: &Board, first: bool) -> Vec<u8> {
    let d = &b.d;
    let slot = d.get(BACK_SLOT);
    let buffer = FRAMES[slot as usize];
    if first {
        d.write(buffer, &vec![0x55; PIXELS]);
    }
    d.put(PENDING, 1);
    let pc = PRESENT[0];
    // Run avh_present without installing a per-frame code hook (which flushes
    // Unicorn's JIT TB cache) and preserve hardware slot contents so the real
    // write-only witness fast path stays active across interactive frames.
    let result = b.call_on_task(b.ui, pc, pc + 4, &[0]);
    assert_eq!(result, 1);
    assert_eq!(d.get(FRONT_SLOT), slot);
    assert_eq!(d.get(BACK_SLOT), 1 - slot);
    assert_eq!(d.get(PENDING), 0);
    assert_eq!(b.s(VISIBLE), 1);
    assert_eq!(b.s(DIRTY), 0);
    // Surface is already RGBA32 (matches SDL_PIXELFORMAT_RGBA32 directly).
    let pixels = d.bytes(b.s(SURFACE), PIXELS);
    assert_eq!(pixels.len(), 840 * 480 * 4);
    // SDL copies the full buffer before returning.
    unsafe { window_frame(pixels.as_ptr()) };
    pixels
}

pub fn run(image: &[u8], state: u32, test: bool) {
    unsafe { window_open(test.into()) };
    'boot: loop {
        let b = Board::init(image, state);
        b.start();
        let home = show(&b, true);
        assert_eq!(b.s(PAGE), 0);
        println!("Material 07 Home ready");
        if test {
            unsafe { window_test_events() };
        }
        let mut releases = 0;
        let initial_sound = b.s(SOUND);
        let (mut x, mut y) = (0, 0);
        let mut ms = 3200u32;
        loop {
            let kind = unsafe { window_input(&mut x, &mut y) };
            match kind {
                -1 => {
                    if test {
                        assert_eq!(releases, 3);
                        println!("Controller VM PASS (Home, equalizer drag, settings)");
                    }
                    break 'boot;
                }
                2 => continue 'boot,
                _ => {}
            }
            // Advance the fixture clock only during interaction. Keep input
            // inside the stock compact panel's calibrated touch area.
            ms = ms.wrapping_add(34);
            b.touch(
                ms,
                kind as u32,
                x.clamp(21, 819) as u32,
                y.clamp(1, 479) as u32,
            );
            if b.s(FOCUS) == 0 {
                assert!(!test, "unexpected stock handoff");
                println!("Controller handed off to stock UI. Restarting Material.");
                continue 'boot;
            }
            if b.s(DIRTY) != 0 {
                let pixels = show(&b, false);
                if test && kind == 1 {
                    assert!(pixels != home);
                }
            }
            if test && kind == 1 {
                releases += 1;
                assert_eq!(b.s(PAGE), if releases == 3 { 4 } else { 1 });
                if releases == 2 {
                    assert_ne!(b.s(SOUND), initial_sound);
                }
            }
        }
    }
    unsafe { window_close() };
}
