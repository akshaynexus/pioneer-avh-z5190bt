//! Exercise the same ARM object shipped for board integration, through its C
//! task interface. The capture program supplies memory, a clock and coordinates.
//! It cannot establish a physical display grant or validate a USB updater.
use avh_state::{catalog, Settings};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

struct Task {
    arm: Child,
    tx: ChildStdin,
    rx: ChildStdout,
    info: [u32; 19],
    ms: u32,
    root: PathBuf,
    pages: BTreeSet<u32>,
    images: usize,
    peak: u32,
}
impl Drop for Task {
    fn drop(&mut self) {
        if matches!(self.arm.try_wait(), Ok(None)) {
            let _ = self.arm.kill();
            let _ = self.arm.wait();
        }
    }
}
impl Task {
    fn start(elf: &Path, root: PathBuf) -> Self {
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("settings")).unwrap();
        let mut arm = Command::new("qemu-arm")
            .arg("-cpu")
            .arg("cortex-a9")
            .arg(elf)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let tx = arm.stdin.take().unwrap();
        let rx = arm.stdout.take().unwrap();
        let mut task = Self {
            arm,
            tx,
            rx,
            info: [0; 19],
            ms: 1,
            root,
            pages: BTreeSet::new(),
            images: 0,
            peak: 0,
        };
        task.received();
        task
    }
    fn received(&mut self) {
        let mut b = [0; 76];
        if let Err(e) = self.rx.read_exact(&mut b) {
            panic!(
                "Target stopped {e}. C exit code is the failing line. {:?}",
                self.arm.wait()
            );
        }
        for (dst, v) in self.info.iter_mut().zip(b.as_chunks::<4>().0) {
            *dst = u32::from_le_bytes(*v);
        }
        self.peak = self.peak.max(self.info[14]);
    }
    fn send(&mut self, kind: u32, focus: u32, x: u32, y: u32) {
        self.ms = self.ms.wrapping_add(34);
        let bytes = [kind, focus, x, y, self.ms].map(u32::to_le_bytes);
        self.tx.write_all(bytes.as_flattened()).unwrap();
        if (1..=15).contains(&kind) || (17..=23).contains(&kind) {
            self.received();
        }
    }
    fn event(&mut self, kind: u32, x: u32, y: u32) {
        self.send(kind, self.info[0], x, y);
    }
    fn key(&mut self, code: u32) {
        self.event(code, 0, 0);
    }
    fn tap(&mut self, x: u32, y: u32) {
        self.event(1, x, y);
        self.event(3, x, y);
        assert_ne!(self.info[11] & 1, 0, "no frame after tap ({x},{y})");
    }
    fn tile(&mut self, i: usize, n: usize, dense: bool) {
        let cols = if dense { 3 } else { 2 };
        let pitch = if dense { 236 } else { 360 };
        let w = if dense { 226 } else { 344 };
        let h = (388 / n.div_ceil(cols) as u32).min(if dense { 126 } else { 96 });
        self.tap(
            112 + pitch * (i % cols) as u32 + w / 2,
            78 + h * (i / cols) as u32 + h / 2,
        );
    }
    fn capture(&mut self, name: &str) {
        self.key(100);
        let mut pixels = vec![0; 840 * 480 * 4];
        self.rx.read_exact(&mut pixels).unwrap();
        encode_rgba(pixels, name, &self.root.join(format!("{name}.png")));
        self.images += 1;
    }
    fn report(&mut self, session: u32, track: u32) {
        let source = self.info[3];
        let mut words = [0u32; 16];
        words[..4].copy_from_slice(&[session, source, track, 2]);
        let (title, artist) = match source {
            2 | 4 => {
                words[4..8].copy_from_slice(&[31, 8, 97000, 244000]);
                if source == 2 {
                    ("Between Stations", "North Quay · Bluetooth test")
                } else {
                    words[3] = 3;
                    words[5] = 16;
                    ("Light on the Water", "Studio session · USB test")
                }
            }
            3 => {
                words[4] = 480;
                if track == 1 {
                    words[9..]
                        .copy_from_slice(&[96300, 88300, 92500, 96300, 99100, 102500, 106750]);
                    ("Studio FM", "")
                } else {
                    words[8..].copy_from_slice(&[3, 810, 540, 693, 810, 1017, 1161, 0]);
                    ("Studio AM", "")
                }
            }
            5 => ("", ""),
            _ => unreachable!(),
        };
        self.key(16);
        self.tx
            .write_all(words.map(u32::to_le_bytes).as_flattened())
            .unwrap();
        for text in [title, artist] {
            let mut field = [0u8; 96];
            field[..text.len()].copy_from_slice(text.as_bytes());
            self.tx.write_all(&field).unwrap();
        }
        self.received();
    }
    fn expect_command(&mut self, x: u32, y: u32, kind: u32, arg: u32) {
        self.tap(x, y);
        assert_eq!(self.info[11], 65);
        assert_eq!(&self.info[17..], [kind, arg]);
    }
    fn sources(&mut self) {
        for (i, name) in ["bluetooth", "radio", "usb", "aux"].into_iter().enumerate() {
            let source = 2 + i as u32;
            self.key(5);
            self.tap(222 + 240 * (source % 3), 174 + 190 * (source / 3));
            assert_eq!((self.info[3], self.info[9]), (source, 7));
            assert_ne!(self.info[11] & 4, 0);
            let session = self.info[15];
            assert_ne!(session, 0);
            assert_eq!(self.info[16], 0);
            self.capture(&format!("{name}-offline"));
            self.report(session - 1, 1);
            assert_eq!(self.info[16], 0);
            self.report(session, 1);
            assert_eq!(self.info[16], 1);
            self.capture(name);
            match source {
                2 | 4 => {
                    let toggle = if source == 2 { 3 } else { 2 };
                    self.event(18, session - 1, 1);
                    assert_eq!(self.info[11], 0);
                    for (key, request) in [(18, 1), (19, toggle), (20, 4)] {
                        self.event(key, session, 1);
                        assert_eq!(self.info[11], 65);
                        assert_eq!(&self.info[17..], [request, 0]);
                    }
                    self.expect_command(620, 314, toggle, 0);
                    self.expect_command(476, 314, 1, 0);
                    self.expect_command(764, 314, 4, 0);
                    self.expect_command(550, 437, 6, u32::from(source == 4));
                    self.expect_command(690, 437, 7, u32::from(source == 2));
                    self.event(1, 528, 224);
                    self.event(2, 712, 224);
                    if source == 2 {
                        self.capture("seek");
                    }
                    self.event(3, 712, 224);
                    assert_eq!(&self.info[17..], [5, 183000]);
                    assert_eq!(self.info[11], 65);
                    self.event(1, 620, 314);
                    self.report(session, 2);
                    self.event(3, 620, 314);
                    assert_eq!(self.info[11] & 64, 0);
                }
                3 => {
                    for (x, y, kind, arg) in [
                        (410, 152, 8, 0),
                        (774, 152, 9, 0),
                        (441, 244, 10, 0),
                        (743, 244, 11, 0),
                        (441, 337, 13, 0),
                        (592, 244, 12, 1),
                    ] {
                        self.expect_command(x, y, kind, arg);
                    }
                    self.event(20, session, 1);
                    assert_eq!(self.info[17], 11);
                    self.report(session, 2);
                    self.capture("am");
                    self.expect_command(592, 244, 12, 0);
                    self.tap(721, 39);
                    assert_eq!(self.info[9], 4);
                    self.key(6);
                    assert_eq!(self.info[9], 7);
                }
                _ => {
                    for key in [21, 22, 23, 23] {
                        self.key(key);
                        assert_eq!(self.info[11], 1 | 2 | 32);
                    }
                    for x in [154, 314, 234, 234] {
                        self.tap(x, 438);
                        assert_eq!(self.info[11], 1 | 2 | 32);
                    }
                }
            }
        }
        self.key(5);
    }
    fn finish(&mut self) {
        self.key(0);
        let mut bytes = [0; 4];
        self.rx.read_exact(&mut bytes).unwrap();
        let len = u32::from_le_bytes(bytes) as usize;
        assert!((1..=65536).contains(&len));
        let mut bytes = vec![0; len];
        self.rx.read_exact(&mut bytes).unwrap();
        let mut stack = [0; 4];
        self.rx.read_exact(&mut stack).unwrap();
        let touched = u32::from_le_bytes(stack);
        assert!((4..256 * 1024).contains(&touched) && touched.is_multiple_of(4));
        println!("ARM  stack high-water mark {touched} bytes");
        assert!(self.arm.wait().unwrap().success());
        let s = Settings::parse(&bytes).unwrap();
        assert!(s.dark() && s.mixer.sub() && s.mixer.gain(0) > 0);
        assert_eq!(s.favorites, ["atmos"]);
        assert_eq!(s.request(), 100);
    }
}
const NATIVE_CAPTURES: [&str; 7] = [
    "home",
    "equalizer",
    "subwoofer",
    "display",
    "settings",
    "spatial",
    "atmos",
];

fn encode_rgba(pixels: Vec<u8>, name: &str, out_png: &Path) {
    assert_eq!(
        pixels.len(),
        840 * 480 * 4,
        "unexpected RGBA size for {name}"
    );
    assert!(
        pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
        "transparent pixel in {name}"
    );
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 180)
            .count()
            > 300,
        "blank capture for {name}"
    );
    if name == "home" {
        assert_eq!(pixels[3356..3360], [17, 19, 24, 255]);
    }
    let size = tiny_skia::IntSize::from_wh(840, 480).unwrap();
    let image = tiny_skia::Pixmap::from_vec(pixels, size).unwrap();
    image.save_png(out_png).unwrap();
}

fn encode_native(dir: &Path) {
    assert!(
        fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false),
        "expected an existing capture directory: {}",
        dir.display()
    );
    let mut seen = BTreeSet::new();
    for name in NATIVE_CAPTURES {
        let raw = dir.join(format!("{name}.rgba"));
        let pixels =
            fs::read(&raw).unwrap_or_else(|e| panic!("failed to read {}: {e}", raw.display()));
        assert!(
            seen.insert(pixels.clone()),
            "duplicate native capture for {name}"
        );
        encode_rgba(pixels, name, &dir.join(format!("{name}.png")));
    }
    println!(
        "Encoded {} native application captures to PNG in {}",
        NATIVE_CAPTURES.len(),
        dir.display()
    );
}

fn main() {
    let mut args = env::args_os().skip(1);
    let first = args.next().expect("ARM consumer or --encode-native");
    if first == "--encode-native" {
        let dir = PathBuf::from(args.next().expect("native capture directory"));
        assert!(
            args.next().is_none(),
            "expected only --encode-native <directory>"
        );
        encode_native(&dir);
        return;
    }
    let elf = PathBuf::from(first);
    let root = PathBuf::from(args.next().expect("fresh output directory"));
    assert!(args.next().is_none());
    let mut t = Task::start(&elf, root);
    assert_eq!(t.info[0], 0);
    t.key(104); // allocation and replacement of a full RGB background
    t.key(11);
    assert_ne!(t.info[0], 0);
    assert_eq!(&t.info[5..8], [100, 1, 0]);
    t.capture("home");
    t.key(105); // padded UYVY scanout before returning to RGBA
    t.key(101); // previously decoded 5.1.4 and stereo PCM on this ARM build
    t.sources();
    t.tap(218, 176);
    assert_eq!(t.info[9], 5);
    assert_ne!(t.info[11] & 4, 0);
    t.capture("carplay");
    t.key(5);
    t.tap(458, 176);
    assert_eq!(t.info[9], 6);
    t.capture("android-auto");
    t.key(5);
    t.tap(44, 145);
    assert_eq!(t.info[9], 1);
    let focus = t.info[0];
    let old = t.info[1];
    t.event(1, 676, 264);
    t.key(12);
    assert_eq!(t.info[0], 0);
    t.key(103);
    t.key(11);
    assert_ne!(focus, t.info[0]);
    t.send(3, focus, 676, 264);
    assert_eq!(t.info[1], old);
    t.tap(676, 264);
    assert_eq!(t.info[11] & (2 | 32), 2 | 32);
    t.tap(676, 264);
    t.tap(260, 326);
    t.tap(676, 388);
    t.capture("equalizer");
    let base = t.info[1];
    t.event(1, 240, 127);
    t.event(2, 243, 111);
    assert_eq!(t.info[1], base);
    t.event(3, 243, 111);
    assert_ne!(t.info[1], base);
    assert_ne!(t.info[11] & 32, 0);
    t.capture("bands");
    t.tap(760, 41); // Undo all the motion in one operation.
    t.key(8);
    t.tap(292, 42);
    t.tap(676, 200);
    t.capture("subwoofer");
    t.key(9);
    t.event(1, 650, 247);
    t.event(2, 230, 247);
    assert_eq!(t.info[5], 100);
    t.event(3, 230, 247);
    assert!(t.info[5] < 30);
    let light = t.info[5];
    let rev = t.info[1];
    t.tap(421, 42); // reversible sunlight, even from a low manual request
    assert_eq!(&t.info[5..7], [100, 0]);
    assert_eq!(t.info[1], rev);
    assert_eq!(t.info[11], 1 | 16);
    t.capture("sunlight");
    t.event(17, 68, 59940);
    assert_eq!(t.info[5], 100);
    assert_ne!(t.info[11] & 1, 0);
    t.event(17, u32::MAX, 0);
    t.tap(421, 42);
    assert_eq!(&t.info[5..7], [light, 1]);
    assert_eq!(t.info[1], rev);
    t.tap(720, 423);
    assert_eq!(t.info[5], 100);
    t.capture("display");
    t.key(102); // display revoked between drawing a frame and presenting it
    t.key(5);
    assert_eq!(t.info[0], 0);
    assert_eq!(t.info[13], 2);
    t.key(11);
    t.tap(44, 423);
    t.capture("settings");
    for (group, g) in catalog::groups().iter().enumerate() {
        t.tile(group, catalog::groups().len() + 1, false);
        t.capture(&format!("settings/group-{}", g.id));
        for (i, p) in g.sections.iter().enumerate() {
            t.tile(i, g.sections.len(), g.sections.len() > 8);
            assert_eq!(t.info[9], 4);
            assert_eq!(t.info[10], catalog::detail_code(p.id), "{}", p.id);
            assert!(t.pages.insert(t.info[10]));
            if p.id == "atmos" {
                t.tap(786, 39);
            }
            t.capture(&format!("settings/{}", p.id));
            t.tap(132, 39);
            assert_eq!(t.info[10], 0);
        }
        t.tap(132, 39);
        println!("ARM  {} / {} detailed pages", g.title, g.sections.len());
    }
    assert_eq!(t.pages.len(), 65);
    t.tile(9, 10, false);
    t.capture("favorites");
    t.tile(0, 1, false);
    assert_eq!(t.info[10], 8);
    t.key(15);
    t.key(15);
    assert_eq!(t.info[12], 1);
    t.finish();
    println!(
        "ARM  {} pages, {} captures, peak heap {} bytes",
        t.pages.len(),
        t.images,
        t.peak
    );
    println!("ARM  Home, playback, tuner, EQ, PCM, drag, focus loss, stale gesture, save and restart passed");
}
