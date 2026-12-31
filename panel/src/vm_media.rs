//! Host-only macOS Now Playing reader for the accelerated controller VM.
//! Full snapshots arrive on a pipe. No listener, artwork files or media logs.
use crate::{
    artwork::{self, BYTES, SIDE},
    media::{self, Now},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{imageops::FilterType, ImageReader, Limits};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Cursor, Read},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LINE: u64 = 16 * 1024 * 1024;

#[repr(C)]
pub struct Mailbox {
    seq: u32,
    art_revision: u32,
    art_len: u32,
    now: Now,
    album: [u8; 96],
    blocks: [u8; BYTES],
}

const _: () = assert!(size_of::<Mailbox>() == 12 + 352 + BYTES);

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

fn text(s: &Value) -> [u8; 96] {
    let mut bytes = [0; 96];
    let mut at = 0;
    for ch in s.as_str().unwrap_or_default().trim().chars() {
        if at + ch.len_utf8() > bytes.len() {
            break;
        }
        let ch = if ch.is_control() { ' ' } else { ch };
        at += ch.encode_utf8(&mut bytes[at..]).len();
    }
    bytes
}

fn thumbnail(encoded: &str) -> Option<Vec<u8>> {
    let raw = STANDARD.decode(encoded).ok()?;
    let mut reader = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    // Crop before resampling so even very wide video thumbnails stay bounded.
    let s = image.width().min(image.height());
    if s == 0 {
        return None;
    }
    let rgb = image
        .crop_imm((image.width() - s) / 2, (image.height() - s) / 2, s, s)
        .resize_exact(SIDE as u32, SIDE as u32, FilterType::Triangle)
        .to_rgb8();
    let mut pixels = Vec::with_capacity(SIDE * SIDE * 2);
    for &image::Rgb([r, g, b]) in rgb.pixels() {
        let v = ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3);
        pixels.extend_from_slice(&v.to_le_bytes());
    }
    Some(artwork::encode::blocks(&pixels))
}

struct Snapshot {
    now: Now,
    album: [u8; 96],
    at: u64,
    rate: f64,
    art_revision: u32,
    art: Option<Arc<[u8]>>,
}

impl Snapshot {
    fn report(&self, us: u64) -> Now {
        let mut now = self.now;
        if now.state == media::PLAYING && self.at != 0 {
            let elapsed = (us.saturating_sub(self.at) as f64 * self.rate / 1000.) as u32;
            now.position_ms = now.position_ms.saturating_add(elapsed);
            now.position_ms -= now.position_ms % 250;
        }
        if now.duration_ms > 0 {
            now.position_ms = now.position_ms.min(now.duration_ms);
        }
        now
    }

    fn publish(&self, dst: &mut Mailbox, us: u64) {
        let now = self.report(us);
        if dst.now == now && dst.album == self.album && dst.art_revision == self.art_revision {
            return;
        }
        if dst.art_revision != self.art_revision {
            dst.art_revision = self.art_revision;
            dst.art_len = 0;
            if let Some(art) = &self.art {
                dst.blocks.copy_from_slice(art);
                dst.art_len = BYTES as u32;
            } else {
                dst.blocks.fill(0);
            }
        }
        dst.now = now;
        dst.album = self.album;
        dst.seq = dst.seq.wrapping_add(1).max(1);
    }
}

#[derive(Default)]
struct Stream {
    identity: Vec<Value>,
    item: u32,
    encoded: String,
    art: Option<Arc<[u8]>>,
    revision: u32,
}

impl Stream {
    fn update(&mut self, v: &Value, received: u64) -> Snapshot {
        // The phone may publish album text after the title. Match the
        // controller's treatment of album as metadata on the same track.
        let id: Vec<_> = ["bundleIdentifier", "uniqueIdentifier", "title", "artist"]
            .map(|field| v[field].clone())
            .into();
        if id != self.identity {
            self.item = self.item.wrapping_add(1).max(1);
            self.identity = id;
        }
        let title = text(&v["title"]);
        let available = title[0] != 0;
        let encoded = if available {
            v["artworkData"].as_str().unwrap_or("")
        } else {
            ""
        };
        if self.encoded != encoded {
            self.revision = self.revision.wrapping_add(1).max(1);
            self.encoded = encoded.to_owned();
            self.art = thumbnail(encoded).map(Arc::from);
        }
        let ms = |key: &str| (v[key].as_f64().unwrap_or_default() / 1000.) as u32;
        let rate = v["playbackRate"].as_f64().unwrap_or(1.).clamp(0., 16.);
        let playing = v["playing"]
            .as_bool()
            .unwrap_or_else(|| v["playbackRate"].as_f64().is_some_and(|r| r > 0.));
        let at = if v["elapsedTimeMicros"].is_number() {
            v["timestampEpochMicros"].as_u64().unwrap_or(received)
        } else {
            0
        };
        let duration = ms("durationMicros");
        let mut now = Now {
            // The guest supplies the actual session immediately before delivery.
            session: 1,
            source: 2,
            item: 0,
            state: 0,
            caps: 0,
            modes: 0,
            position_ms: 0,
            duration_ms: 0,
            band: 0,
            khz: 0,
            presets: [0; 6],
            title,
            artist: text(&v["artist"]),
        };
        if available {
            now.item = self.item;
            now.state = if playing {
                media::PLAYING
            } else {
                media::PAUSED
            };
            now.duration_ms = duration;
            now.position_ms = ms("elapsedTimeMicros");
            now.caps = media::PLAYBACK | media::SKIP | media::SHUFFLE | media::REPEAT;
            if duration != 0 {
                now.caps |= media::SEEK;
            }
            for (key, mode) in [
                ("repeatMode", media::REPEAT),
                ("shuffleMode", media::SHUFFLE),
            ] {
                if matches!(v[key].as_u64(), Some(2 | 3)) {
                    now.modes |= mode;
                }
            }
        }
        Snapshot {
            now,
            album: if available {
                text(&v["album"])
            } else {
                [0; 96]
            },
            at,
            rate,
            art_revision: self.revision,
            art: self.art.clone(),
        }
    }
}

type Latest = Arc<Mutex<Option<Snapshot>>>;
struct Reader {
    child: Child,
    latest: Latest,
}
static READER: Mutex<Option<Reader>> = Mutex::new(None);

fn read_stream(mut input: impl BufRead, latest: Latest) {
    let mut stream = Stream::default();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if !matches!(input.by_ref().take(MAX_LINE).read_until(b'\n', &mut bytes),Ok(n) if n>0) {
            break;
        }
        if !bytes.ends_with(b"\n") {
            if input.skip_until(b'\n').is_err() {
                break;
            }
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if event["diff"] == true || event.get("payload").is_none() {
            continue;
        }
        let snapshot = stream.update(&event["payload"], clock());
        *latest.lock().unwrap() = Some(snapshot);
    }
    *latest.lock().unwrap() = Some(stream.update(&Value::Null, clock()));
}

#[no_mangle]
pub extern "C" fn avh_vm_wireless_report() -> u32 {
    let r = avh_state::wireless::Report::read();
    u32::from_le_bytes([r.state, r.configured, r.platform, r.error])
}

#[no_mangle]
pub extern "C" fn avh_vm_media_start() -> bool {
    let mut reader = READER.lock().unwrap();
    if reader.is_some() {
        return false;
    }
    let Ok(mut child) = Command::new("media-control")
        .args(["stream", "--micros", "--no-diff"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let latest = Latest::default();
    let out = child.stdout.take().unwrap();
    let notify = latest.clone();
    std::thread::spawn(move || read_stream(BufReader::new(out), notify));
    *reader = Some(Reader { child, latest });
    true
}

/// # Safety
/// Only the host writes this aligned, zero-initialized mailbox, between CPU slices.
#[no_mangle]
pub unsafe extern "C" fn avh_vm_media_poll(dst: *mut Mailbox) {
    if let Some(r) = READER.lock().unwrap().as_ref() {
        if let Ok(slot) = r.latest.try_lock() {
            if let Some(s) = slot.as_ref() {
                s.publish(unsafe { &mut *dst }, clock());
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn avh_vm_media_stop() {
    if let Some(mut reader) = READER.lock().unwrap().take() {
        let _ = reader.child.kill();
        let _ = reader.child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clock_and_track_identity_follow_full_updates() {
        let mut reader = Stream::default();
        let mut input = json!({"bundleIdentifier":"music","title":"After\nHours","artist":"雪".repeat(40),
            "playing":true,"elapsedTimeMicros":2000000,"timestampEpochMicros":1000000,
            "durationMicros":8000000,"shuffleMode":2,"repeatMode":3});
        let n = reader.update(&input, 1000000).report(2500000);
        assert!(n.valid());
        assert_eq!(n.position_ms, 3500);
        assert_eq!(n.modes, media::SHUFFLE | media::REPEAT);
        assert_eq!(n.title(), "After Hours");
        assert_eq!(n.artist().chars().count(), 32);
        input["playing"] = false.into();
        let paused = reader.update(&input, 4000000).report(7000000);
        assert_eq!(paused.item, n.item);
        assert_eq!(paused.position_ms, 2000);
        assert_eq!(paused.state, media::PAUSED);
        input["title"] = "Next".into();
        let next = reader.update(&input, 5000000).report(5000000);
        assert_ne!(next.item, paused.item);
        let cleared = reader.update(&Value::Null, 0).report(0);
        assert!(cleared.valid());
        assert_eq!(cleared.state, 0);
    }

    #[test]
    fn late_cover_and_removal_are_published_without_changing_track() {
        let mut reader = Stream::default();
        let mut input = json!({"title":"Track","artist":"Artist","playing":true});
        let first = reader.update(&input, 1000000);
        let mut dst = Mailbox {
            seq: 0,
            art_revision: 0,
            art_len: 0,
            now: first.now,
            album: [0; 96],
            blocks: [0; BYTES],
        };
        assert_eq!(first.now.caps & media::SEEK, 0);
        input["album"] = "夜の音".into();
        reader.update(&input, 1000000).publish(&mut dst, 1000000);
        assert_eq!(dst.now.item, first.now.item);
        assert_eq!(crate::bridge::cstr_clean(&dst.album), "夜の音");
        assert_eq!(dst.seq, 1);
        input["album"] = Value::Null;
        reader.update(&input, 1000000).publish(&mut dst, 1000000);
        assert_eq!(dst.album, [0; 96]);
        assert_eq!(dst.seq, 2);
        let mut image = tiny_skia::Pixmap::new(7, 5).unwrap();
        image.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        input["artworkData"] = STANDARD.encode(image.encode_png().unwrap()).into();
        let second = reader.update(&input, 2000000);
        second.publish(&mut dst, 2000000);
        assert_eq!(dst.now.item, first.now.item);
        assert_eq!(dst.art_len as usize, BYTES);
        assert_eq!(&dst.blocks[..2], &[0, 0xf8]);
        let seq = dst.seq;
        reader.update(&input, 3000000).publish(&mut dst, 3000000);
        assert_eq!(dst.seq, seq);
        input["artworkData"] = "invalid artwork".into();
        reader.update(&input, 4000000).publish(&mut dst, 4000000);
        assert_eq!(dst.art_len, 0);
        assert!(dst.blocks.iter().all(|&b| b == 0));
    }

    #[test]
    fn child_pipe_sends_snapshot_and_clears_on_exit() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let (mut tx, rx) = UnixStream::pair().unwrap();
        let slot = Latest::default();
        let sender = slot.clone();
        let worker = std::thread::spawn(move || read_stream(BufReader::new(rx), sender));
        tx.write_all(b"bad json\n{\"diff\":false,\"payload\":{\"title\":\"Live stream\",\"playing\":true}}\n").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while slot.lock().unwrap().is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            slot.lock().unwrap().as_ref().unwrap().now.title(),
            "Live stream"
        );
        drop(tx);
        worker.join().unwrap();
        assert_eq!(slot.lock().unwrap().as_ref().unwrap().now.state, 0);
    }
}
