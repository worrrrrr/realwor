//! Small, dependency-free UTC date/time helpers used by the audit log and
//! staleness checks.

use std::time::{SystemTime, UNIX_EPOCH};

/// Current UTC time in ISO8601 with millisecond precision, e.g.
/// `2026-12-16T10:00:00.123Z`.
pub(crate) fn now_iso8601_ms() -> String {
    format_iso8601_ms(now_millis())
}

/// Generate a monotonically increasing UTC timestamp (millisecond precision).
pub(crate) fn next_timestamp(last_ms: &mut u64) -> String {
    let now = now_millis();
    let ms = if now > *last_ms { now } else { *last_ms + 1 };
    *last_ms = ms;
    format_iso8601_ms(ms)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn format_iso8601_ms(ms: u64) -> String {
    let total_seconds = ms / 1000;
    let millis = ms % 1000;
    let days = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Today's UTC date as `YYYY-MM-DD`.
pub(crate) fn today_utc_date() -> String {
    now_iso8601_ms()[..10].to_string()
}

/// Parse a canonical ISO8601 UTC timestamp into epoch milliseconds. Returns
/// `None` when the format is not one produced by this crate.
pub(crate) fn parse_timestamp_ms(ts: &str) -> Option<u64> {
    if ts.len() < 20 || !ts.ends_with('Z') {
        return None;
    }
    let bytes = ts.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year: i64 = ts[0..4].parse().ok()?;
    let month: u32 = ts[5..7].parse().ok()?;
    let day: u32 = ts[8..10].parse().ok()?;
    let hour: u64 = ts[11..13].parse().ok()?;
    let minute: u64 = ts[14..16].parse().ok()?;
    let second: u64 = ts[17..19].parse().ok()?;
    if !date_is_valid(year, month, day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let millis: u64 = if ts.len() > 20 {
        let fraction = ts[19..ts.len() - 1].strip_prefix('.')?;
        let digits: String = fraction.chars().take(3).collect();
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let padded = format!("{digits:0<3}");
        padded.parse().ok()?
    } else {
        0
    };
    let days = days_from_civil(year, month, day);
    if days < 0 {
        return None;
    }
    let seconds = days as u64 * 86_400 + hour * 3600 + minute * 60 + second;
    Some(seconds * 1000 + millis)
}

/// Validate an ISO date (`YYYY-MM-DD`) including calendar day bounds.
pub(crate) fn validate_iso_date(value: &str) -> bool {
    parse_iso_date(value).is_some()
}

/// Parse an ISO date (`YYYY-MM-DD`) into days since 1970-01-01.
pub(crate) fn parse_iso_date(value: &str) -> Option<i64> {
    if value.len() != 10 {
        return None;
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = value[0..4].parse().ok()?;
    let month: u32 = value[5..7].parse().ok()?;
    let day: u32 = value[8..10].parse().ok()?;
    if !date_is_valid(year, month, day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

/// Number of whole days between an ISO date and today's UTC date (positive when
/// the date is in the past).
pub(crate) fn age_in_days(iso_date: &str) -> Option<i64> {
    let reviewed = parse_iso_date(iso_date)?;
    let today = parse_iso_date(&today_utc_date())?;
    Some(today - reviewed)
}

fn date_is_valid(year: i64, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    day <= days_in_month(year, month)
}

fn days_in_month(year: i64, month: u32) -> u32 {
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

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_roundtrip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(
            civil_from_days(days_from_civil(2026, 12, 16)),
            (2026, 12, 16)
        );
    }

    #[test]
    fn dates_validate_calendar_bounds() {
        assert!(validate_iso_date("2026-12-16"));
        assert!(validate_iso_date("2024-02-29"));
        assert!(!validate_iso_date("2025-02-29"));
        assert!(!validate_iso_date("2026-13-01"));
        assert!(!validate_iso_date("2026-04-31"));
        assert!(!validate_iso_date("2026-1-1"));
        assert!(!validate_iso_date("not-a-date"));
    }

    #[test]
    fn timestamps_are_monotonic() {
        let mut last = 0;
        let first = next_timestamp(&mut last);
        let second = next_timestamp(&mut last);
        assert!(first.ends_with('Z'));
        assert!(second > first);
        assert!(parse_timestamp_ms(&first).is_some());
    }
}
