//! Stable, typed identifiers.
//!
//! Every identifier is an opaque string with a short type prefix (`sess_`,
//! `run_`, `msg_`, `call_`, `perm_`). An identifier is generated once, when the
//! entity is created, and is stable from then on: it is stored and serialized
//! verbatim, so the same entity keeps the same identifier across process
//! restarts, storage round-trips and UI updates.
//!
//! Generation mixes the current UNIX time in nanoseconds, the process id and a
//! process-wide atomic counter, which makes collisions practically impossible
//! on one machine while keeping this crate dependency-free. These identifiers
//! are *not* cryptographically random and must not be used as security tokens.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn generate(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let counter = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{nanos:032x}_{pid:08x}_{counter:x}")
}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Generate a new identifier that is unique on this machine.
            pub fn new() -> Self {
                Self(generate($prefix))
            }

            /// Wrap an existing identifier string, for example one loaded from
            /// storage. No validation is performed beyond what the caller
            /// guarantees; ids are opaque strings.
            pub fn from_string(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            /// Borrow the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Consume the identifier and return the underlying string.
            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl Default for $name {
            /// Generate a new identifier, same as [`Self::new`].
            fn default() -> Self {
                Self::new()
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl From<String> for $name {
            fn from(id: String) -> Self {
                Self(id)
            }
        }

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.to_owned())
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    };
}

define_id!(
    /// Identifier of an agent session (one conversation with the user).
    SessionId,
    "sess"
);
define_id!(
    /// Identifier of one agent run inside a session.
    RunId,
    "run"
);
define_id!(
    /// Identifier of a stored message.
    MessageId,
    "msg"
);
define_id!(
    /// Identifier correlating a tool call with its result.
    ToolCallId,
    "call"
);
define_id!(
    /// Identifier correlating a permission request with its resolution.
    PermissionRequestId,
    "perm"
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn generated_ids_are_prefixed_and_unique() {
        let mut seen = HashSet::new();
        for _ in 0..1_000 {
            let id = SessionId::new();
            assert!(id.as_str().starts_with("sess_"), "unexpected id: {id}");
            assert!(seen.insert(id), "duplicate id generated");
        }
        assert!(RunId::new().as_str().starts_with("run_"));
        assert!(MessageId::new().as_str().starts_with("msg_"));
        assert!(ToolCallId::new().as_str().starts_with("call_"));
        assert!(PermissionRequestId::new().as_str().starts_with("perm_"));
    }

    #[test]
    fn ids_round_trip_as_transparent_strings() {
        let original = RunId::new();
        let json = serde_json::to_string(&original).unwrap();
        assert_eq!(json, format!("\"{original}\""));
        let decoded: RunId = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn ids_convert_to_and_from_strings() {
        let id = SessionId::from_string("sess_fixed");
        assert_eq!(id.as_str(), "sess_fixed");
        assert_eq!(id.to_string(), "sess_fixed");
        assert_eq!(String::from(id.clone()), "sess_fixed");
        let from_str: SessionId = "sess_fixed".into();
        let from_string: SessionId = String::from("sess_fixed").into();
        assert_eq!(from_str, id);
        assert_eq!(from_string, id);
        assert_eq!(id.into_string(), "sess_fixed");
    }

    #[test]
    fn ids_are_ordered_by_their_string_value() {
        let low = SessionId::from("sess_a");
        let high = SessionId::from("sess_b");
        assert!(low < high);
    }
}
