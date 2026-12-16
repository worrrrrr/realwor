//! Wall-clock time helpers.
//!
//! All timestamps in this crate are **milliseconds since the UNIX epoch
//! (UTC)**, stored as `u64`. This is wall-clock time, not a monotonic clock:
//! it can jump backwards if the system clock is adjusted. Model constructors
//! stamp values with [`now_unix_millis`]; the runtime may overwrite the public
//! timestamp fields with an injected clock when deterministic time is needed.

use std::time::{SystemTime, UNIX_EPOCH};

/// Return the current wall-clock time in milliseconds since the UNIX epoch.
///
/// Returns `0` if the system clock is before the epoch.
pub fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_is_after_the_year_2020() {
        // 2020-01-01T00:00:00Z in milliseconds. Guards against a seconds epoch.
        assert!(now_unix_millis() > 1_577_836_800_000);
    }
}
