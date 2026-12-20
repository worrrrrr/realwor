//! Small time helpers without external dependencies.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Generate an identifier such as `conv-1766...-3`. Identifiers are unique
/// within a process and practically unique across restarts because of the
/// millisecond timestamp.
pub fn new_id(prefix: &str) -> String {
    let count = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{count}", now_unix_millis())
}

/// Convert Unix seconds to a UTC `YYYY-MM-DDTHH:MM:SSZ` timestamp.
pub fn rfc3339_from_unix_seconds(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Current UTC timestamp in RFC 3339 form (second precision).
pub fn now_rfc3339() -> String {
    rfc3339_from_unix_seconds((now_unix_millis() / 1000) as i64)
}

/// Current UTC date in `YYYY-MM-DD` form.
pub fn now_date() -> String {
    let now = now_rfc3339();
    now[..10.min(now.len())].to_string()
}

/// Howard Hinnant's civil-from-days algorithm. Returns `(year, month, day)`.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_unix_timestamps() {
        assert_eq!(rfc3339_from_unix_seconds(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339_from_unix_seconds(946_684_800),
            "2000-01-01T00:00:00Z"
        );
        assert_eq!(
            rfc3339_from_unix_seconds(1_767_225_599),
            "2025-12-31T23:59:59Z"
        );
    }

    #[test]
    fn leap_day_and_negative_timestamps() {
        assert_eq!(
            rfc3339_from_unix_seconds(951_782_400),
            "2000-02-29T00:00:00Z"
        );
        assert_eq!(rfc3339_from_unix_seconds(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn generated_ids_are_unique() {
        let a = new_id("test");
        let b = new_id("test");
        assert_ne!(a, b);
        assert!(a.starts_with("test-"));
    }
}
