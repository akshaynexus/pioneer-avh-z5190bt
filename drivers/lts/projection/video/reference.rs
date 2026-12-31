// SPDX-License-Identifier: LGPL-2.1-or-later
//! Host-only independent YUV reference for the emulated RGB565 panel.
use std::{
    env, fs,
    io::{self, Read},
    process::Command,
};

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    b << 16 | a
}

fn panel(video: &[u8], index: usize) -> Vec<u8> {
    const N: usize = 800 * 480;
    const FRAME: usize = N * 3 / 2;
    assert_eq!(video.len(), 6 * FRAME, "expected six frames");
    let frame = &video[index * FRAME..][..FRAME];
    let mut screen = vec![0; 840 * 480 * 2];
    for y in 0..480 {
        for x in 0..800 {
            let chroma = (y / 2) * 400 + x / 2;
            let luma = 298 * (i32::from(frame[y * 800 + x]) - 16);
            let u = i32::from(frame[N + chroma]) - 128;
            let v = i32::from(frame[N + N / 4 + chroma]) - 128;
            // BT.601 studio range. VFB red is in bits 0..4, blue in 11..15.
            let red = ((luma + 409 * v + 128) >> 11).clamp(0, 31);
            let green = ((luma - 100 * u - 208 * v + 128) >> 10).clamp(0, 63);
            let blue = ((luma + 516 * u + 128) >> 11).clamp(0, 31);
            let pixel = (red | green << 5 | blue << 11) as u16;
            let start = 2 * (y * 840 + x + 20);
            screen[start..start + 2].copy_from_slice(&pixel.to_le_bytes());
        }
    }
    screen
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--switch" {
        let mut data = vec![];
        io::stdin().read_to_end(&mut data)?;
        assert_eq!(data.len(), (800 * 480 * 6 + 1280 * 720 * 3) * 3 / 2);
        println!(
            "AVH-VIDEO width=1280 height=720 frames=9 adler32={:08x}",
            adler32(&data)
        );
        return Ok(());
    }
    let (source, dest, live) = match args.as_slice() {
        [source, dest] => (source, dest, None),
        [source, dest, live] => (source, dest, Some(live)),
        _ => {
            return Err(io::Error::other(
                "expected input.h264 output.rgb565 [live.rgb565]",
            ))
        }
    };
    let output = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(source)
        .args(["-pix_fmt", "yuv420p", "-f", "rawvideo", "-"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    fs::write(dest, panel(&output.stdout, 5))?;
    if let Some(live) = live {
        // The Annex B parser buffers the last access unit until EOF. On a
        // paused baseline stream the fifth image is the last complete one.
        fs::write(live, panel(&output.stdout, 4))?;
    }
    println!(
        "AVH-VIDEO width=800 height=480 frames=6 adler32={:08x}",
        adler32(&output.stdout)
    );
    Ok(())
}
