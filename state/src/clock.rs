//! Local display time. No privilege to set the OS, MCU or phone clock is needed.
//! Store a difference in minutes so the clock keeps running after a restart.
use super::Settings;
use alloc::{format, string::String};
#[cfg(target_os = "none")]
static LOCAL: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[cfg(not(target_os = "none"))]
std::thread_local! {
    static RECEIVER: core::cell::Cell<Option<Date>> = const {core::cell::Cell::new(None)};
}
const IDS: [&str; 5] = [
    "time_year",
    "time_month",
    "time_day",
    "time_hour",
    "time_min",
];
pub fn is_field(id: &str) -> bool {
    IDS.contains(&id)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date(pub [i16; 5]);
fn days(y: i16, m: i16) -> i16 {
    match m {
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
impl Date {
    /// Minutes since 1970 in the receiver's local time zone.
    pub fn from_minutes(minute: u32) -> Option<Self> {
        if i64::from(minute) > Self([2099, 12, 31, 23, 59]).stamp() {
            return None;
        }
        Some(Self([1970, 1, 1, 0, 0]).advance(i64::from(minute)))
    }
    /// Scope the board RTC to a single UI transaction. The ARM app has one UI
    /// task. Desktop callers can run independently on different threads.
    pub fn on_receiver<T>(minute: u32, f: impl FnOnce() -> T) -> Option<T> {
        let date = Self::from_minutes(minute)?;
        #[cfg(target_os = "none")]
        {
            LOCAL.store(date.stamp() as u32, core::sync::atomic::Ordering::Relaxed);
            Some(f())
        }
        #[cfg(not(target_os = "none"))]
        {
            struct Restore(Option<Date>);
            impl Drop for Restore {
                fn drop(&mut self) {
                    RECEIVER.set(self.0);
                }
            }
            let _restore = Restore(RECEIVER.replace(Some(date)));
            Some(f())
        }
    }
    #[cfg(target_os = "none")]
    pub fn system() -> Self {
        Self::from_minutes(LOCAL.load(core::sync::atomic::Ordering::Relaxed)).unwrap()
    }
    #[cfg(not(target_os = "none"))]
    pub fn system() -> Self {
        if let Some(date) = RECEIVER.get() {
            return date;
        }
        // SAFETY: localtime_r uses this private, writable tm. The 32-bit
        // system clock is never asked to convert a user-selected future date.
        let mut t: libc::tm = unsafe { std::mem::zeroed() };
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        if unsafe { libc::localtime_r(&now, &mut t) }.is_null() || !(70..=199).contains(&t.tm_year)
        {
            return Self([1970, 1, 1, 0, 0]);
        }
        Self([
            (t.tm_year + 1900) as i16,
            (t.tm_mon + 1) as i16,
            t.tm_mday as i16,
            t.tm_hour as i16,
            t.tm_min as i16,
        ])
    }
    fn stamp(self) -> i64 {
        let [y, m, d, h, min] = self.0;
        let years: i64 = (1970..y).map(|year| 337 + i64::from(days(year, 2))).sum();
        let months: i64 = (1..m).map(|month| i64::from(days(y, month))).sum();
        (years + months + i64::from(d - 1)) * 1440 + i64::from(h) * 60 + i64::from(min)
    }
    fn advance(self, offset: i64) -> Self {
        if offset == 0 {
            return self;
        }
        let minute = (self.stamp() + offset).clamp(0, Self([2099, 12, 31, 23, 59]).stamp());
        let mut day = minute / 1440;
        let mut y = 1970;
        while day >= 337 + i64::from(days(y, 2)) {
            day -= 337 + i64::from(days(y, 2));
            y += 1;
        }
        let mut m = 1;
        while day >= i64::from(days(y, m)) {
            day -= i64::from(days(y, m));
            m += 1;
        }
        Self([
            y,
            m,
            (day + 1) as i16,
            ((minute / 60) % 24) as i16,
            (minute % 60) as i16,
        ])
    }
    pub fn time(self, style: i16) -> String {
        let [_, _, _, h, m] = self.0;
        match style {
            1 => format!(
                "{}:{m:02} {}",
                (h + 11) % 12 + 1,
                if h < 12 { "AM" } else { "PM" }
            ),
            2 => format!("{h:02}:{m:02}"),
            _ => String::new(),
        }
    }
    pub fn date(self, order: i16) -> String {
        let [y, m, d, ..] = self.0;
        match order {
            1 => format!("{d:02}/{m:02}/{y}"),
            2 => format!("{m:02}/{d:02}/{y}"),
            _ => String::new(),
        }
    }
}
impl Settings {
    pub fn clock(&self) -> Date {
        Date::system().advance(self.clock_offset)
    }
    /// Minutes to review for the receiver's 2000–2099 date editor.
    /// A local-only date outside that range cannot be sent to the RTC.
    pub fn receiver_clock_edit(&self) -> Option<(u32, u32)> {
        let live = Date::system();
        let edit = live.advance(self.clock_offset);
        (live != edit && edit.0[0] >= 2000).then(|| (live.stamp() as u32, edit.stamp() as u32))
    }
    pub fn sync_clock(&mut self) {
        self.clock_offset = 0;
    }
    pub(super) fn time_value(&self, id: &str) -> Option<i16> {
        IDS.iter().position(|&k| k == id).map(|i| self.clock().0[i])
    }
    pub(super) fn adjust_clock(&mut self, id: &str, value: i16) -> bool {
        self.edit_time(Date::system(), id, value)
    }
    fn edit_time(&mut self, system: Date, id: &str, value: i16) -> bool {
        let Some(index) = IDS.iter().position(|&k| k == id) else {
            return false;
        };
        let mut picked = system.advance(self.clock_offset);
        picked.0[index] = value;
        let limit = days(picked.0[0], picked.0[1]);
        picked.0[2] = picked.0[2].min(limit);
        self.clock_offset = picked.stamp() - system.stamp();
        true
    }
    pub fn time_limit(&self, id: &str, max: i16) -> i16 {
        if id != "time_day" {
            return max;
        }
        let [year, month, ..] = self.clock().0;
        days(year, month)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leap_days_rollovers_and_local_dimmer() {
        let mut s = Settings::default();
        let sys = Date([2024, 1, 31, 23, 59]);
        s.edit_time(sys, "time_month", 2);
        assert_eq!(sys.advance(s.clock_offset), Date([2024, 2, 29, 23, 59]));
        assert_eq!(sys.advance(s.clock_offset + 1), Date([2024, 3, 1, 0, 0]));
        s.edit_time(sys, "time_year", 2099);
        assert_eq!(sys.advance(s.clock_offset), Date([2099, 2, 28, 23, 59]));
        s.edit_time(sys, "time_hour", 18);
        assert_eq!(sys.advance(s.clock_offset).time(1), "6:59 PM");
        s.set("trigger", 1);
        assert!(s.schedule(23 * 60 + 59));
        assert!(s.mixer.night());
        s.sync_clock();
        assert_eq!(s.clock_offset, 0);
        let min = Date([1970, 1, 1, 0, 0]);
        for y in 1970..=2099 {
            for m in 1..=12 {
                let v = Date([y, m, days(y, m), 13, 2]);
                assert_eq!(min.advance(v.stamp()), v);
            }
        }
    }
}
