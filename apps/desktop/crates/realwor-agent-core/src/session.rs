//! Sessions and runs.
//!
//! A [`Session`] is a conversation. A [`Run`] is one execution of the agent
//! inside a session (one user turn, potentially with many model calls and tool
//! calls). Message history is stored per session by the session store; runs
//! carry their lifecycle [`RunStatus`] and accumulated [`Usage`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{RunId, SessionId};
use crate::time::now_unix_millis;
use crate::usage::Usage;

/// A conversation with the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Stable session id.
    pub id: SessionId,
    /// Display title, if the user or runtime set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Workspace root this session operates in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<PathBuf>,
    /// Default model id for the session, if selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Creation time in milliseconds since the UNIX epoch.
    pub created_at_ms: u64,
    /// Last update time in milliseconds since the UNIX epoch.
    pub updated_at_ms: u64,
    /// Free-form caller metadata (for example UI layout state).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl Session {
    /// Create a session with a fresh id and current timestamps.
    pub fn new(workspace_root: Option<PathBuf>) -> Self {
        let now = now_unix_millis();
        Self {
            id: SessionId::new(),
            title: None,
            workspace_root,
            model: None,
            created_at_ms: now,
            updated_at_ms: now,
            metadata: BTreeMap::new(),
        }
    }

    /// Set the display title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the default model id.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// Update `updated_at_ms` to the current time.
    pub fn touch(&mut self) {
        self.updated_at_ms = now_unix_millis();
    }
}

/// Lifecycle state of a run.
///
/// Allowed transitions:
///
/// * `Queued` → `Running`, `Failed`, `Cancelled`
/// * `Running` → `WaitingForPermission`, `Completed`, `Failed`, `Cancelled`
/// * `WaitingForPermission` → `Running`, `Failed`, `Cancelled`
///
/// Terminal states are `Completed`, `Failed` and `Cancelled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// Accepted but not yet executing.
    Queued,
    /// Actively producing output.
    Running,
    /// Blocked until the user answers a permission request.
    WaitingForPermission,
    /// Finished successfully.
    Completed,
    /// Finished with an error.
    Failed,
    /// Stopped because cancellation was requested.
    Cancelled,
}

impl RunStatus {
    /// Whether this is a final state that cannot transition further.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Whether the run is still active (queued or running).
    pub fn is_active(self) -> bool {
        !self.is_terminal()
    }

    /// Whether a direct transition from `self` to `next` is allowed.
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Queued, Self::Running | Self::Failed | Self::Cancelled)
                | (
                    Self::Running,
                    Self::WaitingForPermission | Self::Completed | Self::Failed | Self::Cancelled
                )
                | (
                    Self::WaitingForPermission,
                    Self::Running | Self::Failed | Self::Cancelled
                )
        )
    }
}

/// Error returned when a run is asked to make an invalid status transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunStatusError {
    /// Status the run was in.
    pub from: RunStatus,
    /// Status the caller tried to move to.
    pub to: RunStatus,
}

impl fmt::Display for RunStatusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid run status transition: {} -> {}",
            self.from, self.to
        )
    }
}

impl std::error::Error for RunStatusError {}

impl fmt::Display for RunStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingForPermission => "waiting_for_permission",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        })
    }
}

/// One execution of the agent inside a session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Stable run id.
    pub id: RunId,
    /// Session this run belongs to.
    pub session_id: SessionId,
    /// Current lifecycle state.
    pub status: RunStatus,
    /// Model id used for this run, if selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Creation time in milliseconds since the UNIX epoch.
    pub created_at_ms: u64,
    /// Time the run first entered `Running`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<u64>,
    /// Time the run reached a terminal status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    /// Accumulated token usage for the entire run.
    #[serde(default)]
    pub usage: Usage,
    /// Final error message when the run failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Run {
    /// Create a queued run with a fresh id and current creation time.
    pub fn new(session_id: impl Into<SessionId>, model: Option<String>) -> Self {
        Self {
            id: RunId::new(),
            session_id: session_id.into(),
            status: RunStatus::Queued,
            model,
            created_at_ms: now_unix_millis(),
            started_at_ms: None,
            finished_at_ms: None,
            usage: Usage::default(),
            error: None,
        }
    }

    /// Move the run to `next`, applying the transition rules documented on
    /// [`RunStatus`]. On success, timestamps are updated: the first entry into
    /// `Running` sets `started_at_ms`, and entering a terminal state sets
    /// `finished_at_ms`.
    pub fn transition_to(&mut self, next: RunStatus) -> Result<(), RunStatusError> {
        if !self.status.can_transition_to(next) {
            return Err(RunStatusError {
                from: self.status,
                to: next,
            });
        }
        let now = now_unix_millis();
        if next == RunStatus::Running && self.started_at_ms.is_none() {
            self.started_at_ms = Some(now);
        }
        if next.is_terminal() {
            self.finished_at_ms = Some(now);
        }
        self.status = next;
        Ok(())
    }

    /// Mark the run completed. Fails with [`RunStatusError`] if already
    /// terminal or not in a state that may complete.
    pub fn complete(&mut self) -> Result<(), RunStatusError> {
        self.transition_to(RunStatus::Completed)
    }

    /// Mark the run failed with `error`. The error is only stored when the
    /// transition succeeds.
    pub fn fail(&mut self, error: impl Into<String>) -> Result<(), RunStatusError> {
        self.transition_to(RunStatus::Failed)?;
        self.error = Some(error.into());
        Ok(())
    }

    /// Mark the run cancelled.
    pub fn cancel(&mut self) -> Result<(), RunStatusError> {
        self.transition_to(RunStatus::Cancelled)
    }

    /// Add usage from one model call to the run total.
    pub fn add_usage(&mut self, usage: &Usage) {
        self.usage += usage;
    }

    /// Whether the run has reached a terminal status.
    pub fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_round_trips_and_has_sensible_defaults() {
        let mut session = Session::new(Some(PathBuf::from("/tmp/ws")))
            .with_title("My session")
            .with_model("model-a");
        session.metadata.insert("key".into(), "value".into());
        session.touch();

        assert!(session.id.as_str().starts_with("sess_"));
        assert_eq!(session.title.as_deref(), Some("My session"));
        assert_eq!(session.model.as_deref(), Some("model-a"));
        assert_eq!(session.workspace_root, Some(PathBuf::from("/tmp/ws")));
        assert!(session.updated_at_ms >= session.created_at_ms);
        assert_eq!(
            session.metadata.get("key").map(String::as_str),
            Some("value")
        );

        let json = serde_json::to_string(&session).unwrap();
        let decoded: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, session);
    }

    #[test]
    fn session_omits_empty_optional_fields() {
        let mut session = Session::new(None);
        // Pin timestamps for a stable comparison.
        session.created_at_ms = 1;
        session.updated_at_ms = 2;
        let value = serde_json::to_value(&session).unwrap();
        assert!(value.get("title").is_none());
        assert!(value.get("workspace_root").is_none());
        assert!(value.get("metadata").is_none());
        assert_eq!(value["id"], session.id.as_str());
    }

    #[test]
    fn run_round_trips() {
        let mut run = Run::new("sess_1", Some("model-a".into()));
        run.transition_to(RunStatus::Running).unwrap();
        run.add_usage(&Usage::new(3, 4));
        run.transition_to(RunStatus::WaitingForPermission).unwrap();
        run.transition_to(RunStatus::Running).unwrap();
        run.complete().unwrap();

        assert_eq!(run.status, RunStatus::Completed);
        assert!(run.is_terminal());
        assert!(run.started_at_ms.is_some());
        assert!(run.finished_at_ms.is_some());
        assert_eq!(run.usage, Usage::new(3, 4));

        let json = serde_json::to_string(&run).unwrap();
        let decoded: Run = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, run);
    }

    #[test]
    fn run_rejects_invalid_transitions() {
        let mut run = Run::new("sess_1", None);
        assert!(run.transition_to(RunStatus::Completed).is_err());
        assert!(run.transition_to(RunStatus::WaitingForPermission).is_err());
        run.transition_to(RunStatus::Running).unwrap();
        run.complete().unwrap();
        assert!(run.complete().is_err());
        assert!(run.cancel().is_err());
        assert!(run.fail("late").is_err());
        assert_eq!(run.error, None);
    }

    #[test]
    fn waiting_for_permission_can_cancel_or_fail() {
        let mut run = Run::new("sess_1", None);
        run.transition_to(RunStatus::Running).unwrap();
        run.transition_to(RunStatus::WaitingForPermission).unwrap();
        run.fail("permission denied").unwrap();
        assert_eq!(run.status, RunStatus::Failed);
        assert_eq!(run.error.as_deref(), Some("permission denied"));

        let mut run = Run::new("sess_1", None);
        run.transition_to(RunStatus::Running).unwrap();
        run.transition_to(RunStatus::WaitingForPermission).unwrap();
        run.cancel().unwrap();
        assert_eq!(run.status, RunStatus::Cancelled);
    }

    #[test]
    fn status_transition_matrix_is_closed() {
        use RunStatus::*;
        let all = [
            Queued,
            Running,
            WaitingForPermission,
            Completed,
            Failed,
            Cancelled,
        ];
        for from in all {
            for to in all {
                let allowed = match from {
                    Queued => matches!(to, Running | Failed | Cancelled),
                    Running => matches!(to, WaitingForPermission | Completed | Failed | Cancelled),
                    WaitingForPermission => matches!(to, Running | Failed | Cancelled),
                    Completed | Failed | Cancelled => false,
                };
                assert_eq!(from.can_transition_to(to), allowed, "{from} -> {to}");
            }
        }
        assert!(Completed.is_terminal());
        assert!(Failed.is_terminal());
        assert!(Cancelled.is_terminal());
        assert!(!Queued.is_terminal());
        assert!(Queued.is_active());
        assert!(Running.is_active());
        assert!(WaitingForPermission.is_active());
    }

    #[test]
    fn failed_transition_does_not_store_the_error() {
        let mut run = Run::new("sess_1", None);
        run.transition_to(RunStatus::Running).unwrap();
        run.complete().unwrap();
        assert!(run.fail("boom").is_err());
        assert_eq!(run.error, None);
        assert_eq!(run.status, RunStatus::Completed);

        // Failing from Queued is a valid transition and stores the error.
        let mut queued = Run::new("sess_1", None);
        queued.fail("boom").unwrap();
        assert_eq!(queued.status, RunStatus::Failed);
        assert_eq!(queued.error.as_deref(), Some("boom"));
    }

    #[test]
    fn run_status_error_displays_both_states() {
        let error = RunStatusError {
            from: RunStatus::Queued,
            to: RunStatus::Completed,
        };
        assert!(error.to_string().contains("queued"));
        assert!(error.to_string().contains("completed"));
    }
}
