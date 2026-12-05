//! Calendar dates and times of day as the date controls use them, with the
//! string forms the host ABI carries (`yyyy-MM-dd`, ISO 8601 round-trip and
//! `hh:mm:ss`) and .NET tick counts.

use crate::value::Value;
use std::cmp::Ordering;

/// Ticks (100 ns) per day.
pub const TICKS_PER_DAY: i64 = 864_000_000_000;
/// Ticks (100 ns) per second.
pub const TICKS_PER_SECOND: i64 = 10_000_000;

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A proleptic Gregorian calendar date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl PartialOrd for Date {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Date {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.year, self.month, self.day).cmp(&(other.year, other.month, other.day))
    }
}

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        _ => 28,
    }
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        if !(1..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || day == 0
            || day > days_in_month(year, month)
        {
            return None;
        }
        Some(Date { year, month, day })
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    pub fn days_from_epoch(self) -> i64 {
        let y = self.year as i64 - (self.month <= 2) as i64;
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = self.month as i64;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    pub fn from_days(z: i64) -> Date {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        Date {
            year: (y + (m <= 2) as i64) as i32,
            month: m,
            day: d,
        }
    }

    pub fn add_days(self, n: i64) -> Date {
        let d = Date::from_days(self.days_from_epoch() + n);
        d.clamp_range()
    }

    fn clamp_range(self) -> Date {
        if self.year < 1 {
            Date::new(1, 1, 1).unwrap()
        } else if self.year > 9999 {
            Date::new(9999, 12, 31).unwrap()
        } else {
            self
        }
    }

    /// Adds months, clamping the day to the target month's length.
    pub fn add_months(self, n: i32) -> Date {
        let total = self.year * 12 + self.month as i32 - 1 + n;
        let year = total.div_euclid(12);
        let month = total.rem_euclid(12) as u32 + 1;
        if year < 1 {
            return Date::new(1, 1, 1).unwrap();
        }
        if year > 9999 {
            return Date::new(9999, 12, 31).unwrap();
        }
        let day = self.day.min(days_in_month(year, month));
        Date { year, month, day }
    }

    pub fn first_of_month(self) -> Date {
        Date { day: 1, ..self }
    }

    /// 0 = Sunday … 6 = Saturday.
    /// Day of the year, from 1.
    pub fn day_of_year(self) -> u32 {
        let jan1 = Date {
            year: self.year,
            month: 1,
            day: 1,
        };
        (self.days_from_epoch() - jan1.days_from_epoch()) as u32 + 1
    }

    /// .NET `Calendar.GetWeekOfYear`: `rule` is FirstDay (0), FirstFullWeek
    /// (1) or FirstFourDayWeek (2); `first_day` the first day of the week
    /// (0 is Sunday).
    pub fn week_of_year(self, rule: i64, first_day: u32) -> u32 {
        let day_of_year = self.day_of_year() as i64 - 1;
        let day_for_jan1 = self.weekday() as i64 - day_of_year % 7;
        let first_day = first_day as i64 % 7;
        if rule == 0 {
            let offset = (day_for_jan1 - first_day + 14).rem_euclid(7);
            return ((day_of_year + offset) / 7 + 1) as u32;
        }
        let full_days = if rule == 1 { 7 } else { 4 };
        let mut offset = (first_day - day_for_jan1 + 14).rem_euclid(7);
        if offset != 0 && offset >= full_days {
            offset -= 7;
        }
        let day = day_of_year - offset;
        if day >= 0 {
            return (day / 7 + 1) as u32;
        }
        // Part of the previous year's last week.
        self.add_days(-(day_of_year + 1))
            .week_of_year(rule, first_day as u32)
    }

    pub fn weekday(self) -> u32 {
        (self.days_from_epoch() + 4).rem_euclid(7) as u32
    }

    /// .NET `DateTime.Ticks` at midnight.
    pub fn ticks(self) -> i64 {
        (self.days_from_epoch() + 719_162) * TICKS_PER_DAY
    }

    pub fn from_ticks(ticks: i64) -> Date {
        Date::from_days(ticks.div_euclid(TICKS_PER_DAY) - 719_162)
    }

    pub fn today() -> Date {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Date::from_days((secs + local_offset_seconds()).div_euclid(86_400))
    }

    /// `yyyy-MM-dd`.
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// The short date form (`M/d/yyyy`).
    pub fn short(self) -> String {
        format!("{}/{}/{:04}", self.month, self.day, self.year)
    }

    /// The long date form (`dddd, MMMM d, yyyy`).
    pub fn long(self) -> String {
        format!(
            "{}, {} {}, {:04}",
            DAYS[self.weekday() as usize],
            MONTHS[self.month as usize - 1],
            self.day,
            self.year
        )
    }

    /// Formats with a .NET-style custom pattern (`d`, `dd`, `ddd`, `dddd`,
    /// `M`, `MM`, `MMM`, `MMMM`, `y`, `yy`, `yyyy`, quoted literals).
    pub fn format(self, pattern: &str) -> String {
        format_pattern(pattern, Some(self), None)
    }

    /// Parses `yyyy-MM-dd`, an ISO 8601 date-time (the date part is used),
    /// `M/d/yyyy` or a long form with an English month name.
    pub fn parse(s: &str) -> Option<Date> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let head = s.split(['T', ' ']).next().unwrap_or(s);
        let parts: Vec<&str> = head.split('-').collect();
        if parts.len() == 3 && parts[0].len() >= 4 {
            return Date::new(
                parts[0].parse().ok()?,
                parts[1].parse().ok()?,
                parts[2].parse().ok()?,
            );
        }
        let parts: Vec<&str> = s.split(['/', '.']).map(str::trim).collect();
        if parts.len() == 3 {
            let (a, b, c) = (
                parts[0].parse::<u32>().ok()?,
                parts[1].parse::<u32>().ok()?,
                parts[2].parse::<i32>().ok()?,
            );
            let year = if c < 100 { 2000 + c } else { c };
            return Date::new(year, a, b).or_else(|| Date::new(year, b, a));
        }
        // "Saturday, December 5, 2026" or "December 5, 2026" or "5 December 2026".
        let words: Vec<String> = s
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        let month = words.iter().find_map(|w| {
            MONTHS
                .iter()
                .position(|m| m.to_lowercase().starts_with(w.as_str()) && w.len() >= 3)
        })? as u32
            + 1;
        let numbers: Vec<i64> = words.iter().filter_map(|w| w.parse().ok()).collect();
        let (day, year) = match numbers.as_slice() {
            [a, b] if *a > 31 => (*b, *a),
            [a, b] => (*a, *b),
            _ => return None,
        };
        Date::new(year as i32, month, day as u32)
    }
}

/// A time of day (or a non-negative span under a day).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Time {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Time {
    pub fn new(hour: u32, minute: u32, second: u32) -> Option<Time> {
        (hour < 24 && minute < 60 && second < 60).then_some(Time {
            hour,
            minute,
            second,
        })
    }

    pub fn now() -> Time {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
            + local_offset_seconds();
        let s = secs.rem_euclid(86_400) as u32;
        Time {
            hour: s / 3600,
            minute: s / 60 % 60,
            second: s % 60,
        }
    }

    /// `hh:mm:ss`.
    pub fn iso(self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    pub fn ticks(self) -> i64 {
        (self.hour as i64 * 3600 + self.minute as i64 * 60 + self.second as i64) * TICKS_PER_SECOND
    }

    pub fn from_ticks(ticks: i64) -> Time {
        let s = ticks.div_euclid(TICKS_PER_SECOND).rem_euclid(86_400) as u32;
        Time {
            hour: s / 3600,
            minute: s / 60 % 60,
            second: s % 60,
        }
    }

    /// Parses `h:mm`, `hh:mm:ss`, `d.hh:mm:ss` (days ignored) and an
    /// optional `AM`/`PM` suffix.
    pub fn parse(s: &str) -> Option<Time> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let lower = s.to_ascii_lowercase();
        let (body, pm) = if let Some(b) = lower.strip_suffix("pm") {
            (b.trim().to_string(), Some(true))
        } else if let Some(b) = lower.strip_suffix("am") {
            (b.trim().to_string(), Some(false))
        } else {
            (lower, None)
        };
        let body = body.rsplit('.').next().unwrap_or(&body).to_string();
        let parts: Vec<&str> = body.split(':').collect();
        if parts.len() < 2 {
            return None;
        }
        let mut hour: u32 = parts[0].trim().parse().ok()?;
        let minute: u32 = parts[1].trim().parse().ok()?;
        let second: u32 = parts
            .get(2)
            .and_then(|s| s.split('.').next())
            .map_or(Some(0), |s| s.trim().parse().ok())?;
        match pm {
            Some(true) if hour < 12 => hour += 12,
            Some(false) if hour == 12 => hour = 0,
            _ => {}
        }
        Time::new(hour, minute, second)
    }

    /// `h:mm tt` (12-hour clock) or `HH:mm` (24-hour clock), with seconds
    /// when `seconds`.
    pub fn display(self, twelve_hour: bool, seconds: bool) -> String {
        let secs = if seconds {
            format!(":{:02}", self.second)
        } else {
            String::new()
        };
        if twelve_hour {
            let h = match self.hour % 12 {
                0 => 12,
                h => h,
            };
            let tt = if self.hour < 12 { "AM" } else { "PM" };
            format!("{h}:{:02}{secs} {tt}", self.minute)
        } else {
            format!("{:02}:{:02}{secs}", self.hour, self.minute)
        }
    }
}

/// The local UTC offset in seconds, from the `TZ`-independent platform
/// clock where available (0 otherwise).
pub fn local_offset_seconds() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            dow: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            ms: u16,
        }
        extern "system" {
            fn GetLocalTime(t: *mut SystemTime);
            fn GetSystemTime(t: *mut SystemTime);
        }
        let mut local = SystemTime {
            year: 0,
            month: 0,
            dow: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            ms: 0,
        };
        let mut utc = SystemTime { ..local };
        // SAFETY: both calls only write the out structure.
        unsafe {
            GetLocalTime(&mut local);
            GetSystemTime(&mut utc);
        }
        let secs = |t: &SystemTime| {
            Date::new(t.year as i32, t.month as u32, t.day as u32)
                .map(|d| d.days_from_epoch())
                .unwrap_or(0)
                * 86_400
                + t.hour as i64 * 3600
                + t.minute as i64 * 60
                + t.second as i64
        };
        let diff = secs(&local) - secs(&utc);
        // Round to the minute: the two reads can straddle a second.
        (diff as f64 / 60.0).round() as i64 * 60
    }
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Tm {
            sec: i32,
            min: i32,
            hour: i32,
            mday: i32,
            mon: i32,
            year: i32,
            wday: i32,
            yday: i32,
            isdst: i32,
            gmtoff: std::ffi::c_long,
            zone: *const std::ffi::c_char,
        }
        extern "C" {
            fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // SAFETY: `localtime_r` writes only to `tm`.
        unsafe {
            let mut tm: Tm = std::mem::zeroed();
            if localtime_r(&now, &mut tm).is_null() {
                0
            } else {
                tm.gmtoff as i64
            }
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        0
    }
}

fn format_pattern(pattern: &str, date: Option<Date>, time: Option<Time>) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let handled = match (c, date, time) {
            ('d', Some(d), _) => {
                out.push_str(&match n {
                    1 => d.day.to_string(),
                    2 => format!("{:02}", d.day),
                    3 => DAYS[d.weekday() as usize][..3].to_string(),
                    _ => DAYS[d.weekday() as usize].to_string(),
                });
                true
            }
            ('M', Some(d), _) => {
                out.push_str(&match n {
                    1 => d.month.to_string(),
                    2 => format!("{:02}", d.month),
                    3 => MONTHS[d.month as usize - 1][..3].to_string(),
                    _ => MONTHS[d.month as usize - 1].to_string(),
                });
                true
            }
            ('y', Some(d), _) => {
                out.push_str(&match n {
                    1 => (d.year % 100).to_string(),
                    2 => format!("{:02}", d.year % 100),
                    _ => format!("{:0width$}", d.year, width = n.max(4)),
                });
                true
            }
            ('h', _, Some(t)) => {
                let h = match t.hour % 12 {
                    0 => 12,
                    h => h,
                };
                out.push_str(&if n >= 2 {
                    format!("{h:02}")
                } else {
                    h.to_string()
                });
                true
            }
            ('H', _, Some(t)) => {
                out.push_str(&if n >= 2 {
                    format!("{:02}", t.hour)
                } else {
                    t.hour.to_string()
                });
                true
            }
            ('m', _, Some(t)) => {
                out.push_str(&if n >= 2 {
                    format!("{:02}", t.minute)
                } else {
                    t.minute.to_string()
                });
                true
            }
            ('s', _, Some(t)) => {
                out.push_str(&if n >= 2 {
                    format!("{:02}", t.second)
                } else {
                    t.second.to_string()
                });
                true
            }
            ('t', _, Some(t)) => {
                let tt = if t.hour < 12 { "AM" } else { "PM" };
                out.push_str(if n >= 2 { tt } else { &tt[..1] });
                true
            }
            _ => false,
        };
        if !handled {
            for _ in 0..n {
                out.push(c);
            }
        }
        i += n;
    }
    out
}

/// A date from a property value: a date string, ticks or a date-time string.
pub fn date_of(v: &Value) -> Option<Date> {
    match v {
        Value::Str(s) => Date::parse(s),
        Value::Int(t) if *t > TICKS_PER_DAY => Some(Date::from_ticks(*t)),
        Value::Null => None,
        other => Date::parse(&other.display_string()),
    }
}

/// A time of day from a property value.
pub fn time_of(v: &Value) -> Option<Time> {
    match v {
        Value::Str(s) => Time::parse(s),
        Value::Int(t) => Some(Time::from_ticks(*t)),
        Value::Null => None,
        other => Time::parse(&other.display_string()),
    }
}

/// Formats `date` the way a .NET `DateTimeOffset` round-trips (`o`), at
/// local midnight.
pub fn date_time_offset_string(date: Date) -> String {
    let off = local_offset_seconds();
    let sign = if off < 0 { '-' } else { '+' };
    let off = off.abs();
    format!(
        "{}T00:00:00.0000000{sign}{:02}:{:02}",
        date.iso(),
        off / 3600,
        off / 60 % 60
    )
}

/// Formats a time with a .NET-style custom pattern.
pub fn format_time(time: Time, pattern: &str) -> String {
    format_pattern(pattern, None, Some(time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for days in [-719_162, -1, 0, 1, 10_957, 20_792, 2_932_896] {
            assert_eq!(Date::from_days(days).days_from_epoch(), days);
        }
        let d = Date::new(2026, 12, 5).unwrap();
        assert_eq!(d.weekday(), 6);
        assert_eq!(Date::from_ticks(d.ticks()), d);
        assert_eq!(d.add_months(-11).iso(), "2026-01-05");
        assert_eq!(
            Date::new(2024, 1, 31).unwrap().add_months(1).iso(),
            "2024-02-29"
        );
        // .NET: new DateTime(2026, 12, 5).Ticks
        assert_eq!(d.ticks(), 639_320_256_000_000_000);
    }

    #[test]
    fn parse_and_format() {
        let d = Date::new(2026, 12, 5).unwrap();
        assert_eq!(Date::parse("2026-12-05"), Some(d));
        assert_eq!(Date::parse("2026-12-05T00:00:00.0000000-05:00"), Some(d));
        assert_eq!(Date::parse("12/5/2026"), Some(d));
        assert_eq!(Date::parse("Saturday, December 5, 2026"), Some(d));
        assert_eq!(d.long(), "Saturday, December 5, 2026");
        assert_eq!(d.format("ddd dd MMM yyyy"), "Sat 05 Dec 2026");
        let t = Time::parse("1:05 PM").unwrap();
        assert_eq!(t.iso(), "13:05:00");
        assert_eq!(t.display(true, false), "1:05 PM");
        assert_eq!(Time::from_ticks(t.ticks()), t);
    }
}
