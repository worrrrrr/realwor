//! Civil time, UTC offsets and Julian Day conversions.

use crate::{AstroError, Result};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// A local or UTC calendar date-time with fractional seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CivilDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: f64,
}

impl CivilDateTime {
    /// Create and validate a civil date-time.
    pub fn new(
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: f64,
    ) -> Result<Self> {
        if !(1..=12).contains(&month) {
            return Err(AstroError::InvalidDateTime(format!("month {month}")));
        }
        let max_day = days_in_month(year, month);
        if day == 0 || day > max_day {
            return Err(AstroError::InvalidDateTime(format!(
                "day {day} for {year}-{month:02}"
            )));
        }
        if hour > 23 || minute > 59 || !(0.0..60.0).contains(&second) || second.is_nan() {
            return Err(AstroError::InvalidDateTime(format!(
                "time {hour:02}:{minute:02}:{second}"
            )));
        }
        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }

    /// Julian Day at this civil time interpreted as UTC.
    pub fn jd(&self) -> f64 {
        let days = days_from_civil(self.year, self.month, self.day) as f64;
        let frac = (self.hour as f64 + self.minute as f64 / 60.0 + self.second / 3600.0) / 24.0;
        days + 2_440_587.5 + frac
    }

    /// Convert a Julian Day into UTC civil components (rounded to milliseconds).
    pub fn from_jd(jd: f64) -> Self {
        let z = jd + 0.5;
        let mut day_number = z.floor() as i64;
        let frac = z - z.floor();
        let mut millis = (frac * 86_400_000.0).round() as i64;
        if millis >= 86_400_000 {
            day_number += 1;
            millis -= 86_400_000;
        } else if millis < 0 {
            day_number -= 1;
            millis += 86_400_000;
        }
        let (year, month, day) = civil_from_days(day_number - 2_440_588);
        let hour = (millis / 3_600_000) as u32;
        let minute = ((millis % 3_600_000) / 60_000) as u32;
        let second = (millis % 60_000) as f64 / 1000.0;
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    /// Day of week, Sunday = 0 … Saturday = 6.
    pub fn weekday(&self) -> u32 {
        weekday_from_jdn(jdn_from_ymd(self.year, self.month, self.day))
    }

    /// Format as `YYYY-MM-DD HH:MM:SS` (fractional seconds only when present).
    pub fn format_datetime(&self) -> String {
        if self.second.fract().abs() > 1e-9 {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:06.3}",
                self.year, self.month, self.day, self.hour, self.minute, self.second
            )
        } else {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                self.year,
                self.month,
                self.day,
                self.hour,
                self.minute,
                self.second.round() as i64
            )
        }
    }
}

/// An absolute instant (stored as JD in UTC) plus the local fixed UTC offset
/// that should be used when presenting local time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    jd_ut: f64,
    offset_minutes: i32,
}

impl Moment {
    pub fn from_jd(jd_ut: f64, offset_minutes: i32) -> Self {
        Self {
            jd_ut,
            offset_minutes,
        }
    }

    /// Current instant from the system clock, expressed as a UTC moment.
    pub fn now_utc() -> Self {
        let unix_seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs_f64())
            .unwrap_or(0.0);
        Self {
            jd_ut: unix_seconds / 86_400.0 + 2_440_587.5,
            offset_minutes: 0,
        }
    }

    /// Build a moment from local civil time and a fixed UTC offset.
    pub fn from_local(local: CivilDateTime, offset_minutes: i32) -> Self {
        Self {
            jd_ut: local.jd() - offset_minutes as f64 / 1440.0,
            offset_minutes,
        }
    }

    /// Parse an ISO-8601-like date-time. An explicit `Z` or `±HH:MM` suffix
    /// overrides `default_offset_minutes`. A missing time means 00:00.
    pub fn parse(input: &str, default_offset_minutes: i32) -> Result<Self> {
        let s = input.trim();
        if s.is_empty() {
            return Err(AstroError::InvalidDateTime("empty string".into()));
        }
        let (core, explicit_offset) = split_offset(s)?;
        let core = core.trim();
        let mut parts = core.splitn(2, |c: char| c == 'T' || c == 't' || c.is_whitespace());
        let date_part = parts.next().unwrap_or("").trim();
        let time_part = parts.next().map(|t| t.trim()).filter(|t| !t.is_empty());

        let mut d = date_part.split('-');
        let year: i32 = d
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| AstroError::InvalidDateTime(input.to_string()))?;
        let month: u32 = d
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| AstroError::InvalidDateTime(input.to_string()))?;
        let day: u32 = d
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| AstroError::InvalidDateTime(input.to_string()))?;
        if d.next().is_some() {
            return Err(AstroError::InvalidDateTime(input.to_string()));
        }

        let (hour, minute, second) = if let Some(t) = time_part {
            let t = t.trim_end_matches('Z').trim_end_matches('z');
            let mut tp = t.split(':');
            let hour: u32 = tp
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| AstroError::InvalidDateTime(input.to_string()))?;
            let minute: u32 = tp.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let second: f64 = tp.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            if tp.next().is_some() {
                return Err(AstroError::InvalidDateTime(input.to_string()));
            }
            (hour, minute, second)
        } else {
            (0, 0, 0.0)
        };
        let local = CivilDateTime::new(year, month, day, hour, minute, second)?;
        // A trailing Z inside the time component only occurs when no offset was
        // split off (for example "2024-01-01 12:00Z").
        let offset = explicit_offset.unwrap_or(default_offset_minutes);
        Ok(Self::from_local(local, offset))
    }

    pub fn jd_ut(&self) -> f64 {
        self.jd_ut
    }

    pub fn offset_minutes(&self) -> i32 {
        self.offset_minutes
    }

    /// Set the presentation offset without changing the instant.
    pub fn with_offset_minutes(mut self, offset_minutes: i32) -> Self {
        self.offset_minutes = offset_minutes;
        self
    }

    /// Set the instant, keeping the offset.
    pub fn with_jd(mut self, jd_ut: f64) -> Self {
        self.jd_ut = jd_ut;
        self
    }

    pub fn utc(&self) -> CivilDateTime {
        CivilDateTime::from_jd(self.jd_ut)
    }

    pub fn local(&self) -> CivilDateTime {
        CivilDateTime::from_jd(self.jd_ut + self.offset_minutes as f64 / 1440.0)
    }

    /// Julian Day Number of the local calendar date (integer, noon-based).
    pub fn local_jdn(&self) -> i64 {
        let l = self.local();
        jdn_from_ymd(l.year, l.month, l.day)
    }

    /// ISO-like rendering with numeric offset, e.g. `1990-05-15 14:30:00 +07:00`.
    pub fn format_with_offset(&self) -> String {
        format!(
            "{} {}",
            self.local().format_datetime(),
            format_offset_minutes(self.offset_minutes)
        )
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format_with_offset())
    }
}

/// Parse a UTC offset such as `+07:00`, `-0530`, `Z`, `UTC+7` or `+7`.
pub fn parse_offset(input: &str) -> Result<i32> {
    let s = input.trim();
    if s.is_empty() {
        return Err(AstroError::InvalidOffset(input.to_string()));
    }
    if s.eq_ignore_ascii_case("z") || s.eq_ignore_ascii_case("utc") || s.eq_ignore_ascii_case("gmt")
    {
        return Ok(0);
    }
    let upper = s.to_ascii_uppercase();
    let s = upper
        .strip_prefix("UTC")
        .or_else(|| upper.strip_prefix("GMT"))
        .unwrap_or(s);
    let s = s.trim();
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'+') => (1, &s[1..]),
        Some(b'-') => (-1, &s[1..]),
        Some(c) if c.is_ascii_digit() => (1, s),
        _ => return Err(AstroError::InvalidOffset(input.to_string())),
    };
    let (h, m) = if let Some((a, b)) = rest.split_once(':') {
        let h: i32 = a
            .parse()
            .map_err(|_| AstroError::InvalidOffset(input.to_string()))?;
        let m: i32 = b
            .parse()
            .map_err(|_| AstroError::InvalidOffset(input.to_string()))?;
        (h, m)
    } else if rest.len() == 4 && rest.chars().all(|c| c.is_ascii_digit()) {
        (
            rest[..2]
                .parse()
                .map_err(|_| AstroError::InvalidOffset(input.to_string()))?,
            rest[2..]
                .parse()
                .map_err(|_| AstroError::InvalidOffset(input.to_string()))?,
        )
    } else {
        let h: i32 = rest
            .parse()
            .map_err(|_| AstroError::InvalidOffset(input.to_string()))?;
        (h, 0)
    };
    if h > 14 || m > 59 || (h == 14 && m > 0) || h < 0 || m < 0 {
        return Err(AstroError::InvalidOffset(input.to_string()));
    }
    Ok(sign * (h * 60 + m))
}

pub fn format_offset_minutes(offset_minutes: i32) -> String {
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let a = offset_minutes.abs();
    format!("{sign}{:02}:{:02}", a / 60, a % 60)
}

/// Split a trailing UTC offset from an ISO-like timestamp.
fn split_offset(s: &str) -> Result<(&str, Option<i32>)> {
    let trimmed = s.trim();
    if let Some(stripped) = trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix('z'))
    {
        return Ok((stripped.trim_end(), Some(0)));
    }
    // Look for the last '+'/'-' that is not part of the date. Date hyphens are
    // at byte positions 4 and 7 for four-digit years.
    let bytes = trimmed.as_bytes();
    let mut split_at = None;
    for i in (10..bytes.len()).rev() {
        if bytes[i] == b'+' || bytes[i] == b'-' {
            let tail = &trimmed[i..];
            if parse_offset(tail).is_ok() {
                split_at = Some(i);
                break;
            }
            return Err(AstroError::InvalidOffset(tail.to_string()));
        }
    }
    if let Some(i) = split_at {
        Ok((trimmed[..i].trim_end(), Some(parse_offset(&trimmed[i..])?)))
    } else {
        Ok((trimmed, None))
    }
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`].
pub fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m as u32, d as u32)
}

/// Julian Day Number (the integer JD at noon UT) for a calendar date.
pub fn jdn_from_ymd(year: i32, month: u32, day: u32) -> i64 {
    days_from_civil(year, month, day) + 2_440_588
}

/// Calendar date from a Julian Day Number.
pub fn ymd_from_jdn(jdn: i64) -> (i32, u32, u32) {
    civil_from_days(jdn - 2_440_588)
}

/// Weekday (Sunday = 0) for a Julian Day Number.
pub fn weekday_from_jdn(jdn: i64) -> u32 {
    (jdn + 1).rem_euclid(7) as u32
}

pub const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jd_j2000() {
        let c = CivilDateTime::new(2000, 1, 1, 12, 0, 0.0).unwrap();
        assert!((c.jd() - 2_451_545.0).abs() < 1e-9);
        assert_eq!(c.weekday(), 6); // Saturday
        let back = CivilDateTime::from_jd(2_451_545.0);
        assert_eq!(back, c);
    }

    #[test]
    fn unix_epoch() {
        let c = CivilDateTime::new(1970, 1, 1, 0, 0, 0.0).unwrap();
        assert!((c.jd() - 2_440_587.5).abs() < 1e-9);
        assert_eq!(c.weekday(), 4); // Thursday
    }

    #[test]
    fn parses_offsets() {
        assert_eq!(parse_offset("+07:00").unwrap(), 420);
        assert_eq!(parse_offset("-0530").unwrap(), -330);
        assert_eq!(parse_offset("z").unwrap(), 0);
        assert_eq!(parse_offset("UTC+7").unwrap(), 420);
        assert!(parse_offset("+15:00").is_err());
    }

    #[test]
    fn moment_roundtrip() {
        let m = Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap();
        assert_eq!(m.offset_minutes(), 420);
        let l = m.local();
        assert_eq!(
            (l.year, l.month, l.day, l.hour, l.minute),
            (1990, 5, 15, 14, 30)
        );
        let u = m.utc();
        assert_eq!((u.hour, u.minute), (7, 30));
        let m2 = Moment::parse("1990-05-15T14:30:00+07:00", 0).unwrap();
        assert!((m.jd_ut() - m2.jd_ut()).abs() < 1e-9);
    }

    #[test]
    fn leap_day_validation() {
        assert!(CivilDateTime::new(2023, 2, 29, 0, 0, 0.0).is_err());
        assert!(CivilDateTime::new(2024, 2, 29, 0, 0, 0.0).is_ok());
    }
}
