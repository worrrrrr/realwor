//! Live event delivery for a run.

use realwor_agent_core::AgentEvent;

/// Receives every [`AgentEvent`] of a run in the order it is produced.
///
/// The runtime calls the sink synchronously on the thread executing the run,
/// while the run holds no locks. Events are delivered live: text deltas arrive
/// while the provider is still streaming.
///
/// A sink cannot veto an event or stop the run. To stop a run, cancel the
/// [`CancellationToken`](realwor_agent_core::CancellationToken) passed in the
/// run specification. A sink that blocks stalls the run; a panic unwinds the
/// call to [`AgentRuntime::run`](crate::AgentRuntime::run). The run always also
/// records its events in [`RunOutcome::events`](crate::RunOutcome::events), so
/// callers that only persist or inspect the outcome may use [`NoopEventSink`].
///
/// A closure `FnMut(&AgentEvent)` implements this trait:
///
/// ```
/// use realwor_agent_core::AgentEvent;
/// use realwor_runtime::EventSink;
///
/// let mut seen: Vec<String> = Vec::new();
/// let mut sink = |event: &AgentEvent| seen.push(event.kind().to_owned());
/// sink.on_event(&AgentEvent::RunFinished {
///     run_id: "run_1".into(),
///     status: realwor_agent_core::RunStatus::Completed,
///     usage: Default::default(),
///     error: None,
/// });
/// assert_eq!(seen, vec!["run_finished".to_owned()]);
/// ```
pub trait EventSink {
    /// Receive one event.
    fn on_event(&mut self, event: &AgentEvent);
}

impl<F> EventSink for F
where
    F: FnMut(&AgentEvent),
{
    fn on_event(&mut self, event: &AgentEvent) {
        self(event);
    }
}

/// An [`EventSink`] that discards every event.
///
/// The outcome still records all events, so this is useful when only
/// persistence or the final [`RunOutcome`](crate::RunOutcome) matters.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn on_event(&mut self, _event: &AgentEvent) {}
}
