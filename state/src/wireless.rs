//! Compact, read-only projection diagnostics. Device identifiers, credentials
//! and raw error strings never cross the display interface.
use crate::connection::Mode;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub state: u8,
    pub configured: u8,
    pub platform: u8,
    pub error: u8,
}

pub const UNKNOWN: u8 = 0;
pub const SDIO: u8 = 1;
pub const USB: u8 = 2;
pub const AP: u8 = 3;
pub const LINK: u8 = 4;
pub const ABSENT: u8 = 5;
pub const DRIVER: u8 = 6;
pub const CALIBRATION: u8 = 7;
pub const PAIR: u8 = 8;
pub const JOIN: u8 = 9;
pub const ACTIVE: u8 = 10;
pub const ENDED: u8 = 11;
pub const DETECTED: u8 = 12;
pub const SERVICE: u8 = 13;
pub const INVALID_REPORT: u8 = 14;
pub const USB_ONLY: u8 = 15;

pub const ERR_RADIO: u8 = 1;
pub const ERR_BT: u8 = 2;
pub const ERR_AP: u8 = 3;
pub const ERR_BRIDGE: u8 = 4;
pub const ERR_PHONE: u8 = 5;
pub const ERR_LINK: u8 = 6;
pub const ERR_ACCESSORY: u8 = 7;
pub const ERR_IDENTITY: u8 = 8;
pub const ERR_ANDROID_IDENTITY: u8 = 9;
pub const ERR_MFI_HELPER: u8 = 10;

/// Keep the shared network status independent of the requested phone app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Unknown,
    Waiting,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionView {
    pub title: &'static str,
    pub wifi: &'static str,
    pub signal: Signal,
    pub failed: bool,
    pub advice: &'static str,
}

impl Report {
    /// Apply the same validity rules to the display ABI and the Linux snapshot.
    pub fn validated(self) -> Option<Self> {
        (self.state <= USB_ONLY
            && self.configured <= 3
            && self.platform <= 2
            && (self.error <= ERR_LINK
                || (self.platform == Mode::Apple.mask()
                    && matches!(
                        (self.error, self.state),
                        (ERR_ACCESSORY | ERR_MFI_HELPER, ENDED) | (ERR_IDENTITY, ENDED | PAIR)
                    ))
                || (self.platform == Mode::Android.mask()
                    && self.error == ERR_ANDROID_IDENTITY
                    && self.state == ENDED))
            && self.platform & !self.configured == 0
            && (self.state != ACTIVE || self.platform != 0)
            && (!self.session_in_progress() || self.error == 0)
            && (self.state != USB_ONLY || (self.configured == 0 && self.error == 0)))
            .then_some(self)
    }

    pub fn session_in_progress(self) -> bool {
        matches!(self.state, AP | JOIN | LINK | ACTIVE)
    }

    fn other(self, mode: Mode) -> bool {
        self.platform != 0 && self.platform != mode.mask()
    }

    fn unconfigured(self, mode: Mode) -> bool {
        self.configured != 0 && self.configured & mode.mask() == 0
    }

    pub fn view(self, mode: Mode) -> ConnectionView {
        use Signal::*;
        let (wifi, signal) = match self.state {
            USB_ONLY => ("USB only", Unknown),
            ABSENT => ("No adapter detected", Failed),
            DRIVER => ("Driver unavailable", Failed),
            CALIBRATION => ("Calibration needed", Failed),
            SERVICE => ("Service offline", Failed),
            INVALID_REPORT => ("Status unavailable", Failed),
            SDIO | USB | DETECTED if self.error == 0 => ("Adapter detected", Waiting),
            PAIR => ("Waiting for Bluetooth", Waiting),
            AP => ("5 GHz network ready", Ready),
            JOIN => ("Connecting", Waiting),
            LINK | ACTIVE if self.error == 0 => ("Phone connected", Ready),
            _ if self.error == ERR_AP => ("Setup failed", Failed),
            _ if self.error == ERR_RADIO => ("Check failed", Failed),
            _ if self.error == ERR_LINK => ("Connection lost", Failed),
            ENDED if matches!(self.error, ERR_ANDROID_IDENTITY | ERR_MFI_HELPER) => {
                ("Adapter detected", Waiting)
            }
            ENDED => ("Disconnected", Unknown),
            _ => ("Status unknown", Unknown),
        };
        let waiting_for_identity = self.error == ERR_IDENTITY && self.state == PAIR;
        let failed =
            signal == Failed || (self.error != 0 && !self.other(mode) && !waiting_for_identity);
        let title = if self.state == USB_ONLY {
            "Connect by USB"
        } else if signal == Failed {
            match self.state {
                SERVICE | INVALID_REPORT => "Can’t check Wi-Fi",
                _ if self.error == ERR_LINK => "Connection lost",
                _ => "Wi-Fi unavailable",
            }
        } else if self.unconfigured(mode) {
            "Wireless profile unavailable"
        } else if waiting_for_identity && self.other(mode) {
            "Pair your phone"
        } else if self.other(mode) {
            match self.platform {
                _ if !self.session_in_progress() => "Connect your phone",
                _ if self.state != ACTIVE => "Wi-Fi in use",
                1 => "CarPlay in use",
                _ => "Android Auto in use",
            }
        } else if self.error != 0 {
            match self.error {
                ERR_BT => "Bluetooth pairing failed",
                ERR_BRIDGE => "Android Auto couldn’t start",
                ERR_ACCESSORY => "CarPlay authentication failed",
                ERR_IDENTITY => "CarPlay setup needed",
                ERR_ANDROID_IDENTITY => "Android Auto setup needed",
                ERR_MFI_HELPER => "CarPlay setup needed",
                _ => "Wireless connection failed",
            }
        } else {
            match self.state {
                ACTIVE if self.platform == mode.mask() => "Wireless projection active",
                LINK | ACTIVE => "Waiting for projection",
                AP | JOIN => "Connecting your phone",
                PAIR => "Pair your phone",
                USB | SDIO | DETECTED => "Checking Wi-Fi",
                ENDED => "Phone disconnected",
                _ => "Connect your phone",
            }
        };
        ConnectionView {
            title,
            wifi,
            signal,
            failed,
            advice: self.detail(mode),
        }
    }
    /// Short, source-specific readout for the Home tiles.
    pub fn for_mode(self, mode: Mode) -> &'static str {
        match self.state {
            USB_ONLY => "Connect by USB",
            ABSENT => "No Wi-Fi adapter",
            DRIVER | CALIBRATION => "Wi-Fi unavailable",
            SERVICE => "Wi-Fi service offline",
            INVALID_REPORT => "Wi-Fi status error",
            _ if self.unconfigured(mode) => "Use USB",
            PAIR if self.error == ERR_IDENTITY && self.other(mode) => "Pair via Bluetooth",
            _ if self.other(mode) && !self.session_in_progress() => "Wi-Fi idle",
            _ if self.other(mode) => "Wi-Fi in use",
            _ if self.error == ERR_ACCESSORY => "CarPlay auth failed",
            _ if self.error == ERR_IDENTITY => "Connect USB first",
            _ if matches!(self.error, ERR_ANDROID_IDENTITY | ERR_MFI_HELPER) => "Setup needed",
            _ if self.error != 0 => "Wireless failed",
            PAIR => "Pair via Bluetooth",
            AP => "5 GHz network ready",
            JOIN => "Wi-Fi connecting",
            LINK => "Wi-Fi connected",
            ACTIVE if self.platform == mode.mask() => "Wireless active",
            ENDED => "Wi-Fi disconnected",
            USB | SDIO | DETECTED => "Wi-Fi detected",
            _ => "Wi-Fi unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self.state {
            USB_ONLY => "USB projection only",
            SDIO => "SDIO Wi-Fi detected",
            USB => "USB Wi-Fi detected",
            AP => "5 GHz AP ready",
            LINK => "Wi-Fi connected",
            ABSENT => "No Wi-Fi adapter detected",
            DRIVER => "Wi-Fi driver unavailable",
            CALIBRATION => "Wi-Fi calibration required",
            PAIR if self.error == ERR_BT => "Bluetooth pairing failed",
            PAIR => "Waiting for Bluetooth",
            JOIN => "Wi-Fi connecting",
            ACTIVE => "Wireless projection active",
            ENDED if matches!(self.error, ERR_ANDROID_IDENTITY | ERR_MFI_HELPER) => {
                "Wi-Fi detected"
            }
            ENDED if self.error != 0 => "Wireless session failed",
            ENDED => "Wi-Fi disconnected",
            DETECTED => "Wi-Fi detected",
            SERVICE => "Wi-Fi service offline",
            INVALID_REPORT => "Wi-Fi status error",
            _ if self.error != 0 => "Wi-Fi check failed",
            _ => "Wi-Fi status unknown",
        }
    }

    pub fn detail(self, mode: Mode) -> &'static str {
        match self.state {
            USB_ONLY => return "This receiver software requires a USB cable.",
            ABSENT => return "Check the 5 GHz adapter or use a USB cable.",
            DRIVER => return "Check the adapter driver or use USB.",
            CALIBRATION => return "Check the adapter calibration or use USB.",
            SERVICE => return "Restart the wireless service or use USB.",
            INVALID_REPORT => return "Check the wireless service on the receiver.",
            _ if self.error == ERR_AP => {
                return "Check that the adapter can start a 5 GHz network."
            }
            _ if self.error == ERR_RADIO => return "Check the Wi-Fi adapter and driver.",
            _ if self.error == ERR_LINK => return "Check Wi-Fi on your phone and reconnect.",
            _ => {}
        }
        if self.unconfigured(mode) {
            return match mode {
                Mode::Apple => "Wireless CarPlay is not configured. Use a USB cable.",
                Mode::Android => "Wireless Android Auto is not configured. Use a USB cable.",
            };
        }
        if self.other(mode) {
            return if self.session_in_progress() {
                "Disconnect the other phone to switch."
            } else {
                "Pair over Bluetooth or use a USB cable."
            };
        }
        match self.error {
            ERR_BT => "Try pairing again in Bluetooth settings.",
            ERR_BRIDGE => "Check the Android Auto USB bridge and retry.",
            ERR_ACCESSORY => "Disconnect wired CarPlay and retry, or use USB.",
            ERR_IDENTITY => "Start CarPlay by USB, then unplug and try again.",
            ERR_ANDROID_IDENTITY => "Check the receiver certificate and phone trust store.",
            ERR_MFI_HELPER => "Check the CarPlay authorization service on this receiver.",
            ERR_PHONE if mode == Mode::Apple => {
                "Confirm CarPlay is enabled on your iPhone and retry."
            }
            ERR_PHONE => "Check Android Auto permissions on your phone and retry.",
            0 => match self.state {
                PAIR => "Use Bluetooth to start a wireless connection.",
                AP | JOIN => "Leave Wi-Fi on and follow the steps on your phone.",
                LINK => "Check your phone for a prompt to continue.",
                ACTIVE if self.platform == mode.mask() => "Your phone is connected over Wi-Fi.",
                ACTIVE => "The receiver has not identified the active phone profile.",
                ENDED => "Reconnect your phone to start a new session.",
                SDIO | USB | DETECTED => "Checking the adapter driver and network support.",
                _ => "The receiver hasn’t reported Wi-Fi status. Use a USB cable.",
            },
            _ => "Check the wireless receiver log.",
        }
    }
}

#[cfg(not(target_os = "none"))]
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub enum WirelessState {
    HardwareUnknown,
    NoWifiDetected,
    RadioDetected,
    DriverUnavailable,
    CalibrationRequired,
    ApReady,
    BtAuthRequired,
    Connecting,
    TransportConnected,
    ProjectionActive,
    Disconnected,
    ServiceUnavailable,
}

#[cfg(not(target_os = "none"))]
impl Report {
    /// Consume the receiver's atomic snapshot. Ignore arbitrary raw messages
    /// and the SSID, MAC and interface fields in that private file.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        use WirelessState::*;
        #[derive(serde::Deserialize)]
        struct Snapshot<'a> {
            state: WirelessState,
            #[serde(default)]
            bus: &'a str,
            #[serde(default)]
            configured: u8,
            #[serde(default)]
            platform: u8,
            #[serde(default)]
            error: u8,
            owner_pid: Option<i32>,
        }
        let s: Snapshot<'_> = serde_json::from_slice(bytes).ok()?;
        if let Some(pid) = s.owner_pid {
            // Signal zero checks liveness without sending a signal. Never
            // keep reporting a live network after the owning service died.
            if pid < 1
                || (unsafe { libc::kill(pid, 0) } != 0
                    && std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM))
            {
                return Some(Self {
                    state: SERVICE,
                    ..Self::default()
                });
            }
        }
        let state = match s.state {
            HardwareUnknown => UNKNOWN,
            NoWifiDetected => ABSENT,
            RadioDetected if s.bus == "sdio" => SDIO,
            RadioDetected if s.bus == "usb" => USB,
            RadioDetected => DETECTED,
            DriverUnavailable => DRIVER,
            CalibrationRequired => CALIBRATION,
            ApReady => AP,
            BtAuthRequired => PAIR,
            Connecting => JOIN,
            TransportConnected => LINK,
            ProjectionActive => ACTIVE,
            Disconnected => ENDED,
            ServiceUnavailable => SERVICE,
        };
        Self {
            state,
            configured: s.configured,
            platform: s.platform,
            error: s.error,
        }
        .validated()
    }

    pub fn read() -> Self {
        use std::path::PathBuf;
        let path = std::env::var_os("AVH_WIRELESS_STATUS")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/run/avh-wireless.status"));
        Self::read_path(&path)
    }

    fn read_path(path: &std::path::Path) -> Self {
        use std::{
            fs::OpenOptions,
            io::{ErrorKind, Read},
            os::unix::fs::OpenOptionsExt,
        };
        let invalid = Self {
            state: INVALID_REPORT,
            ..Self::default()
        };
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Self::default(),
            Err(_) => return invalid,
        };
        let mut bytes = Vec::new();
        if !file.metadata().is_ok_and(|m| m.is_file())
            || file.take(4097).read_to_end(&mut bytes).is_err()
            || bytes.len() > 4096
        {
            return invalid;
        }
        Self::decode(&bytes).unwrap_or(invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessory_error_is_specific_to_a_failed_apple_link() {
        let mut r = Report {
            state: ENDED,
            platform: Mode::Apple.mask(),
            configured: 3,
            error: ERR_ACCESSORY,
        };
        assert_eq!(r.validated(), Some(r));
        assert_eq!(r.view(Mode::Apple).title, "CarPlay authentication failed");
        assert!(!r.view(Mode::Android).failed);
        r.state = PAIR;
        r.error = ERR_IDENTITY;
        assert_eq!(r.validated(), Some(r));
        assert_eq!(r.view(Mode::Apple).title, "CarPlay setup needed");
        assert!(!r.view(Mode::Apple).failed);
        assert_eq!(r.for_mode(Mode::Android), "Pair via Bluetooth");
        assert_eq!(r.view(Mode::Android).title, "Pair your phone");
        r.platform = Mode::Android.mask();
        assert!(r.validated().is_none());
    }

    #[test]
    fn local_receiver_setup_failures_stay_with_their_platform() {
        for (mode, other, error, title) in [
            (
                Mode::Android,
                Mode::Apple,
                ERR_ANDROID_IDENTITY,
                "Android Auto setup needed",
            ),
            (
                Mode::Apple,
                Mode::Android,
                ERR_MFI_HELPER,
                "CarPlay setup needed",
            ),
        ] {
            let mut report = Report {
                configured: 3,
                platform: mode.mask(),
                state: ENDED,
                error,
            };
            assert_eq!(report.validated(), Some(report));
            assert!(report.view(mode).failed);
            assert_eq!(report.view(mode).title, title);
            assert_eq!(report.view(mode).wifi, "Adapter detected");
            assert_eq!(report.for_mode(mode), "Setup needed");
            assert!(!report.view(other).failed);
            assert_eq!(report.for_mode(other), "Wi-Fi idle");
            assert_ne!(report.detail(mode), report.detail(other));
            report.state = ACTIVE;
            assert!(report.validated().is_none());
            report.state = ENDED;
            report.platform = other.mask();
            assert!(report.validated().is_none());
        }
    }

    #[test]
    fn availability_link_and_projection_are_independent() {
        for mode in [Mode::Android, Mode::Apple] {
            let mut r = Report {
                configured: 3,
                platform: mode.mask(),
                ..Report::default()
            };
            for (state, wifi, title) in [
                (UNKNOWN, "Status unknown", "Connect your phone"),
                (ABSENT, "No adapter detected", "Wi-Fi unavailable"),
                (USB, "Adapter detected", "Checking Wi-Fi"),
                (PAIR, "Waiting for Bluetooth", "Pair your phone"),
                (AP, "5 GHz network ready", "Connecting your phone"),
                (JOIN, "Connecting", "Connecting your phone"),
                (LINK, "Phone connected", "Waiting for projection"),
                (ACTIVE, "Phone connected", "Wireless projection active"),
                (ENDED, "Disconnected", "Phone disconnected"),
            ] {
                r.state = state;
                let v = r.view(mode);
                assert_eq!((v.wifi, v.title), (wifi, title));
                assert_eq!(v.failed, state == ABSENT);
            }
            r.error = ERR_PHONE;
            assert!(r.view(mode).failed);
            r.error = ERR_LINK;
            assert_eq!(r.view(mode).wifi, "Connection lost");
            r.state = PAIR;
            r.error = ERR_BT;
            assert_eq!(r.view(mode).wifi, "Waiting for Bluetooth");
            assert_eq!(r.view(mode).title, "Bluetooth pairing failed");
        }
    }

    #[test]
    fn stock_capability_and_other_profile_progress_are_distinct() {
        let mut report = Report {
            state: USB_ONLY,
            ..Default::default()
        };
        assert_eq!(report.validated(), Some(report));
        assert_eq!(report.view(Mode::Apple).title, "Connect by USB");
        report.configured = 3;
        assert!(report.validated().is_none());
        report.platform = Mode::Apple.mask();
        for state in [AP, JOIN, LINK] {
            report.state = state;
            assert_eq!(report.view(Mode::Android).title, "Wi-Fi in use");
        }
        report.state = ACTIVE;
        assert_eq!(report.view(Mode::Android).title, "CarPlay in use");
        report.error = ERR_LINK;
        assert!(report.validated().is_none());
    }

    #[test]
    fn unavailable_or_invalid_status_never_confirms_a_connection() {
        let path = std::env::temp_dir().join(format!("avh-radio-{}.test", std::process::id()));
        assert_eq!(Report::read_path(&path).state, UNKNOWN);
        let file = std::fs::File::create_new(&path).unwrap();
        file.set_len(4097).unwrap();
        assert_eq!(Report::read_path(&path).state, INVALID_REPORT);
        std::fs::write(&path, b"bad snapshot").unwrap();
        assert_eq!(Report::read_path(&path).state, INVALID_REPORT);
        std::fs::write(&path, br#"{"state":"TransportConnected","owner_pid":0}"#).unwrap();
        assert_eq!(Report::read_path(&path).state, SERVICE);
        std::fs::remove_file(path).unwrap();
        assert!(Report::decode(br#"{"state":"TransportConnected","error":5}"#).is_none());
    }

    #[test]
    fn wireless_state_is_mode_specific_and_transport_is_not_projection() {
        let a = Report::decode(
            br#"{"state":"TransportConnected","configured":2,"platform":2,"ssid":"Secret"}"#,
        )
        .unwrap();
        assert_eq!(a.label(), "Wi-Fi connected");
        assert_eq!(a.for_mode(Mode::Apple), "Use USB");
        assert!(a.detail(Mode::Apple).contains("CarPlay"));
        assert!(!a.detail(Mode::Android).contains("Secret"));
        assert!(Report::decode(br#"{"state":"ProjectionActive"}"#).is_none());
        assert!(
            Report::decode(br#"{"state":"ProjectionActive","configured":1,"platform":2}"#)
                .is_none()
        );
        assert!(Report::decode(b"{").is_none());
        assert_eq!(Report::default().label(), "Wi-Fi status unknown");
        assert_eq!(
            Report::decode(br#"{"state":"NoWifiDetected"}"#)
                .unwrap()
                .state,
            ABSENT
        );
        let e = Report::decode(br#"{"state":"Disconnected","configured":3,"platform":1,"error":5,"last_error":"Private"}"#).unwrap();
        assert!(e.detail(Mode::Apple).contains("CarPlay"));
        assert!(!e.detail(Mode::Android).contains("failed"));
        assert!(!e.for_mode(Mode::Android).contains("failed"));
    }
}
