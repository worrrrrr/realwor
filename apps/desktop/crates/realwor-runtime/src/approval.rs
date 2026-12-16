//! User-facing approval hook for permission decisions that need confirmation.
//!
//! [`PermissionPolicy`](realwor_agent_core::PermissionPolicy) never prompts.
//! When it answers `Ask`, the runtime calls an [`ApprovalHandler`] on the run's
//! thread, with the run in `WaitingForPermission` and without holding the
//! policy lock. The handler may therefore block until a user answers, or call
//! back into the runtime to change the permission mode.
//!
//! The runtime treats every handler failure as a denial (it fails closed) and
//! always feeds the user's choice back through
//! [`PermissionPolicy::resolve_user_choice`](realwor_agent_core::PermissionPolicy::resolve_user_choice),
//! so a mode ceiling or deny rule still wins over "allow always".

use std::fmt;

use realwor_agent_core::{PermissionRequest, UserPermissionChoice};

/// Failure reported by an [`ApprovalHandler`].
///
/// The runtime denies the request for every error variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalError {
    /// No user interface was available to answer (for example the window was
    /// closed before the user answered).
    Unavailable(String),
    /// The pending request was cancelled before an answer was given.
    Cancelled,
    /// Any other handler failure.
    Other(String),
}

impl ApprovalError {
    /// Convenience constructor for [`ApprovalError::Unavailable`].
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable(message.into())
    }

    /// Convenience constructor for [`ApprovalError::Other`].
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

impl fmt::Display for ApprovalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => {
                write!(formatter, "approval unavailable: {message}")
            }
            Self::Cancelled => formatter.write_str("approval cancelled"),
            Self::Other(message) => write!(formatter, "approval error: {message}"),
        }
    }
}

impl std::error::Error for ApprovalError {}

/// Synchronous, thread-safe hook that answers a
/// [`PermissionDecision::Ask`](realwor_agent_core::PermissionDecision::Ask).
///
/// The trait is object-safe and `Send + Sync`, so a UI can keep its own `Arc`
/// to the same handler and hand another clone to the runtime.
pub trait ApprovalHandler: Send + Sync {
    /// Answer `request` with the user's choice.
    ///
    /// Returning `Ok(Deny)` denies; returning [`ApprovalError`] also denies
    /// (fail closed). Returning `AllowOnce` or `AllowAlways` is applied through
    /// the permission policy, which re-checks rules and the mode ceiling.
    fn approve(&self, request: &PermissionRequest) -> Result<UserPermissionChoice, ApprovalError>;
}

/// Fail-closed default handler used when no [`ApprovalHandler`] is configured:
/// it denies every approval request.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyAllApproval;

impl ApprovalHandler for DenyAllApproval {
    fn approve(&self, _request: &PermissionRequest) -> Result<UserPermissionChoice, ApprovalError> {
        Ok(UserPermissionChoice::Deny)
    }
}
