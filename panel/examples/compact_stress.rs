//! Bounded compact-allocator ARM32 regression driver.
//! Exercises the sealed ARM object via `panel/tests/compact_harness.c` under
//! `qemu-arm` using the exact 1.75 MiB (`0x1c0000`) arena and 48 KiB private
//! stack. Fails on OOM, insufficient heap headroom, excessive stack usage,
//! missing pages, surface pointer mismatch, or ABI contract regressions.
use avh_panel::{
    bridge::NativeTelemetry,
    media::{Now, Transport, PAUSED, PLAYING, READY},
    menu::{Command as MenuCmd, View},
    ui::{Act, Frame, Knob, Page, Panel},
};
use avh_state::{
    catalog::{self, Kind},
    clock::Date,
    connection::Status,
};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

const FRAME_BYTES: u32 = 840 * 480 * 4;
const COMPACT_ARENA: u32 = 0x1c_0000;
const MIN_HEADROOM: u32 = 64 * 1024;
const MAX_PEAK: u32 = COMPACT_ARENA - MIN_HEADROOM;
const MAX_STACK: u32 = 40 * 1024;
const REQUIRED_PAGES: usize = 65;
const TONE_FIELDS: [&str; 4] = ["boost", "loudness", "leveler", "retriever"];

// Stage UI bitflags matching panel/src/menu.rs (STAGE_UI_*).
const STAGE_READY: u8 = 1 << 0;
const STAGE_EDITABLE: u8 = 1 << 1;
const STAGE_FADER_AVAIL: u8 = 1 << 2;
const STAGE_HAS_BALANCE: u8 = 1 << 3;
const STAGE_HAS_FADER: u8 = 1 << 4;
const STAGE_FULL_FLAGS: u8 =
    STAGE_READY | STAGE_EDITABLE | STAGE_FADER_AVAIL | STAGE_HAS_BALANCE | STAGE_HAS_FADER;

// Sound seed flags matching panel/src/home/native_sound.rs (SEED_*).
const SEED_HAS_EQ: u8 = 1 << 0;
const SEED_SELECT_SLOT: u8 = 1 << 1;
const SEED_HAS_SUB_EN: u8 = 1 << 2;
const SEED_HAS_CUTOFF: u8 = 1 << 3;
const SEED_HAS_PHASE: u8 = 1 << 5;
const SEED_HAS_LEVEL: u8 = 1 << 6;

const VALID_RTC_MIN: u32 = 29_974_208;

#[derive(Clone, Copy, Debug, Default)]
struct MaterialInfo {
    focus: u32,
    revision: u32,
    frame: u32,
    source: u32,
    policy: u32,
    brightness: u32,
    dark: u32,
    night: u32,
    sound_revision: u32,
    page: u32,
    detail: u32,
    session: u32,
    item: u32,
    transport: u32,
    argument: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct ReplyPkt {
    rc: i32,
    peak: u32,
    pixels_ok: u32,
    h1: u32,
    h2: u32,
    info: MaterialInfo,
}

impl ReplyPkt {
    fn from_bytes(b: &[u8; 80]) -> Self {
        let word = |idx: usize| -> u32 {
            let off = idx * 4;
            u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
        };
        Self {
            rc: word(0) as i32,
            peak: word(1),
            pixels_ok: word(2),
            h1: word(3),
            h2: word(4),
            info: MaterialInfo {
                focus: word(5),
                revision: word(6),
                frame: word(7),
                source: word(8),
                policy: word(9),
                brightness: word(10),
                dark: word(11),
                night: word(12),
                sound_revision: word(13),
                page: word(14),
                detail: word(15),
                session: word(16),
                item: word(17),
                transport: word(18),
                argument: word(19),
            },
        }
    }
}

struct ArmRunner {
    child: Child,
    tx: ChildStdin,
    rx: ChildStdout,
    ms: u32,
    last: ReplyPkt,
    shadow: Panel,
    cached_frame: Option<Frame>,
    local_min: u32,
    renders: usize,
    frame_checks: usize,
}

impl Drop for ArmRunner {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn read_reply(rx: &mut ChildStdout, child: &mut Child) -> ReplyPkt {
    let mut buf = [0u8; 80];
    if let Err(e) = rx.read_exact(&mut buf) {
        let status = child.wait();
        panic!("ARM compact harness terminated ({e}): {status:?}");
    }
    ReplyPkt::from_bytes(&buf)
}

fn encode_now(n: &Now) -> [u8; 256] {
    let mut out = [0u8; 256];
    let words = [
        n.session,
        n.source,
        n.item,
        n.state,
        n.caps,
        n.modes,
        n.position_ms,
        n.duration_ms,
        n.band,
        n.khz,
        n.presets[0],
        n.presets[1],
        n.presets[2],
        n.presets[3],
        n.presets[4],
        n.presets[5],
    ];
    for (i, w) in words.into_iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out[64..160].copy_from_slice(&n.title);
    out[160..256].copy_from_slice(&n.artist);
    out
}

impl ArmRunner {
    fn start(elf: &Path) -> Self {
        let mut child = Command::new("qemu-arm")
            .arg("-cpu")
            .arg("cortex-a9")
            .arg(elf)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn qemu-arm");
        let tx = child.stdin.take().unwrap();
        let mut rx = child.stdout.take().unwrap();
        let rep = read_reply(&mut rx, &mut child);
        assert_eq!(rep.rc, 0, "compact_harness init failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);

        let shadow = Panel {
            receiver_build: true,
            factory_home: true,
            time_unset: true,
            ..Panel::default()
        };
        Self {
            child,
            tx,
            rx,
            ms: 1000,
            last: rep,
            shadow,
            cached_frame: None,
            local_min: 0,
            renders: 0,
            frame_checks: 0,
        }
    }

    fn send(&mut self, op: u32, a: u32, b: u32, c: u32, d: u32, e: u32) -> ReplyPkt {
        let pkt = [op, a, b, c, d, e];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert_eq!(rep.pixels_ok, 1, "surface pointer != arena base");
        assert!(
            rep.peak < MAX_PEAK,
            "heap peak {} exceeded budget ceiling {} (arena {}, min headroom {})",
            rep.peak,
            MAX_PEAK,
            COMPACT_ARENA,
            MIN_HEADROOM
        );
        self.last = rep;
        rep
    }

    fn resume(&mut self) {
        let r = self.send(1, 0, 0, 0, 0, 0);
        assert!(r.rc >= 0 && r.info.focus != 0, "resume failed: {r:?}");
        self.renders += 1;
    }

    fn suspend(&mut self) {
        let f = self.last.info.focus;
        let r = self.send(2, f, 0, 0, 0, 0);
        assert_eq!(r.rc, 0, "suspend failed: {r:?}");
        self.shadow.reported_light = None;
        self.shadow.refresh_millihz = None;
        self.shadow.connection = None;
        self.shadow.now = None;
        self.shadow.native_stage = 0;
        self.shadow.native_tone_valid = 0;
        self.shadow.native_tone_editable = 0;
        if matches!(self.shadow.page, Page::Player | Page::Phone(_)) {
            self.shadow.page = Page::Home;
            self.shadow.source_settings = None;
        }
        self.cached_frame = None;
    }

    fn sync_env(&mut self) {
        self.shadow.sync_illumination();
        if !self.shadow.time_unset {
            self.shadow
                .settings
                .schedule((self.local_min % 1440) as i16);
        }
        self.shadow.sunlight &= self.shadow.can_use_sunlight();
        self.cached_frame = None;
    }

    fn shadow_frame(&mut self) -> &Frame {
        if self.cached_frame.is_none() {
            let f = Date::on_receiver(self.local_min, || self.shadow.render()).unwrap();
            self.cached_frame = Some(f);
        }
        self.cached_frame.as_ref().unwrap()
    }

    fn key(&mut self, op: u32) -> ReplyPkt {
        self.ms = self.ms.wrapping_add(40);
        let f = self.last.info.focus;
        let r = self.send(3, f, op, 0, 0, self.ms);
        assert!(r.rc >= 0, "key {op} failed: {r:?}");
        if r.rc & 1 != 0 {
            self.renders += 1;
        }
        match op {
            5 => {
                self.shadow.apply(Act::Show(Page::Home), 0);
            }
            6 => {
                let back = match self.shadow.page {
                    Page::Settings if self.shadow.menu.current().is_some() => {
                        Act::Menu(MenuCmd::Back)
                    }
                    Page::Eq if self.shadow.expanded_eq => Act::ExpandEq(false),
                    Page::Eq if self.shadow.fine => Act::Detail(false),
                    Page::Eq | Page::Light | Page::Sub | Page::Phone(_)
                        if self.shadow.menu.current().is_some() =>
                    {
                        Act::Return
                    }
                    _ => Act::Show(Page::Home),
                };
                self.shadow.apply(back, 0);
            }
            7 => {
                self.shadow.apply(Act::Show(Page::Eq), 0);
            }
            8 => {
                self.shadow.apply(Act::Show(Page::Sub), 0);
            }
            9 => {
                self.shadow.apply(Act::Show(Page::Light), 0);
            }
            10 => {
                self.shadow.apply(Act::Show(Page::Settings), 0);
            }
            _ => {}
        }
        self.sync_env();
        r
    }

    fn tap_xy(&mut self, x: u32, y: u32) -> ReplyPkt {
        let f = self.last.info.focus;
        self.ms = self.ms.wrapping_add(300);
        let r1 = self.send(3, f, 1, x, y, self.ms);
        assert!(r1.rc >= 0, "down ({x},{y}) failed: {r1:?}");
        if r1.rc & 1 != 0 {
            self.renders += 1;
        }
        self.ms = self.ms.wrapping_add(30);
        let r2 = self.send(3, f, 3, x, y, self.ms);
        assert!(r2.rc >= 0, "up ({x},{y}) failed: {r2:?}");
        if r2.rc & 1 != 0 {
            self.renders += 1;
        }
        r2
    }

    fn tap_act(&mut self, act: Act) -> ReplyPkt {
        let (x, y) = self.shadow_frame().center(act).unwrap_or_else(|| {
            panic!(
                "missing hitbox for {act:?} on page {:?} view {:?}",
                self.shadow.page,
                self.shadow.menu.current()
            )
        });
        let r = self.tap_xy(x as u32, y as u32);
        Date::on_receiver(self.local_min, || self.shadow.apply_position(act, x, y));
        self.sync_env();
        r
    }

    fn drag_xy(&mut self, x0: u32, y0: u32, steps: &[(u32, u32)], commit: bool) {
        let f = self.last.info.focus;
        self.ms = self.ms.wrapping_add(300);
        let r = self.send(3, f, 1, x0, y0, self.ms);
        assert!(r.rc >= 0, "drag down ({x0},{y0}) failed: {r:?}");
        if r.rc & 1 != 0 {
            self.renders += 1;
        }
        let mut lx = x0;
        let mut ly = y0;
        for &(x, y) in steps {
            self.ms = self.ms.wrapping_add(25);
            let rm = self.send(3, f, 2, x, y, self.ms);
            assert!(rm.rc >= 0, "drag move ({x},{y}) failed: {rm:?}");
            if rm.rc & 1 != 0 {
                self.renders += 1;
            }
            lx = x;
            ly = y;
        }
        self.ms = self.ms.wrapping_add(25);
        if commit {
            let ru = self.send(3, f, 3, lx, ly, self.ms);
            assert!(ru.rc >= 0, "drag up failed: {ru:?}");
            if ru.rc & 1 != 0 {
                self.renders += 1;
            }
        } else {
            let rc = self.send(3, f, 4, 0, 0, self.ms);
            assert!(rc.rc >= 0, "drag cancel failed: {rc:?}");
            if rc.rc & 1 != 0 {
                self.renders += 1;
            }
        }
    }

    fn clock(&mut self, minutes: u32, lights: u32) {
        let r = self.send(4, minutes, lights, 0, 0, 0);
        assert!(r.rc >= 0, "clock({minutes},{lights}) failed: {r:?}");
        if r.rc & 1 != 0 {
            self.renders += 1;
        }
        self.local_min = minutes;
        self.shadow.time_unset = minutes == 0;
        self.shadow.headlights = match lights {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => unreachable!(),
        };
        self.sync_env();
    }

    fn display_report(&mut self, backlight: u32, millihz: u32) {
        let f = self.last.info.focus;
        let r = self.send(5, f, backlight, millihz, 0, 0);
        assert!(r.rc >= 0, "display_report failed: {r:?}");
        if r.rc & 1 != 0 {
            self.renders += 1;
        }
        self.shadow.reported_light = if backlight <= 100 {
            Some(backlight as u8)
        } else {
            None
        };
        self.shadow.refresh_millihz = if millihz > 0 { Some(millihz) } else { None };
        self.cached_frame = None;
    }

    fn projection(&mut self, cfg: u8, allow: u8, act: u8, step: u8) {
        let r = self.send(6, cfg.into(), allow.into(), act.into(), step.into(), 0);
        assert!(r.rc >= 0, "projection failed: {r:?}");
        if r.rc & 1 != 0 {
            self.renders += 1;
        }
        self.shadow.connection = if [cfg, allow, act, step] == [0; 4] {
            None
        } else {
            Some(Status::decode([1, cfg, allow, act, step]).unwrap())
        };
        self.cached_frame = None;
    }

    fn playback(&mut self, now: &Now) {
        let f = self.last.info.focus;
        let pkt = [7u32, f, 0, 0, 0, 0];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        self.tx.write_all(&encode_now(now)).unwrap();
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert!(rep.rc >= 0, "playback failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);
        assert!(rep.peak < MAX_PEAK);
        if rep.rc & 1 != 0 {
            self.renders += 1;
        }
        self.last = rep;
        self.shadow.now = Some(*now);
        self.cached_frame = None;
    }

    fn cover(&mut self, n: &Now, pixels: &[u8]) {
        for word in [17u32, self.last.info.focus, n.session, n.item, 0, 0] {
            self.tx.write_all(&word.to_le_bytes()).unwrap();
        }
        self.tx.write_all(pixels).unwrap();
        self.tx.flush().unwrap();
        let reply = read_reply(&mut self.rx, &mut self.child);
        assert_eq!(reply.rc, 1, "cover update failed: {reply:?}");
        assert_eq!(reply.pixels_ok, 1);
        assert!(reply.peak < MAX_PEAK);
        self.renders += 1;
        self.last = reply;
        self.shadow.cover = avh_panel::artwork::Cover::from_blocks(n, pixels);
        self.cached_frame = None;
    }

    fn usb_cover(&mut self, n: &Now, jpeg: &[u8]) {
        use avh_panel::artwork::{record, Cover, BYTES};
        let mut slot = vec![0; 16];
        slot[8] = 1;
        slot[12..16].copy_from_slice(&(jpeg.len() as u32).to_le_bytes());
        slot.extend_from_slice(jpeg);
        let mut pixels = vec![0; BYTES];
        let decoded = record::cover(&slot, record::USB_EVENT, &mut pixels);
        for word in [
            19,
            self.last.info.focus,
            n.session,
            n.item,
            slot.len() as u32,
            record::USB_EVENT,
        ] {
            self.tx.write_all(&word.to_le_bytes()).unwrap();
        }
        self.tx.write_all(&slot).unwrap();
        self.tx.flush().unwrap();
        let reply = read_reply(&mut self.rx, &mut self.child);
        assert_eq!(reply.rc, 1, "native cover update failed: {reply:?}");
        assert_eq!(reply.pixels_ok, 1);
        assert!(reply.peak < MAX_PEAK);
        self.renders += 1;
        self.last = reply;
        self.shadow.cover = decoded.then(|| Cover::from_blocks(n, &pixels).unwrap());
        self.cached_frame = None;
    }

    fn check_native_sound_and_stage(&mut self) -> [u8; 13] {
        let rev = self.last.info.revision;
        let srev = self.last.info.sound_revision;
        let r = self.send(8, rev, srev, 0, 0, 0);
        assert_eq!(r.rc, 0, "native sound/stage snapshot failed: {r:?}");
        let mut gains = [0; 13];
        self.rx.read_exact(&mut gains).unwrap();
        gains
    }

    fn undo_band_edit(&mut self, before: [u8; 13]) {
        assert_ne!(
            self.check_native_sound_and_stage(),
            before,
            "EQ drag had no effect"
        );
        self.tap_act(Act::Undo);
        assert_eq!(
            self.check_native_sound_and_stage(),
            before,
            "Undo failed to restore EQ"
        );
    }

    fn open_choice(&mut self, id: &'static str) {
        let reply = self.tap_act(Act::Menu(MenuCmd::Tap(id)));
        assert_eq!(self.shadow.menu.current(), Some(View::Choices(id)));
        assert_eq!(
            (reply.info.page, reply.info.detail),
            (
                4,
                if self.shadow.factory_home && id == "zoom" {
                    catalog::detail_code("screen")
                } else {
                    0
                }
            ),
            "choice list {id}"
        );
        assert_ne!(reply.rc & avh_panel::home::FRAME, 0, "no redraw for {id}");
    }

    fn open_leaf(&mut self, id: &'static str) {
        let reply = self.tap_act(Act::Menu(MenuCmd::Open(View::Leaf(id))));
        assert_eq!(reply.info.page, 4);
        assert_eq!(
            reply.info.detail,
            catalog::detail_code(id),
            "wrong native page for {id}"
        );
    }

    fn seed_sound(
        &mut self,
        gains: [i8; 13],
        slot: u8,
        sub_en: u8,
        cutoff: u8,
        rev: u8,
        sub_db: i8,
    ) {
        let pkt = [9u32, 0, 0, 0, 0, 0];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        let mut buf = [0u8; 21];
        for (i, g) in gains.into_iter().enumerate() {
            buf[i] = g as u8;
        }
        buf[13] = SEED_HAS_EQ
            | SEED_SELECT_SLOT
            | SEED_HAS_SUB_EN
            | SEED_HAS_CUTOFF
            | SEED_HAS_PHASE
            | SEED_HAS_LEVEL;
        buf[14] = slot;
        buf[15] = sub_en;
        buf[16] = cutoff;
        buf[17] = 0;
        buf[18] = rev;
        buf[19] = sub_db as u8;
        buf[20] = 0;
        self.tx.write_all(&buf).unwrap();
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert!(rep.rc >= 0, "native_seed failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);
        assert!(rep.peak < MAX_PEAK);
        if rep.rc & 1 != 0 {
            self.renders += 1;
        }
        self.last = rep;
        // Mirror seed into shadow panel.
        for s in 0..2 {
            self.shadow.settings.mixer.select_slot(s);
            let mut t = self.shadow.settings.mixer.tuning();
            if s == usize::from(slot) {
                t.gains = gains;
            }
            t.sub_enabled = sub_en != 0;
            t.cutoff = cutoff;
            t.reversed = rev != 0;
            t.sub_db = sub_db;
            self.shadow.settings.mixer.apply(t);
            self.shadow.settings.mixer.clear_undo();
        }
        self.shadow.settings.mixer.select_slot(usize::from(slot));
        self.cached_frame = None;
    }

    fn seed_stage(&mut self, balance: i8, fader: i8, flags: u8) {
        let pkt = [10u32, 0, 0, 0, 0, 0];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        let buf = [balance as u8, fader as u8, flags, 0u8];
        self.tx.write_all(&buf).unwrap();
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert!(rep.rc >= 0, "native_stage_seed failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);
        assert!(rep.peak < MAX_PEAK);
        if rep.rc & 1 != 0 {
            self.renders += 1;
        }
        self.last = rep;
        if (flags & STAGE_HAS_BALANCE) != 0 {
            self.shadow.settings.set("balance", i16::from(balance));
        }
        if (flags & STAGE_HAS_FADER) != 0 {
            self.shadow.settings.set("fader", i16::from(fader));
        }
        self.shadow.native_stage = flags;
        self.cached_frame = None;
    }

    // Give the host hit-test model and the sealed ARM object the same live
    // receiver state. Serialize fields explicitly so no host padding is sent.
    fn parked_feedback(&mut self, front: u8, family: u8, phone: u8) {
        self.parked_report(front, family, phone, [4; 40], 0, false);
    }

    fn parked_report(
        &mut self,
        front: u8,
        family: u8,
        phone: u8,
        wheel_keys: [u8; 40],
        guidance: u32,
        aa_music: bool,
    ) {
        use std::mem::{offset_of, size_of};
        let t = NativeTelemetry {
            front_source: front,
            top_window: 43,
            parking_brake: 2,
            autoeq_status: 1,
            cam_mode: 0,
            bt_pin_ready: 1,
            smartphone_mode: phone,
            av_input: 2,
            aux_en: 2,
            beep: 1,
            bt_ring: 1,
            av_signal: 2,
            aux_signal: 3,
            app_radio: 1,
            auto_mix: 1,
            demo: 1,
            driver_side: 1,
            aa_launch: 1,
            mute_level: 3,
            keyboard_lang: 5,
            speaker_mode: 1,
            rear_out: 1,
            ta_mask: 0x60,
            ta_mode: 1,
            autoeq_en: 1,
            radio_family: family,
            radio_subband: if family == 1 { 2 } else { 0 },
            radio_settings: match (front, family) {
                (1, 0) => [1, 2, 0, 0, 0, 0, 1, 0, 0, 0],
                (2, 1) => [0, 0, 5, 0, 2, 1, 0, 1, 2, 1],
                (2, 2) => [0, 0, 0, 3, 0, 0, 0, 0, 0, 0],
                _ => [0; 10],
            },
            mix_duration: 1,
            mix_display: 2,
            mix_cut: 1,
            mix_style: 1,
            mix_flash: 16,
            mix_effects: if front == 16 { 0x168a } else { 0 },
            wheel_mode: 2,
            wheel_keys,
            guidance,
            aap_connected: aa_music.into(),
            aap_allowed: aa_music.into(),
            proj_audio_focus: if aa_music {
                avh_panel::bridge::AVH_PROJ_AA_MEDIA
            } else {
                0
            },
            sla_db: if aa_music { -2 } else { 0 },
            screen_fit: match front {
                6 => u32::from_le_bytes([2, 1, 10, 6]),
                16 if family == 3 => u32::from_le_bytes([1, 2, 8, 16]),
                _ => 0,
            },
            disc_avail: 1,
            disc_form: 10,
            disc_state: 7,
            photo_interval: 1,
            dvd_aspect: 1,
            dvd_angle: 2,
            dvd_auto: 1,
            dvd_lang: [0x0514, 0x0618, 0x1412],
            key_mode: 4,
            key_tone: 51,
            key_level: 10,
            ..Default::default()
        };
        let mut wire = [0; size_of::<NativeTelemetry>()];
        macro_rules! bytes {
            ($($field:ident),*) => {
                $(wire[offset_of!(NativeTelemetry, $field)] = t.$field as u8;)*
            };
        }
        bytes!(
            front_source,
            top_window,
            parking_brake,
            autoeq_status,
            cam_mode,
            bt_pin_ready,
            smartphone_mode,
            av_input,
            aux_en,
            beep,
            bt_ring,
            av_signal,
            aux_signal,
            app_radio,
            auto_mix,
            demo,
            driver_side,
            aa_launch,
            mute_level,
            keyboard_lang,
            speaker_mode,
            rear_out,
            ta_mask,
            ta_mode,
            autoeq_en,
            radio_family,
            radio_subband,
            mix_duration,
            mix_display,
            mix_cut,
            mix_style,
            mix_flash,
            key_mode,
            key_tone,
            key_level,
            master_vol,
            thermal_zone,
            thermal_cap,
            backlight_duty,
            listen_pos,
            sla_db,
            aap_connected,
            aap_allowed,
            proj_audio_focus,
            bt_autoconn,
            bt_visibility,
            disc_avail,
            disc_form,
            disc_state,
            dvd_aspect,
            dvd_angle,
            dvd_auto,
            photo_interval,
            wheel_mode
        );
        let i = offset_of!(NativeTelemetry, wheel_keys);
        wire[i..i + t.wheel_keys.len()].copy_from_slice(&t.wheel_keys);
        let i = offset_of!(NativeTelemetry, guidance);
        wire[i..i + 4].copy_from_slice(&t.guidance.to_le_bytes());
        let i = offset_of!(NativeTelemetry, mix_effects);
        wire[i..i + 2].copy_from_slice(&t.mix_effects.to_le_bytes());
        let i = offset_of!(NativeTelemetry, screen_fit);
        wire[i..i + 4].copy_from_slice(&t.screen_fit.to_le_bytes());
        let i = offset_of!(NativeTelemetry, dvd_lang);
        for (pair, code) in wire[i..i + 6]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(t.dvd_lang)
        {
            pair.copy_from_slice(&code.to_le_bytes());
        }
        let i = offset_of!(NativeTelemetry, radio_settings);
        wire[i..i + t.radio_settings.len()].copy_from_slice(&t.radio_settings);
        let i = offset_of!(NativeTelemetry, spk_levels);
        wire[i..i + t.spk_levels.len()].fill(i8::MAX as u8);
        let i = offset_of!(NativeTelemetry, pic_vals);
        wire[i..i + t.pic_vals.len()].fill(i8::MAX as u8);
        for w in [18, self.last.info.focus, 0, 0, 0, 0] {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        self.tx.write_all(&wire).unwrap();
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert!(rep.rc >= 0, "receiver feedback failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);
        assert!(rep.peak < MAX_PEAK);
        if rep.rc & 1 != 0 {
            self.renders += 1;
        }
        if self.last.info.session != rep.info.session {
            self.shadow.now = None;
            self.shadow.cover = None;
        }
        self.last = rep;
        self.shadow.telemetry = Some(t);
        self.shadow.smartphone_mode = phone;
        match front {
            1 => (), // Source OFF ends the session without changing the selection.
            2 => self.shadow.settings.mixer.choose_source(3),
            6 | 16 => self.shadow.settings.mixer.choose_source(4),
            _ => unreachable!(),
        }
        self.cached_frame = None;
    }

    fn seed_neutral_tone(&mut self) {
        let r = self.send(14, 0, 0, 0, 0, 0);
        assert!(
            matches!(r.rc, 0 | avh_panel::home::FRAME),
            "tone seed: {r:?}"
        );
        self.renders += usize::from(r.rc != 0);
        for id in TONE_FIELDS {
            self.shadow.settings.set(id, 0);
        }
        self.shadow.native_tone_valid = 15;
        self.shadow.native_tone_editable = 15;
        self.cached_frame = None;
        self.check_tone(0);
    }

    fn check_tone(&mut self, intent: u8) {
        let info = self.last.info;
        let r = self.send(15, info.revision, info.sound_revision, 0, 0, 0);
        assert_eq!(r.rc, 0, "tone snapshot: {r:?}");
        let valid = self.shadow.native_tone_valid;
        let mut values = [0; 4];
        for (i, id) in TONE_FIELDS.iter().enumerate() {
            if valid & (1 << i) != 0 {
                values[i] = self.shadow.settings.value(id) as u8;
            }
        }
        assert_eq!(r.h1.to_le_bytes(), values, "native tone values");
        assert_eq!(
            r.h2.to_le_bytes(),
            [valid, self.shadow.native_tone_editable, intent, 0],
            "native tone masks"
        );
    }

    fn check_setting(&mut self, key: &str) -> i16 {
        let rev = self.last.info.revision;
        let pkt = [11u32, rev, key.len() as u32, 0, 0, 0];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        self.tx.write_all(key.as_bytes()).unwrap();
        self.tx.flush().unwrap();
        let rep = read_reply(&mut self.rx, &mut self.child);
        assert_eq!(rep.rc, 0, "material_setting({key}) failed: {rep:?}");
        assert_eq!(rep.pixels_ok, 1);
        self.last = rep;
        rep.h1 as i32 as i16
    }

    fn check_status_sync(&self) {
        let info = self.last.info;
        let s = &self.shadow.settings;
        assert_eq!(info.source, u32::from(s.mixer.active_source()));
        assert_eq!(info.policy, 0);
        assert_eq!(info.brightness, u32::from(self.shadow.light_request()));
        assert_eq!(info.dark, u32::from(self.shadow.dark()));
        assert_eq!(info.night, u32::from(s.mixer.night()));
        assert_eq!(info.item, self.shadow.now.map_or(0, |v| v.item));
        assert_eq!((info.transport, info.argument), (0, 0));
    }

    fn check_frame(&mut self) -> (u32, u32) {
        self.check_status_sync();
        let f = self.last.info.focus;
        let fr = self.last.info.frame;
        let r = self.send(12, f, fr, 0, 0, 0);
        assert_eq!(r.rc, 0, "frame check failed: {r:?}");
        self.frame_checks += 1;
        (r.h1, r.h2)
    }

    fn capture_png(&mut self, out_png: &Path, name: &str, seen: &mut BTreeSet<(u32, u32)>) {
        self.check_status_sync();
        let f = self.last.info.focus;
        let fr = self.last.info.frame;
        let r = self.send(13, f, fr, 0, 0, 0);
        assert_eq!(r.rc, 0, "native frame capture failed for {name}: {r:?}");
        let mut pixels = vec![0u8; FRAME_BYTES as usize];
        self.rx
            .read_exact(&mut pixels)
            .unwrap_or_else(|e| panic!("failed reading native RGBA pixels for {name}: {e}"));
        // The ARM harness verifies opacity and content before streaming the
        // frame. Retain its two checksums instead of 62 full host pixmaps.
        assert!(seen.insert((r.h1, r.h2)), "duplicate capture for {name}");
        let size = tiny_skia::IntSize::from_wh(840, 480).unwrap();
        let image = tiny_skia::Pixmap::from_vec(pixels, size).unwrap();
        image.save_png(out_png).unwrap();
        self.frame_checks += 1;
    }

    fn finish(mut self) -> (u32, u32, usize, usize) {
        let peak = self.last.peak;
        let renders = self.renders;
        let frame_checks = self.frame_checks;
        let pkt = [0u32; 6];
        for w in pkt {
            self.tx.write_all(&w.to_le_bytes()).unwrap();
        }
        self.tx.flush().unwrap();
        let mut stack_buf = [0u8; 4];
        self.rx.read_exact(&mut stack_buf).unwrap();
        let stack = u32::from_le_bytes(stack_buf);
        let status = self.child.wait().unwrap();
        assert!(
            status.success(),
            "ARM compact harness exit status: {status:?}"
        );
        (peak, stack, renders, frame_checks)
    }
}

fn fill_str(dst: &mut [u8; 96], s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(95);
    dst[..n].copy_from_slice(&b[..n]);
}

fn run_stress(elf: &Path) {
    let mut r = ArmRunner::start(elf);
    r.resume();
    let home_unset = r.check_frame();
    assert_eq!(r.check_setting("monitor_db"), 0);

    // 1. Unset-RTC Home, Arrange swap + restore, Display report, and Clock valid/unset transitions.
    r.tap_act(Act::Arrange);
    r.tap_act(Act::Source(0));
    r.tap_act(Act::Source(4));
    r.tap_act(Act::Arrange);
    r.tap_act(Act::Arrange);
    r.tap_act(Act::Source(0));
    r.tap_act(Act::Source(4));
    r.tap_act(Act::Arrange);
    r.display_report(75, 59_940);

    // Visit date_time under unset RTC, then switch to valid RTC, enable Home clock,
    // and verify Home repaints across valid -> minute tick -> unset -> valid transitions.
    r.key(10);
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(8))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("date_time"))));
    let dt_unset = r.check_frame();
    r.clock(VALID_RTC_MIN, 1);
    let dt_valid = r.check_frame();
    assert_ne!(
        dt_unset, dt_valid,
        "valid RTC clock did not update date_time"
    );
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(3))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("theme"))));
    r.tap_act(Act::Menu(MenuCmd::Tap("clock")));
    r.tap_act(Act::Menu(MenuCmd::Choose("clock", 1)));
    r.key(5);
    let home_valid_clock = r.check_frame();
    assert_ne!(
        home_unset, home_valid_clock,
        "enabled Home clock did not update Home"
    );
    r.clock(VALID_RTC_MIN + 1, 2);
    let home_next_min = r.check_frame();
    assert_ne!(
        home_valid_clock, home_next_min,
        "minute tick did not repaint Home clock"
    );
    r.clock(0, 0);
    let home_reunset = r.check_frame();
    assert_eq!(
        home_reunset, home_unset,
        "returning to unset clock did not restore Home"
    );
    r.clock(VALID_RTC_MIN, 1);

    // 2. EQ hold/drag/cancel/commit, Undo, native sound seed/snap, Sub, and Light.
    r.key(7);
    let eq_before = r.check_frame();
    let bass_pos = r
        .shadow_frame()
        .center(Act::Slide(Knob::Equalize(0, 3)))
        .unwrap();
    r.drag_xy(
        bass_pos.0 as u32,
        bass_pos.1 as u32,
        &[
            (bass_pos.0 as u32 + 40, bass_pos.1 as u32),
            (bass_pos.0 as u32 + 90, bass_pos.1 as u32),
        ],
        false,
    );
    assert_eq!(
        r.check_frame(),
        eq_before,
        "cancelled EQ drag mutated frame"
    );
    r.drag_xy(
        bass_pos.0 as u32,
        bass_pos.1 as u32,
        &[
            (bass_pos.0 as u32 + 30, bass_pos.1 as u32),
            (bass_pos.0 as u32 + 80, bass_pos.1 as u32),
        ],
        true,
    );
    r.shadow
        .apply(Act::Slide(Knob::Equalize(0, 3)), bass_pos.0 + 80);
    r.cached_frame = None;
    let eq_after = r.check_frame();
    assert_ne!(
        eq_before, eq_after,
        "committed EQ drag did not update frame"
    );
    r.check_native_sound_and_stage();

    // Hold on EQ band (native held_band preview) then cancel without commit.
    let b4 = r.shadow_frame().center(Act::Band(4)).unwrap();
    r.drag_xy(b4.0 as u32, b4.1 as u32, &[], false);
    assert_eq!(
        r.check_frame(),
        eq_after,
        "cancelled band hold mutated frame"
    );

    // Vertical band sweep drag -> commit -> Undo -> back to overview.
    let before = r.check_native_sound_and_stage();
    r.drag_xy(
        b4.0 as u32,
        b4.1 as u32,
        &[
            (b4.0 as u32, b4.1 as u32 - 20),
            (b4.0 as u32, b4.1 as u32 - 48),
        ],
        true,
    );
    r.shadow.apply(Act::TuneBand(4), 48);
    r.cached_frame = None;
    r.undo_band_edit(before);
    r.tap_act(Act::ExpandEq(true));
    let (x, y) = r.shadow_frame().center(Act::Band(12)).unwrap();
    r.drag_xy(x as u32, y as u32, &[(x as u32, y as u32 - 36)], true);
    r.shadow.apply(Act::TuneBand(12), 16);
    r.cached_frame = None;
    r.undo_band_edit(before);
    r.key(6);
    r.key(6);
    r.tap_act(Act::Preset(1));
    r.tap_act(Act::Adjust(Knob::Equalize(0, 3), 1));
    r.tap_act(Act::Preset(0));
    r.tap_act(Act::Flat);
    r.seed_sound([4, 2, 0, -2, -4, 0, 2, 4, 2, 0, -2, 0, 2], 0, 1, 6, 1, -4);
    r.check_native_sound_and_stage();

    r.key(8);
    for knob in [Knob::Cutoff, Knob::Trim, Knob::Delay, Knob::Width] {
        let p = r.shadow_frame().center(Act::Slide(knob)).unwrap();
        r.drag_xy(
            p.0 as u32,
            p.1 as u32,
            &[(p.0 as u32 + 45, p.1 as u32), (p.0 as u32 - 30, p.1 as u32)],
            true,
        );
        r.shadow.apply(Act::Slide(knob), p.0 - 30);
        r.cached_frame = None;
    }
    r.tap_act(Act::Phase);
    r.check_native_sound_and_stage();

    r.key(9);
    let lp = r.shadow_frame().center(Act::Slide(Knob::Light)).unwrap();
    r.drag_xy(
        lp.0 as u32,
        lp.1 as u32,
        &[
            (lp.0 as u32 - 120, lp.1 as u32),
            (lp.0 as u32 - 200, lp.1 as u32),
        ],
        true,
    );
    r.shadow.apply(Act::Slide(Knob::Light), lp.0 - 200);
    r.cached_frame = None;
    r.tap_act(Act::Sunlight);
    r.tap_act(Act::Sunlight);
    r.tap_act(Act::Max);

    // 3. All detailed pages + all unblocked choice lists + 12 pins + maxed Settings.
    // Exercise unseeded stage (defaults unavailable), then seed live balance/fader stage.
    let mut visited_pages = 0;
    let mut visited_choices = 0usize;
    let mut unavailable = BTreeSet::new();
    let mut camera_locks = Vec::new();
    let mut pinned = 0usize;

    r.key(10);
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(0))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("stage"))));
    let stage_unseeded = r.check_frame();
    r.seed_stage(-4, 6, STAGE_FULL_FLAGS);
    let stage_seeded = r.check_frame();
    assert_ne!(stage_unseeded, stage_seeded, "seeded stage did not repaint");
    for sid in ["balance", "fader"] {
        let sp = r
            .shadow_frame()
            .center(Act::Menu(MenuCmd::Slide(sid)))
            .unwrap();
        r.drag_xy(
            sp.0 as u32,
            sp.1 as u32,
            &[(sp.0 as u32 + 40, sp.1 as u32)],
            false,
        );
    }
    r.tap_act(Act::Menu(MenuCmd::Delta("balance", 1)));
    r.tap_act(Act::Menu(MenuCmd::Delta("fader", -1)));
    r.check_native_sound_and_stage();
    r.tap_act(Act::Menu(MenuCmd::Tap("center")));
    r.check_native_sound_and_stage();
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("tone"))));
    r.check_tone(0);
    r.seed_neutral_tone();
    let neutral = r.check_frame();
    let (x, y) = r
        .shadow_frame()
        .center(Act::Menu(MenuCmd::Slide("boost")))
        .unwrap();
    r.drag_xy(x as u32, y as u32, &[(x as u32 + 80, y as u32)], false);
    r.check_tone(0);
    assert_eq!(r.check_frame(), neutral, "cancelled tone preview");
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));

    for (gi, g) in catalog::groups().iter().enumerate() {
        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(gi))));
        for p in g.sections {
            visited_pages += 1;
            r.open_leaf(p.id);
            if p.id == "joc_render" {
                // The native leaf itself is a six-choice stereo preset grid.
                for index in [3, 4, 0] {
                    r.tap_act(Act::Menu(MenuCmd::Choose("dolby_profile", index)));
                    assert_eq!(r.shadow.menu.current(), Some(View::Leaf("joc_render")));
                }
                visited_choices += 1;
            }
            if p.id == "tone" {
                // Prior Sound/Spatial pages drive Sound Retriever through the
                // Dolby/Stereo hardware DSP bridge; re-seed neutral tone so the
                // dedicated Tone page checks start from a known hardware state.
                r.seed_neutral_tone();
            }
            if pinned < catalog::MAX_PINS {
                r.tap_act(Act::Menu(MenuCmd::Pin(p.id)));
                pinned += 1;
            }
            for row in p.rows {
                let id = row.id;
                if matches!(
                    id,
                    "equalizer"
                        | "subwoofer"
                        | "display"
                        | "carplay"
                        | "android"
                        | "reset_audio"
                        | "reset_screen"
                        | "reset_all"
                        | "reset_picture"
                        | "guide_default"
                        | "reset_cal"
                        | "restore_space"
                        | "center"
                        | "sync_clock"
                        | "calibrate"
                        | "fine_cal"
                        | "bt_audio"
                        | "aux"
                        | "speaker_mode"
                        | "atmos_mode"
                        | "joc_layout"
                        | "contrast"
                        | "debounce"
                        | "tolerance"
                ) {
                    continue;
                }
                if row.kind == Kind::Choice || matches!(id, "recipe" | "slot") {
                    // This runner does not seed a parked camera. Both paths
                    // to the video standard and the trigger must stay locked.
                    if matches!(id, "polarity" | "signal_camera") {
                        assert!(r
                            .shadow_frame()
                            .center(Act::Menu(MenuCmd::Tap(id)))
                            .is_none());
                        camera_locks.push((p.id, id));
                        continue;
                    }
                    if r.shadow_frame()
                        .center(Act::Menu(MenuCmd::Tap(id)))
                        .is_none()
                    {
                        assert!(unavailable.insert((p.id, id)));
                        continue;
                    }
                    r.open_choice(id);
                    if p.id == "tone" {
                        r.check_tone(0);
                    }
                    visited_choices += 1;
                    let count = if id == "recipe" {
                        5
                    } else if id == "slot" {
                        2
                    } else {
                        row.options.len()
                    };
                    let mut best_idx: i16 = 0;
                    let mut best_len: usize = 0;
                    for oi in 0..count {
                        if r.shadow_frame()
                            .center(Act::Menu(MenuCmd::Choose(id, oi as i16)))
                            .is_some()
                        {
                            let l = if id == "recipe" || id == "slot" {
                                oi
                            } else {
                                row.options[oi].len()
                            };
                            if l >= best_len && (oi as i16 != row.initial || best_len == 0) {
                                best_len = l;
                                best_idx = oi as i16;
                            }
                        }
                    }
                    if id == "recipe" {
                        r.tap_act(Act::Menu(MenuCmd::Back));
                    } else {
                        r.tap_act(Act::Menu(MenuCmd::Choose(id, best_idx)));
                        if let Some(i) = TONE_FIELDS.iter().position(|&key| key == id) {
                            r.check_tone(1 << i);
                        }
                    }
                } else if row.kind == Kind::Toggle {
                    if r.shadow_frame()
                        .center(Act::Menu(MenuCmd::Tap(id)))
                        .is_some()
                    {
                        r.tap_act(Act::Menu(MenuCmd::Tap(id)));
                    }
                } else if row.kind == Kind::Range && row.unit == "code" {
                    if r.shadow_frame()
                        .center(Act::Menu(MenuCmd::Tap(id)))
                        .is_some()
                    {
                        r.tap_act(Act::Menu(MenuCmd::Tap(id)));
                        for d in [9u8, 8, 7, 6] {
                            r.tap_act(Act::Menu(MenuCmd::Digit(d)));
                        }
                        r.tap_act(Act::Menu(MenuCmd::AcceptCode(id)));
                    }
                } else if row.kind == Kind::Range {
                    if r.shadow_frame()
                        .center(Act::Menu(MenuCmd::Delta(id, 1)))
                        .is_some()
                    {
                        r.tap_act(Act::Menu(MenuCmd::Delta(id, 1)));
                        if id == "boost" {
                            r.check_tone(1);
                        }
                    } else if r
                        .shadow_frame()
                        .center(Act::Menu(MenuCmd::Delta(id, -1)))
                        .is_some()
                    {
                        r.tap_act(Act::Menu(MenuCmd::Delta(id, -1)));
                    }
                }
            }
            r.tap_act(Act::Menu(MenuCmd::Back));
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    assert_eq!(visited_pages, REQUIRED_PAGES, "missing detail pages");

    for (cat_idx, page_id, row_id) in [
        (2, "speaker_output", "speaker_mode"),
        (3, "touch", "debounce"),
        (3, "touch", "tolerance"),
    ] {
        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(cat_idx))));
        r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf(page_id))));
        if r.shadow_frame()
            .center(Act::Menu(MenuCmd::Tap(row_id)))
            .is_some()
        {
            r.open_choice(row_id);
            visited_choices += 1;
            r.tap_act(Act::Menu(MenuCmd::Back));
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    r.tap_act(Act::Menu(MenuCmd::Open(View::Favorites)));
    r.check_frame();
    r.tap_act(Act::Menu(MenuCmd::Back));

    // 4. Maxed Settings: save_sound, 16-pt fine cal, 10-source picture overrides, guide drags, EQ drag.
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(0))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("profiles"))));
    r.tap_act(Act::Menu(MenuCmd::Tap("save_audio")));
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));

    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(3))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("touch"))));
    r.tap_act(Act::Menu(MenuCmd::Tap("fine_cal")));
    for _ in 0..16 {
        r.tap_act(Act::Menu(MenuCmd::Target));
    }
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));

    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("source_picture"))));
    for src_opt in 1..=10i16 {
        r.tap_act(Act::Menu(MenuCmd::Tap("picture_source")));
        r.tap_act(Act::Menu(MenuCmd::Choose("picture_source", src_opt)));
        r.tap_act(Act::Menu(MenuCmd::Tap("picture")));
        for pid in [
            "black",
            "picture_contrast",
            "picture_step",
            "hue",
            "chroma",
            "temp",
        ] {
            if r.shadow_frame()
                .center(Act::Menu(MenuCmd::Delta(pid, 1)))
                .is_some()
            {
                r.tap_act(Act::Menu(MenuCmd::Delta(pid, 1)));
            } else if r
                .shadow_frame()
                .center(Act::Menu(MenuCmd::Delta(pid, -1)))
                .is_some()
            {
                r.tap_act(Act::Menu(MenuCmd::Delta(pid, -1)));
            }
        }
        if src_opt == 10 {
            let sp = r
                .shadow_frame()
                .center(Act::Menu(MenuCmd::Slide("picture_contrast")))
                .unwrap();
            r.drag_xy(
                sp.0 as u32,
                sp.1 as u32,
                &[
                    (sp.0 as u32 + 50, sp.1 as u32),
                    (sp.0 as u32 - 40, sp.1 as u32),
                ],
                false,
            );
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));

    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(6))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("guide"))));
    for gid in ["near", "far", "shift", "horizon"] {
        let gp = r
            .shadow_frame()
            .center(Act::Menu(MenuCmd::Slide(gid)))
            .unwrap();
        r.drag_xy(
            gp.0 as u32,
            gp.1 as u32,
            &[
                (gp.0 as u32 + 30, gp.1 as u32),
                (gp.0 as u32 - 20, gp.1 as u32),
            ],
            true,
        );
        r.shadow.apply(Act::Menu(MenuCmd::Slide(gid)), gp.0 - 20);
        r.cached_frame = None;
    }
    r.check_frame();
    r.tap_act(Act::Menu(MenuCmd::Back));
    r.tap_act(Act::Menu(MenuCmd::Back));

    r.key(7);
    let before = r.check_native_sound_and_stage();
    let b6 = r.shadow_frame().center(Act::Band(6)).unwrap();
    r.drag_xy(
        b6.0 as u32,
        b6.1 as u32,
        &[
            (b6.0 as u32, b6.1 as u32 - 32),
            (b6.0 as u32, b6.1 as u32 + 24),
        ],
        true,
    );
    r.shadow.apply(Act::TuneBand(6), -24);
    r.cached_frame = None;
    r.undo_band_edit(before);
    r.check_native_sound_and_stage();

    // 5. Active Phones (CarPlay & Android Auto) + Playback/Tuner with 95-byte UTF-8 labels.
    r.key(5);
    for &(cfg, allow, act, step) in &[
        (0u8, 0u8, 0u8, 0u8),
        (1, 0, 1, 3),
        (1, 1, 1, 3),
        (3, 3, 2, 3),
        (3, 2, 2, 1),
        (3, 3, 2, 4),
    ] {
        r.projection(cfg, allow, act, step);
    }
    r.tap_act(Act::Source(0));
    r.projection(1, 1, 1, 3);
    let cp_frame = r.check_frame();
    r.key(5);
    r.tap_act(Act::Source(1));
    r.projection(2, 2, 2, 3);
    let aa_frame = r.check_frame();
    assert_ne!(cp_frame, aa_frame);
    r.key(5);

    let long_title_95 =
        "Extremely Long Symphony Movement Title — Live Orchestra Session · Part IV (Remastered 2026!)";
    let long_artist_95 =
        "International Philharmonic Chamber Ensemble · Featuring Guest Soloists & Acoustic Quartet Live!";
    for src in [2usize, 3, 4, 5] {
        r.key(5);
        r.tap_act(Act::Source(src));
        let sess = r.last.info.session;
        assert_ne!(sess, 0);
        let mut status = Now {
            session: sess,
            source: src as u32,
            item: 1,
            state: 0,
            caps: 0,
            modes: 0,
            position_ms: 0,
            duration_ms: 0,
            band: 0,
            khz: 0,
            presets: [0; 6],
            title: [0; 96],
            artist: [0; 96],
        };
        r.playback(&status);
        status.item = 2;
        status.state = PLAYING;
        fill_str(&mut status.title, long_title_95);
        fill_str(&mut status.artist, long_artist_95);
        if src == 3 {
            status.band = 0;
            status.khz = 106_750;
            status.presets = [88_300, 92_500, 96_300, 99_100, 102_500, 106_750];
        }
        r.playback(&status);
        r.check_frame();
        if src == 2 {
            let mut full = status;
            full.item = 20;
            full.caps = 1 | 2 | 4 | 8 | 16;
            full.modes = 8 | 16;
            full.position_ms = 97_000;
            full.duration_ms = 244_000;
            r.playback(&full);
            let plain = r.check_frame();
            let cover = [0x1f, 0x00].repeat(avh_panel::artwork::BYTES / 2);
            r.cover(&full, &cover);
            assert_ne!(plain, r.check_frame());
            let sp = r
                .shadow_frame()
                .center(Act::Media(Transport::Seek))
                .unwrap();
            r.drag_xy(
                sp.0 as u32,
                sp.1 as u32,
                &[(sp.0 as u32 + 90, sp.1 as u32)],
                false,
            );
        } else if src == 4 {
            let plain = r.check_frame();
            r.usb_cover(&status, art_fixtures::QUAD_420);
            assert_ne!(plain, r.check_frame());
            r.usb_cover(&status, art_fixtures::QUAD_PROGRESSIVE);
            assert_ne!(plain, r.check_frame());
            r.usb_cover(&status, &art_fixtures::QUAD_420[..128]);
            assert_eq!(plain, r.check_frame());
        } else if src == 3 {
            let mut full = status;
            full.item = 21;
            full.caps = 32 | 64 | 128 | 256;
            r.playback(&full);
            status.item = 3;
            status.band = 3;
            status.khz = 1161;
            status.presets = [540, 693, 810, 1017, 1161, 0];
            r.playback(&status);
        }
        status.item = 4;
        status.state = PAUSED;
        r.playback(&status);
        status.item = 5;
        status.state = READY;
        r.playback(&status);
    }

    // 6. Fragmentation churn: 4 cycles of suspend/resume, clock/night flips, load_audio,
    //    dense page sweeps, accent/contrast toggles, reset_all + re-edit.
    for round in 0..4u32 {
        r.suspend();
        r.resume();
        r.check_tone(0);
        r.seed_neutral_tone();
        r.clock(
            if round == 1 {
                0
            } else {
                VALID_RTC_MIN + round * 120
            },
            if round % 2 == 0 { 2 } else { 1 },
        );
        r.seed_stage(-2, 2, STAGE_FULL_FLAGS);
        r.key(10);
        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(0))));
        r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("profiles"))));
        if r.shadow_frame()
            .center(Act::Menu(MenuCmd::Tap("load_audio")))
            .is_some()
        {
            r.tap_act(Act::Menu(MenuCmd::Tap("load_audio")));
            r.tap_act(Act::Menu(MenuCmd::Confirm("load_audio")));
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
        r.tap_act(Act::Menu(MenuCmd::Back));

        for &(ci, pid) in &[
            (0usize, "eq"),
            (0, "stage"),
            (1, "atmos"),
            (2, "delayview"),
            (3, "picture"),
            (3, "keys"),
            (3, "theme"),
            (4, "projection"),
            (5, "stations"),
            (6, "guide"),
            (7, "codes"),
            (8, "date_time"),
            (8, "set_clock"),
            (8, "info"),
        ] {
            r.tap_act(Act::Menu(MenuCmd::Open(View::Category(ci))));
            r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf(pid))));
            r.tap_act(Act::Menu(MenuCmd::Back));
            r.tap_act(Act::Menu(MenuCmd::Back));
        }

        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(3))));
        r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("theme"))));
        r.tap_act(Act::Menu(MenuCmd::Tap("accent")));
        r.tap_act(Act::Menu(MenuCmd::Choose("accent", (round % 5) as i16)));
        r.tap_act(Act::Menu(MenuCmd::Back));
        r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("brightness"))));
        r.tap_act(Act::Menu(MenuCmd::Tap("contrast")));
        r.tap_act(Act::Menu(MenuCmd::Back));
        r.tap_act(Act::Menu(MenuCmd::Back));

        if round == 2 {
            r.tap_act(Act::Menu(MenuCmd::Open(View::Category(8))));
            r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("reset"))));
            r.tap_act(Act::Menu(MenuCmd::Tap("reset_all")));
            r.tap_act(Act::Menu(MenuCmd::Confirm("reset_all")));
        }
        r.key(7);
        let before = r.check_native_sound_and_stage();
        let b2 = r.shadow_frame().center(Act::Band(2)).unwrap();
        r.drag_xy(
            b2.0 as u32,
            b2.1 as u32,
            &[(b2.0 as u32, b2.1 as u32 - 36)],
            true,
        );
        r.shadow.apply(Act::TuneBand(2), 36);
        r.cached_frame = None;
        r.undo_band_edit(before);
        r.key(5);
    }

    // Exercise the real slide and ripple cache after the long session, with
    // glyphs and pinned settings already resident in the controller arena.
    let focus = r.last.info.focus;
    assert_eq!(r.send(16, focus, r.ms, 0, 0, 0).rc, 0);
    for act in [
        Act::Show(Page::Settings),
        Act::Menu(MenuCmd::Open(View::Category(4))),
        Act::Menu(MenuCmd::Open(View::Leaf("paired"))),
        Act::Menu(MenuCmd::Open(View::PairPhone)),
        Act::Menu(MenuCmd::Back),
        Act::Menu(MenuCmd::Open(View::HandsFree)),
        Act::Menu(MenuCmd::Open(View::Leaf("guidance"))),
        Act::Menu(MenuCmd::Back),
        Act::Show(Page::Light),
        Act::Contrast,
    ] {
        r.tap_act(act);
        let entry = r.check_frame();
        let start = r.ms;
        for dt in [17, 34, 67, 100, 134, 167, 250] {
            let state = r.send(16, focus, start.wrapping_add(dt), 0, 0, 0);
            assert_eq!(state.rc, if dt == 250 { 2 } else { 1 }, "{act:?}");
            r.renders += 1;
            if dt == 34 {
                assert_ne!(entry, r.check_frame(), "stationary animation {act:?}");
            }
        }
        let settled = r.check_frame();
        assert_eq!(r.send(16, focus, start.wrapping_add(275), 0, 0, 0).rc, 0);
        assert_eq!(settled, r.check_frame());
    }
    // Exercise cover focus with the gesture cache and fonts already resident.
    if r.shadow.settings.contrast {
        r.tap_act(Act::Contrast);
    }
    r.key(5);
    r.tap_act(Act::Source(2));
    let song = cover::track(r.last.info.session, 2, "Cover transition", "Artist");
    r.playback(&song);
    let checker = [0x00, 0xf8, 0, 0, 0x44, 0x11, 0x44, 0x11].repeat(avh_panel::artwork::BYTES / 8);
    r.cover(&song, &checker);
    let blurred = r.check_frame();
    let start = r.ms;
    assert_eq!(r.send(16, focus, start, 0, 0, 0).rc, 1);
    assert_eq!(r.send(16, focus, start.wrapping_add(68), 0, 0, 0).rc, 1);
    assert_ne!(blurred, r.check_frame());
    assert_eq!(r.send(16, focus, start.wrapping_add(330), 0, 0, 0).rc, 2);
    r.renders += 2;
    r.tap_act(Act::Show(Page::Eq));
    r.check_frame();
    // Revisit gated lists only after a complete parked report, with the
    // corresponding source, band or phone mode. A missing target must fail.
    r.key(10);
    for (source, band, phone, group, leaf, ids) in [
        (
            1,
            0,
            3,
            1,
            "music_filters",
            &["pcm_hp", "pcm_shape", "pcm_slope"][..],
        ),
        (1, 0, 3, 2, "filters", &["front_hp", "rear_hp", "hp_order"]),
        (1, 0, 3, 2, "speaker_output", &["rear_output", "mute"]),
        (1, 0, 3, 4, "projection", &["side"]),
        (1, 0, 3, 5, "input", &["app_radio"]),
        (1, 0, 3, 5, "radio", &["fm_step", "am_step"]),
        (2, 1, 3, 5, "radio", &["local_fm"]),
        (2, 2, 3, 5, "radio", &["local_am"]),
        (16, 0, 3, 5, "mix", &["duration", "effect"]),
        (1, 0, 3, 7, "signal", &["signal_av", "signal_aux"]),
        (6, 0, 3, 7, "dvd", &["aspect"]),
        (6, 0, 3, 7, "languages", &["subtitles", "dub", "dvd_menu"]),
        (6, 0, 3, 3, "screen", &["zoom"]),
        (16, 3, 3, 7, "photos", &["interval", "zoom"]),
        (1, 0, 3, 8, "general", &["side"]),
        (1, 0, 2, 8, "keyboard_lang", &["keyboard_lang_id"]),
    ] {
        r.parked_feedback(source, band, phone);
        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(group))));
        r.open_leaf(leaf);
        for &id in ids {
            assert!(
                unavailable.remove(&(leaf, id)),
                "{leaf}/{id} unlocked without feedback"
            );
            r.open_choice(id);
            r.check_frame();
            visited_choices += 1;
            r.tap_act(Act::Menu(MenuCmd::Back));
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    r.parked_feedback(1, 0, 3);
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(8))));
    r.open_leaf("wheel");
    r.open_leaf("wheel_learn");
    for _ in 0..4 {
        r.tap_act(Act::Menu(MenuCmd::Delta("wheel_page", 1)));
    }
    for to in [0, 0x3e] {
        let reply = r.tap_act(Act::Menu(MenuCmd::Open(View::WheelKey {
            slot: 39,
            mode: 2,
            from: 4,
            to,
        })));
        assert_eq!(reply.info.detail, catalog::detail_code("wheel_learn"));
        r.check_frame();
    }
    for _ in 0..5 {
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    r.parked_feedback(6, 0, 3);
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(7))));
    r.open_leaf("codes");
    for id in ["code_0", "code_1", "code_2"] {
        r.tap_act(Act::Menu(MenuCmd::Tap(id)));
        for digit in [0, 1, 1, 8] {
            r.tap_act(Act::Menu(MenuCmd::Digit(digit)));
        }
        r.check_frame();
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    let (peak, stack, renders, frame_checks) = r.finish();
    assert_eq!(
        camera_locks,
        [
            ("rear", "polarity"),
            ("rear", "signal_camera"),
            ("signal", "signal_camera")
        ]
    );
    assert_eq!(visited_choices, 66, "missing native choice lists");
    // These catalog choices use custom pages (phone, keys, flash, and
    // tuner) or read-only receiver state. Catch any new silent omissions.
    assert_eq!(
        unavailable,
        BTreeSet::from([
            ("calls", "names"),
            ("calls", "outgoing"),
            ("flash", "pattern"),
            ("keys", "illumination"),
            ("stations", "pty"),
            ("stations", "radio_band"),
            ("wheel", "adapter"),
            ("wheel_learn", "adapter"),
        ])
    );
    assert_eq!(pinned, catalog::MAX_PINS);
    assert!(frame_checks >= 12, "missing frame verification checks");
    assert!(
        peak > FRAME_BYTES && peak < MAX_PEAK,
        "peak {peak} outside ({FRAME_BYTES}, {MAX_PEAK})"
    );
    assert!(
        stack > 0 && stack <= MAX_STACK,
        "stack {stack} outside (0, {MAX_STACK}]"
    );

    println!(
        "ARM compact stress: {} pages, {} choices, {} renders, peak heap {} bytes (non-surface {} bytes, margin {} bytes), stack {} bytes",
        visited_pages,
        visited_choices,
        renders,
        peak,
        peak - FRAME_BYTES,
        COMPACT_ARENA - peak,
        stack
    );
}

fn run_gallery(elf: &Path, dir: &Path) {
    fs::create_dir(dir).expect("failed to create fresh gallery output directory");

    let mut r = ArmRunner::start(elf);
    r.resume();
    // Clean, user-friendly defaults: valid sample receiver time, dark theme,
    // neutral seeded Standard/Full stage, plausible neutral speaker state,
    // and no fabricated projection status.
    r.clock(VALID_RTC_MIN, 1);
    r.seed_stage(0, 0, STAGE_FULL_FLAGS);
    r.seed_sound([0; 13], 0, 1, 5, 0, 0);
    r.seed_neutral_tone();
    assert_eq!(r.last.info.dark, 1, "expected dark theme default");
    assert!(r.shadow.connection.is_none());
    assert_eq!(r.check_setting("balance"), 0);
    assert_eq!(r.check_setting("fader"), 0);

    let mut visited_pages = 0;
    let mut seen_names = BTreeSet::new();
    let mut seen_pixels = BTreeSet::new();

    // Use the same status packet and normal touch targets as the regression
    // runner. These fixtures exist only in the gallery, never on the receiver.
    let mut wheel_keys = [0; 40];
    wheel_keys[..8].copy_from_slice(&[4, 3, 0x3e, 1, 8, 9, 0x16, 0x15]);
    let mut last_report = None;
    r.key(10);
    for (gi, g) in catalog::groups().iter().enumerate() {
        r.tap_act(Act::Menu(MenuCmd::Open(View::Category(gi))));
        for p in g.sections {
            assert_ne!(
                p.id, "home-with-clock",
                "catalog leaf collides with home-with-clock"
            );
            assert!(
                seen_names.insert(p.id),
                "duplicate catalog leaf id {}",
                p.id
            );
            visited_pages += 1;
            let report = match p.id {
                "radio" | "rds" | "stations" | "interrupt" | "guidance" => (2, 1, 3),
                "mix" | "flash" | "sources" => (16, 0, 3),
                "other_levels" => (2, 2, 3),
                "screen" | "dvd" | "languages" | "codes" => (6, 0, 3),
                "photos" => (16, 3, 3),
                "keyboard_lang" => (1, 0, 2),
                _ => (1, 0, 3),
            };
            let guidance = if p.id == "guidance" {
                u32::from_le_bytes([14, 1, 6, 1])
            } else {
                0
            };
            let aa_music = p.id == "sources";
            if last_report != Some((report, guidance, aa_music)) {
                r.parked_report(report.0, report.1, report.2, wheel_keys, guidance, aa_music);
                last_report = Some((report, guidance, aa_music));
            }
            r.open_leaf(p.id);
            if aa_music {
                assert_eq!(r.check_setting("src1"), -2);
            }
            if p.id == "music_filters" {
                r.open_choice("pcm_hp");
                r.tap_act(Act::Menu(MenuCmd::Choose("pcm_hp", 6)));
                assert_eq!(r.check_setting("pcm_hp"), 6);
            }
            r.capture_png(&dir.join(format!("{}.png", p.id)), p.id, &mut seen_pixels);
            if p.id == "music_filters" {
                r.tap_act(Act::Menu(MenuCmd::Tap("pcm_reset")));
                assert_eq!(r.check_setting("pcm_hp"), 0);
            }
            r.tap_act(Act::Menu(MenuCmd::Back));
        }
        r.tap_act(Act::Menu(MenuCmd::Back));
    }
    assert_eq!(visited_pages, REQUIRED_PAGES, "missing detail pages");

    // Enable Home clock (12 hour) after default leaf captures and capture home-with-clock.png.
    r.tap_act(Act::Menu(MenuCmd::Open(View::Category(3))));
    r.tap_act(Act::Menu(MenuCmd::Open(View::Leaf("theme"))));
    r.tap_act(Act::Menu(MenuCmd::Tap("clock")));
    r.tap_act(Act::Menu(MenuCmd::Choose("clock", 1)));
    r.key(5);
    assert_eq!(r.last.info.page, 0);
    assert_eq!(r.check_setting("clock"), 1);
    r.capture_png(
        &dir.join("home-with-clock.png"),
        "home-with-clock",
        &mut seen_pixels,
    );

    let (peak, stack, renders, captures) = r.finish();
    assert_eq!(captures, REQUIRED_PAGES + 1);
    assert!(
        peak > FRAME_BYTES && peak < MAX_PEAK,
        "peak {peak} outside ({FRAME_BYTES}, {MAX_PEAK})"
    );
    assert!(
        stack > 0 && stack <= MAX_STACK,
        "stack {stack} outside (0, {MAX_STACK}]"
    );

    println!(
        "ARM compact gallery: {} pages, {} PNGs (65 leaves + home-with-clock), {} renders, peak heap {} bytes (non-surface {} bytes, margin {} bytes), stack {} bytes",
        visited_pages,
        captures,
        renders,
        peak,
        peak - FRAME_BYTES,
        COMPACT_ARENA - peak,
        stack
    );
}

#[path = "../src/artwork/jpeg/tests/fixtures.rs"]
mod art_fixtures;
#[path = "common/cover.rs"]
mod cover;

/// Time the receiver's software renderer in qemu-arm, without SDL, the VM
/// raster device or stock scanout. Host round trips are included. Check the
/// actual image outside the timed region so duplicate frames don't count.
fn render_bench(elf: &Path) {
    use std::time::Instant;
    let started = Instant::now();
    let mut r = ArmRunner::start(elf);
    r.resume();
    let first_frame_ms = started.elapsed().as_secs_f64() * 1000.0;
    let f = r.last.info.focus;
    assert_eq!(r.send(16, f, 0, 0, 0, 0).rc, 0);
    let mut previous = (0, 0);
    let mut measured = |r: &mut ArmRunner, samples: &mut Vec<f64>, [op, a, b, c, d]: [u32; 5]| {
        let start = Instant::now();
        let reply = r.send(op, f, a, b, c, d);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(reply.rc >= 0, "{reply:?}");
        let image = r.send(12, f, reply.info.frame, 0, 0, 0);
        assert_eq!(image.rc, 0);
        let changed = previous != (image.h1, image.h2);
        previous = (image.h1, image.h2);
        if changed {
            samples.push(ms);
        }
        changed
    };
    let mut presses = vec![];
    let mut pages = vec![];
    let mut slides = vec![];
    let mut drags = vec![];
    let mut at = 100;
    for pass in 0..3 {
        for (x, y) in [
            (58, 144),
            (58, 432),
            (284, 104),
            (284, 104),
            (132, 39),
            (132, 39),
            (58, 336),
            (58, 240),
            (58, 48),
        ] {
            assert!(measured(&mut r, &mut presses, [3, 1, x, y, at]));
            at += 33;
            assert!(measured(&mut r, &mut pages, [3, 3, x, y, at]));
            let before = slides.len();
            for tick in 1..=15 {
                measured(&mut r, &mut slides, [16, at + (tick * 50 + 1) / 3, 0, 0, 0]);
            }
            assert!(slides.len() >= before + 8, "missing transition at {x},{y}");
            at += 400;
            if y == 144 {
                let band_x = 128 + pass * 270;
                assert!(measured(&mut r, &mut presses, [3, 1, band_x, 141, at]));
                for tick in 0..96 {
                    let y = (173 - 8 * (tick % 16_i32 - 8).abs()) as u32;
                    let ms = at + ((tick as u32 + 1) * 50 + 1) / 3;
                    assert!(measured(&mut r, &mut drags, [3, 2, band_x, y, ms]));
                }
                at += 1617;
                assert!(r.send(3, f, 3, band_x, 117, at).rc >= 0);
                at += 400;
                assert!(r.send(16, f, at, 0, 0, 0).rc >= 0);
            }
        }
    }
    // Full-screen EQ has taller lanes and a separate detail strip. Exercise
    // three previously untouched bands including the final edge of the graph.
    let mut expanded = vec![];
    for (x, y) in [(58, 144), (352, 42)] {
        assert!(r.send(3, f, 1, x, y, at).rc >= 0);
        assert!(r.send(3, f, 3, x, y, at + 33).rc >= 0);
        at += 450;
        assert!(r.send(16, f, at, 0, 0, 0).rc >= 0);
    }
    for band in [2, 7, 12] {
        let x = 85 + 58 * band;
        assert!(r.send(3, f, 1, x, 208, at).rc >= 0);
        for tick in 0..96 {
            let y = (208 + (4 - (tick % 16_i32 - 8).abs()) * 18) as u32;
            let ms = at + ((tick as u32 + 1) * 50 + 1) / 3;
            assert!(
                measured(&mut r, &mut expanded, [3, 2, x, y, ms]),
                "missing full EQ frame at band {band}, tick {tick}"
            );
        }
        at += 1617;
        assert!(r.send(3, f, 3, x, 154, at).rc >= 0);
        at += 400;
        assert!(r.send(16, f, at, 0, 0, 0).rc >= 0);
    }
    let (peak, stack, _, _) = r.finish();
    println!(
        "QEMU ARM startup: process to first frame {first_frame_ms:.2} ms, peak heap {peak} bytes, stack {stack} bytes"
    );
    for (name, mut ms) in [
        ("Press", presses),
        ("Open", pages),
        ("Motion", slides),
        ("EQ drag", drags),
        ("Expanded EQ", expanded),
    ] {
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        let late = ms.iter().filter(|&&v| v > 1000.0 / 60.0).count();
        println!(
            "QEMU ARM render {name}: {n} changed, {late} over 16.67 ms, p50 {:.2} p95 {:.2} max {:.2} ms",
            ms[(n - 1) / 2], ms[(n * 95 - 1) / 100], ms[n - 1]
        );
    }
}

const USAGE: &str = "usage: compact_stress <elf-path> [--gallery <fresh-output-dir> | --render-bench | --cover <png> <output> <title> <artist>]";

fn main() {
    let mut args = env::args_os().skip(1);
    let elf = PathBuf::from(args.next().expect(USAGE));
    match args.next() {
        None => run_stress(&elf),
        Some(flag) if flag == "--render-bench" => render_bench(&elf),
        Some(flag) if flag == "--cover" => {
            let a: Vec<_> = args.map(|s| s.into_string().unwrap()).collect();
            assert_eq!(a.len(), 4, "expected cover.png output.png title artist");
            let mut r = ArmRunner::start(&elf);
            r.resume();
            r.tap_act(Act::Source(2));
            let now = cover::track(r.last.info.session, 2, &a[2], &a[3]);
            r.playback(&now);
            r.cover(&now, &cover::blocks(&a[0]));
            r.capture_png(Path::new(&a[1]), "Bluetooth cover", &mut BTreeSet::new());
            let (peak, stack, _, _) = r.finish();
            assert!(peak < MAX_PEAK && stack < MAX_STACK);
            println!("ARM player capture complete, {peak} heap bytes and {stack} stack bytes");
        }
        Some(flag) if flag == "--gallery" => {
            let dir = PathBuf::from(
                args.next()
                    .expect("missing <fresh-output-dir> after --gallery"),
            );
            assert!(args.next().is_none(), "{USAGE}");
            run_gallery(&elf, &dir);
        }
        Some(_) => panic!("{USAGE}"),
    }
}
