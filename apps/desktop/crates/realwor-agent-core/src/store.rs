//! Storage contracts and a simple in-memory implementation.
//!
//! Two object-safe traits separate durable concerns:
//!
//! * [`SessionStore`] persists sessions, runs and messages.
//! * [`EventStore`] persists the ordered event stream of each run.
//!
//! [`InMemoryStore`] implements both and is intended for tests, previews and
//! lightweight runs. Real persistent backends (SQLite, files, ...) implement
//! the same traits in a separate crate. Methods are synchronous and take
//! `&mut self` for writes so implementations do not need internal locking; the
//! runtime can wrap a store in a mutex or own it on a worker thread.
//!
//! Errors are reported as [`AgentError`] so a backend can surface I/O or
//! serialization failures without changing the trait.

use std::collections::HashMap;

use crate::error::AgentError;
use crate::event::{AgentEvent, EventRecord};
use crate::ids::{MessageId, RunId, SessionId};
use crate::message::Message;
use crate::session::{Run, Session};
use crate::time::now_unix_millis;

/// Persistence contract for sessions, runs and messages.
///
/// Implementations must keep message order within a session (insertion order
/// is the transcript order) and should keep run order stable as well. Upserts
/// replace an existing record with the same id; they never create duplicates.
pub trait SessionStore {
    /// Insert or replace a session.
    fn upsert_session(&mut self, session: Session) -> Result<(), AgentError>;
    /// Fetch a session by id.
    fn get_session(&self, id: &SessionId) -> Result<Option<Session>, AgentError>;
    /// List all sessions, ordered by creation time and then id.
    fn list_sessions(&self) -> Result<Vec<Session>, AgentError>;
    /// Delete a session and all of its runs, messages and events.
    ///
    /// Returns `true` if the session existed.
    fn delete_session(&mut self, id: &SessionId) -> Result<bool, AgentError>;

    /// Insert or replace a run.
    fn upsert_run(&mut self, run: Run) -> Result<(), AgentError>;
    /// Fetch a run by id.
    fn get_run(&self, id: &RunId) -> Result<Option<Run>, AgentError>;
    /// List a session's runs in insertion order.
    fn list_runs(&self, session_id: &SessionId) -> Result<Vec<Run>, AgentError>;

    /// Insert or replace a message in its session's transcript.
    fn upsert_message(&mut self, message: Message) -> Result<(), AgentError>;
    /// Fetch a message by id.
    fn get_message(&self, id: &MessageId) -> Result<Option<Message>, AgentError>;
    /// List a session's messages in transcript (insertion) order.
    fn list_messages(&self, session_id: &SessionId) -> Result<Vec<Message>, AgentError>;
}

/// Persistence contract for a run's event stream.
///
/// Events are appended in order. Each run has its own sequence: the first
/// event appended for a run gets `seq = 1`, the next `seq = 2`, and so on. The
/// store fills in `seq` and `at_ms` and returns the stored record. Reading a
/// run with no events returns an empty list rather than an error.
pub trait EventStore {
    /// Append an event to its run's stream and return the stored record.
    fn append_event(&mut self, event: AgentEvent) -> Result<EventRecord, AgentError>;
    /// All events for a run, ordered by sequence.
    fn list_events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, AgentError>;
    /// Events for a run with `seq > after_seq`, ordered by sequence. Useful
    /// for resuming a UI subscription.
    fn list_events_since(
        &self,
        run_id: &RunId,
        after_seq: u64,
    ) -> Result<Vec<EventRecord>, AgentError>;
}

/// Simple in-memory implementation of [`SessionStore`] and [`EventStore`].
///
/// Not thread-safe by itself (the traits take `&mut self`); wrap it in a
/// `Mutex` or keep it on one thread. Data is lost when the store is dropped.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    sessions: HashMap<SessionId, Session>,
    runs: HashMap<RunId, Run>,
    run_order: HashMap<SessionId, Vec<RunId>>,
    messages: HashMap<MessageId, Message>,
    message_order: HashMap<SessionId, Vec<MessageId>>,
    events: HashMap<RunId, Vec<EventRecord>>,
}

impl InMemoryStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append an event with a caller-supplied timestamp. Same sequencing rules
    /// as [`EventStore::append_event`]; useful for deterministic tests.
    pub fn append_event_at(
        &mut self,
        event: AgentEvent,
        at_ms: u64,
    ) -> Result<EventRecord, AgentError> {
        let run_id = event.run_id().clone();
        let seq = self
            .events
            .get(&run_id)
            .and_then(|events| events.last())
            .map_or(1, |record| record.seq + 1);
        let record = EventRecord { seq, at_ms, event };
        self.events.entry(run_id).or_default().push(record.clone());
        Ok(record)
    }
}

impl SessionStore for InMemoryStore {
    fn upsert_session(&mut self, session: Session) -> Result<(), AgentError> {
        self.sessions.insert(session.id.clone(), session);
        Ok(())
    }

    fn get_session(&self, id: &SessionId) -> Result<Option<Session>, AgentError> {
        Ok(self.sessions.get(id).cloned())
    }

    fn list_sessions(&self) -> Result<Vec<Session>, AgentError> {
        let mut sessions: Vec<Session> = self.sessions.values().cloned().collect();
        sessions.sort_by(|left, right| {
            (left.created_at_ms, &left.id).cmp(&(right.created_at_ms, &right.id))
        });
        Ok(sessions)
    }

    fn delete_session(&mut self, id: &SessionId) -> Result<bool, AgentError> {
        if self.sessions.remove(id).is_none() {
            return Ok(false);
        }
        if let Some(run_ids) = self.run_order.remove(id) {
            for run_id in run_ids {
                self.runs.remove(&run_id);
                self.events.remove(&run_id);
            }
        }
        if let Some(message_ids) = self.message_order.remove(id) {
            for message_id in message_ids {
                self.messages.remove(&message_id);
            }
        }
        Ok(true)
    }

    fn upsert_run(&mut self, run: Run) -> Result<(), AgentError> {
        let run_id = run.id.clone();
        let session_id = run.session_id.clone();
        let previous = self.runs.insert(run_id.clone(), run);
        let already_in_order = previous
            .as_ref()
            .is_some_and(|old| old.session_id == session_id);
        if let Some(old) = previous {
            if old.session_id != session_id {
                if let Some(order) = self.run_order.get_mut(&old.session_id) {
                    order.retain(|id| id != &run_id);
                }
            }
        }
        if !already_in_order {
            self.run_order.entry(session_id).or_default().push(run_id);
        }
        Ok(())
    }

    fn get_run(&self, id: &RunId) -> Result<Option<Run>, AgentError> {
        Ok(self.runs.get(id).cloned())
    }

    fn list_runs(&self, session_id: &SessionId) -> Result<Vec<Run>, AgentError> {
        let runs = self
            .run_order
            .get(session_id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.runs.get(id).cloned())
                    .collect()
            })
            .unwrap_or_default();
        Ok(runs)
    }

    fn upsert_message(&mut self, message: Message) -> Result<(), AgentError> {
        let message_id = message.id.clone();
        let session_id = message.session_id.clone();
        let previous = self.messages.insert(message_id.clone(), message);
        let already_in_order = previous
            .as_ref()
            .is_some_and(|old| old.session_id == session_id);
        if let Some(old) = previous {
            if old.session_id != session_id {
                if let Some(order) = self.message_order.get_mut(&old.session_id) {
                    order.retain(|id| id != &message_id);
                }
            }
        }
        if !already_in_order {
            self.message_order
                .entry(session_id)
                .or_default()
                .push(message_id);
        }
        Ok(())
    }

    fn get_message(&self, id: &MessageId) -> Result<Option<Message>, AgentError> {
        Ok(self.messages.get(id).cloned())
    }

    fn list_messages(&self, session_id: &SessionId) -> Result<Vec<Message>, AgentError> {
        let messages = self
            .message_order
            .get(session_id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.messages.get(id).cloned())
                    .collect()
            })
            .unwrap_or_default();
        Ok(messages)
    }
}

impl EventStore for InMemoryStore {
    fn append_event(&mut self, event: AgentEvent) -> Result<EventRecord, AgentError> {
        self.append_event_at(event, now_unix_millis())
    }

    fn list_events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, AgentError> {
        Ok(self.events.get(run_id).cloned().unwrap_or_default())
    }

    fn list_events_since(
        &self,
        run_id: &RunId,
        after_seq: u64,
    ) -> Result<Vec<EventRecord>, AgentError> {
        let records = self
            .events
            .get(run_id)
            .map(|events| {
                events
                    .iter()
                    .filter(|record| record.seq > after_seq)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Ok(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::AgentEvent;
    use crate::ids::{RunId, SessionId};
    use crate::message::Message;
    use crate::session::{Run, RunStatus};
    use crate::usage::Usage;

    fn text(run: &RunId, delta: &str) -> AgentEvent {
        AgentEvent::TextDelta {
            run_id: run.clone(),
            message_id: MessageId::from("msg_1"),
            delta: delta.into(),
        }
    }

    fn started(run: &RunId, session: &SessionId) -> AgentEvent {
        AgentEvent::RunStarted {
            run_id: run.clone(),
            session_id: session.clone(),
            model: None,
        }
    }

    fn finished(run: &RunId) -> AgentEvent {
        AgentEvent::RunFinished {
            run_id: run.clone(),
            status: RunStatus::Completed,
            usage: Usage::default(),
            error: None,
        }
    }

    fn store_with_session() -> (InMemoryStore, SessionId) {
        let mut store = InMemoryStore::new();
        let session = Session::new(None);
        let id = session.id.clone();
        store.upsert_session(session).unwrap();
        (store, id)
    }

    #[test]
    fn sessions_and_runs_round_trip_through_the_store() {
        let (mut store, session_id) = store_with_session();
        let session = store.get_session(&session_id).unwrap().unwrap();
        assert_eq!(session.id, session_id);

        let mut run = Run::new(session_id.clone(), Some("model-a".into()));
        let run_id = run.id.clone();
        store.upsert_run(run.clone()).unwrap();
        assert_eq!(store.get_run(&run_id).unwrap(), Some(run.clone()));
        assert_eq!(store.list_runs(&session_id).unwrap(), vec![run.clone()]);

        run.status = RunStatus::Running;
        run.usage = Usage::new(1, 2);
        store.upsert_run(run.clone()).unwrap();
        assert_eq!(store.get_run(&run_id).unwrap(), Some(run.clone()));
        assert_eq!(store.list_runs(&session_id).unwrap(), vec![run]);

        assert_eq!(
            store.list_runs(&SessionId::from("sess_other")).unwrap(),
            vec![]
        );
        assert_eq!(store.get_run(&RunId::from("run_missing")).unwrap(), None);
    }

    #[test]
    fn messages_keep_transcript_order_and_upserts_do_not_duplicate() {
        let (mut store, session_id) = store_with_session();
        let first = Message::user(session_id.clone(), "first");
        let second = Message::assistant(session_id.clone(), vec![crate::Content::text("second")]);
        store.upsert_message(first.clone()).unwrap();
        store.upsert_message(second.clone()).unwrap();
        assert_eq!(
            store.list_messages(&session_id).unwrap(),
            vec![first.clone(), second.clone()]
        );

        let mut edited = first.clone();
        edited.content = vec![crate::Content::text("edited")];
        store.upsert_message(edited.clone()).unwrap();
        assert_eq!(
            store.list_messages(&session_id).unwrap(),
            vec![edited.clone(), second]
        );
        assert_eq!(store.get_message(&edited.id).unwrap(), Some(edited));
        assert_eq!(
            store.list_messages(&SessionId::from("sess_other")).unwrap(),
            vec![]
        );
    }

    #[test]
    fn deleting_a_session_cascades_to_runs_messages_and_events() {
        let (mut store, session_id) = store_with_session();
        let run = Run::new(session_id.clone(), None);
        let run_id = run.id.clone();
        store.upsert_run(run).unwrap();
        let message = Message::user(session_id.clone(), "hello");
        store.upsert_message(message).unwrap();
        store.append_event(started(&run_id, &session_id)).unwrap();
        assert_eq!(store.list_events(&run_id).unwrap().len(), 1);

        assert!(store.delete_session(&session_id).unwrap());
        assert!(!store.delete_session(&session_id).unwrap());
        assert_eq!(store.get_session(&session_id).unwrap(), None);
        assert_eq!(store.list_sessions().unwrap(), vec![]);
        assert_eq!(store.get_run(&run_id).unwrap(), None);
        assert_eq!(store.list_runs(&session_id).unwrap(), vec![]);
        assert_eq!(store.list_messages(&session_id).unwrap(), vec![]);
        assert_eq!(store.list_events(&run_id).unwrap(), vec![]);
    }

    #[test]
    fn sessions_are_listed_by_creation_time_then_id() {
        let mut store = InMemoryStore::new();
        let mut late = Session::new(None);
        let late_id = late.id.clone();
        late.created_at_ms = 200;
        let early_id = SessionId::from("sess_a");
        let mut early = Session::new(None);
        early.id = early_id.clone();
        early.created_at_ms = 100;
        let mut same_time_a = Session::new(None);
        same_time_a.id = SessionId::from("sess_a2");
        same_time_a.created_at_ms = 100;
        let mut same_time_b = Session::new(None);
        same_time_b.id = SessionId::from("sess_b");
        same_time_b.created_at_ms = 100;
        for session in [late, same_time_b, early, same_time_a] {
            store.upsert_session(session).unwrap();
        }
        let ids: Vec<SessionId> = store
            .list_sessions()
            .unwrap()
            .into_iter()
            .map(|session| session.id)
            .collect();
        assert_eq!(
            ids,
            vec![
                early_id,
                SessionId::from("sess_a2"),
                SessionId::from("sess_b"),
                late_id,
            ]
        );
    }

    #[test]
    fn events_are_sequenced_per_run_and_can_be_read_incrementally() {
        let mut store = InMemoryStore::new();
        let run_a = RunId::from("run_a");
        let run_b = RunId::from("run_b");
        let session = SessionId::from("sess_1");

        assert!(store.list_events(&run_a).unwrap().is_empty());
        let first = store.append_event(started(&run_a, &session)).unwrap();
        assert_eq!(first.seq, 1);
        let second = store.append_event(text(&run_a, "a")).unwrap();
        assert_eq!(second.seq, 2);
        let other_first = store.append_event(text(&run_b, "b")).unwrap();
        assert_eq!(other_first.seq, 1);
        let third = store.append_event(text(&run_a, "c")).unwrap();
        assert_eq!(third.seq, 3);
        let last = store.append_event(finished(&run_a)).unwrap();
        assert_eq!(last.seq, 4);
        store.append_event(finished(&run_b)).unwrap();

        let events_a = store.list_events(&run_a).unwrap();
        assert_eq!(events_a.len(), 4);
        assert_eq!(
            events_a.iter().map(|record| record.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert_eq!(events_a[0].event, started(&run_a, &session));
        assert_eq!(events_a[1].event, text(&run_a, "a"));
        assert_eq!(events_a[3].event, finished(&run_a));

        let since_two = store.list_events_since(&run_a, 2).unwrap();
        assert_eq!(
            since_two
                .iter()
                .map(|record| record.seq)
                .collect::<Vec<_>>(),
            vec![3, 4]
        );
        assert!(store.list_events_since(&run_a, 4).unwrap().is_empty());
        assert_eq!(store.list_events(&run_b).unwrap().len(), 2);
        assert!(store.list_events_since(&run_b, 0).unwrap().len() == 2);
    }

    #[test]
    fn append_event_at_controls_the_timestamp() {
        let mut store = InMemoryStore::new();
        let run = RunId::from("run_a");
        let record = store
            .append_event_at(text(&run, "x"), 1_700_000_000_000)
            .unwrap();
        assert_eq!(record.seq, 1);
        assert_eq!(record.at_ms, 1_700_000_000_000);
        assert_eq!(store.list_events(&run).unwrap(), vec![record]);
    }

    #[test]
    fn store_traits_are_object_safe() {
        let mut store = InMemoryStore::new();
        let session = Session::new(None);
        let session_id = session.id.clone();
        let run = Run::new(session_id.clone(), None);
        let run_id = run.id.clone();
        {
            let session_store: &mut dyn SessionStore = &mut store;
            session_store.upsert_session(session).unwrap();
            session_store.upsert_run(run).unwrap();
            session_store
                .upsert_message(Message::user(session_id.clone(), "hi"))
                .unwrap();
            assert_eq!(session_store.list_sessions().unwrap().len(), 1);
            assert_eq!(session_store.list_runs(&session_id).unwrap().len(), 1);
            assert_eq!(session_store.list_messages(&session_id).unwrap().len(), 1);
            assert_eq!(
                session_store.get_session(&session_id).unwrap().unwrap().id,
                session_id
            );
        }
        {
            let event_store: &mut dyn EventStore = &mut store;
            event_store
                .append_event(started(&run_id, &session_id))
                .unwrap();
            assert_eq!(event_store.list_events(&run_id).unwrap().len(), 1);
        }
        assert_eq!(store.list_events(&run_id).unwrap().len(), 1);
    }
}
