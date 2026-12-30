//! Shared ABI types, constants, and formatting helpers matching
//! `panel/port/avh811/bridge.h` byte-for-byte.
use alloc::{format, string::String};
use core::{mem::size_of, str};

pub const AVH_BRIDGE_API_V1: u32 = 1;
pub const AVH_BRIDGE_API_V2: u32 = 2;

pub const AVH_MUTE_UNKNOWN: u8 = 0;
pub const AVH_MUTE_CLEAR: u8 = 1;
pub const AVH_MUTE_MUTED: u8 = 2;
pub const AVH_MUTE_ATT: u8 = 3;

pub use avh_state::wireless::{
    AP as AVH_WIFI_AP_READY, LINK as AVH_WIFI_CONNECTED, SDIO as AVH_WIFI_SDIO_DETECTED,
    UNKNOWN as AVH_WIFI_STOCK_NONE, USB as AVH_WIFI_USB_DETECTED,
};

pub const AVH_PROJ_CP_AUDIO: u8 = 1 << 0;
pub const AVH_PROJ_AA_MEDIA: u8 = 1 << 1;
pub const AVH_PROJ_AA_NAV: u8 = 1 << 2;
pub const AVH_PROJ_AA_VIDEO: u8 = 1 << 3;
pub const AVH_PROJ_AA_CALL: u8 = 1 << 4;

pub const AVH_BT_CAP_HFP: u8 = 0x80;
pub const AVH_BT_CAP_AUDIO: u8 = 0x40;
pub const AVH_BT_CAP_SPP: u8 = 0x20;
pub const AVH_BT_CAP_IAP: u8 = 0x10;

pub const AVH_LOG_BOOT: u8 = 1;
pub const AVH_LOG_OPEN: u8 = 2;
pub const AVH_LOG_RELEASE: u8 = 3;
pub const AVH_LOG_PIONEER_ENTER: u8 = 4;
pub const AVH_LOG_PIONEER_RETURN: u8 = 5;
pub const AVH_LOG_SOURCE_SELECT: u8 = 6;
pub const AVH_LOG_SOURCE_REJECT: u8 = 7;
pub const AVH_LOG_TRANSPORT: u8 = 8;
pub const AVH_LOG_VOLUME_OSD: u8 = 9;
pub const AVH_LOG_VOLUME_CMD: u8 = 10;
pub const AVH_LOG_LIGHT: u8 = 11;
pub const AVH_LOG_SOUND_CMD: u8 = 12;
pub const AVH_LOG_SYS_ACTION: u8 = 13;
pub const AVH_LOG_BT_EVENT: u8 = 14;
pub const AVH_LOG_ISC_LOG_EXPORT: u8 = 15;
pub const AVH_LOG_DIAG: u8 = 16;

pub const AVH_ACT_NONE: u32 = 0;
pub const AVH_ACT_VOL_UP: u32 = 1;
pub const AVH_ACT_VOL_DOWN: u32 = 2;
pub const AVH_ACT_MUTE_TOGGLE: u32 = 3;
pub const AVH_ACT_ATT_TOGGLE: u32 = 4;
pub const AVH_ACT_SPK_LEVEL: u32 = 5;
pub const AVH_ACT_LISTEN_POS: u32 = 6;
pub const AVH_ACT_SLA: u32 = 7;
pub const AVH_ACT_TA_MODE: u32 = 8;
pub const AVH_ACT_TA_SET: u32 = 80;
pub const AVH_ACT_TA_STEP: u32 = 81;
pub const AVH_ACT_CROSSOVER_HP: u32 = 9;
pub const AVH_ACT_REAR_OUT: u32 = 10;
pub const AVH_ACT_AUTOEQ: u32 = 11;
pub const AVH_ACT_PIC_ADJUST: u32 = 12;
pub const AVH_ACT_BT_AUDIO_EN: u32 = 13;
pub const AVH_ACT_BT_SELECT_DEV: u32 = 14;
pub const AVH_ACT_BT_OPEN_MENU: u32 = 15;
pub const AVH_ACT_BT_ANSWER: u32 = 60;
pub const AVH_ACT_BT_HANGUP: u32 = 61;
pub const AVH_ACT_BT_PIN_SET: u32 = 62;
pub const AVH_ACT_AUX_EN: u32 = 16;
pub const AVH_ACT_CAM_EN: u32 = 17;
pub const AVH_ACT_OPEN_CAMERA: u32 = 18;
pub const AVH_ACT_CAM_GUIDES: u32 = 50;
pub const AVH_ACT_CAM_POLARITY: u32 = 51;
pub const AVH_ACT_CAM_SIGNAL: u32 = 52;

// Auto, PAL, NTSC, PAL-M, PAL-N, SECAM (AVH811 menu table 0x20cd4650).
pub(crate) const CAMERA_FORMATS: [u8; 6] = [1, 3, 2, 4, 5, 6];
pub const AVH_ACT_DISPLAY_OFF: u32 = 19;
pub const AVH_ACT_OPEN_PIONEER_SRC: u32 = 20;
pub const AVH_ACT_EXPORT_LOGS: u32 = 21;
pub const AVH_ACT_SYSTEM_INFO: u32 = 56;
pub const AVH_ACT_SOURCE_OFF: u32 = 22;
pub const AVH_ACT_EQ_PRESET: u32 = 23;
pub const AVH_ACT_BT_CONNECT: u32 = 24;
pub const AVH_ACT_BT_DISCONNECT: u32 = 25;
pub const AVH_ACT_BT_DELETE: u32 = 26;
pub const AVH_ACT_BT_CLEAR_MEM: u32 = 27;
pub const AVH_ACT_BT_AUTOCONN: u32 = 28;
pub const AVH_ACT_BT_VISIBILITY: u32 = 29;
pub const AVH_ACT_BT_AUTOANSWER: u32 = 30;
pub const AVH_ACT_SMARTPHONE_MODE: u32 = 31;
pub const AVH_ACT_USB_MTP: u32 = 32;
pub const AVH_ACT_AUTOEQ_MEASURE: u32 = 33;
pub const AVH_ACT_SAVE_SOUND: u32 = 34;
pub const AVH_ACT_LOAD_SOUND: u32 = 35;
pub const AVH_ACT_DIMMER_PERSIST: u32 = 36;
pub const AVH_ACT_FOLDER_STEP: u32 = 37;
pub const AVH_ACT_DISC_OPEN: u32 = 38;
pub const AVH_ACT_MEDIA_LIST: u32 = 39;
pub const AVH_ACT_PHONE_VOLUME: u32 = 48;
pub const AVH_ACT_DAP_SYNC: u32 = 40;

pub const LOG_CAP: usize = 32;
pub const ACTION_CAP: usize = 64;

/// Exact 404-byte live hardware telemetry snapshot matching `struct avh_telemetry`
/// in `panel/port/avh811/bridge.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeTelemetry {
    pub fw_main: [u8; 16],
    pub fw_bt: [u8; 16],
    pub fw_mecha: [u8; 16],
    pub bt_device: [u8; 48],
    pub bt_connected: u8,
    pub bt_audio_en: u8,
    pub bt_play_state: u8,
    pub bt_active_slot: u8,
    pub bt_paired_count: u8,
    pub front_source: u8,
    pub carplay_raw: u8,
    pub aap_connected: u8,
    pub aap_allowed: u8,
    pub ext_mode: u8,
    pub usb_dev_type: u8,
    pub speaker_mode: u8,
    pub rear_out: u8,
    pub master_vol: u8,
    pub mute_state: u8,
    pub thermal_zone: u8,
    pub thermal_cap: u8,
    pub backlight_duty: u8,
    pub top_window: u8,
    pub vol_osd_active: u8,
    pub avail_mask: [u8; 4],
    pub aux_en: u8,
    pub cam_en: u8,
    pub listen_pos: u8,
    pub ta_mode: u8,
    pub sla_db: i8,
    pub autoeq_en: u8,
    pub wifi_state: u8,
    pub wifi_configured: u8,
    pub stock_heap_free: u32,
    pub mat_heap_peak: u32,
    pub spk_levels: [i8; 4],
    pub pic_vals: [i8; 5],
    pub wifi_platform: u8,
    pub wifi_error: u8,
    pub bt_generation: u8,
    pub bt_names: [[u8; 24]; 5],
    /* v2 fields (offset 268..384) */
    pub bt_local_mac: [u8; 18],
    pub bt_autoconn: u8,
    pub bt_visibility: u8,
    pub bt_autoanswer: u8,
    pub bt_hfp_state: u8,
    pub bt_hfp_slot: u8,
    pub bt_slot_caps: [u8; 5],
    pub smartphone_mode: u8,
    pub usb_mtp_mode: u8,
    pub proj_audio_focus: u8,
    pub autoeq_mic: u8,
    pub autoeq_measured: u8,
    pub autoeq_status: u8,
    pub parking_brake: u8,
    pub disc_avail: u8,
    pub disc_form: u8,
    pub disc_state: u8,
    pub media_repeat: u8,
    pub media_shuffle: u8,
    pub proj_phone_name: [u8; 36],
    pub media_folder: [u8; 40],
    pub bt_call_token: u32,
    pub bt_pin_ready: u8,
    pub ta_steps: [u8; 5],
    pub ta_mask: u8,
    pub cam_guides: u8,
    pub cam_mode: u8,
    pub cam_allowed: u8,
    pub cam_polarity: u8,
    pub cam_signal: u8,
    pub phone_volume: u32,
}

const _: () = assert!(size_of::<NativeTelemetry>() == 404);

impl Default for NativeTelemetry {
    fn default() -> Self {
        Self {
            fw_main: [0; 16],
            fw_bt: [0; 16],
            fw_mecha: [0; 16],
            bt_device: [0; 48],
            bt_connected: 0,
            bt_audio_en: 0,
            bt_play_state: 0,
            bt_active_slot: 0,
            bt_paired_count: 0,
            front_source: 0,
            carplay_raw: 0,
            aap_connected: 0,
            aap_allowed: 0,
            ext_mode: 0,
            usb_dev_type: 0,
            speaker_mode: 0,
            rear_out: 0,
            master_vol: 0xff,
            mute_state: 0,
            thermal_zone: 0xff,
            thermal_cap: 0xff,
            backlight_duty: 0xff,
            top_window: 0,
            vol_osd_active: 0,
            avail_mask: [0; 4],
            aux_en: 0,
            cam_en: 0,
            listen_pos: 0xff,
            ta_mode: 0xff,
            sla_db: 127,
            autoeq_en: 0,
            wifi_state: 0,
            wifi_configured: 0,
            stock_heap_free: 0,
            mat_heap_peak: 0,
            spk_levels: [i8::MAX; 4],
            pic_vals: [i8::MAX; 5],
            wifi_platform: 0,
            wifi_error: 0,
            bt_generation: 0,
            bt_names: [[0; 24]; 5],
            bt_local_mac: [0; 18],
            bt_autoconn: 0xff,
            bt_visibility: 0xff,
            bt_autoanswer: 0,
            bt_hfp_state: 0,
            bt_hfp_slot: 0,
            bt_slot_caps: [0; 5],
            smartphone_mode: 0,
            usb_mtp_mode: 0,
            proj_audio_focus: 0,
            autoeq_mic: 0,
            autoeq_measured: 0,
            autoeq_status: 0,
            parking_brake: 0,
            disc_avail: 0,
            disc_form: 0,
            disc_state: 0,
            media_repeat: 0,
            media_shuffle: 0,
            proj_phone_name: [0; 36],
            media_folder: [0; 40],
            bt_call_token: 0,
            bt_pin_ready: 0,
            ta_steps: [0; 5],
            ta_mask: 0,
            cam_guides: 0,
            cam_mode: 0xff,
            cam_allowed: 0,
            cam_polarity: 0,
            cam_signal: 0,
            phone_volume: 0,
        }
    }
}

pub fn cstr_clean(raw: &[u8]) -> &str {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    match str::from_utf8(&raw[..end]) {
        Ok(s) if !s.chars().any(char::is_control) => s.trim(),
        _ => "",
    }
}

impl NativeTelemetry {
    /// An opaque single-use stream revision and a confirmed 7-bit AVRCP level.
    pub(crate) fn phone_level(&self) -> Option<(u32, u8)> {
        let ticket = self.phone_volume;
        let level = ticket as u8;
        (self.front_source == 22
            && self.ext_mode == 0
            && self.bt_connected == 1
            && (1..=5).contains(&self.bt_active_slot)
            && self.bt_generation != 0
            && ticket >> 8 != 0
            && (1..=128).contains(&level))
            .then(|| (ticket, level - 1))
    }

    /// Task 31 issues a token only for the current, unambiguous HFP target.
    /// Keep the displayed phase and phone slot part of touch identity too.
    pub(crate) fn call_key(&self) -> Option<(u32, u8, u8)> {
        (self.bt_call_token != 0
            && (2..=4).contains(&self.bt_hfp_state)
            && (1..=5).contains(&self.bt_hfp_slot)
            && (1..=34).contains(&self.front_source)
            && self.top_window == 43
            && self.cam_mode == 0
            && self.ext_mode == 0
            && self.carplay_raw == 0
            && self.aap_connected == 0
            && self.proj_audio_focus == 0)
            .then_some((self.bt_call_token, self.bt_hfp_state, self.bt_hfp_slot))
    }

    // 0x20384414 returns the decoded byte, one higher than event 0x287.
    // A terminal report alone does not prove a calibration is stored.
    pub(crate) fn autoeq_idle(&self) -> bool {
        matches!(self.autoeq_status, 1 | 5..=7)
    }

    pub fn disc_active(&self) -> bool {
        self.front_source == 6
            && (1..=18).contains(&self.disc_form)
            && self.disc_state < 19
            && !matches!(self.disc_state, 8 | 9)
    }

    pub fn fw_main_str(&self) -> &str {
        cstr_clean(&self.fw_main)
    }
    pub fn fw_bt_str(&self) -> &str {
        cstr_clean(&self.fw_bt)
    }
    pub fn fw_mecha_str(&self) -> &str {
        cstr_clean(&self.fw_mecha)
    }
    pub fn bt_device_str(&self) -> &str {
        cstr_clean(&self.bt_device)
    }
    pub fn bt_name_str(&self, index: usize) -> &str {
        self.bt_names.get(index).map_or("", |b| cstr_clean(b))
    }
    pub fn bt_local_mac_str(&self) -> &str {
        cstr_clean(&self.bt_local_mac)
    }
    pub fn proj_phone_name_str(&self) -> &str {
        cstr_clean(&self.proj_phone_name)
    }
    pub fn media_folder_str(&self) -> &str {
        cstr_clean(&self.media_folder)
    }
    pub fn wireless(&self) -> avh_state::wireless::Report {
        avh_state::wireless::Report {
            state: self.wifi_state,
            configured: self.wifi_configured,
            platform: self.wifi_platform,
            error: self.wifi_error,
        }
        .validated()
        .unwrap_or(avh_state::wireless::Report {
            state: avh_state::wireless::INVALID_REPORT,
            ..Default::default()
        })
    }
    pub fn wifi_label(&self) -> &'static str {
        self.wireless().label()
    }
    pub fn smartphone_mode_label(&self) -> &'static str {
        match self.smartphone_mode {
            2 => "iPhone / CarPlay",
            3 => "Android",
            4 => "Other",
            _ => "Unknown",
        }
    }
    pub fn proj_focus_summary(&self) -> String {
        let mut parts: [&str; 6] = [""; 6];
        let mut n = 0usize;
        if (self.proj_audio_focus & AVH_PROJ_CP_AUDIO) != 0 {
            parts[n] = "CP Audio";
            n += 1;
        }
        if (self.proj_audio_focus & AVH_PROJ_AA_MEDIA) != 0 {
            parts[n] = "Media";
            n += 1;
        }
        if (self.proj_audio_focus & AVH_PROJ_AA_NAV) != 0 {
            parts[n] = "Nav";
            n += 1;
        }
        if (self.proj_audio_focus & AVH_PROJ_AA_VIDEO) != 0 {
            parts[n] = "Video";
            n += 1;
        }
        if (self.proj_audio_focus & AVH_PROJ_AA_CALL) != 0 {
            parts[n] = "Call";
            n += 1;
        }
        if self.bt_hfp_state != 0 {
            parts[n] = "HFP";
            n += 1;
        }
        if n == 0 {
            "Idle".into()
        } else {
            parts[..n].join(" · ")
        }
    }
    pub fn disc_form_label(&self) -> &'static str {
        match self.disc_form {
            2 | 14 => "Audio CD",
            3..=6 => "Audio Data Disc",
            7 | 15..=18 => "Video Disc",
            9 => "Video CD",
            10 => "DVD Video",
            11 => "DVD-VR",
            13 => "Data Disc",
            _ => "CD / DVD",
        }
    }
    pub fn disc_state_label(&self) -> &'static str {
        match self.disc_state {
            2 | 10 => "Loading",
            3 | 6 => "Playing",
            4 => "Fast-Forward",
            5 => "Rewind",
            7 => "Paused",
            8 => "Ejecting",
            9 => "No Disc",
            13 => "Disc Menu",
            15 => "Stopped",
            19 => "Off",
            _ => "Ready",
        }
    }
}

/// Format a compact controller event into one human-readable line for the Debug Log viewer.
pub fn format_log_entry(ms: u32, tag: u8, a: u8, b: u8, val: u32) -> String {
    let sec = ms / 1000;
    let tenths = (ms % 1000) / 100;
    let min = (sec / 60) % 100;
    let s = sec % 60;
    let name = match tag {
        AVH_LOG_BOOT => "BOOT",
        AVH_LOG_OPEN => "OPEN",
        AVH_LOG_RELEASE => "RELEASE",
        AVH_LOG_PIONEER_ENTER => "PIO_IN",
        AVH_LOG_PIONEER_RETURN => "PIO_OUT",
        AVH_LOG_SOURCE_SELECT => "SRC_SEL",
        AVH_LOG_SOURCE_REJECT => "SRC_REJ",
        AVH_LOG_TRANSPORT => "MEDIA",
        AVH_LOG_VOLUME_OSD => "VOL_OSD",
        AVH_LOG_VOLUME_CMD => "VOL_CMD",
        AVH_LOG_LIGHT => "LIGHT",
        AVH_LOG_SOUND_CMD => "SOUND",
        AVH_LOG_SYS_ACTION => "SYS_ACT",
        AVH_LOG_BT_EVENT => "BT_EVT",
        AVH_LOG_ISC_LOG_EXPORT => "LOG_EXP",
        AVH_LOG_DIAG => "DIAG",
        _ => "EVT",
    };
    match tag {
        AVH_LOG_VOLUME_OSD => format!(
            "[{min:02}:{s:02}.{tenths}] {name} vol={a} mute={b} osd={val}"
        ),
        AVH_LOG_VOLUME_CMD => format!(
            "[{min:02}:{s:02}.{tenths}] {name} op={a} rc={b} val={val}"
        ),
        AVH_LOG_LIGHT => format!(
            "[{min:02}:{s:02}.{tenths}] {name} step={a} duty={b} lim={val}"
        ),
        AVH_LOG_SOURCE_SELECT | AVH_LOG_SOURCE_REJECT => format!(
            "[{min:02}:{s:02}.{tenths}] {name} src={a} st={b} raw={val}"
        ),
        AVH_LOG_TRANSPORT => format!(
            "[{min:02}:{s:02}.{tenths}] {name} cmd={a} src={b} arg={val}"
        ),
        AVH_LOG_SOUND_CMD => format!(
            "[{min:02}:{s:02}.{tenths}] {name} kind={a} sub={b} val={val}"
        ),
        AVH_LOG_SYS_ACTION => format!(
            "[{min:02}:{s:02}.{tenths}] {name} op={a} a0={b} rc={val}"
        ),
        AVH_LOG_BT_EVENT => format!(
            "[{min:02}:{s:02}.{tenths}] {name} slot={a} conn={b} st={val}"
        ),
        AVH_LOG_ISC_LOG_EXPORT => format!(
            "[{min:02}:{s:02}.{tenths}] {name} st={a} code={b} n={val}"
        ),
        _ => format!("[{min:02}:{s:02}.{tenths}] {name} a={a} b={b} v={val}"),
    }
}
