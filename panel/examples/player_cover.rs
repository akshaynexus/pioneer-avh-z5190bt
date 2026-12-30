//! Render a local PNG through the actual player without bundling it in firmware.
//! cargo run --release -p avh-panel --example player_cover -- cover.png out.png "Title" "Artist"
use avh_panel::{
    artwork::Cover,
    ui::{Page, Panel},
};
#[path = "common/cover.rs"]
mod cover;

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert!(
        (5..=6).contains(&args.len()),
        "Expected cover.png out.png title artist [usb|thumb|light|home|eq|settings|focus]"
    );
    let mode = args.get(5).map(String::as_str).unwrap_or("bt");
    assert!(matches!(
        mode,
        "bt" | "usb" | "thumb" | "light" | "home" | "eq" | "settings" | "focus"
    ));
    let mut p = Panel::new(Default::default());
    p.factory_home = true;
    p.receiver_build = true;
    p.page = match mode {
        "home" => Page::Home,
        "eq" => Page::Eq,
        "settings" => Page::Settings,
        _ => Page::Player,
    };
    if mode == "light" {
        p.settings.set("theme_mode", 1);
    }
    let source = if mode == "usb" { 4 } else { 2 };
    p.settings.mixer.choose_source(source);
    let now = cover::track(1, source as u32, &args[3], &args[4]);
    p.now = Some(now);
    p.cover = if matches!(mode, "thumb" | "home" | "eq" | "settings" | "focus") {
        Cover::from_blocks(&now, &cover::blocks(&args[1]))
    } else {
        Cover::from_rgb565(&now, 288, &cover::thumbnail(&args[1], 288))
    };
    if mode == "focus" {
        p.motion.focus_cover();
        let mut last = 0;
        for ms in (0..=340).step_by(17) {
            p.motion.advance(ms);
            if p.motion.cover_radius == last {
                continue;
            }
            last = p.motion.cover_radius;
            let file = std::path::Path::new(&args[2]).with_extension(format!("{ms}.png"));
            p.render().p.pixels.save_png(file).unwrap();
            if last == 0 {
                break;
            }
        }
    }
    let frame = p.render();
    println!(
        "Primary #{:06x}, surface #{:06x}",
        frame.p.t.key, frame.p.t.canvas
    );
    frame.p.pixels.save_png(&args[2]).unwrap();
}
