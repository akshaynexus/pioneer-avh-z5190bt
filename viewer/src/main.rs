//! Interactive viewer for the ARM programs taken directly from the package.
mod playback;
mod runtime;
use avh_state::{
    surface::{Event, HEIGHT, WIDTH},
    Result, Settings,
};
use playback::Playback;
use runtime::Panel;
use sdl2::{
    event::{Event as Input, WindowEvent},
    keyboard::Keycode,
    mouse::MouseButton,
    pixels::PixelFormatEnum,
    render::{Texture, WindowCanvas},
    Sdl,
};
use std::{
    env,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn display(canvas: &mut WindowCanvas, texture: &mut Texture<'_>, panel: &Panel) -> Result<()> {
    texture.update(None, &panel.pixels, panel.pixels.len() / HEIGHT as usize)?;
    canvas.clear();
    canvas.copy(texture, None, None)?;
    canvas.present();
    Ok(())
}
fn inside(x: i32, y: i32) -> bool {
    (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y)
}
fn interactive(
    sdl: &Sdl,
    panel: &mut Panel,
    canvas: &mut WindowCanvas,
    texture: &mut Texture<'_>,
    mut audio: Option<Playback>,
) -> Result<()> {
    let mut input = sdl.event_pump()?;
    let mut mouse = false;
    let mut paused = false;
    let mut focused = true;
    let mut poll = Instant::now();
    loop {
        if let Some(playback) = &mut audio {
            if playback.pump()? {
                eprintln!("Finished playback. The profile is still editable.");
                audio = None;
            }
        }
        let mut dirty = false;
        let mut motion = None;
        let wait = if audio.is_some() || mouse { 8 } else { 120 };
        let mut first = input.wait_event_timeout(wait);
        while let Some(event) = first.take().or_else(|| input.poll_event()) {
            let msg = match event {
                Input::Quit { .. }
                | Input::Window {
                    win_event: WindowEvent::Close,
                    ..
                }
                | Input::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => return Ok(()),
                Input::KeyDown {
                    keycode: Some(Keycode::Space),
                    repeat: false,
                    ..
                } => {
                    paused = !paused;
                    if let Some(track) = &mut audio {
                        track.pause(paused || !focused)
                    }
                    continue;
                }
                Input::Window {
                    win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
                    ..
                } => {
                    mouse = false;
                    motion = None;
                    focused = false;
                    if let Some(track) = &mut audio {
                        track.pause(true)
                    }
                    Event::Suspend
                }
                Input::Window {
                    win_event: WindowEvent::FocusGained | WindowEvent::Restored,
                    ..
                } => {
                    focused = true;
                    if let Some(track) = &mut audio {
                        track.pause(paused)
                    }
                    Event::Resume
                }
                Input::Window {
                    win_event:
                        WindowEvent::Exposed
                        | WindowEvent::Resized(_, _)
                        | WindowEvent::SizeChanged(_, _),
                    ..
                } => {
                    dirty = true;
                    continue;
                }
                Input::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } if focused && inside(x, y) => {
                    mouse = true;
                    Event::Down(x as u16, y as u16)
                }
                Input::MouseMotion { x, y, .. } if mouse => {
                    if inside(x, y) {
                        motion = Some(Event::Move(x as u16, y as u16));
                        continue;
                    }
                    mouse = false;
                    motion = None;
                    Event::Cancel
                }
                Input::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } if mouse => {
                    mouse = false;
                    if inside(x, y) {
                        Event::Up(x as u16, y as u16)
                    } else {
                        Event::Cancel
                    }
                }
                _ => continue,
            };
            if let Some(m) = motion.take() {
                dirty |= panel.send(m)?;
            }
            dirty |= panel.send(msg)?;
        }
        if let Some(m) = motion.take() {
            dirty |= panel.send(m)?
        }
        if poll.elapsed() >= Duration::from_millis(500) && focused {
            poll = Instant::now();
            dirty |= panel.send(Event::Poll)?;
        }
        if dirty {
            display(canvas, texture, panel)?
        }
    }
}
fn check(
    sdl: &Sdl,
    panel: &mut Panel,
    canvas: &mut WindowCanvas,
    texture: &mut Texture<'_>,
    root: &Path,
    config: &Path,
) -> Result<()> {
    let initial = panel.pixels.clone();
    let flat = Settings::load(config)?.mixer.curve();
    for e in [
        Event::Down(43, 138),
        Event::Suspend,
        Event::Resume,
        Event::Up(43, 138),
    ] {
        panel.send(e)?;
    }
    if panel.pixels != initial {
        return Err("A suspended touch changed the page".into());
    }
    for e in [Event::Down(43, 138), Event::Up(43, 138)] {
        panel.send(e)?;
    }
    if panel.pixels == initial {
        return Err("EQ view unavailable".into());
    }
    display(canvas, texture, panel)?;
    let eq = panel.pixels.clone();
    for e in [Event::Down(419, 263), Event::Move(601, 263)] {
        panel.send(e)?;
    }
    if panel.pixels == eq || Settings::load(config)?.mixer.curve() != flat {
        return Err("The slider must preview without saving".into());
    }
    panel.send(Event::Up(601, 263))?;
    if Settings::load(config)?.mixer.curve() == flat {
        return Err("Slider release failed to save the new curve".into());
    }
    display(canvas, texture, panel)?;
    println!("ARM panel passed navigation, focus loss, drag preview and saved EQ.");
    let mut track = Playback::new(sdl, root, config, None)?;
    let start = Instant::now();
    while !track.pump()? {
        if start.elapsed() > Duration::from_secs(20) {
            return Err("Playback timeout".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    if track.frames != 12000 || !track.nonzero {
        return Err("Missing tone on ARM audio output".into());
    }
    println!("ARM audio passed 12,000 stereo frames through the dummy sound device.");
    drop(track);
    if let Some(clip) = env::var_os("AVH_TEST_JOC") {
        let tap = |panel: &mut Panel, x, y| -> Result<()> {
            panel.send(Event::Down(x, y))?;
            panel.send(Event::Up(x, y))?;
            Ok(())
        };
        tap(panel, 44, 423)?; // Settings
        tap(panel, 601, 117)?; // Spatial audio
        tap(panel, 601, 118)?; // JOC speaker render
        tap(panel, 706, 316)?; // Raise the height fold by one dB.
        if Settings::load(config)?.value("height_db") != 1 {
            return Err("Height control did not persist".into());
        }
        for (objects, expected) in [(true, 9248), (false, 9216)] {
            if !objects {
                tap(panel, 227, 112)?; // Local playback
                tap(panel, 601, 119)?; // Off · stereo
            }
            let mut track = Playback::new(sdl, root, config, Some(Path::new(&clip)))?;
            let start = Instant::now();
            while !track.pump()? {
                if start.elapsed() > Duration::from_secs(30) {
                    return Err("JOC playback timeout".into());
                }
                thread::sleep(Duration::from_millis(5));
            }
            if track.objects != objects || track.frames != expected || !track.nonzero {
                return Err(format!(
                    "Invalid monitor objects={} frames={} signal={}",
                    track.objects, track.frames, track.nonzero
                )
                .into());
            }
        }
        println!("ARM spatial controls passed: 9,248 object-rendered frames and 9,216 stereo fallback frames.");
    }
    Ok(())
}
fn check_boot(
    profile: &Path,
    panel: &mut Panel,
    canvas: &mut WindowCanvas,
    texture: &mut Texture<'_>,
) -> Result<Vec<u8>> {
    let capture = |name: &str, frame: &[u8]| -> Result<()> {
        use std::io::Write;
        if let Some(dir) = env::var_os("AVH_GUEST_CAPTURES") {
            std::fs::File::create_new(Path::new(&dir).join(format!("{name}.uyvy")))?
                .write_all(frame)?;
        }
        Ok(())
    };
    let home = panel.pixels.clone();
    capture("home", &home)?;
    // Clock changes may occur across a minute boundary. Compare the tiles.
    let body = WIDTH as usize * 2 * 80;
    if home.len() != avh_state::uyvy::SIZE
        || home[body..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p == &home[body..body + 4])
    {
        return Err("No visible boot image".into());
    }
    for e in [
        Event::Down(44, 144),
        Event::Suspend,
        Event::Resume,
        Event::Up(44, 144),
    ] {
        panel.send(e)?;
    }
    if panel.pixels[body..] != home[body..] {
        return Err("Interrupted tap changed the boot screen".into());
    }
    let mut taps = Vec::new();
    let mut tap = |p: &mut Panel, x: u16, y: u16| -> Result<()> {
        let before = p.pixels.clone();
        let start = Instant::now();
        p.send(Event::Down(x, y))?;
        let changed = p.send(Event::Up(x, y))?;
        let micros = start.elapsed().as_micros();
        if !changed || p.pixels == before {
            return Err(format!("No change after tap at {x},{y}").into());
        }
        taps.push((x, y, micros));
        display(canvas, texture, p)
    };
    tap(panel, 44, 423)?; // Settings
    let settings = panel.pixels.clone();
    capture("settings", &settings)?;
    tap(panel, 601, 118)?; // Spatial audio
    capture("spatial", &panel.pixels)?;
    tap(panel, 601, 118)?; // JOC speaker render
    let original = panel.pixels.clone();
    capture("atmos", &original)?;
    tap(panel, 706, 316)?; // Height +1
    let changed = Settings::load(profile)?;
    if changed.value("height_db") != 1
        || changed.value("key_r") != 107
        || changed.request() != 100
        || !changed.dark()
    {
        return Err("Booted preferences failed the profile round trip".into());
    }
    if panel.pixels == original {
        return Err("No height change".into());
    }
    tap(panel, 300, 316)?; // Return to 0 dB
    if panel.pixels != original {
        return Err("Height adjustment did not reverse".into());
    }
    tap(panel, 130, 36)?;
    tap(panel, 226, 222)?; // Stereo soundstage
    tap(panel, 706, 163)?; // Width 105%
    tap(panel, 226, 220)?; // Ambience
    tap(panel, 601, 118)?; // Studio
    tap(panel, 706, 277)?; // Rear delay
    capture("stereo", &panel.pixels)?;
    let stage = Settings::load(profile)?;
    if stage.value("stereo_width") != 105
        || stage.value("space") != 1
        || stage.value("rear_lag") != 1
    {
        return Err("Soundstage controls missed the saved profile".into());
    }
    tap(panel, 226, 384)?; // Reset stage
    tap(panel, 130, 36)?;
    tap(panel, 226, 318)?; // Crossover & delay
    tap(panel, 662, 113)?; // Cutoff
    tap(panel, 226, 347)?; // 63 Hz
    tap(panel, 662, 183)?; // Curve
    tap(panel, 601, 118)?; // Butterworth
    tap(panel, 662, 253)?; // Slope
    tap(panel, 226, 216)?; // 24 dB/oct
    tap(panel, 706, 327)?; // Left channel
    tap(panel, 706, 394)?; // Right channel
    tap(panel, 706, 394)?;
    let crossover = Settings::load(profile)?;
    let values = |s: &Settings| {
        ["pcm_hp", "pcm_shape", "pcm_slope", "pcm_left", "pcm_right"].map(|id| s.value(id))
    };
    if values(&crossover) != [6, 1, 2, 1, 2] {
        return Err(format!("Unexpected crossover profile {:?}", values(&crossover)).into());
    }
    capture("crossover", &panel.pixels)?;
    tap(panel, 675, 40)?; // Reset
    if values(&Settings::load(profile)?) != [0; 5] {
        return Err("Crossover reset failed".into());
    }
    tap(panel, 130, 36)?;
    tap(panel, 601, 222)?; // Audio formats
    capture("formats", &panel.pixels)?;
    tap(panel, 130, 36)?;
    tap(panel, 130, 36)?;
    tap(panel, 601, 191)?; // Display & touch
    tap(panel, 601, 222)?; // Theme & clock
    capture("theme", &panel.pixels)?;
    tap(panel, 226, 112)?; // Appearance
    tap(panel, 601, 118)?; // Light
    tap(panel, 130, 36)?;
    tap(panel, 130, 36)?;
    if panel.pixels == settings {
        return Err("Light theme was not applied".into());
    }
    tap(panel, 601, 191)?;
    tap(panel, 601, 222)?;
    tap(panel, 226, 112)?;
    tap(panel, 226, 118)?; // Dark
    tap(panel, 130, 36)?;
    tap(panel, 130, 36)?;
    if panel.pixels != settings {
        return Err("Dark theme did not return".into());
    }
    tap(panel, 226, 416)?; // System
    tap(panel, 226, 174)?; // System information
    capture("information", &panel.pixels)?;
    tap(panel, 130, 36)?;
    tap(panel, 130, 36)?;
    if panel.pixels != settings {
        return Err("System settings did not close".into());
    }
    tap(panel, 226, 120)?; // Sound
    capture("sound", &panel.pixels)?;
    tap(panel, 226, 120)?; // Equalizer & presets
    tap(panel, 785, 38)?; // Pin
    let saved = panel.pixels.clone();
    capture("presets", &saved)?;
    tap(panel, 130, 36)?;
    tap(panel, 130, 36)?;
    if panel.pixels != settings {
        return Err("Could not return to Settings".into());
    }
    tap(panel, 601, 416)?; // Favorites
    tap(panel, 226, 120)?;
    if panel.pixels != saved {
        return Err("Pinned screen did not reopen".into());
    }
    tap(panel, 44, 144)?;
    let flat = Settings::load(profile)?.mixer.curve();
    let drag = |panel: &mut Panel| -> Result<()> {
        for event in [
            Event::Down(419, 263),
            Event::Move(601, 263),
            Event::Up(601, 263),
        ] {
            panel.send(event)?;
        }
        Ok(())
    };
    drag(panel)?;
    let edited = panel.pixels.clone();
    let curve = Settings::load(profile)?.mixer.curve();
    if curve == flat {
        return Err("EQ did not change on the booted panel".into());
    }
    capture("equalizer", &edited)?;
    // A fresh process has no undo history. Use an actual Undo to capture
    // that state, then reapply the edit so the next boot must restore it.
    for (x, y) in [(44, 423), (601, 416), (226, 120), (226, 384)] {
        tap(panel, x, y)?;
    }
    let no_undo = panel.pixels.clone();
    if Settings::load(profile)?.mixer.curve() != flat {
        return Err("Undo did not restore the original curve".into());
    }
    tap(panel, 44, 144)?;
    drag(panel)?;
    if panel.pixels != edited || Settings::load(profile)?.mixer.curve() != curve {
        return Err("Reapplying the same adjustment changed its result".into());
    }
    tap(panel, 44, 237)?;
    tap(panel, 297, 42)?; // Enable the subwoofer before editing its level.
    let trim = Settings::load(profile)?.mixer.trim();
    tap(panel, 676, 200)?;
    let sub = Settings::load(profile)?.mixer;
    if !sub.sub() || sub.trim() != trim + 1 {
        return Err("Subwoofer switch and level did not reach the audio profile".into());
    }
    capture("subwoofer", &panel.pixels)?;
    tap(panel, 44, 330)?;
    capture("display", &panel.pixels)?;
    tap(panel, 44, 50)?;
    if panel.pixels[body..] != home[body..] {
        return Err("Home did not return".into());
    }
    if env::var_os("AVH_PANEL_KERNEL").is_some() {
        // Exclude the host SDL blit, validation and screenshot writes.
        // Each sample includes the full touch and the new guest video frame.
        for (i, (x, y, us)) in taps.iter().enumerate() {
            println!("AVH-TOUCH {i} {x} {y} {us}");
        }
        taps.sort_unstable_by_key(|t| t.2);
        let percentile = |q: usize| taps[(taps.len() * q).div_ceil(100) - 1].2;
        println!(
            "AVH-RESPONSE {} {} {} {}",
            taps.len(),
            percentile(50),
            percentile(95),
            percentile(100)
        );
    }
    println!(
        "Live boot passed dark Home, theme switching, local JOC, soundstage, crossover, delay, focus loss, System Information, Sound, Favorites, EQ drag, subwoofer and display."
    );
    Ok(no_undo)
}
fn run() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if !(2..=3).contains(&args.len()) {
        return Err("Use run-panel.sh [path-to-song] or run-panel.sh --self-test".into());
    }
    let boot = args[0] == "--boot";
    let root = Path::new(&args[0]);
    let config = Path::new(&args[1]);
    let test = args.get(2).is_some_and(|a| a == "--self-test");
    if test {
        if !boot && config.exists() {
            return Err("Self-test must use a fresh temporary profile".into());
        }
        env::set_var("SDL_VIDEODRIVER", "dummy");
        env::set_var("SDL_AUDIODRIVER", "dummy");
    }
    // A cold guest boot can take several seconds. Keep the window hidden
    // until it has a full Home frame to present.
    let sdl = sdl2::init()?;
    let label = if boot {
        match env::var("AVH_PANEL_KERNEL").as_deref() {
            Ok("3") => "AVH-Z5190BT  ·  Material  ·  Linux 3.14.19",
            Ok("6") => "AVH-Z5190BT  ·  Material  ·  Linux 6.18.71",
            Ok(_) => return Err("Unknown Linux panel guest".into()),
            Err(_) => "AVH-Z5190BT  ·  Material  ·  ARM boot",
        }
    } else {
        "AVH-Z5190BT  ·  ARM lab"
    };
    let window = sdl
        .video()?
        .window(label, WIDTH, HEIGHT)
        .position_centered()
        .hidden()
        .resizable()
        .allow_highdpi()
        .build()?;
    let mut canvas = window.into_canvas().software().build()?;
    canvas.set_logical_size(WIDTH, HEIGHT)?;
    let maker = canvas.texture_creator();
    let format = if boot {
        PixelFormatEnum::UYVY
    } else {
        PixelFormatEnum::RGBA32
    };
    let mut texture = maker.create_texture_streaming(format, WIDTH, HEIGHT)?;
    let profile = if boot && !test {
        std::path::PathBuf::from(
            env::var_os("AVH_VIEW_PROFILE")
                .ok_or("Use run-boot.sh to choose the local state directory")?,
        )
    } else if boot {
        config.join("self-test.json")
    } else {
        config.to_path_buf()
    };
    let mut panel = if boot {
        if test {
            if profile.try_exists()? {
                return Err("Test profile exists".into());
            }
            let mut seed = Settings::default();
            seed.set("key_r", 107);
            seed.save(&profile)?;
        }
        let start = Instant::now();
        let guest = Panel::boot(config, &profile)?;
        if test && env::var_os("AVH_PANEL_KERNEL").is_some() {
            println!("AVH-FIRST-FRAME {}", start.elapsed().as_micros());
        }
        guest
    } else {
        Panel::new(root, config)?
    };
    display(&mut canvas, &mut texture, &panel)?;
    if !test {
        canvas.window_mut().show();
    }
    if boot && test {
        let pinned = check_boot(&profile, &mut panel, &mut canvas, &mut texture)?;
        let saved = Settings::load(&profile)?;
        if saved.favorites != ["eq"]
            || saved.mixer.curve()[0] == 0
            || !saved.mixer.sub()
            || !saved.dark()
            || saved.value("height_db") != 0
        {
            return Err("Live touch updates did not reach the saved profile".into());
        }
        println!("AVH profile passed host import, touch edits and validated export.");
        if let Some(clip) = env::var_os("AVH_TEST_JOC") {
            let mut audio = Playback::new(&sdl, config, &profile, Some(Path::new(&clip)))?;
            let start = Instant::now();
            while !audio.pump()? {
                if start.elapsed() > Duration::from_secs(30) {
                    return Err("No boot-session audio".into());
                }
                thread::sleep(Duration::from_millis(5));
            }
            if !audio.objects || audio.frames != 9248 || !audio.nonzero {
                return Err("Boot-session monitor failed".into());
            }
            println!("AVH live audio passed through the booted profile and the ARM JOC monitor.");
        }
        // Repeat from a cold filesystem, leaving the first VM and its RAM
        // behind. Only the validated snapshot can restore the pinned page.
        let plain = panel.pixels.clone();
        panel.close()?;
        std::fs::remove_file(config.join("display.sock"))?;
        std::fs::rename(config.join("boot.log"), config.join("first.log"))?;
        let mut expected = saved;
        expected.set("home_background", 3);
        expected.save(&profile)?;
        std::fs::write(
            config.join(avh_state::transfer::IMAGE),
            vec![200; avh_state::transfer::RGB_SIZE],
        )?;
        let start = Instant::now();
        panel = Panel::boot(config, &profile)?;
        let restored = start.elapsed().as_micros();
        if panel.pixels == plain || Settings::load(&profile)? != expected {
            return Err("Cold boot did not restore the profile and background".into());
        }
        if env::var_os("AVH_PANEL_KERNEL").is_some() {
            println!("AVH-RESTORED-FRAME {restored}");
        }
        for (x, y) in [(44, 423), (601, 416), (226, 120)] {
            panel.send(Event::Down(x, y))?;
            panel.send(Event::Up(x, y))?;
        }
        if panel.pixels != pinned {
            return Err(
                "Cold boot did not reopen the same pinned page with a clean undo history".into(),
            );
        }
        println!(
            "AVH restart passed saved EQ, theme, background and favorite page after a cold boot."
        );
    } else if test {
        check(&sdl, &mut panel, &mut canvas, &mut texture, root, config)?;
    } else {
        let audio = args
            .get(2)
            .map(|path| {
                Playback::new(
                    &sdl,
                    if boot { config } else { root },
                    &profile,
                    Some(Path::new(path)),
                )
            })
            .transpose()?;
        println!(
            "ARM profile at {}. Escape exits. Space pauses or resumes local audio.",
            profile.display()
        );
        interactive(&sdl, &mut panel, &mut canvas, &mut texture, audio)?;
    }
    panel.close()
}
fn main() {
    if let Err(e) = run() {
        eprintln!("AVH viewer: {e}");
        std::process::exit(1)
    }
}
