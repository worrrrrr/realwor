//! The agent execution loop.
//!
//! [`AgentRuntime::run`] drives one run from a [`RunSpec`]: it builds the
//! [`ChatRequest`], streams the provider response, executes requested tools
//! after permission checks, feeds the results back into the transcript and
//! repeats until the model stops asking for tools, the step limit is reached or
//! the run is cancelled.
//!
//! # Streaming
//!
//! The runtime calls [`Provider::stream_chat`] and forwards every
//! [`ProviderEvent::TextDelta`] as an [`AgentEvent::TextDelta`] immediately, so
//! UI listeners receive text while the provider is still producing it. Tool
//! call deltas are accumulated by index as the provider's contract requires.
//! The agent event vocabulary has no partial tool-call variant, so a complete
//! [`AgentEvent::ToolCall`] is emitted once the model call finishes and the
//! accumulated arguments have been validated as JSON.
//!
//! # Failure and cancellation
//!
//! * A provider `Err` other than cancellation, a stream without `Finished`, or
//!   unparseable tool call arguments fail the run (`RunStatus::Failed`) after a
//!   fatal [`AgentEvent::Error`] and a final [`AgentEvent::RunFinished`].
//! * Cooperative cancellation is checked before each model call, in the stream
//!   sink (the sink returns [`StreamControl::Cancel`]), between permission
//!   steps and before/after each tool call. A cancelled run ends with
//!   `RunStatus::Cancelled`; tool calls that were announced but not executed
//!   still receive error tool results ("tool call cancelled") so the stored
//!   transcript stays consistent.
//! * A tool failure (`ToolError`, an unknown tool name, a denied permission) is
//!   not fatal: it becomes an error tool result that the model can react to.
//! * Hitting the step limit fails the run with `maximum step limit reached`.
//!
//! # Persistence
//!
//! With [`AgentRuntime::run_with_store`] the runtime upserts the [`Run`] on
//! every lifecycle change, upserts each produced assistant/tool message in
//! transcript order, and appends every event to the event store. The session
//! record itself is owned by the caller; only its id and messages are used.
//! A store failure fails the run (fail closed). Without a store the same state
//! is returned in the [`RunOutcome`] and emitted through the [`EventSink`].
//!
//! # Deterministic identifiers
//!
//! Callers choose the session/run ids, and provider-supplied tool call ids are
//! preserved. Identifiers the runtime has to invent are derived from the run
//! id and a per-run counter (`msg_<run>_m<n>`, `perm_<run>_p<n>`,
//! `call_<run>_s<step>_i<index>` for a tool call the provider left unnamed), so
//! two runs with the same inputs produce the same ids. Run ids are expected to
//! be unique per run; reusing a run id for a new execution may overwrite stored
//! messages with the same derived ids.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use realwor_agent_core::{
    now_unix_millis, AgentError, AgentEvent, CancellationToken, ChatRequest, Content, DenialReason,
    EventStore, FinishReason, Message, MessageId, PermissionDecision, PermissionMode,
    PermissionPolicy, PermissionRequest, PermissionRequestId, PermissionRule, Provider,
    ProviderError, ProviderEvent, Role, Run, RunId, RunStatus, SessionId, SessionStore,
    StreamControl, StreamSink, Tool, ToolCallId, ToolContext, ToolError, Usage,
};

use crate::approval::{ApprovalHandler, DenyAllApproval};
use crate::events::EventSink;
use crate::tool_registry::{RegisteredTool, ToolCallInfo, ToolPermission, ToolRegistry};

/// Default maximum number of model calls in one run.
pub const DEFAULT_MAX_STEPS: usize = 24;

/// A persistence backend for a run: sessions, runs, messages and event streams.
///
/// A single mutable reference is passed to [`AgentRuntime::run_with_store`], so
/// one backend (for example `InMemoryStore` or a future SQLite store) must
/// implement both [`SessionStore`] and [`EventStore`]. Any such type is
/// automatically a `RunStore`.
pub trait RunStore: SessionStore + EventStore {}

impl<T: SessionStore + EventStore + ?Sized> RunStore for T {}

/// Everything needed to execute one run.
///
/// `messages` is the session transcript at the start of the run in
/// chronological order (including any system message and the user turn that
/// triggered the run). The runtime appends the assistant and tool messages it
/// produces. The workspace root used for tool contexts and relative permission
/// paths comes from the runtime's [`PermissionPolicy`].
#[derive(Clone, Debug)]
pub struct RunSpec {
    /// Session containing the run.
    pub session_id: SessionId,
    /// Stable id for this run.
    pub run_id: RunId,
    /// Model id sent in every [`ChatRequest`].
    pub model: String,
    /// Transcript before the run begins.
    pub messages: Vec<Message>,
    /// Cooperative cancellation flag shared with provider and tools.
    pub cancellation: CancellationToken,
    /// Maximum model calls for this run; `None` uses the runtime default.
    pub max_steps: Option<usize>,
    /// Sampling temperature for each model call, if any.
    pub temperature: Option<f32>,
    /// Maximum output tokens for each model call, if any.
    pub max_output_tokens: Option<u32>,
    /// Stop sequences for each model call.
    pub stop_sequences: Vec<String>,
}

impl RunSpec {
    /// Create a specification with a fresh cancellation token and default
    /// generation options. Use the `with_*` builders for the rest.
    pub fn new(
        session_id: impl Into<SessionId>,
        run_id: impl Into<RunId>,
        model: impl Into<String>,
        messages: Vec<Message>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            run_id: run_id.into(),
            model: model.into(),
            messages,
            cancellation: CancellationToken::new(),
            max_steps: None,
            temperature: None,
            max_output_tokens: None,
            stop_sequences: Vec::new(),
        }
    }

    /// Cancel the run through `cancellation` (the token can be cloned and
    /// triggered from another thread before or during the run).
    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = cancellation;
        self
    }

    /// Override the runtime's maximum number of model calls for this run.
    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = Some(max_steps);
        self
    }

    /// Set the sampling temperature for each model call.
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Set the maximum output tokens for each model call.
    pub fn with_max_output_tokens(mut self, max_output_tokens: u32) -> Self {
        self.max_output_tokens = Some(max_output_tokens);
        self
    }

    /// Set stop sequences for each model call.
    pub fn with_stop_sequences(mut self, stop_sequences: Vec<String>) -> Self {
        self.stop_sequences = stop_sequences;
        self
    }
}

/// The final state of a run.
///
/// `status` is always terminal. `messages` is the full transcript after the run
/// (input plus produced messages), while `produced_messages` holds only the
/// assistant and tool messages created by this run. `events` is the complete
/// ordered event stream the runtime emitted. `run` is the final run record that
/// was stored when a store was provided.
#[derive(Clone, Debug, PartialEq)]
pub struct RunOutcome {
    /// Run id from the specification.
    pub run_id: RunId,
    /// Session id from the specification.
    pub session_id: SessionId,
    /// Terminal run status.
    pub status: RunStatus,
    /// Token usage accumulated across all model calls.
    pub usage: Usage,
    /// Final error message when the run failed.
    pub error: Option<String>,
    /// Number of model calls started.
    pub steps: usize,
    /// Number of times a registered tool was actually invoked.
    pub tool_calls_executed: usize,
    /// Finish reason of the last model call that produced a `Finished` event.
    pub finish_reason: Option<FinishReason>,
    /// Full transcript after the run.
    pub messages: Vec<Message>,
    /// Messages created by this run, in transcript order.
    pub produced_messages: Vec<Message>,
    /// Final run record.
    pub run: Run,
    /// Every event emitted during the run, in order.
    pub events: Vec<AgentEvent>,
}

/// Orchestrates agent runs: provider streaming, tool dispatch, permissions and
/// approvals, events and optional persistence.
///
/// `AgentRuntime` is `Send + Sync` and holds no per-run state, so a worker
/// thread can own an `Arc<AgentRuntime>` and execute runs for different
/// sessions concurrently. The permission policy is shared behind a mutex and
/// is never locked while the provider streams, a tool runs or an approval
/// handler waits for a user; [`AgentRuntime::set_policy_mode`] and
/// [`AgentRuntime::add_permission_rule`] can therefore be called while a run is
/// in flight.
pub struct AgentRuntime {
    provider: Arc<dyn Provider>,
    tools: ToolRegistry,
    approval: Arc<dyn ApprovalHandler>,
    policy: Mutex<PermissionPolicy>,
    max_steps: usize,
}

impl AgentRuntime {
    /// Create a runtime for `provider` with no tools registered, the
    /// fail-closed [`DenyAllApproval`] handler and [`DEFAULT_MAX_STEPS`].
    /// `policy` supplies the permission mode/rules and the workspace root used
    /// for tool contexts and relative permission paths.
    pub fn new(provider: Arc<dyn Provider>, policy: PermissionPolicy) -> Self {
        Self {
            provider,
            tools: ToolRegistry::new(),
            approval: Arc::new(DenyAllApproval),
            policy: Mutex::new(policy),
            max_steps: DEFAULT_MAX_STEPS,
        }
    }

    /// Set the approval handler used when the policy answers `Ask`.
    pub fn with_approval_handler(mut self, handler: Arc<dyn ApprovalHandler>) -> Self {
        self.approval = handler;
        self
    }

    /// Replace the approval handler.
    pub fn set_approval_handler(&mut self, handler: Arc<dyn ApprovalHandler>) {
        self.approval = handler;
    }

    /// Set the default maximum number of model calls per run.
    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = max_steps;
        self
    }

    /// Replace the default maximum number of model calls per run.
    pub fn set_max_steps(&mut self, max_steps: usize) {
        self.max_steps = max_steps;
    }

    /// Replace the whole tool registry.
    pub fn with_tools(mut self, tools: ToolRegistry) -> Self {
        self.tools = tools;
        self
    }

    /// The tool registry.
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// The provider.
    pub fn provider(&self) -> &Arc<dyn Provider> {
        &self.provider
    }

    /// Register a tool together with the permission plan its calls must pass.
    ///
    /// Fails with [`AgentError::InvalidInput`] for an empty or duplicate tool
    /// name. See [`ToolRegistry::register`] and the trust note in
    /// [`crate::tool_registry`].
    pub fn register_tool(
        &mut self,
        tool: Arc<dyn Tool>,
        permission: impl ToolPermission + 'static,
    ) -> Result<(), AgentError> {
        self.tools.register(tool, permission)
    }

    /// Register a tool that performs no policy-governed operation. Its calls
    /// still receive a baseline policy decision before execution; see the
    /// trust note in [`crate::tool_registry`].
    pub fn register_tool_without_permissions(
        &mut self,
        tool: Arc<dyn Tool>,
    ) -> Result<(), AgentError> {
        self.tools.register_without_permissions(tool)
    }

    /// A snapshot of the current permission policy (mode, rules, workspace).
    pub fn policy(&self) -> PermissionPolicy {
        self.lock_policy().clone()
    }

    /// Change the permission mode. Existing rules are kept and re-evaluated
    /// against the new ceiling. Takes effect for subsequent permission
    /// evaluations, including ones later in an in-flight run.
    pub fn set_policy_mode(&self, mode: PermissionMode) {
        self.lock_policy().set_mode(mode);
    }

    /// Add a permission rule. Takes effect for subsequent evaluations.
    pub fn add_permission_rule(
        &self,
        rule: PermissionRule,
    ) -> Result<(), realwor_agent_core::PermissionError> {
        self.lock_policy().add_rule(rule)
    }

    /// Remove all allow and deny rules, keeping the mode and workspace root.
    pub fn clear_permission_rules(&self) {
        self.lock_policy().clear_rules();
    }

    /// Execute one run without persistence.
    ///
    /// Events are delivered live to `event_sink` and are also collected in the
    /// returned [`RunOutcome`]. Messages, the final run and events are not
    /// written anywhere except the outcome.
    pub fn run(&self, spec: RunSpec, event_sink: &mut dyn EventSink) -> RunOutcome {
        self.run_with_store_impl(spec, None, event_sink)
    }

    /// Execute one run and persist runs, messages and events through `store`.
    ///
    /// See the module docs for what is stored and when.
    pub fn run_with_store(
        &self,
        spec: RunSpec,
        store: &mut dyn RunStore,
        event_sink: &mut dyn EventSink,
    ) -> RunOutcome {
        self.run_with_store_impl(spec, Some(store), event_sink)
    }

    fn run_with_store_impl<'a>(
        &'a self,
        spec: RunSpec,
        store: Option<&'a mut dyn RunStore>,
        event_sink: &'a mut dyn EventSink,
    ) -> RunOutcome {
        let RunSpec {
            session_id,
            run_id,
            model,
            messages,
            cancellation,
            max_steps,
            temperature,
            max_output_tokens,
            stop_sequences,
        } = spec;
        let max_steps = max_steps.unwrap_or(self.max_steps);
        let workspace_root = self.lock_policy().workspace_root().to_path_buf();
        let run = Run {
            id: run_id.clone(),
            session_id: session_id.clone(),
            status: RunStatus::Queued,
            model: Some(model.clone()),
            created_at_ms: now_unix_millis(),
            started_at_ms: None,
            finished_at_ms: None,
            usage: Usage::default(),
            error: None,
        };
        let journal = RunJournal {
            listener: event_sink,
            store,
            events: Vec::new(),
        };
        let mut context = RunContext {
            run_id,
            session_id,
            model,
            transcript: messages,
            produced: Vec::new(),
            run,
            cancellation,
            max_steps,
            steps: 0,
            tool_calls_executed: 0,
            last_finish_reason: None,
            message_seq: 0,
            permission_seq: 0,
            provider: self.provider.as_ref(),
            tools: &self.tools,
            approval: self.approval.as_ref(),
            policy: &self.policy,
            workspace_root,
            temperature,
            max_output_tokens,
            stop_sequences,
            journal,
        };
        let end = context.run_loop();
        context.finish(end)
    }

    fn lock_policy(&self) -> MutexGuard<'_, PermissionPolicy> {
        // A panic while a lock is held cannot leave the policy half-updated in
        // a way that matters here; recover the value instead of cascading.
        self.policy.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn lock_policy(policy: &Mutex<PermissionPolicy>) -> MutexGuard<'_, PermissionPolicy> {
    policy.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a run stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RunEnd {
    /// The model made no more tool calls and the run completed.
    Completed,
    /// Cancellation was requested (or the provider reported cancellation).
    Cancelled,
    /// The run failed with a human-readable message.
    Failed(String),
}

/// What the loop should do after handling one model call.
enum StepFlow {
    /// Tool calls were executed and their results appended; ask the model again.
    Continue,
    /// The model finished without requesting a tool; the run completed.
    Completed,
    /// Stop the run with this end.
    End(RunEnd),
}

/// Result of the permission gate for one tool call.
enum AuthorizeOutcome {
    /// Every required permission was allowed; the tool may run.
    Allowed,
    /// Do not run the tool; the model receives an error tool result.
    Denied(String),
    /// The run was cancelled while waiting; end the run as cancelled.
    Cancelled,
    /// An event or persistence failure; end the run as failed.
    Failed(String),
}

/// One validated, complete tool call from a model response.
struct ResolvedToolCall {
    call_id: ToolCallId,
    name: String,
    arguments: serde_json::Value,
}

/// Accumulator for one tool call while its deltas stream in.
#[derive(Default)]
struct PartialToolCall {
    id: Option<ToolCallId>,
    name: Option<String>,
    arguments: String,
}

/// What one model call produced, after the stream ended.
struct ModelCallParts {
    result: Result<(), ProviderError>,
    text: String,
    tool_calls: BTreeMap<u32, PartialToolCall>,
    usage: Usage,
    finish_reason: Option<FinishReason>,
    event_error: Option<AgentError>,
}

/// Live event delivery and optional persistence for one run.
struct RunJournal<'a> {
    listener: &'a mut dyn EventSink,
    store: Option<&'a mut dyn RunStore>,
    events: Vec<AgentEvent>,
}

impl RunJournal<'_> {
    /// Deliver and record one event. The event is always pushed to `events`
    /// and handed to the listener before the store is asked to persist it, so a
    /// failing store still leaves the in-memory record and the live listener
    /// up to date.
    fn emit(&mut self, event: AgentEvent) -> Result<(), AgentError> {
        self.events.push(event.clone());
        self.listener.on_event(&event);
        if let Some(store) = self.store.as_deref_mut() {
            store.append_event(event)?;
        }
        Ok(())
    }

    fn upsert_run(&mut self, run: &Run) -> Result<(), AgentError> {
        if let Some(store) = self.store.as_deref_mut() {
            store.upsert_run(run.clone())?;
        }
        Ok(())
    }

    fn upsert_message(&mut self, message: &Message) -> Result<(), AgentError> {
        if let Some(store) = self.store.as_deref_mut() {
            store.upsert_message(message.clone())?;
        }
        Ok(())
    }
}

/// Stream sink that accumulates one model call and forwards text deltas as
/// agent events while the provider is still streaming.
struct StreamCollector<'a, 'b> {
    run_id: RunId,
    message_id: MessageId,
    cancellation: CancellationToken,
    journal: &'a mut RunJournal<'b>,
    text: String,
    tool_calls: BTreeMap<u32, PartialToolCall>,
    usage: Usage,
    finish_reason: Option<FinishReason>,
    event_error: Option<AgentError>,
}

impl StreamSink for StreamCollector<'_, '_> {
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
        if self.cancellation.is_cancelled() || self.event_error.is_some() {
            return StreamControl::Cancel;
        }
        match event {
            ProviderEvent::TextDelta { delta } => {
                if !delta.is_empty() {
                    self.text.push_str(&delta);
                    let agent_event = AgentEvent::TextDelta {
                        run_id: self.run_id.clone(),
                        message_id: self.message_id.clone(),
                        delta,
                    };
                    if let Err(error) = self.journal.emit(agent_event) {
                        self.event_error = Some(error);
                        return StreamControl::Cancel;
                    }
                }
            }
            ProviderEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments_delta,
            } => {
                let call = self.tool_calls.entry(index).or_default();
                if let Some(id) = id {
                    call.id = Some(id);
                }
                if let Some(name) = name {
                    call.name = Some(name);
                }
                call.arguments.push_str(&arguments_delta);
            }
            ProviderEvent::Usage { usage } => {
                self.usage = usage;
            }
            ProviderEvent::Finished {
                finish_reason,
                usage,
            } => {
                self.finish_reason = Some(finish_reason);
                self.usage = usage;
            }
        }
        StreamControl::Continue
    }
}

/// Per-run mutable state and the execution loop.
struct RunContext<'a> {
    run_id: RunId,
    session_id: SessionId,
    model: String,
    transcript: Vec<Message>,
    produced: Vec<Message>,
    run: Run,
    cancellation: CancellationToken,
    max_steps: usize,
    steps: usize,
    tool_calls_executed: usize,
    last_finish_reason: Option<FinishReason>,
    message_seq: u64,
    permission_seq: u64,
    provider: &'a dyn Provider,
    tools: &'a ToolRegistry,
    approval: &'a dyn ApprovalHandler,
    policy: &'a Mutex<PermissionPolicy>,
    workspace_root: PathBuf,
    temperature: Option<f32>,
    max_output_tokens: Option<u32>,
    stop_sequences: Vec<String>,
    journal: RunJournal<'a>,
}

impl<'a> RunContext<'a> {
    fn emit(&mut self, event: AgentEvent) -> Result<(), AgentError> {
        self.journal.emit(event)
    }

    fn persist_run(&mut self) -> Result<(), AgentError> {
        let run = self.run.clone();
        self.journal.upsert_run(&run)
    }

    fn next_message_id(&mut self) -> MessageId {
        self.message_seq += 1;
        MessageId::from(format!(
            "msg_{}_m{}",
            self.run_id.as_str(),
            self.message_seq
        ))
    }

    fn next_permission_id(&mut self) -> PermissionRequestId {
        self.permission_seq += 1;
        PermissionRequestId::from(format!(
            "perm_{}_p{}",
            self.run_id.as_str(),
            self.permission_seq
        ))
    }

    fn make_message(
        &self,
        id: MessageId,
        role: Role,
        content: Vec<Content>,
        usage: Option<Usage>,
    ) -> Message {
        Message {
            id,
            session_id: self.session_id.clone(),
            role,
            content,
            run_id: Some(self.run_id.clone()),
            created_at_ms: now_unix_millis(),
            usage,
        }
    }

    /// Append a produced message to the transcript and persist it. The message
    /// is kept in the in-memory outcome even if the store rejects it.
    fn append_message(&mut self, message: Message) -> Result<(), AgentError> {
        let stored = self.journal.upsert_message(&message);
        self.transcript.push(message.clone());
        self.produced.push(message);
        stored
    }

    /// Append an assistant text-only message if `text` is non-empty. Used for
    /// the final assistant message when it has no tool calls and for partial
    /// text kept from a failed or cancelled stream.
    fn append_assistant_text(
        &mut self,
        message_id: &MessageId,
        text: &str,
        usage: Usage,
    ) -> Result<(), AgentError> {
        if text.is_empty() {
            return Ok(());
        }
        let message = self.make_message(
            message_id.clone(),
            Role::Assistant,
            vec![Content::text(text)],
            Some(usage),
        );
        self.append_message(message)
    }

    fn start(&mut self) -> Result<(), RunEnd> {
        if let Err(error) = self.persist_run() {
            return Err(RunEnd::Failed(format!("failed to persist run: {error}")));
        }
        if let Err(error) = self.run.transition_to(RunStatus::Running) {
            return Err(RunEnd::Failed(format!("could not start run: {error}")));
        }
        if let Err(error) = self.persist_run() {
            return Err(RunEnd::Failed(format!("failed to persist run: {error}")));
        }
        let model = self.run.model.clone();
        if let Err(error) = self.emit(AgentEvent::RunStarted {
            run_id: self.run_id.clone(),
            session_id: self.session_id.clone(),
            model,
        }) {
            return Err(RunEnd::Failed(format!(
                "failed to record run start: {error}"
            )));
        }
        Ok(())
    }

    fn build_request(&self) -> ChatRequest {
        let mut request = ChatRequest::new(self.model.clone(), self.transcript.clone())
            .with_tools(self.tools.specs())
            .with_session(self.session_id.clone())
            .with_run(self.run_id.clone());
        if let Some(temperature) = self.temperature {
            request = request.with_temperature(temperature);
        }
        if let Some(max_output_tokens) = self.max_output_tokens {
            request = request.with_max_output_tokens(max_output_tokens);
        }
        if !self.stop_sequences.is_empty() {
            request = request.with_stop_sequences(self.stop_sequences.clone());
        }
        request
    }

    fn run_loop(&mut self) -> RunEnd {
        if let Err(end) = self.start() {
            return end;
        }
        loop {
            if self.cancellation.is_cancelled() {
                return RunEnd::Cancelled;
            }
            if self.steps >= self.max_steps {
                return RunEnd::Failed(format!("maximum step limit reached ({})", self.max_steps));
            }
            self.steps += 1;
            let message_id = self.next_message_id();
            let request = self.build_request();
            let parts = self.stream_model_call(&request, &message_id);
            match self.handle_model_result(message_id, parts) {
                StepFlow::Continue => {}
                StepFlow::Completed => return RunEnd::Completed,
                StepFlow::End(end) => return end,
            }
        }
    }

    fn stream_model_call(
        &mut self,
        request: &ChatRequest,
        message_id: &MessageId,
    ) -> ModelCallParts {
        let provider = self.provider;
        let cancellation = self.cancellation.clone();
        let mut collector = StreamCollector {
            run_id: self.run_id.clone(),
            message_id: message_id.clone(),
            cancellation: cancellation.clone(),
            journal: &mut self.journal,
            text: String::new(),
            tool_calls: BTreeMap::new(),
            usage: Usage::default(),
            finish_reason: None,
            event_error: None,
        };
        let result = provider.stream_chat(request, &cancellation, &mut collector);
        let StreamCollector {
            text,
            tool_calls,
            usage,
            finish_reason,
            event_error,
            ..
        } = collector;
        ModelCallParts {
            result,
            text,
            tool_calls,
            usage,
            finish_reason,
            event_error,
        }
    }

    /// Handle one finished (or failed) provider stream.
    fn handle_model_result(&mut self, message_id: MessageId, parts: ModelCallParts) -> StepFlow {
        let ModelCallParts {
            result,
            text,
            tool_calls,
            usage,
            finish_reason,
            event_error,
        } = parts;
        self.run.add_usage(&usage);

        if let Some(error) = event_error {
            return StepFlow::End(RunEnd::Failed(format!("failed to record event: {error}")));
        }

        let cancelled =
            self.cancellation.is_cancelled() || matches!(result, Err(ProviderError::Cancelled));
        if cancelled {
            let end = match self.append_assistant_text(&message_id, &text, usage) {
                Ok(()) => RunEnd::Cancelled,
                Err(error) => RunEnd::Failed(format!(
                    "failed to persist partial assistant message: {error}"
                )),
            };
            return StepFlow::End(end);
        }

        if let Err(error) = result {
            let end = match self.append_assistant_text(&message_id, &text, usage) {
                Ok(()) => RunEnd::Failed(error.to_string()),
                Err(persist_error) => RunEnd::Failed(format!(
                    "{error}; failed to persist partial assistant message: {persist_error}"
                )),
            };
            return StepFlow::End(end);
        }

        let Some(finish_reason) = finish_reason else {
            let message =
                ProviderError::Protocol("provider stream ended without a Finished event".into())
                    .to_string();
            return StepFlow::End(self.fail_protocol(&message_id, &text, usage, message));
        };
        self.last_finish_reason = Some(finish_reason.clone());

        if finish_reason == FinishReason::Cancelled {
            let end = match self.append_assistant_text(&message_id, &text, usage) {
                Ok(()) => RunEnd::Cancelled,
                Err(error) => RunEnd::Failed(format!(
                    "failed to persist partial assistant message: {error}"
                )),
            };
            return StepFlow::End(end);
        }

        // Validate and assemble the accumulated tool calls. The provider
        // contract promises valid JSON and a name per call; a violation is a
        // protocol error and no tool is invoked.
        let mut calls: Vec<ResolvedToolCall> = Vec::with_capacity(tool_calls.len());
        let mut seen_ids: HashSet<ToolCallId> = HashSet::with_capacity(tool_calls.len());
        for (index, partial) in tool_calls {
            let Some(name) = partial.name.filter(|name| !name.is_empty()) else {
                let message = ProviderError::Protocol(format!(
                    "tool call delta at index {index} never supplied a name"
                ))
                .to_string();
                return StepFlow::End(self.fail_protocol(&message_id, &text, usage, message));
            };
            let arguments = if partial.arguments.trim().is_empty() {
                serde_json::json!({})
            } else {
                match serde_json::from_str::<serde_json::Value>(&partial.arguments) {
                    Ok(value) => value,
                    Err(error) => {
                        let message = ProviderError::Protocol(format!(
                            "tool call at index {index} has invalid JSON arguments: {error}"
                        ))
                        .to_string();
                        return StepFlow::End(self.fail_protocol(
                            &message_id,
                            &text,
                            usage,
                            message,
                        ));
                    }
                }
            };
            let call_id = partial
                .id
                .filter(|id| !id.as_str().is_empty())
                .unwrap_or_else(|| {
                    ToolCallId::from(format!(
                        "call_{}_s{}_i{}",
                        self.run_id.as_str(),
                        self.steps,
                        index
                    ))
                });
            if !seen_ids.insert(call_id.clone()) {
                let message = ProviderError::Protocol(format!(
                    "tool call at index {index} reused call id {call_id}"
                ))
                .to_string();
                return StepFlow::End(self.fail_protocol(&message_id, &text, usage, message));
            }
            calls.push(ResolvedToolCall {
                call_id,
                name,
                arguments,
            });
        }

        if calls.is_empty() {
            if let Err(error) = self.append_assistant_text(&message_id, &text, usage) {
                return StepFlow::End(RunEnd::Failed(format!(
                    "failed to persist assistant message: {error}"
                )));
            }
            // A final response is still subject to cancellation, and an empty
            // response with no tool calls simply completes the run.
            return if self.cancellation.is_cancelled() {
                StepFlow::End(RunEnd::Cancelled)
            } else {
                StepFlow::Completed
            };
        }

        // Build the assistant message with text first, then tool calls in
        // index order (matching Provider::complete).
        let mut content = Vec::new();
        if !text.is_empty() {
            content.push(Content::text(text));
        }
        for call in &calls {
            content.push(Content::tool_call(
                call.call_id.clone(),
                call.name.clone(),
                call.arguments.clone(),
            ));
        }
        let message = self.make_message(message_id, Role::Assistant, content, Some(usage));
        if let Err(error) = self.append_message(message) {
            return StepFlow::End(RunEnd::Failed(format!(
                "failed to persist assistant message: {error}"
            )));
        }

        // Announce every complete call before any permission check or
        // execution. The assistant message is already in the transcript.
        for call in &calls {
            if let Err(error) = self.emit(AgentEvent::ToolCall {
                run_id: self.run_id.clone(),
                call_id: call.call_id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
            }) {
                return StepFlow::End(RunEnd::Failed(format!(
                    "failed to record tool call event: {error}"
                )));
            }
        }

        match self.execute_tool_calls(&calls) {
            Some(end) => StepFlow::End(end),
            None => StepFlow::Continue,
        }
    }

    fn fail_protocol(
        &mut self,
        message_id: &MessageId,
        text: &str,
        usage: Usage,
        message: String,
    ) -> RunEnd {
        match self.append_assistant_text(message_id, text, usage) {
            Ok(()) => RunEnd::Failed(message),
            Err(error) => RunEnd::Failed(format!(
                "{message}; failed to persist partial assistant message: {error}"
            )),
        }
    }

    /// Run every announced tool call in order. Returns `Some(end)` when the
    /// run must stop, `None` to ask the model again with the tool results.
    fn execute_tool_calls(&mut self, calls: &[ResolvedToolCall]) -> Option<RunEnd> {
        for (index, call) in calls.iter().enumerate() {
            if self.cancellation.is_cancelled() {
                return Some(self.cancel_remaining(calls, index));
            }
            let tools = self.tools;
            let Some(registered) = tools.get(&call.name) else {
                // Unknown tool: never a fatal run failure, just an error result
                // the model can react to. No permission plan exists to check.
                if let Err(error) = self.record_tool_result(
                    &call.call_id,
                    format!("unknown tool: {}", call.name),
                    true,
                ) {
                    return Some(RunEnd::Failed(format!(
                        "failed to record tool result: {error}"
                    )));
                }
                continue;
            };

            match self.authorize(registered, call) {
                AuthorizeOutcome::Allowed => {
                    if self.cancellation.is_cancelled() {
                        return Some(self.cancel_remaining(calls, index));
                    }
                    let tool = registered.tool().clone();
                    let context = ToolContext::new(self.workspace_root.clone())
                        .with_cancellation(self.cancellation.clone());
                    self.tool_calls_executed += 1;
                    let result = tool.call(call.arguments.clone(), &context);
                    let cancelled_after = self.cancellation.is_cancelled();
                    let (content, is_error) = match result {
                        Ok(result) => (result.content, result.is_error),
                        Err(ToolError::Cancelled) => ("tool call cancelled".to_owned(), true),
                        Err(error) => (error.to_string(), true),
                    };
                    if let Err(error) = self.record_tool_result(&call.call_id, content, is_error) {
                        return Some(RunEnd::Failed(format!(
                            "failed to record tool result: {error}"
                        )));
                    }
                    if cancelled_after {
                        return Some(self.cancel_remaining(calls, index + 1));
                    }
                }
                AuthorizeOutcome::Denied(message) => {
                    if let Err(error) = self.record_tool_result(&call.call_id, message, true) {
                        return Some(RunEnd::Failed(format!(
                            "failed to record tool result: {error}"
                        )));
                    }
                }
                AuthorizeOutcome::Cancelled => {
                    return Some(self.cancel_remaining(calls, index));
                }
                AuthorizeOutcome::Failed(message) => {
                    return Some(RunEnd::Failed(message));
                }
            }
        }
        if self.cancellation.is_cancelled() {
            return Some(RunEnd::Cancelled);
        }
        None
    }

    /// Permission gate for one tool call.
    ///
    /// The plan is evaluated, then the policy decides each request. Deny rules
    /// always win: they are re-checked after every user interaction, so a rule
    /// added while a run waits for approval still blocks the call, and a user
    /// choice can never lift a hard denial. Tools are called only on
    /// [`AuthorizeOutcome::Allowed`].
    fn authorize(
        &mut self,
        registered: &'a RegisteredTool,
        call: &ResolvedToolCall,
    ) -> AuthorizeOutcome {
        let info = ToolCallInfo {
            run_id: self.run_id.clone(),
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
            workspace_root: self.workspace_root.clone(),
        };
        let mut requests = match registered.permission_requests(&info) {
            Ok(requests) => requests,
            Err(error) => {
                let message = format!("could not determine required permissions: {error}");
                let request_id = self.next_permission_id();
                let decision = PermissionDecision::Deny {
                    reason: DenialReason::InvalidRequest {
                        message: message.clone(),
                    },
                };
                if let Err(emit_error) = self.emit(AgentEvent::PermissionResolved {
                    run_id: self.run_id.clone(),
                    request_id,
                    decision,
                    choice: None,
                }) {
                    return AuthorizeOutcome::Failed(format!(
                        "failed to record permission event: {emit_error}"
                    ));
                }
                return AuthorizeOutcome::Denied(format!(
                    "permission denied: invalid permission request: {message}"
                ));
            }
        };
        if requests.is_empty() {
            // The plan declared no policy-governed access (for example the
            // tool is registered as requiring no permissions). The runtime
            // still obtains a policy decision for the call by asking to read
            // the workspace root, which every mode auto-allows unless a deny
            // rule matches. No tool is ever invoked without a policy decision.
            requests.push(
                PermissionRequest::read_path(self.workspace_root.clone()).with_reason(format!(
                    "baseline policy check for tool `{}` (no permissions declared by its plan)",
                    call.name
                )),
            );
        }
        // Correlation metadata is owned by the runtime, never by the plan.
        for request in &mut requests {
            request.run_id = Some(self.run_id.clone());
            request.tool_call_id = Some(call.call_id.clone());
            request.tool_name = Some(call.name.clone());
        }
        let count = requests.len();

        let mut user_approved = vec![false; count];
        let mut resolved_reported = vec![false; count];

        loop {
            if self.cancellation.is_cancelled() {
                return AuthorizeOutcome::Cancelled;
            }
            let policy = self.policy;
            let evaluations: Vec<PermissionDecision> = {
                let guard = lock_policy(policy);
                requests
                    .iter()
                    .map(|request| guard.evaluate(request))
                    .collect()
            };

            // Deny-wins across all requirements, including ones a user already
            // approved earlier in this call.
            if let Some(position) = evaluations.iter().position(PermissionDecision::is_denied) {
                let decision = evaluations[position].clone();
                let request_id = self.next_permission_id();
                if let Err(error) = self.emit(AgentEvent::PermissionResolved {
                    run_id: self.run_id.clone(),
                    request_id,
                    decision: decision.clone(),
                    choice: None,
                }) {
                    return AuthorizeOutcome::Failed(format!(
                        "failed to record permission event: {error}"
                    ));
                }
                let message = match &decision {
                    PermissionDecision::Deny { reason } => {
                        format!("permission denied: {reason}")
                    }
                    _ => "permission denied".to_owned(),
                };
                return AuthorizeOutcome::Denied(message);
            }

            let next_ask = (0..count).find(|&position| {
                matches!(evaluations[position], PermissionDecision::Ask { .. })
                    && !user_approved[position]
            });
            let Some(position) = next_ask else {
                break;
            };
            if self.cancellation.is_cancelled() {
                return AuthorizeOutcome::Cancelled;
            }

            let request = requests[position].clone();
            let request_id = self.next_permission_id();

            // Mark the run as waiting before showing the request to the user.
            if let Err(error) = self.run.transition_to(RunStatus::WaitingForPermission) {
                return AuthorizeOutcome::Failed(format!(
                    "invalid run state while requesting permission: {error}"
                ));
            }
            if let Err(error) = self.persist_run() {
                return AuthorizeOutcome::Failed(format!("failed to persist run state: {error}"));
            }
            if let Err(error) = self.emit(AgentEvent::PermissionRequested {
                run_id: self.run_id.clone(),
                request_id: request_id.clone(),
                request: request.clone(),
            }) {
                return AuthorizeOutcome::Failed(format!(
                    "failed to record permission request: {error}"
                ));
            }

            // The policy lock is not held while waiting for the user.
            let approval = self.approval.approve(&request);
            let (resolved, choice) = match approval {
                Ok(choice) => {
                    let resolved = {
                        let mut guard = lock_policy(self.policy);
                        guard.resolve_user_choice(&request, choice)
                    };
                    (resolved, Some(choice))
                }
                Err(error) => (
                    // Fail closed: a handler failure denies and cannot be
                    // remembered as an allow rule.
                    PermissionDecision::Deny {
                        reason: DenialReason::InvalidRequest {
                            message: format!("approval handler failed: {error}"),
                        },
                    },
                    None,
                ),
            };

            if let Err(error) = self.run.transition_to(RunStatus::Running) {
                return AuthorizeOutcome::Failed(format!(
                    "invalid run state after permission decision: {error}"
                ));
            }
            if let Err(error) = self.persist_run() {
                return AuthorizeOutcome::Failed(format!("failed to persist run state: {error}"));
            }
            if let Err(error) = self.emit(AgentEvent::PermissionResolved {
                run_id: self.run_id.clone(),
                request_id,
                decision: resolved.clone(),
                choice,
            }) {
                return AuthorizeOutcome::Failed(format!(
                    "failed to record permission decision: {error}"
                ));
            }
            resolved_reported[position] = true;

            if self.cancellation.is_cancelled() {
                return AuthorizeOutcome::Cancelled;
            }
            if !resolved.is_allow() {
                let message = match &resolved {
                    PermissionDecision::Deny { reason } => {
                        format!("permission denied: {reason}")
                    }
                    _ => "permission denied".to_owned(),
                };
                return AuthorizeOutcome::Denied(message);
            }
            user_approved[position] = true;
        }

        // Report automatically allowed requirements (policy Allow and no
        // approval prompt) for the audit trail.
        for reported in &resolved_reported {
            if !*reported {
                let request_id = self.next_permission_id();
                if let Err(error) = self.emit(AgentEvent::PermissionResolved {
                    run_id: self.run_id.clone(),
                    request_id,
                    decision: PermissionDecision::Allow,
                    choice: None,
                }) {
                    return AuthorizeOutcome::Failed(format!(
                        "failed to record permission event: {error}"
                    ));
                }
            }
        }
        if self.cancellation.is_cancelled() {
            return AuthorizeOutcome::Cancelled;
        }
        AuthorizeOutcome::Allowed
    }

    fn record_tool_result(
        &mut self,
        call_id: &ToolCallId,
        content: String,
        is_error: bool,
    ) -> Result<(), AgentError> {
        let message_id = self.next_message_id();
        let message = self.make_message(
            message_id,
            Role::Tool,
            vec![Content::tool_result(
                call_id.clone(),
                content.clone(),
                is_error,
            )],
            None,
        );
        self.append_message(message)?;
        self.emit(AgentEvent::ToolResult {
            run_id: self.run_id.clone(),
            call_id: call_id.clone(),
            content,
            is_error,
        })
    }

    /// Give every announced-but-not-executed call an error result so the
    /// transcript stays consistent, then end the run as cancelled.
    fn cancel_remaining(&mut self, calls: &[ResolvedToolCall], from: usize) -> RunEnd {
        for call in calls.iter().skip(from) {
            if let Err(error) =
                self.record_tool_result(&call.call_id, "tool call cancelled".to_owned(), true)
            {
                return RunEnd::Failed(format!("failed to record cancelled tool result: {error}"));
            }
        }
        RunEnd::Cancelled
    }

    fn finish(mut self, mut end: RunEnd) -> RunOutcome {
        match end.clone() {
            RunEnd::Completed => {
                if let Err(error) = self.run.complete() {
                    end = RunEnd::Failed(format!("could not complete run: {error}"));
                }
            }
            RunEnd::Cancelled => {
                if let Err(error) = self.run.cancel() {
                    end = RunEnd::Failed(format!("could not cancel run: {error}"));
                }
            }
            RunEnd::Failed(_) => {}
        }

        // A fatal error is followed by RunFinished with a non-completed status.
        if let RunEnd::Failed(message) = &end {
            if self.run.status != RunStatus::Failed {
                let _ = self.emit(AgentEvent::Error {
                    run_id: self.run_id.clone(),
                    message: message.clone(),
                    fatal: true,
                });
                if self.run.fail(message.clone()).is_err() {
                    // Force a terminal state so RunFinished never reports a
                    // non-terminal status.
                    self.run.status = RunStatus::Failed;
                    self.run.error = Some(message.clone());
                    self.run.finished_at_ms = Some(now_unix_millis());
                }
            }
        }

        // Persist the terminal run. If that fails on an otherwise successful
        // run, report the failure instead of claiming success.
        if let Err(error) = self.persist_run() {
            if !matches!(end, RunEnd::Failed(_)) {
                let message = format!("failed to persist run: {error}");
                let _ = self.emit(AgentEvent::Error {
                    run_id: self.run_id.clone(),
                    message: message.clone(),
                    fatal: true,
                });
                self.run.status = RunStatus::Failed;
                self.run.error = Some(message.clone());
                self.run.finished_at_ms = Some(now_unix_millis());
                let _ = self.persist_run();
            }
        }

        let status = self.run.status;
        let usage = self.run.usage;
        let error = self.run.error.clone();
        let _ = self.emit(AgentEvent::RunFinished {
            run_id: self.run_id.clone(),
            status,
            usage,
            error: error.clone(),
        });
        self.into_outcome()
    }

    fn into_outcome(self) -> RunOutcome {
        let RunContext {
            transcript,
            produced,
            run,
            steps,
            tool_calls_executed,
            last_finish_reason,
            journal,
            ..
        } = self;
        RunOutcome {
            run_id: run.id.clone(),
            session_id: run.session_id.clone(),
            status: run.status,
            usage: run.usage,
            error: run.error.clone(),
            steps,
            tool_calls_executed,
            finish_reason: last_finish_reason,
            messages: transcript,
            produced_messages: produced,
            run,
            events: journal.events,
        }
    }
}
