//! Verify the raw pipe contract through the CLI. No audio hardware needed.
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn render(command: &str, format: &[&str], rate: &str, route: &str, input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_avh-audio"))
        .args([
            command,
            concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/avh-settings.json"),
        ])
        .args(format)
        .args([rate, route])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    output.stdout
}

fn compare(command: &str, format: &[&str], rate: &str, input: &[u8], frames: usize) -> Vec<i32> {
    let wide = render(command, format, rate, "stereo24", input);
    let narrow = render(command, format, rate, "stereo", input);
    assert_eq!(wide.len(), frames * 8);
    assert_eq!(narrow.len(), frames * 4);
    let mut out = Vec::new();
    for (&a, &b) in wide
        .as_chunks::<4>()
        .0
        .iter()
        .zip(narrow.as_chunks::<2>().0)
    {
        let sample = i32::from_le_bytes(a);
        assert!((-8_388_608..=8_388_607).contains(&sample));
        // Both routes mix at full precision before the final rounding step.
        let low = i32::from(i16::from_le_bytes(b));
        assert!((sample - low * 256).abs() <= if low == 32767 { 255 } else { 128 });
        out.push(sample);
    }
    assert!(out.iter().any(|s| s & 255 != 0), "padded 16-bit samples");
    out
}

#[test]
fn stream_keeps_the_original_s16_input_across_read_boundaries() {
    // Cross the live reader's 256-frame boundary twice.
    let bytes = [0, 64, 0, 192].repeat(513);
    let out = compare("stream", &[], "48000", &bytes, 513);
    assert!(out[0] > 0 && out[1] < 0);
}

#[cfg(feature = "airplay")]
#[test]
fn alac24_retains_quiet_samples_and_channel_order() {
    // Length prefix + one uncompressed stereo ALAC partial frame. The
    // input pairs are (5, -7), (127, -63), (0x12345, -0x54321), (max, min).
    let packet = [
        0, 0, 0, 32, 0x20, 0, 0x12, 0, 0, 0, 8, 0, 0, 11, 255, 255, 0xf2, 0, 0, 255, 255, 255,
        0x82, 2, 0x46, 0x8b, 0xf5, 0x79, 0xbe, 255, 255, 255, 0, 0, 1, 0xc0,
    ];
    for rate in ["44100", "48000"] {
        let out = compare("airplay", &["alac24"], rate, &packet, 4);
        assert_eq!(&out[..2], &[1, -1]);
        assert!(out.as_chunks::<2>().0.iter().all(|&[l, r]| l > 0 && r < 0));
    }
}
