//! Scripted in-memory provider for tests and previews.
//!
//! [`MockProvider`] replays a queue of event scripts, one per `stream_chat`
//! call. It performs no I/O and requires no network, so runtime tests can drive
//! multi-turn agent loops deterministically. Every request is recorded and can
//! be inspected with [`MockProvider::requests`].
//!
//! A script is replayed exactly as queued. A successful script must end with
//! [`ProviderEvent::Finished`]; events after `Finished` are ignored so the
//! provider never emits after a terminal event. [`MockProvider::push_text`]
//! queues a text delta followed by `Finished` automatically.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use realwor_agent_core::{
    CancellationToken, ChatRequest, FinishReason, ModelInfo, Provider, ProviderError,
    ProviderEvent, StreamControl, StreamSink, Usage,
};

/// A provider that replays pre-scripted event sequences.
pub struct MockProvider {
    id: String,
    models: Vec<ModelInfo>,
    scripts: Mutex<VecDeque<Vec<ProviderEvent>>>,
    requests: Mutex<Vec<ChatRequest>>,
}

impl MockProvider {
    /// Create a mock provider with id `mock` and model `mock-model`.
    pub fn new() -> Self {
        Self {
            id: "mock".to_owned(),
            models: vec![ModelInfo::new("mock", "mock-model").with_tools()],
            scripts: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Create a mock provider and queue one script.
    pub fn scripted(events: impl IntoIterator<Item = ProviderEvent>) -> Self {
        let provider = Self::new();
        provider.push_events(events);
        provider
    }

    /// Override the provider id. The provider field of the advertised models is
    /// updated to match.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        let id = id.into();
        for model in &mut self.models {
            model.provider = id.clone();
        }
        self.id = id;
        self
    }

    /// Advertise a single model that supports tools.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.models = vec![ModelInfo::new(self.id.clone(), model).with_tools()];
        self
    }

    /// Advertise an explicit list of models.
    pub fn with_models(mut self, models: Vec<ModelInfo>) -> Self {
        self.models = models;
        self
    }

    /// Queue one script (a full list of events for one call).
    pub fn push_events(&self, events: impl IntoIterator<Item = ProviderEvent>) -> &Self {
        lock(&self.scripts).push_back(events.into_iter().collect());
        self
    }

    /// Queue a text response plus the trailing `Finished` event.
    pub fn push_text(&self, text: impl Into<String>) -> &Self {
        let text = text.into();
        let mut events = Vec::new();
        if !text.is_empty() {
            events.push(ProviderEvent::TextDelta { delta: text });
        }
        events.push(ProviderEvent::Finished {
            finish_reason: FinishReason::Stop,
            usage: Usage::default(),
        });
        self.push_events(events)
    }

    /// All requests received so far, in call order.
    pub fn requests(&self) -> Vec<ChatRequest> {
        lock(&self.requests).clone()
    }

    /// Number of calls made so far, including calls that found no script.
    pub fn call_count(&self) -> usize {
        lock(&self.requests).len()
    }

    /// Number of scripts still queued.
    pub fn pending_scripts(&self) -> usize {
        lock(&self.scripts).len()
    }
}

impl Default for MockProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }

    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        lock(&self.requests).push(request.clone());
        let script = lock(&self.scripts).pop_front();
        let Some(events) = script else {
            return Err(ProviderError::Other(
                "mock provider has no scripted response left".into(),
            ));
        };

        for event in events {
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let is_finished = matches!(event, ProviderEvent::Finished { .. });
            match sink.on_event(event) {
                StreamControl::Continue => {}
                StreamControl::Cancel => return Err(ProviderError::Cancelled),
            }
            if is_finished {
                return Ok(());
            }
        }

        Err(ProviderError::Protocol(
            "mock script ended without a Finished event".into(),
        ))
    }
}
