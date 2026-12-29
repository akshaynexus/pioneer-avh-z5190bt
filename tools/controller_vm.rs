use super::*;

extern "C" {
    fn window_open(test: i32);
    fn window_frame(rgba: *const u8);
    fn window_input(x: *mut i32, y: *mut i32) -> i32;
    fn window_close();
    fn window_test_events();
}

fn show(b: &Board) -> Vec<u8> {
    let pixels = b.present(0, true);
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
        let home = show(&b);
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
                let pixels = show(&b);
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
