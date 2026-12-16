//! Persistent session/event store for the Realwor desktop agent.
//!
//! [`RedbStore`] is a durable implementation of the [`SessionStore`] and
//! [`EventStore`] contracts from `realwor-agent-core`, backed by
//! [redb](https://crates.io/crates/redb), a pure-Rust embedded ACID database.
//! It stores the same records as the in-memory store, serialized as JSON, in a
//! single database file, and preserves session ordering, per-session run and
//! message insertion order, and per-run event sequence numbers across process
//! restarts.
//!
//! # Opening and closing
//!
//! [`RedbStore::open`] (and its alias [`RedbStore::new`]) creates the file and
//! all tables on first use and opens the existing data on later calls. The
//! parent directory must already exist; an invalid or unwritable path, a
//! corrupted file, or a file that is already open in another [`RedbStore`]
//! handle is reported as an [`AgentError::Io`] with the context `"opening
//! store"`. No path is ever created implicitly outside the database file.
//!
//! The store owns the redb [`Database`]. Dropping it flushes and releases the
//! database (the file lock included), so a later `open` on the same path sees
//! every committed write. [`RedbStore::close`] is the fallible, explicit
//! alternative. No transactions are held between calls, and the store never
//! leaks a write transaction or a lock on an error path.
//!
//! # Transactions and durability
//!
//! Every mutating trait method is exactly one redb write transaction, and every
//! read method runs in a redb read transaction. Write transactions are
//! committed with [`redb::Durability::Immediate`] (redb's default), so a
//! successful return means the change is durable on disk; a failed operation is
//! rolled back by dropping the transaction, leaving no partial writes. Each
//! operation is atomic (for example, appending an event writes the sequence
//! number and the record together, and deleting a session removes the session,
//! its runs, messages and events, and the order indexes in one commit).
//!
//! Writes require `&mut self` as the traits specify, so the store needs no
//! internal locking; wrap it in a `Mutex` (or own it on one worker thread) to
//! share it. `&RedbStore` read methods can be called concurrently from several
//! threads. `RedbStore` is `Send + Sync`.
//!
//! # Ordering and identifiers
//!
//! * Sessions are id-keyed and listed by `(created_at_ms, id)`, matching
//!   [`InMemoryStore`](realwor_agent_core::InMemoryStore).
//! * Each run and message gets a monotonically increasing insertion order from
//!   a counter stored in the `meta` table. Run and message records keep their
//!   order when re-upserted into the same session, and are appended to the new
//!   session's order when moved to a different one, again matching the
//!   in-memory store. `list_runs` / `list_messages` return records in that
//!   order.
//! * Events are keyed by `(run_id, seq)`; `append_event` reads the highest
//!   sequence for the run, writes `seq + 1`, fills in `at_ms` with
//!   [`now_unix_millis`], and returns the
//!   stored record. Sequence numbers start at 1 per run and are independent of
//!   other runs. Events do not require the run or session to exist, matching
//!   the in-memory store.
//!
//! # Schema
//!
//! All tables use `redb`'s typed table definitions. Keys are strings or
//! `(session_or_run_id, order_or_seq)` tuples; values are JSON bytes encoded
//! with `serde_json` (or a `u64` counter in `meta`). The database is therefore
//! not opaque, and records are decoded strictly: a record that no longer
//! matches the JSON shape is reported as [`AgentError::Serialization`] rather
//! than silently skipped.
//!
//! * `sessions`: `session_id -> Session`
//! * `runs`: `run_id -> RunRecord { order, run }`
//! * `runs_by_session`: `(session_id, order) -> run_id`
//! * `messages`: `message_id -> MessageRecord { order, message }`
//! * `messages_by_session`: `(session_id, order) -> message_id`
//! * `events`: `(run_id, seq) -> EventRecord`
//! * `meta`: `"next_order" -> u64` (next insertion order to hand out)
//!
//! # Searching messages
//!
//! [`RedbStore::search_messages`] and [`RedbStore::search_messages_bounded`]
//! are **not** backed by an inverted/full-text index. They are a linear scan
//! over every stored message (cost proportional to total stored message
//! bytes), matching the query as a case-insensitive substring against text
//! blocks, tool-result content, tool-call names and serialized tool-call
//! arguments. Results are ordered newest first by `(created_at_ms, message id)`
//! and capped at [`DEFAULT_SEARCH_LIMIT`] or at the caller's `limit`. An empty
//! query returns no results. A Tantivy-style index was deliberately left out
//! of this crate to keep the dependency tree small and the persistence format
//! simple.
//!
//! # Limitations
//!
//! * The store uses redb's default exclusive-writer concurrency mode: one
//!   process (and one live [`RedbStore`]) owns the database at a time.
//! * There are no schema migrations beyond creating missing tables on open;
//!   the JSON records must remain compatible with the versions of the core
//!   types that wrote them.
//! * Ordering counters are global `u64`s and are never reused; wrapping is
//!   reported as an [`AgentError::InvalidInput`] (not realistic in practice).
//! * Record `seq`/`at_ms` are filled in by the store itself; there is no
//!   public "append at this timestamp" variant (unlike `InMemoryStore`).

use std::io;
use std::path::{Path, PathBuf};

use realwor_agent_core::{
    now_unix_millis, AgentError, AgentEvent, Content, EventRecord, EventStore, Message, MessageId,
    Run, RunId, Session, SessionId, SessionStore,
};
use redb::{
    Database, Durability, ReadableDatabase, ReadableTable, TableDefinition, WriteTransaction,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Maximum number of messages returned by [`RedbStore::search_messages`].
pub const DEFAULT_SEARCH_LIMIT: usize = 50;

/// All sessions, keyed by session id. Listed by sorting on
/// `(created_at_ms, id)`.
const SESSIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("sessions");

/// Runs keyed by run id. The value is a [`RunRecord`] (the run plus its
/// insertion order).
const RUNS: TableDefinition<&str, &[u8]> = TableDefinition::new("runs");

/// Session-scoped run order: `(session_id, order) -> run_id`.
const RUNS_BY_SESSION: TableDefinition<(&str, u64), &str> = TableDefinition::new("runs_by_session");

/// Messages keyed by message id. The value is a [`MessageRecord`] (the message
/// plus its insertion order).
const MESSAGES: TableDefinition<&str, &[u8]> = TableDefinition::new("messages");

/// Session-scoped transcript order: `(session_id, order) -> message_id`.
const MESSAGES_BY_SESSION: TableDefinition<(&str, u64), &str> =
    TableDefinition::new("messages_by_session");

/// Event stream keyed by `(run_id, seq)`; the value is an [`EventRecord`].
const EVENTS: TableDefinition<(&str, u64), &[u8]> = TableDefinition::new("events");

/// Small metadata table holding the next insertion order to hand out.
const META: TableDefinition<&str, u64> = TableDefinition::new("meta");

/// Key in [`META`] for the next insertion order.
const NEXT_ORDER_KEY: &str = "next_order";

/// Persisted run plus its position in the owning session's run list.
#[derive(Debug, Serialize, Deserialize)]
struct RunRecord {
    order: u64,
    run: Run,
}

/// Persisted message plus its position in the owning session's transcript.
#[derive(Debug, Serialize, Deserialize)]
struct MessageRecord {
    order: u64,
    message: Message,
}

/// Turn a backend (redb) failure into an [`AgentError`] that keeps the original
/// error in its `source` chain.
fn backend(context: &str, error: impl std::error::Error + Send + Sync + 'static) -> AgentError {
    AgentError::io(context, io::Error::other(error))
}

/// Encode a stored record as compact JSON.
fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, AgentError> {
    Ok(serde_json::to_vec(value)?)
}

/// Decode a stored record from JSON. A mismatch is reported as
/// [`AgentError::Serialization`].
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, AgentError> {
    Ok(serde_json::from_slice(bytes)?)
}

/// Reserve the next global insertion order inside `write`.
///
/// The counter lives in the `meta` table, so orders are never reused even if
/// records are removed or moved between sessions.
fn allocate_order(write: &WriteTransaction) -> Result<u64, AgentError> {
    const CTX: &str = "allocating insertion order";
    let mut meta = write
        .open_table(META)
        .map_err(|error| backend(CTX, error))?;
    let order = meta
        .get(NEXT_ORDER_KEY)
        .map_err(|error| backend(CTX, error))?
        .map(|guard| guard.value())
        .unwrap_or(1);
    let following = order.checked_add(1).ok_or_else(|| {
        AgentError::InvalidInput("storage insertion order counter overflowed".into())
    })?;
    meta.insert(NEXT_ORDER_KEY, following)
        .map_err(|error| backend(CTX, error))?;
    Ok(order)
}

/// Whether `message` contains `needle` (already lowercased) in any searchable
/// text: text blocks, tool-result content, tool-call names, or serialized
/// tool-call arguments.
fn message_matches(message: &Message, needle: &str) -> bool {
    message.content.iter().any(|block| match block {
        Content::Text { text } => text.to_lowercase().contains(needle),
        Content::ToolCall {
            name, arguments, ..
        } => {
            name.to_lowercase().contains(needle)
                || arguments.to_string().to_lowercase().contains(needle)
        }
        Content::ToolResult { content, .. } => content.to_lowercase().contains(needle),
    })
}

/// Durable, redb-backed implementation of the core storage contracts.
///
/// See the [crate documentation](crate) for the persistence model, ordering
/// guarantees and limitations. Use [`RedbStore::open`] (or its alias
/// [`RedbStore::new`]) to create or reopen a store.
#[derive(Debug)]
pub struct RedbStore {
    db: Database,
    path: PathBuf,
}

impl RedbStore {
    /// Open the database at `path`, creating the file and all tables if they do
    /// not exist yet.
    ///
    /// An existing database is opened and its records are preserved exactly.
    /// The parent directory must already exist. Failures (missing parent,
    /// path that is a directory, corrupted file, database already open) are
    /// returned as [`AgentError::Io`] with the context `"opening store"`; the
    /// database handle is not leaked in that case.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AgentError> {
        let path = path.as_ref();
        const CTX: &str = "opening store";

        let db = Database::create(path).map_err(|error| backend(CTX, error))?;
        initialize_tables(&db)?;
        Ok(Self {
            db,
            path: path.to_path_buf(),
        })
    }

    /// Alias for [`RedbStore::open`]: open the store at `path`, creating it on
    /// first use. Existing data is preserved, never overwritten.
    pub fn new(path: impl AsRef<Path>) -> Result<Self, AgentError> {
        Self::open(path)
    }

    /// The path this store was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Close the database explicitly and surface a close error.
    ///
    /// Dropping the store also closes the database, but ignores close errors;
    /// use this when the result matters. After this returns, the same path can
    /// be opened again.
    pub fn close(self) -> Result<(), AgentError> {
        self.db
            .close()
            .map_err(|error| backend("closing store", error))
    }

    /// Begin a write transaction that is durable when committed.
    fn begin_write(&self, context: &str) -> Result<WriteTransaction, AgentError> {
        let mut write = self
            .db
            .begin_write()
            .map_err(|error| backend(context, error))?;
        // Explicit even though Immediate is redb's default: the contract is
        // that a successful mutating call is durable, not merely buffered.
        write
            .set_durability(Durability::Immediate)
            .map_err(|error| backend(context, error))?;
        Ok(write)
    }

    /// Search stored messages for a case-insensitive substring match.
    ///
    /// This is a **linear scan over all stored messages**, not a full-text
    /// index; see the [crate documentation](crate#searching-messages). Matches
    /// text blocks, tool-result content, tool-call names and serialized
    /// tool-call arguments. Hits are returned newest first by
    /// `(created_at_ms, message id)` and capped at [`DEFAULT_SEARCH_LIMIT`]. An
    /// empty query returns an empty list.
    pub fn search_messages(&self, query: &str) -> Result<Vec<Message>, AgentError> {
        self.search_messages_bounded(query, DEFAULT_SEARCH_LIMIT)
    }

    /// Like [`RedbStore::search_messages`], but with an explicit result cap.
    ///
    /// `limit == 0` returns an empty list. The scan itself still visits every
    /// stored message, so the limit bounds the returned results, not the work.
    pub fn search_messages_bounded(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Message>, AgentError> {
        const CTX: &str = "searching messages";
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let needle = query.to_lowercase();

        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read
            .open_table(MESSAGES)
            .map_err(|error| backend(CTX, error))?;
        let mut hits = Vec::new();
        for entry in table.iter().map_err(|error| backend(CTX, error))? {
            let (_key, value) = entry.map_err(|error| backend(CTX, error))?;
            let record: MessageRecord = decode(value.value())?;
            if message_matches(&record.message, &needle) {
                hits.push(record.message);
            }
        }
        // Newest first; the message id breaks ties deterministically.
        hits.sort_by(|left, right| {
            (right.created_at_ms, &right.id).cmp(&(left.created_at_ms, &left.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }
}

/// Create every table (if missing) and seed the order counter.
///
/// Runs in a single committed write transaction before the store is handed
/// out, so read methods can assume the tables exist.
fn initialize_tables(db: &Database) -> Result<(), AgentError> {
    const CTX: &str = "initializing store tables";
    let write = db.begin_write().map_err(|error| backend(CTX, error))?;
    {
        // Opening a table in a write transaction creates it when missing.
        write
            .open_table(SESSIONS)
            .map_err(|error| backend(CTX, error))?;
        write
            .open_table(RUNS)
            .map_err(|error| backend(CTX, error))?;
        write
            .open_table(RUNS_BY_SESSION)
            .map_err(|error| backend(CTX, error))?;
        write
            .open_table(MESSAGES)
            .map_err(|error| backend(CTX, error))?;
        write
            .open_table(MESSAGES_BY_SESSION)
            .map_err(|error| backend(CTX, error))?;
        write
            .open_table(EVENTS)
            .map_err(|error| backend(CTX, error))?;
        let mut meta = write
            .open_table(META)
            .map_err(|error| backend(CTX, error))?;
        if meta
            .get(NEXT_ORDER_KEY)
            .map_err(|error| backend(CTX, error))?
            .is_none()
        {
            meta.insert(NEXT_ORDER_KEY, 1)
                .map_err(|error| backend(CTX, error))?;
        }
    }
    write.commit().map_err(|error| backend(CTX, error))?;
    Ok(())
}

impl SessionStore for RedbStore {
    fn upsert_session(&mut self, session: Session) -> Result<(), AgentError> {
        const CTX: &str = "upserting session";
        let bytes = encode(&session)?;
        let write = self.begin_write(CTX)?;
        {
            let mut table = write
                .open_table(SESSIONS)
                .map_err(|error| backend(CTX, error))?;
            table
                .insert(session.id.as_str(), bytes.as_slice())
                .map_err(|error| backend(CTX, error))?;
        }
        write.commit().map_err(|error| backend(CTX, error))?;
        Ok(())
    }

    fn get_session(&self, id: &SessionId) -> Result<Option<Session>, AgentError> {
        const CTX: &str = "reading session";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read
            .open_table(SESSIONS)
            .map_err(|error| backend(CTX, error))?;
        let session = match table
            .get(id.as_str())
            .map_err(|error| backend(CTX, error))?
        {
            Some(value) => Some(decode(value.value())?),
            None => None,
        };
        Ok(session)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, AgentError> {
        const CTX: &str = "listing sessions";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read
            .open_table(SESSIONS)
            .map_err(|error| backend(CTX, error))?;
        let mut sessions = Vec::new();
        for entry in table.iter().map_err(|error| backend(CTX, error))? {
            let (_key, value) = entry.map_err(|error| backend(CTX, error))?;
            sessions.push(decode::<Session>(value.value())?);
        }
        // The trait orders sessions by creation time and then id, exactly as
        // InMemoryStore does.
        sessions.sort_by(|left, right| {
            (left.created_at_ms, &left.id).cmp(&(right.created_at_ms, &right.id))
        });
        Ok(sessions)
    }

    fn delete_session(&mut self, id: &SessionId) -> Result<bool, AgentError> {
        const CTX: &str = "deleting session";
        let write = self.begin_write(CTX)?;

        let existed = {
            let mut sessions = write
                .open_table(SESSIONS)
                .map_err(|error| backend(CTX, error))?;
            let removed = sessions
                .remove(id.as_str())
                .map_err(|error| backend(CTX, error))?;
            removed.is_some()
        };
        if !existed {
            write.abort().map_err(|error| backend(CTX, error))?;
            return Ok(false);
        }

        // Collect the session's runs and messages (plus their order slots)
        // before deleting anything; the indexes are the source of truth for
        // what belongs to the session, matching the in-memory implementation.
        let run_entries: Vec<(u64, RunId)> = {
            let index = write
                .open_table(RUNS_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            let mut entries = Vec::new();
            for entry in index
                .range((id.as_str(), 0u64)..=(id.as_str(), u64::MAX))
                .map_err(|error| backend(CTX, error))?
            {
                let (key, value) = entry.map_err(|error| backend(CTX, error))?;
                let (_, order) = key.value();
                entries.push((order, RunId::from(value.value())));
            }
            entries
        };
        let message_entries: Vec<(u64, MessageId)> = {
            let index = write
                .open_table(MESSAGES_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            let mut entries = Vec::new();
            for entry in index
                .range((id.as_str(), 0u64)..=(id.as_str(), u64::MAX))
                .map_err(|error| backend(CTX, error))?
            {
                let (key, value) = entry.map_err(|error| backend(CTX, error))?;
                let (_, order) = key.value();
                entries.push((order, MessageId::from(value.value())));
            }
            entries
        };

        {
            let mut runs = write
                .open_table(RUNS)
                .map_err(|error| backend(CTX, error))?;
            for (_, run_id) in &run_entries {
                runs.remove(run_id.as_str())
                    .map_err(|error| backend(CTX, error))?;
            }
        }
        {
            let mut events = write
                .open_table(EVENTS)
                .map_err(|error| backend(CTX, error))?;
            for (_, run_id) in &run_entries {
                let seqs: Vec<u64> = {
                    let mut seqs = Vec::new();
                    for entry in events
                        .range((run_id.as_str(), 0u64)..=(run_id.as_str(), u64::MAX))
                        .map_err(|error| backend(CTX, error))?
                    {
                        let (key, _value) = entry.map_err(|error| backend(CTX, error))?;
                        let (_, seq) = key.value();
                        seqs.push(seq);
                    }
                    seqs
                };
                for seq in seqs {
                    events
                        .remove((run_id.as_str(), seq))
                        .map_err(|error| backend(CTX, error))?;
                }
            }
        }
        {
            let mut index = write
                .open_table(RUNS_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            for (order, _) in &run_entries {
                index
                    .remove((id.as_str(), *order))
                    .map_err(|error| backend(CTX, error))?;
            }
        }
        {
            let mut messages = write
                .open_table(MESSAGES)
                .map_err(|error| backend(CTX, error))?;
            for (_, message_id) in &message_entries {
                messages
                    .remove(message_id.as_str())
                    .map_err(|error| backend(CTX, error))?;
            }
        }
        {
            let mut index = write
                .open_table(MESSAGES_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            for (order, _) in &message_entries {
                index
                    .remove((id.as_str(), *order))
                    .map_err(|error| backend(CTX, error))?;
            }
        }

        write.commit().map_err(|error| backend(CTX, error))?;
        Ok(true)
    }

    fn upsert_run(&mut self, run: Run) -> Result<(), AgentError> {
        const CTX: &str = "upserting run";
        let write = self.begin_write(CTX)?;

        let previous: Option<RunRecord> = {
            let table = write
                .open_table(RUNS)
                .map_err(|error| backend(CTX, error))?;
            let previous = match table
                .get(run.id.as_str())
                .map_err(|error| backend(CTX, error))?
            {
                Some(value) => Some(decode(value.value())?),
                None => None,
            };
            previous
        };

        // Re-upserting into the same session keeps the run's original slot;
        // moving it to another session appends it to that session's list,
        // mirroring InMemoryStore.
        let (order, moved_from) = match &previous {
            Some(record) if record.run.session_id == run.session_id => (record.order, None),
            Some(record) => (
                allocate_order(&write)?,
                Some((record.run.session_id.clone(), record.order)),
            ),
            None => (allocate_order(&write)?, None),
        };

        if let Some((old_session_id, old_order)) = moved_from {
            let mut index = write
                .open_table(RUNS_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            index
                .remove((old_session_id.as_str(), old_order))
                .map_err(|error| backend(CTX, error))?;
        }
        {
            let mut index = write
                .open_table(RUNS_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            index
                .insert((run.session_id.as_str(), order), run.id.as_str())
                .map_err(|error| backend(CTX, error))?;
        }
        {
            let record = RunRecord { order, run };
            let bytes = encode(&record)?;
            let mut table = write
                .open_table(RUNS)
                .map_err(|error| backend(CTX, error))?;
            table
                .insert(record.run.id.as_str(), bytes.as_slice())
                .map_err(|error| backend(CTX, error))?;
        }

        write.commit().map_err(|error| backend(CTX, error))?;
        Ok(())
    }

    fn get_run(&self, id: &RunId) -> Result<Option<Run>, AgentError> {
        const CTX: &str = "reading run";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read.open_table(RUNS).map_err(|error| backend(CTX, error))?;
        let run = match table
            .get(id.as_str())
            .map_err(|error| backend(CTX, error))?
        {
            Some(value) => Some(decode::<RunRecord>(value.value())?.run),
            None => None,
        };
        Ok(run)
    }

    fn list_runs(&self, session_id: &SessionId) -> Result<Vec<Run>, AgentError> {
        const CTX: &str = "listing runs";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let index = read
            .open_table(RUNS_BY_SESSION)
            .map_err(|error| backend(CTX, error))?;
        let runs = read.open_table(RUNS).map_err(|error| backend(CTX, error))?;
        let mut ordered = Vec::new();
        for entry in index
            .range((session_id.as_str(), 0u64)..=(session_id.as_str(), u64::MAX))
            .map_err(|error| backend(CTX, error))?
        {
            let (_key, value) = entry.map_err(|error| backend(CTX, error))?;
            let run_id = value.value();
            if let Some(record) = runs.get(run_id).map_err(|error| backend(CTX, error))? {
                ordered.push(decode::<RunRecord>(record.value())?.run);
            }
        }
        Ok(ordered)
    }

    fn upsert_message(&mut self, message: Message) -> Result<(), AgentError> {
        const CTX: &str = "upserting message";
        let write = self.begin_write(CTX)?;

        let previous: Option<MessageRecord> = {
            let table = write
                .open_table(MESSAGES)
                .map_err(|error| backend(CTX, error))?;
            let previous = match table
                .get(message.id.as_str())
                .map_err(|error| backend(CTX, error))?
            {
                Some(value) => Some(decode(value.value())?),
                None => None,
            };
            previous
        };

        // Same rule as runs: an edit keeps the transcript position; moving a
        // message to another session appends it there.
        let (order, moved_from) = match &previous {
            Some(record) if record.message.session_id == message.session_id => (record.order, None),
            Some(record) => (
                allocate_order(&write)?,
                Some((record.message.session_id.clone(), record.order)),
            ),
            None => (allocate_order(&write)?, None),
        };

        if let Some((old_session_id, old_order)) = moved_from {
            let mut index = write
                .open_table(MESSAGES_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            index
                .remove((old_session_id.as_str(), old_order))
                .map_err(|error| backend(CTX, error))?;
        }
        {
            let mut index = write
                .open_table(MESSAGES_BY_SESSION)
                .map_err(|error| backend(CTX, error))?;
            index
                .insert((message.session_id.as_str(), order), message.id.as_str())
                .map_err(|error| backend(CTX, error))?;
        }
        {
            let record = MessageRecord { order, message };
            let bytes = encode(&record)?;
            let mut table = write
                .open_table(MESSAGES)
                .map_err(|error| backend(CTX, error))?;
            table
                .insert(record.message.id.as_str(), bytes.as_slice())
                .map_err(|error| backend(CTX, error))?;
        }

        write.commit().map_err(|error| backend(CTX, error))?;
        Ok(())
    }

    fn get_message(&self, id: &MessageId) -> Result<Option<Message>, AgentError> {
        const CTX: &str = "reading message";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read
            .open_table(MESSAGES)
            .map_err(|error| backend(CTX, error))?;
        let message = match table
            .get(id.as_str())
            .map_err(|error| backend(CTX, error))?
        {
            Some(value) => Some(decode::<MessageRecord>(value.value())?.message),
            None => None,
        };
        Ok(message)
    }

    fn list_messages(&self, session_id: &SessionId) -> Result<Vec<Message>, AgentError> {
        const CTX: &str = "listing messages";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let index = read
            .open_table(MESSAGES_BY_SESSION)
            .map_err(|error| backend(CTX, error))?;
        let messages = read
            .open_table(MESSAGES)
            .map_err(|error| backend(CTX, error))?;
        let mut ordered = Vec::new();
        for entry in index
            .range((session_id.as_str(), 0u64)..=(session_id.as_str(), u64::MAX))
            .map_err(|error| backend(CTX, error))?
        {
            let (_key, value) = entry.map_err(|error| backend(CTX, error))?;
            let message_id = value.value();
            if let Some(record) = messages
                .get(message_id)
                .map_err(|error| backend(CTX, error))?
            {
                ordered.push(decode::<MessageRecord>(record.value())?.message);
            }
        }
        Ok(ordered)
    }
}

impl EventStore for RedbStore {
    fn append_event(&mut self, event: AgentEvent) -> Result<EventRecord, AgentError> {
        const CTX: &str = "appending event";
        let run_id = event.run_id().clone();
        let write = self.begin_write(CTX)?;

        // The highest existing sequence for this run defines the next one,
        // turning the per-run stream into a contiguous 1-based sequence.
        let seq = {
            let table = write
                .open_table(EVENTS)
                .map_err(|error| backend(CTX, error))?;
            let last = table
                .range((run_id.as_str(), 0u64)..=(run_id.as_str(), u64::MAX))
                .map_err(|error| backend(CTX, error))?
                .next_back();
            match last {
                Some(entry) => {
                    let (key, _value) = entry.map_err(|error| backend(CTX, error))?;
                    let (_, last_seq) = key.value();
                    last_seq.checked_add(1).ok_or_else(|| {
                        AgentError::InvalidInput("event sequence number overflowed".into())
                    })?
                }
                None => 1,
            }
        };

        let record = EventRecord {
            seq,
            at_ms: now_unix_millis(),
            event,
        };
        let bytes = encode(&record)?;
        {
            let mut table = write
                .open_table(EVENTS)
                .map_err(|error| backend(CTX, error))?;
            table
                .insert((run_id.as_str(), seq), bytes.as_slice())
                .map_err(|error| backend(CTX, error))?;
        }
        write.commit().map_err(|error| backend(CTX, error))?;
        Ok(record)
    }

    fn list_events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, AgentError> {
        self.events_from(run_id, 1)
    }

    fn list_events_since(
        &self,
        run_id: &RunId,
        after_seq: u64,
    ) -> Result<Vec<EventRecord>, AgentError> {
        let Some(start) = after_seq.checked_add(1) else {
            return Ok(Vec::new());
        };
        self.events_from(run_id, start)
    }
}

impl RedbStore {
    /// Collect a run's events with `seq >= start_seq`, ordered by sequence.
    ///
    /// Sequence numbers start at 1, so `start_seq = 1` is the whole stream.
    fn events_from(&self, run_id: &RunId, start_seq: u64) -> Result<Vec<EventRecord>, AgentError> {
        const CTX: &str = "listing events";
        let read = self.db.begin_read().map_err(|error| backend(CTX, error))?;
        let table = read
            .open_table(EVENTS)
            .map_err(|error| backend(CTX, error))?;
        let mut events = Vec::new();
        for entry in table
            .range((run_id.as_str(), start_seq)..=(run_id.as_str(), u64::MAX))
            .map_err(|error| backend(CTX, error))?
        {
            let (_key, value) = entry.map_err(|error| backend(CTX, error))?;
            events.push(decode::<EventRecord>(value.value())?);
        }
        Ok(events)
    }
}
