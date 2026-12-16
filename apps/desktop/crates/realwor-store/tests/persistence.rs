//! Integration tests for the redb-backed persistent store.
//!
//! Every test owns a unique directory under
//! `apps/desktop/target/realwor-store-tests` and removes it when the guard is
//! dropped. Nothing is written outside the workspace target directory.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use realwor_agent_core::{
    now_unix_millis, AgentError, AgentEvent, Content, EventStore, Message, MessageId, Run, RunId,
    RunStatus, Session, SessionId, SessionStore, ToolCallId, Usage,
};
use realwor_store::RedbStore;

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

/// A unique, self-cleaning test directory below
/// `apps/desktop/target/realwor-store-tests`.
struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("realwor-store-tests");
        let unique = format!(
            "{name}-{}-{}",
            std::process::id(),
            NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed)
        );
        let path = base.join(unique);
        // Clear leftovers from an earlier, interrupted run with the same name.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create test directory");
        Self { path }
    }

    fn db(&self) -> PathBuf {
        self.path.join("store.redb")
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn started(run_id: &RunId, session_id: &SessionId) -> AgentEvent {
    AgentEvent::RunStarted {
        run_id: run_id.clone(),
        session_id: session_id.clone(),
        model: Some("model-a".into()),
    }
}

fn delta(run_id: &RunId, text: &str) -> AgentEvent {
    AgentEvent::TextDelta {
        run_id: run_id.clone(),
        message_id: MessageId::from("msg_stream"),
        delta: text.into(),
    }
}

fn finished(run_id: &RunId) -> AgentEvent {
    AgentEvent::RunFinished {
        run_id: run_id.clone(),
        status: RunStatus::Completed,
        usage: Usage::new(10, 20),
        error: None,
    }
}

#[test]
fn state_survives_reopen_exactly() {
    let dir = TestDir::new("round-trip");
    let path = dir.db();
    assert!(!path.exists(), "the database file exists only after open");

    let mut store = RedbStore::open(&path).expect("open creates the database");
    assert!(path.exists());
    assert_eq!(store.path(), path.as_path());

    let mut session = Session::new(Some(PathBuf::from("C:/work/project")))
        .with_title("Round trip")
        .with_model("model-a");
    session.created_at_ms = 1_000;
    session.updated_at_ms = 2_000;
    session.metadata.insert("layout".into(), "wide".into());
    let session_id = session.id.clone();
    store.upsert_session(session.clone()).unwrap();

    let mut run = Run::new(session_id.clone(), Some("model-a".into()));
    run.created_at_ms = 3_000;
    run.transition_to(RunStatus::Running).unwrap();
    run.add_usage(&Usage::new(7, 11));
    run.transition_to(RunStatus::WaitingForPermission).unwrap();
    run.fail("permission denied").unwrap();
    let run_id = run.id.clone();
    store.upsert_run(run.clone()).unwrap();

    let mut first = Message::user(session_id.clone(), "hello store");
    first.created_at_ms = 4_000;
    let mut second = Message::assistant(
        session_id.clone(),
        vec![
            Content::text("calling a tool"),
            Content::tool_call(
                ToolCallId::from("call_1"),
                "read_file",
                serde_json::json!({"path": "src/lib.rs", "lines": [1, 20]}),
            ),
        ],
    )
    .with_run(run_id.clone())
    .with_usage(Usage::new(2, 3));
    second.created_at_ms = 4_001;
    let mut third = Message::tool_result(
        session_id.clone(),
        ToolCallId::from("call_1"),
        "file contents\nwith unicode: \u{00e9}\u{4e2d}\u{6587}",
        false,
    );
    third.created_at_ms = 4_002;
    for message in [&first, &second, &third] {
        store.upsert_message(message.clone()).unwrap();
    }

    let mut records = Vec::new();
    for event in [
        started(&run_id, &session_id),
        delta(&run_id, "hel"),
        delta(&run_id, "lo"),
        finished(&run_id),
    ] {
        records.push(store.append_event(event).unwrap());
    }
    assert_eq!(
        records.iter().map(|record| record.seq).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );

    drop(store);

    // `open` on an existing file preserves every record exactly.
    let reopened = RedbStore::open(&path).unwrap();
    assert_eq!(
        reopened.get_session(&session_id).unwrap(),
        Some(session.clone())
    );
    assert_eq!(reopened.list_sessions().unwrap(), vec![session.clone()]);
    assert_eq!(reopened.get_run(&run_id).unwrap(), Some(run.clone()));
    assert_eq!(reopened.list_runs(&session_id).unwrap(), vec![run.clone()]);
    assert_eq!(
        reopened.list_messages(&session_id).unwrap(),
        vec![first.clone(), second.clone(), third.clone()]
    );
    assert_eq!(
        reopened.get_message(&first.id).unwrap(),
        Some(first.clone())
    );
    assert_eq!(
        reopened.get_message(&second.id).unwrap(),
        Some(second.clone())
    );
    assert_eq!(
        reopened.get_message(&third.id).unwrap(),
        Some(third.clone())
    );
    let stored_events = reopened.list_events(&run_id).unwrap();
    assert_eq!(stored_events, records);
    assert_eq!(
        reopened.list_events_since(&run_id, 2).unwrap(),
        records[2..].to_vec()
    );
    assert!(reopened.list_events_since(&run_id, 4).unwrap().is_empty());
    assert!(reopened
        .list_events(&RunId::from("run_missing"))
        .unwrap()
        .is_empty());

    reopened.close().unwrap();

    // `new` is an alias for open and also preserves the existing database.
    let reopened_again = RedbStore::new(&path).unwrap();
    assert_eq!(
        reopened_again.get_session(&session_id).unwrap(),
        Some(session)
    );
    assert_eq!(reopened_again.list_events(&run_id).unwrap(), records);
}

#[test]
fn empty_existing_file_is_initialized_as_a_fresh_store() {
    let dir = TestDir::new("empty-file");
    let path = dir.db();
    std::fs::write(&path, b"").unwrap();

    let mut store = RedbStore::open(&path).unwrap();
    assert!(store.list_sessions().unwrap().is_empty());
    assert!(store
        .list_runs(&SessionId::from("sess_none"))
        .unwrap()
        .is_empty());
    assert!(store
        .list_messages(&SessionId::from("sess_none"))
        .unwrap()
        .is_empty());
    assert!(store
        .list_events(&RunId::from("run_none"))
        .unwrap()
        .is_empty());
    assert_eq!(
        store.get_session(&SessionId::from("sess_missing")).unwrap(),
        None
    );
    assert_eq!(store.get_run(&RunId::from("run_missing")).unwrap(), None);
    assert_eq!(
        store.get_message(&MessageId::from("msg_missing")).unwrap(),
        None
    );

    let session = Session::new(None);
    let id = session.id.clone();
    store.upsert_session(session.clone()).unwrap();
    assert_eq!(store.get_session(&id).unwrap(), Some(session.clone()));
    drop(store);

    let store = RedbStore::open(&path).unwrap();
    assert_eq!(store.list_sessions().unwrap(), vec![session]);
}

#[test]
fn sessions_are_listed_by_creation_time_then_id_and_reorder_after_updates() {
    let dir = TestDir::new("session-order");
    let mut store = RedbStore::open(dir.db()).unwrap();

    let mut late = Session::new(None);
    late.id = SessionId::from("sess_late");
    late.created_at_ms = 200;
    let mut early = Session::new(None);
    early.id = SessionId::from("sess_a");
    early.created_at_ms = 100;
    let mut same_a = Session::new(None);
    same_a.id = SessionId::from("sess_a2");
    same_a.created_at_ms = 100;
    let mut same_b = Session::new(None);
    same_b.id = SessionId::from("sess_b");
    same_b.created_at_ms = 100;
    // Insert out of order; listing must not depend on insertion order.
    for session in [late.clone(), same_b.clone(), early.clone(), same_a.clone()] {
        store.upsert_session(session).unwrap();
    }

    let ids = |store: &RedbStore| -> Vec<SessionId> {
        store
            .list_sessions()
            .unwrap()
            .into_iter()
            .map(|session| session.id)
            .collect()
    };
    assert_eq!(
        ids(&store),
        vec![
            SessionId::from("sess_a"),
            SessionId::from("sess_a2"),
            SessionId::from("sess_b"),
            SessionId::from("sess_late"),
        ]
    );

    // Upserting with a new creation time re-sorts and never duplicates.
    let mut rescheduled = early.clone();
    rescheduled.created_at_ms = 300;
    rescheduled.title = Some("rescheduled".into());
    store.upsert_session(rescheduled.clone()).unwrap();
    assert_eq!(store.list_sessions().unwrap().len(), 4);
    assert_eq!(
        ids(&store),
        vec![
            SessionId::from("sess_a2"),
            SessionId::from("sess_b"),
            SessionId::from("sess_late"),
            SessionId::from("sess_a"),
        ]
    );
    assert_eq!(
        store.get_session(&rescheduled.id).unwrap(),
        Some(rescheduled.clone())
    );

    drop(store);
    let store = RedbStore::open(dir.db()).unwrap();
    assert_eq!(
        ids(&store),
        vec![
            SessionId::from("sess_a2"),
            SessionId::from("sess_b"),
            SessionId::from("sess_late"),
            SessionId::from("sess_a"),
        ]
    );
    assert_eq!(
        store.get_session(&rescheduled.id).unwrap(),
        Some(rescheduled)
    );
}

#[test]
fn run_order_is_insertion_order_and_upserts_or_moves_keep_it() {
    let dir = TestDir::new("run-order");
    let mut store = RedbStore::open(dir.db()).unwrap();
    let s1 = Session::new(None);
    let s1_id = s1.id.clone();
    let s2 = Session::new(None);
    let s2_id = s2.id.clone();
    store.upsert_session(s1).unwrap();
    store.upsert_session(s2).unwrap();

    let r1 = Run::new(s1_id.clone(), Some("m1".into()));
    let r1_id = r1.id.clone();
    let r2 = Run::new(s1_id.clone(), None);
    let r2_id = r2.id.clone();
    let r3 = Run::new(s2_id.clone(), None);
    let r3_id = r3.id.clone();
    // Interleave the inserts so order cannot be confused with ids or timestamps.
    store.upsert_run(r1.clone()).unwrap();
    store.upsert_run(r3.clone()).unwrap();
    store.upsert_run(r2.clone()).unwrap();

    assert_eq!(
        store.list_runs(&s1_id).unwrap(),
        vec![r1.clone(), r2.clone()]
    );
    assert_eq!(store.list_runs(&s2_id).unwrap(), vec![r3.clone()]);
    assert_eq!(store.get_run(&r1_id).unwrap(), Some(r1.clone()));

    // Same-session upsert updates the record in place.
    let mut r1_updated = r1.clone();
    r1_updated.status = RunStatus::Running;
    r1_updated.usage = Usage::new(5, 6);
    store.upsert_run(r1_updated.clone()).unwrap();
    assert_eq!(
        store.list_runs(&s1_id).unwrap(),
        vec![r1_updated.clone(), r2.clone()]
    );
    assert_eq!(store.get_run(&r1_id).unwrap(), Some(r1_updated.clone()));

    // Moving r2 to s2 removes it from s1 and appends it to s2.
    let mut r2_moved = r2.clone();
    r2_moved.session_id = s2_id.clone();
    store.upsert_run(r2_moved.clone()).unwrap();
    assert_eq!(store.list_runs(&s1_id).unwrap(), vec![r1_updated.clone()]);
    assert_eq!(
        store.list_runs(&s2_id).unwrap(),
        vec![r3.clone(), r2_moved.clone()]
    );
    assert_eq!(store.get_run(&r2_id).unwrap(), Some(r2_moved));

    // Moving it back appends it after r1, it does not restore the old slot.
    store.upsert_run(r2.clone()).unwrap();
    assert_eq!(
        store.list_runs(&s1_id).unwrap(),
        vec![r1_updated.clone(), r2.clone()]
    );
    assert_eq!(store.list_runs(&s2_id).unwrap(), vec![r3.clone()]);

    // A brand-new run appends at the end.
    let r4 = Run::new(s1_id.clone(), None);
    let r4_id = r4.id.clone();
    store.upsert_run(r4.clone()).unwrap();
    assert_eq!(store.list_runs(&s1_id).unwrap(), vec![r1_updated, r2, r4]);

    drop(store);
    let store = RedbStore::open(dir.db()).unwrap();
    assert_eq!(
        store
            .list_runs(&s1_id)
            .unwrap()
            .into_iter()
            .map(|run| run.id)
            .collect::<Vec<_>>(),
        vec![r1_id, r2_id, r4_id]
    );
    assert_eq!(
        store
            .list_runs(&s2_id)
            .unwrap()
            .into_iter()
            .map(|run| run.id)
            .collect::<Vec<_>>(),
        vec![r3_id]
    );
    assert!(store
        .list_runs(&SessionId::from("sess_other"))
        .unwrap()
        .is_empty());
}

#[test]
fn message_order_is_transcript_order_and_upserts_or_moves_keep_it() {
    let dir = TestDir::new("message-order");
    let mut store = RedbStore::open(dir.db()).unwrap();
    let s1 = Session::new(None);
    let s1_id = s1.id.clone();
    let s2 = Session::new(None);
    let s2_id = s2.id.clone();
    store.upsert_session(s1).unwrap();
    store.upsert_session(s2).unwrap();

    let m1 = Message::user(s1_id.clone(), "first");
    let m2 = Message::assistant(s1_id.clone(), vec![Content::text("second")]);
    let m3 = Message::user(s2_id.clone(), "other session");
    store.upsert_message(m1.clone()).unwrap();
    store.upsert_message(m3.clone()).unwrap();
    store.upsert_message(m2.clone()).unwrap();
    assert_eq!(
        store.list_messages(&s1_id).unwrap(),
        vec![m1.clone(), m2.clone()]
    );
    assert_eq!(store.list_messages(&s2_id).unwrap(), vec![m3.clone()]);

    // Editing in place keeps the transcript position and does not duplicate.
    let mut m1_edited = m1.clone();
    m1_edited.content = vec![Content::text("first (edited)")];
    store.upsert_message(m1_edited.clone()).unwrap();
    assert_eq!(
        store.list_messages(&s1_id).unwrap(),
        vec![m1_edited.clone(), m2.clone()]
    );
    assert_eq!(store.get_message(&m1.id).unwrap(), Some(m1_edited.clone()));
    assert_eq!(store.list_messages(&s1_id).unwrap().len(), 2);

    // Moving m2 to s2 appends it after m3.
    let mut m2_moved = m2.clone();
    m2_moved.session_id = s2_id.clone();
    store.upsert_message(m2_moved.clone()).unwrap();
    assert_eq!(
        store.list_messages(&s1_id).unwrap(),
        vec![m1_edited.clone()]
    );
    assert_eq!(
        store.list_messages(&s2_id).unwrap(),
        vec![m3.clone(), m2_moved.clone()]
    );

    drop(store);
    let store = RedbStore::open(dir.db()).unwrap();
    assert_eq!(store.list_messages(&s1_id).unwrap(), vec![m1_edited]);
    assert_eq!(store.list_messages(&s2_id).unwrap(), vec![m3, m2_moved]);
    assert!(store
        .list_messages(&SessionId::from("sess_other"))
        .unwrap()
        .is_empty());
}

#[test]
fn events_are_sequenced_per_run_and_survive_reopen() {
    let dir = TestDir::new("events");
    let path = dir.db();
    let mut store = RedbStore::open(&path).unwrap();
    let session = SessionId::from("sess_events");
    let run_a = RunId::from("run_a");
    let run_b = RunId::from("run_b");

    assert!(store.list_events(&run_a).unwrap().is_empty());
    assert!(store.list_events_since(&run_a, 0).unwrap().is_empty());

    let before = now_unix_millis();
    let first = store.append_event(started(&run_a, &session)).unwrap();
    assert_eq!(first.seq, 1);
    assert!(first.at_ms >= before);
    let second = store.append_event(delta(&run_a, "a")).unwrap();
    assert_eq!(second.seq, 2);
    let other_first = store.append_event(delta(&run_b, "b")).unwrap();
    assert_eq!(other_first.seq, 1);
    let third = store.append_event(delta(&run_a, "c")).unwrap();
    assert_eq!(third.seq, 3);
    let last = store.append_event(finished(&run_a)).unwrap();
    assert_eq!(last.seq, 4);
    let other_second = store.append_event(finished(&run_b)).unwrap();
    assert_eq!(other_second.seq, 2);
    assert!(last.at_ms >= first.at_ms);
    assert!(second.at_ms >= first.at_ms);

    let events_a = store.list_events(&run_a).unwrap();
    assert_eq!(
        events_a,
        vec![first.clone(), second.clone(), third.clone(), last.clone()]
    );
    assert_eq!(
        events_a.iter().map(|record| record.seq).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(events_a[0].event, started(&run_a, &session));
    assert_eq!(events_a[1].event, delta(&run_a, "a"));
    assert_eq!(events_a[3].event, finished(&run_a));
    assert_eq!(store.list_events_since(&run_a, 0).unwrap(), events_a);
    assert_eq!(
        store.list_events_since(&run_a, 2).unwrap(),
        vec![third.clone(), last.clone()]
    );
    assert!(store.list_events_since(&run_a, 4).unwrap().is_empty());
    assert!(store.list_events_since(&run_a, 99).unwrap().is_empty());
    assert_eq!(
        store.list_events_since(&run_b, 1).unwrap(),
        vec![other_second.clone()]
    );
    assert_eq!(
        store.list_events(&run_b).unwrap(),
        vec![other_first.clone(), other_second.clone()]
    );
    assert!(store
        .list_events(&RunId::from("run_missing"))
        .unwrap()
        .is_empty());
    drop(store);

    let mut reopened = RedbStore::open(&path).unwrap();
    assert_eq!(reopened.list_events(&run_a).unwrap(), events_a);
    assert_eq!(
        reopened.list_events(&run_b).unwrap(),
        vec![other_first, other_second]
    );

    // Sequences continue after reopen instead of restarting.
    let fifth = reopened.append_event(delta(&run_a, "d")).unwrap();
    assert_eq!(fifth.seq, 5);
    let third_b = reopened.append_event(delta(&run_b, "e")).unwrap();
    assert_eq!(third_b.seq, 3);
    assert_eq!(reopened.list_events(&run_a).unwrap().len(), 5);
    assert_eq!(reopened.list_events(&run_a).unwrap().last().unwrap().seq, 5);
    assert_eq!(reopened.list_events(&run_b).unwrap().len(), 3);

    // Events never require the run or session to exist in the store.
    assert_eq!(reopened.get_run(&run_a).unwrap(), None);
    assert_eq!(reopened.get_session(&session).unwrap(), None);
}

#[test]
fn deleting_a_session_cascades_and_leaves_other_sessions_intact() {
    let dir = TestDir::new("cascade");
    let path = dir.db();
    let mut store = RedbStore::open(&path).unwrap();
    let s1 = Session::new(None).with_title("delete me");
    let s1_id = s1.id.clone();
    let s2 = Session::new(None).with_title("keep me");
    let s2_id = s2.id.clone();
    let s3 = Session::new(None).with_title("empty");
    let s3_id = s3.id.clone();
    for session in [&s1, &s2, &s3] {
        store.upsert_session(session.clone()).unwrap();
    }

    let r1 = Run::new(s1_id.clone(), None);
    let r1_id = r1.id.clone();
    let r2 = Run::new(s2_id.clone(), None);
    let r2_id = r2.id.clone();
    let m1 = Message::user(s1_id.clone(), "delete me");
    let m1_id = m1.id.clone();
    let m2 = Message::user(s2_id.clone(), "keep me");
    let m2_id = m2.id.clone();
    let m1_extra = Message::assistant(s1_id.clone(), vec![Content::text("also delete")]);
    for run in [&r1, &r2] {
        store.upsert_run(run.clone()).unwrap();
    }
    for message in [&m1, &m2, &m1_extra] {
        store.upsert_message(message.clone()).unwrap();
    }
    let e1a = store.append_event(started(&r1_id, &s1_id)).unwrap();
    let e1b = store.append_event(finished(&r1_id)).unwrap();
    let e2 = store.append_event(started(&r2_id, &s2_id)).unwrap();
    assert_eq!(
        store.list_events(&r1_id).unwrap(),
        vec![e1a, e1b],
        "precondition: r1 has two events"
    );

    assert!(store.delete_session(&s1_id).unwrap());
    assert!(!store.delete_session(&s1_id).unwrap());

    assert_eq!(store.get_session(&s1_id).unwrap(), None);
    assert_eq!(store.list_sessions().unwrap().len(), 2);
    assert!(store
        .list_sessions()
        .unwrap()
        .iter()
        .all(|session| session.id != s1_id));
    assert_eq!(store.get_run(&r1_id).unwrap(), None);
    assert!(store.list_runs(&s1_id).unwrap().is_empty());
    assert_eq!(store.get_message(&m1_id).unwrap(), None);
    assert_eq!(store.get_message(&m1_extra.id).unwrap(), None);
    assert!(store.list_messages(&s1_id).unwrap().is_empty());
    assert!(store.list_events(&r1_id).unwrap().is_empty());
    assert!(store.list_events_since(&r1_id, 0).unwrap().is_empty());

    // The other session and all of its data are untouched.
    assert_eq!(store.get_session(&s2_id).unwrap(), Some(s2.clone()));
    assert_eq!(store.get_run(&r2_id).unwrap(), Some(r2.clone()));
    assert_eq!(store.list_runs(&s2_id).unwrap(), vec![r2.clone()]);
    assert_eq!(store.get_message(&m2_id).unwrap(), Some(m2.clone()));
    assert_eq!(store.list_messages(&s2_id).unwrap(), vec![m2.clone()]);
    assert_eq!(store.list_events(&r2_id).unwrap(), vec![e2.clone()]);

    // A session without runs or messages deletes trivially.
    assert!(store.delete_session(&s3_id).unwrap());
    assert_eq!(store.get_session(&s3_id).unwrap(), None);

    drop(store);
    let mut reopened = RedbStore::open(&path).unwrap();
    assert_eq!(reopened.list_sessions().unwrap(), vec![s2.clone()]);
    assert!(reopened.list_events(&r1_id).unwrap().is_empty());
    assert_eq!(reopened.get_run(&r1_id).unwrap(), None);
    assert_eq!(reopened.get_message(&m1_id).unwrap(), None);
    assert_eq!(reopened.list_events(&r2_id).unwrap(), vec![e2]);
    // Deleting again after reopen still reports "not found" and changes nothing.
    assert!(!reopened.delete_session(&s1_id).unwrap());
    // The session and its data remain usable for new records.
    let r2_next = Run::new(s2_id.clone(), None);
    let r2_next_id = r2_next.id.clone();
    reopened.upsert_run(r2_next.clone()).unwrap();
    assert_eq!(
        reopened.get_run(&r2_next_id).unwrap(),
        Some(r2_next.clone())
    );
    assert_eq!(reopened.list_runs(&s2_id).unwrap(), vec![r2, r2_next]);
    // No stale event state remains for the deleted run: a fresh append starts at 1.
    let fresh = reopened.append_event(started(&r1_id, &s1_id)).unwrap();
    assert_eq!(fresh.seq, 1);
}

#[test]
fn search_messages_is_case_insensitive_newest_first_and_bounded() {
    let dir = TestDir::new("search");
    let path = dir.db();
    let mut store = RedbStore::open(&path).unwrap();
    let session = Session::new(None);
    let session_id = session.id.clone();
    store.upsert_session(session).unwrap();

    let mut old_text = Message::user(session_id.clone(), "Alpha beta");
    old_text.created_at_ms = 100;
    old_text.id = MessageId::from("msg_old");
    let mut tool_result = Message::tool_result(
        session_id.clone(),
        ToolCallId::from("call_1"),
        "Command failed: ALPHA not found",
        true,
    );
    tool_result.created_at_ms = 200;
    tool_result.id = MessageId::from("msg_tool_result");
    let mut tool_call = Message::assistant(
        session_id.clone(),
        vec![Content::tool_call(
            ToolCallId::from("call_2"),
            "read_file",
            serde_json::json!({"path": "alpha.txt"}),
        )],
    );
    tool_call.created_at_ms = 250;
    tool_call.id = MessageId::from("msg_tool_call");
    let mut mid_text = Message::assistant(
        session_id.clone(),
        vec![Content::text("The ALPHA value is set.")],
    );
    mid_text.created_at_ms = 300;
    mid_text.id = MessageId::from("msg_mid");
    let mut unrelated = Message::user(session_id.clone(), "delta only");
    unrelated.created_at_ms = 400;
    unrelated.id = MessageId::from("msg_unrelated");

    // Insert in an order unrelated to creation time.
    for message in [&unrelated, &old_text, &mid_text, &tool_result, &tool_call] {
        store.upsert_message(message.clone()).unwrap();
    }

    let ids = |messages: Vec<Message>| -> Vec<MessageId> {
        messages.into_iter().map(|message| message.id).collect()
    };
    let hits = store.search_messages("alpha").unwrap();
    assert_eq!(
        hits,
        vec![
            mid_text.clone(),
            tool_call.clone(),
            tool_result.clone(),
            old_text.clone()
        ]
    );
    // Matching is case-insensitive.
    assert_eq!(store.search_messages("ALPHA").unwrap(), hits);
    // An unrelated message is not returned.
    assert!(!hits.iter().any(|message| message.id == unrelated.id));
    // The explicit cap keeps the newest matches.
    assert_eq!(
        ids(store.search_messages_bounded("alpha", 2).unwrap()),
        vec![MessageId::from("msg_mid"), MessageId::from("msg_tool_call")]
    );
    assert_eq!(
        ids(store.search_messages_bounded("alpha", 1).unwrap()),
        vec![MessageId::from("msg_mid")]
    );
    // Non-text payloads are searchable too.
    assert_eq!(
        ids(store.search_messages("read_file").unwrap()),
        vec![MessageId::from("msg_tool_call")]
    );
    assert_eq!(
        ids(store.search_messages("command failed").unwrap()),
        vec![MessageId::from("msg_tool_result")]
    );
    assert_eq!(
        ids(store.search_messages("alpha.txt").unwrap()),
        vec![MessageId::from("msg_tool_call")]
    );
    // Empty query, zero limit and no match all return nothing.
    assert!(store.search_messages("").unwrap().is_empty());
    assert!(store.search_messages_bounded("", 10).unwrap().is_empty());
    assert!(store
        .search_messages_bounded("alpha", 0)
        .unwrap()
        .is_empty());
    assert!(store.search_messages("no-such-token").unwrap().is_empty());
    drop(store);
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(store.search_messages("alpha").unwrap(), hits);
    assert_eq!(
        ids(store.search_messages_bounded("alpha", 2).unwrap()),
        vec![MessageId::from("msg_mid"), MessageId::from("msg_tool_call")]
    );
}

#[test]
fn missing_parent_directory_and_directory_paths_are_errors() {
    let dir = TestDir::new("bad-paths");

    let missing_parent = dir
        .path
        .join("no-such-parent")
        .join("nested")
        .join("store.redb");
    let error = RedbStore::open(&missing_parent).unwrap_err();
    match &error {
        AgentError::Io { context, .. } => assert_eq!(context, "opening store"),
        other => panic!("expected an I/O error for a missing parent, got {other:?}"),
    }
    assert!(!missing_parent.exists());
    assert!(!missing_parent.parent().unwrap().exists());

    let directory_path = dir.join("a-directory");
    std::fs::create_dir_all(&directory_path).unwrap();
    let error = RedbStore::open(&directory_path).unwrap_err();
    match &error {
        AgentError::Io { context, .. } => assert_eq!(context, "opening store"),
        other => panic!("expected an I/O error for a directory path, got {other:?}"),
    }
}

#[test]
fn corrupted_database_file_is_reported_as_an_error() {
    let dir = TestDir::new("corrupt");
    let path = dir.db();
    // Not a redb file at all.
    let garbage: Vec<u8> = b"this is definitely not a redb database "
        .iter()
        .copied()
        .cycle()
        .take(16 * 1024)
        .collect();
    std::fs::write(&path, &garbage).unwrap();

    let error = RedbStore::open(&path).unwrap_err();
    match &error {
        AgentError::Io { context, .. } => assert_eq!(context, "opening store"),
        other => panic!("expected an I/O error for a corrupted file, got {other:?}"),
    }
    // The failed open leaves no partial state behind: it still fails identically.
    let error = RedbStore::open(&path).unwrap_err();
    match &error {
        AgentError::Io { context, .. } => assert_eq!(context, "opening store"),
        other => panic!("expected an I/O error on the second open, got {other:?}"),
    }
}

#[test]
fn database_is_locked_while_open_and_reusable_after_drop_or_close() {
    let dir = TestDir::new("lock");
    let path = dir.db();
    let mut first = RedbStore::open(&path).unwrap();
    let session = Session::new(None);
    let session_id = session.id.clone();
    first.upsert_session(session.clone()).unwrap();

    // The store holds no open transactions between calls, but the database file
    // itself is exclusively owned while this handle is alive.
    let second = RedbStore::open(&path);
    let error = second.expect_err("a second open while the store is alive must fail");
    match &error {
        AgentError::Io { context, .. } => assert_eq!(context, "opening store"),
        other => panic!("expected an I/O error for an already-open database, got {other:?}"),
    }
    // The failed second open must not disturb the first handle.
    assert_eq!(
        first.get_session(&session_id).unwrap(),
        Some(session.clone())
    );

    // Dropping the handle releases the lock and committed data is visible.
    drop(first);
    let reopened = RedbStore::open(&path).unwrap();
    assert_eq!(
        reopened.get_session(&session_id).unwrap(),
        Some(session.clone())
    );

    // An explicit close releases the lock as well.
    reopened.close().unwrap();
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(store.get_session(&session_id).unwrap(), Some(session));
}

#[test]
fn store_is_object_safe_send_sync_and_meets_the_traits() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<RedbStore>();

    let dir = TestDir::new("object-safety");
    let mut store = RedbStore::open(dir.db()).unwrap();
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
        assert_eq!(event_store.list_events_since(&run_id, 0).unwrap().len(), 1);
    }
    // Shared reads work through trait objects too.
    {
        let reader: &dyn SessionStore = &store;
        assert_eq!(reader.list_sessions().unwrap().len(), 1);
        assert_eq!(reader.list_runs(&session_id).unwrap().len(), 1);
        assert_eq!(reader.list_messages(&session_id).unwrap().len(), 1);
    }
    {
        let reader: &dyn EventStore = &store;
        assert_eq!(reader.list_events(&run_id).unwrap().len(), 1);
        assert_eq!(reader.list_events_since(&run_id, 0).unwrap().len(), 1);
    }
}

#[test]
fn concurrent_readers_and_mutex_guarded_writers_are_safe() {
    let dir = TestDir::new("concurrency");
    let path = dir.db();
    let mut store = RedbStore::open(&path).unwrap();
    let session = Session::new(None);
    let session_id = session.id.clone();
    store.upsert_session(session).unwrap();
    let run = Run::new(session_id.clone(), None);
    let run_id = run.id.clone();
    store.upsert_run(run).unwrap();
    for chunk in 0..3 {
        store
            .append_event(delta(&run_id, &format!("chunk-{chunk}")))
            .unwrap();
    }

    // Several reader threads share `&RedbStore`.
    let store = Arc::new(store);
    let mut readers = Vec::new();
    for _ in 0..4 {
        let store = Arc::clone(&store);
        let run_id = run_id.clone();
        let session_id = session_id.clone();
        readers.push(std::thread::spawn(move || {
            for _ in 0..25 {
                assert_eq!(store.list_events(&run_id).unwrap().len(), 3);
                assert_eq!(store.list_events_since(&run_id, 1).unwrap().len(), 2);
                assert_eq!(store.list_runs(&session_id).unwrap().len(), 1);
                assert_eq!(store.list_sessions().unwrap().len(), 1);
            }
        }));
    }
    for reader in readers {
        reader.join().unwrap();
    }
    drop(store);

    // Writers need `&mut`, so they serialize behind a Mutex, as the runtime does.
    let store = Arc::new(Mutex::new(RedbStore::open(&path).unwrap()));
    let mut writers = Vec::new();
    for writer in 0..4 {
        let store = Arc::clone(&store);
        let session_id = session_id.clone();
        writers.push(std::thread::spawn(move || {
            let run = Run::new(session_id, None);
            let run_id = run.id.clone();
            store.lock().unwrap().upsert_run(run).unwrap();
            for index in 0..4 {
                store
                    .lock()
                    .unwrap()
                    .append_event(delta(&run_id, &format!("w{writer}-{index}")))
                    .unwrap();
            }
            run_id
        }));
    }
    let writer_runs: Vec<RunId> = writers
        .into_iter()
        .map(|writer| writer.join().unwrap())
        .collect();
    let store = Arc::try_unwrap(store).unwrap().into_inner().unwrap();

    assert_eq!(store.list_runs(&session_id).unwrap().len(), 5);
    assert_eq!(store.list_events(&run_id).unwrap().len(), 3);
    for writer_run in writer_runs {
        let events = store.list_events(&writer_run).unwrap();
        assert_eq!(
            events.iter().map(|record| record.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
    }
}
