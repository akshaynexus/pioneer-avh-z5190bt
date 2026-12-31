//! Receiver-provided playback metadata and capability-gated transport requests.
//! A selection asks the source owner for a new session. Only the owner can
//! say a track is playing or a station has changed. No media data is persisted.
use core::str;

pub const PLAYBACK: u32 = 1;
pub const SKIP: u32 = 2;
pub const SEEK: u32 = 4;
pub const SHUFFLE: u32 = 8;
pub const REPEAT: u32 = 16;
pub const STEP: u32 = 32;
pub const SCAN: u32 = 64;
pub const BAND: u32 = 128;
pub const PRESETS: u32 = 256;
pub const STORE_PRESET: u32 = 512;
pub const BEST_STATIONS: u32 = 1024;
pub const CANCEL_BEST_STATIONS: u32 = 2048;
pub const READY: u32 = 1;
pub const PLAYING: u32 = 2;
pub const PAUSED: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Play,
    Pause,
    Next,
    Seek,
    Shuffle,
    Repeat,
    Down,
    Up,
    ScanDown,
    ScanUp,
    Band,
    Recall(u8),
    Store(u8),
    BestStations,
    CancelBestStations,
}
/// A snapshot is valid for a single focus grant and source session. The
/// receiver changes item whenever a track, input or frequency changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Now {
    pub session: u32,
    pub source: u32,
    pub item: u32,
    pub state: u32,
    pub caps: u32,
    pub modes: u32,
    pub position_ms: u32,
    pub duration_ms: u32,
    pub band: u32,
    pub khz: u32,
    pub presets: [u32; 6],
    pub title: [u8; 96],
    pub artist: [u8; 96],
}
fn text(raw: &[u8]) -> Option<&str> {
    let end = raw.iter().position(|v| *v == 0).unwrap_or(raw.len());
    let s = str::from_utf8(&raw[..end]).ok()?;
    (!s.chars().any(char::is_control)).then_some(s.trim())
}
impl Now {
    pub fn title(&self) -> &str {
        text(&self.title).unwrap_or("")
    }
    pub fn artist(&self) -> &str {
        text(&self.artist).unwrap_or("")
    }
    pub fn valid(&self) -> bool {
        if self.session == 0
            || !(2..=5).contains(&self.source)
            || self.state > PAUSED
            || text(&self.title).is_none()
            || text(&self.artist).is_none()
        {
            return false;
        }
        let media = self.source == 2 || self.source == 4;
        let tuner = self.source == 3;
        let allowed = if self.state == 0 {
            0
        } else if media {
            PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT
        } else if tuner {
            STEP | SCAN | BAND | PRESETS | STORE_PRESET | BEST_STATIONS | CANCEL_BEST_STATIONS
        } else {
            0
        };
        if self.caps & !allowed != 0
            || self.modes & !(SHUFFLE | REPEAT) != 0
            || (self.state != 0 && self.item == 0)
        {
            return false;
        }
        if media && self.state != 0 {
            if self.duration_ms == 0 && self.caps & SEEK != 0
                || self.duration_ms != 0 && self.position_ms > self.duration_ms
            {
                return false;
            }
        } else if self.duration_ms | self.position_ms | self.modes != 0 {
            return false;
        }
        if tuner && self.state != 0 {
            // The receiver changes frequency and fills slots during BSM.
            // Only cancellation can target that scan while it is active.
            if self.caps & CANCEL_BEST_STATIONS != 0 {
                return self.caps == CANCEL_BEST_STATIONS
                    && self.state == READY
                    && self.band <= 3
                    && self.khz == 0
                    && self.presets == [0; 6];
            }
            if self.caps & BEST_STATIONS != 0 && self.caps & STORE_PRESET == 0 {
                return false;
            }
            if self.caps & STORE_PRESET != 0 && (self.state != PLAYING || self.caps & PRESETS == 0)
            {
                return false;
            }
            let valid = |n| {
                if self.band == 3 {
                    (100..=30000).contains(&n)
                } else {
                    (60000..=110000).contains(&n)
                }
            };
            self.band <= 3 && valid(self.khz) && self.presets.iter().all(|&k| k == 0 || valid(k))
        } else {
            self.band == 0 && self.khz == 0 && self.presets == [0; 6]
        }
    }
    pub fn position(&self, x: i32) -> u32 {
        (((x - 144).clamp(0, 640) as u64 * u64::from(self.duration_ms) + 320) / 640) as u32
    }
    /// A progress update can arrive in the middle of a drag. Changing the
    /// meaning of any target must instead cancel the pending gesture.
    pub fn same_controls(&self, new: &Self) -> bool {
        Self {
            position_ms: new.position_ms,
            title: new.title,
            artist: new.artist,
            ..*self
        } == *new
    }
    pub fn command(&self, action: Transport, x: i32) -> Option<(u32, u32)> {
        use Transport::*;
        let (cap, kind, arg) = match action {
            Previous => (SKIP, 1, 0),
            Play if self.state != PLAYING => (PLAYBACK, 2, 0),
            Pause if self.state == PLAYING => (PLAYBACK, 3, 0),
            Next => (SKIP, 4, 0),
            Seek if self.duration_ms != 0 => (SEEK, 5, self.position(x)),
            Shuffle => (SHUFFLE, 6, u32::from(self.modes & SHUFFLE == 0)),
            Repeat => (REPEAT, 7, u32::from(self.modes & REPEAT == 0)),
            Down => (STEP, 8, 0),
            Up => (STEP, 9, 0),
            ScanDown => (SCAN, 10, 0),
            ScanUp => (SCAN, 11, 0),
            Band => (BAND, 12, (self.band + 1) % 4),
            Recall(slot) if self.presets.get(slot as usize).copied().unwrap_or(0) != 0 => {
                (PRESETS, 13, u32::from(slot))
            }
            Store(slot)
                if self.source == 3
                    && self.state == PLAYING
                    && self.caps & PRESETS != 0
                    && usize::from(slot) < self.presets.len() =>
            {
                (STORE_PRESET, 14, u32::from(slot))
            }
            BestStations if self.source == 3 && self.valid() => (BEST_STATIONS, 15, 0),
            CancelBestStations if self.source == 3 && self.valid() => (CANCEL_BEST_STATIONS, 16, 0),
            _ => return None,
        };
        (self.state != 0 && self.caps & cap != 0).then_some((kind, arg))
    }
}
