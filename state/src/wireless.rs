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

pub const ERR_RADIO: u8 = 1;
pub const ERR_BT: u8 = 2;
pub const ERR_AP: u8 = 3;
pub const ERR_BRIDGE: u8 = 4;
pub const ERR_PHONE: u8 = 5;
pub const ERR_LINK: u8 = 6;

impl Report {
    pub fn for_mode(self, mode: Mode) -> &'static str {
        if self.configured != 0 && self.configured & mode.mask() == 0 {
            return "Wireless profile unavailable";
        }
        if self.platform != 0 && self.platform != mode.mask() {
            return match self.state {
                ENDED => "Wi-Fi idle",
                _ => "Wireless receiver busy",
            };
        }
        self.label()
    }

    pub fn label(self) -> &'static str {
        match self.state {
            SDIO => "SDIO Wi-Fi detected",
            USB => "USB Wi-Fi detected",
            AP => "5 GHz AP ready",
            LINK => "Phone link open",
            ABSENT => "No Wi-Fi adapter detected",
            DRIVER => "Wi-Fi driver unavailable",
            CALIBRATION => "Wi-Fi calibration required",
            PAIR if self.error == ERR_BT => "Bluetooth authorization failed",
            PAIR => "Wi-Fi ready for pairing",
            JOIN => "Waiting for phone",
            ACTIVE => "Projection active",
            ENDED if self.error != 0 => "Wireless session failed",
            ENDED => "Wireless session ended",
            DETECTED => "Wi-Fi detected",
            SERVICE => "Receiver service unavailable",
            _ if self.error != 0 => "Wi-Fi check failed",
            _ => "No Wi-Fi report",
        }
    }

    pub fn detail(self, mode: Mode) -> &'static str {
        if self.configured != 0 && self.configured & mode.mask() == 0 {
            return match mode {
                Mode::Apple => "Wireless CarPlay needs a provisioned receiver profile.",
                Mode::Android => "Wireless Android Auto needs a configured USB bridge.",
            };
        }
        if self.platform != 0 && self.platform != mode.mask() {
            return match (self.platform, self.state) {
                (1, ENDED) => "Last session was CarPlay. Pair to use Android Auto.",
                (2, ENDED) => "Last session was Android Auto. Pair to use CarPlay.",
                (1, _) => "The receiver is handling CarPlay.",
                (2, _) => "The receiver is handling Android Auto.",
                _ => "Waiting for wireless status.",
            };
        }
        match self.state {
            ABSENT => "Connect the supported 5 GHz Wi-Fi adapter.",
            DRIVER => "Check the Wi-Fi module and adapter firmware.",
            CALIBRATION => "This radio needs board-specific calibration.",
            SERVICE => "Check the receiver configuration and startup log.",
            _ => match self.error {
                ERR_BT => "Bluetooth authorization failed. Pair again.",
                ERR_AP => "Network setup failed. Check 5 GHz access point support.",
                ERR_BRIDGE => "Android Auto USB bridge unavailable. Check VHCI.",
                ERR_PHONE if mode == Mode::Apple => {
                    "CarPlay negotiation failed. Check pairing and receiver setup."
                }
                ERR_PHONE => "Android Auto negotiation failed. Check the phone and retry.",
                ERR_LINK => "Phone link lost. Check Wi-Fi and reconnect.",
                ERR_RADIO => "Radio check failed. Check the adapter and driver.",
                0 => match self.state {
                    PAIR => "Pair your phone over Bluetooth to start wireless setup.",
                    AP | JOIN => "Keep Wi-Fi and Bluetooth on and approve the phone prompt.",
                    LINK => "Transport connected. Waiting for the projection engine.",
                    ACTIVE => "The receiver confirmed wireless projection.",
                    ENDED => "Reconnect your phone to start a new session.",
                    SDIO | USB | DETECTED => "Checking the radio and receiver service.",
                    _ => "Adapter status unknown. Check the receiver service.",
                },
                _ => "Check the wireless receiver log.",
            },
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
        if s.configured > 3
            || s.platform > 2
            || s.error > ERR_LINK
            || (s.platform != 0 && s.platform & s.configured == 0)
            || (s.state == ProjectionActive && (s.platform == 0 || s.error != 0))
        {
            return None;
        }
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
        Some(Self {
            state,
            configured: s.configured,
            platform: s.platform,
            error: s.error,
        })
    }

    pub fn read() -> Self {
        use std::{fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt, path::PathBuf};
        let path = std::env::var_os("AVH_WIRELESS_STATUS")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/run/avh-wireless.status"));
        let load = || {
            let mut file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(path)
                .ok()?;
            if !file.metadata().ok()?.is_file() {
                return None;
            }
            let mut bytes = Vec::new();
            file.by_ref().take(4097).read_to_end(&mut bytes).ok()?;
            if bytes.len() > 4096 {
                return None;
            }
            Self::decode(&bytes)
        };
        load().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireless_state_is_mode_specific_and_transport_is_not_projection() {
        let a = Report::decode(
            br#"{"state":"TransportConnected","configured":2,"platform":2,"ssid":"Secret"}"#,
        )
        .unwrap();
        assert_eq!(a.label(), "Phone link open");
        assert_eq!(a.for_mode(Mode::Apple), "Wireless profile unavailable");
        assert!(a.detail(Mode::Apple).contains("provisioned"));
        assert!(!a.detail(Mode::Android).contains("Secret"));
        assert!(Report::decode(br#"{"state":"ProjectionActive"}"#).is_none());
        assert!(
            Report::decode(br#"{"state":"ProjectionActive","configured":1,"platform":2}"#)
                .is_none()
        );
        assert!(Report::decode(b"{").is_none());
        assert_eq!(Report::default().label(), "No Wi-Fi report");
        assert_eq!(
            Report::decode(br#"{"state":"NoWifiDetected"}"#)
                .unwrap()
                .state,
            ABSENT
        );
        let e = Report::decode(br#"{"state":"Disconnected","configured":3,"platform":1,"error":5,"last_error":"Private"}"#).unwrap();
        assert!(e.detail(Mode::Apple).contains("CarPlay negotiation failed"));
        assert!(!e.detail(Mode::Android).contains("failed"));
        assert!(!e.for_mode(Mode::Android).contains("failed"));
    }
}
