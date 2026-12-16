//! # realwor-providers
//!
//! Concrete, synchronous provider adapters for the Realwor agent runtime.
//! They implement the [`realwor_agent_core::Provider`] streaming contract for:
//!
//! * [`openai::OpenAiProvider`] — OpenAI-compatible Chat Completions (SSE),
//! * [`anthropic::AnthropicProvider`] — Anthropic Messages (SSE),
//! * [`ollama::OllamaProvider`] — Ollama native `/api/chat` (NDJSON),
//! * [`mock::MockProvider`] — scripted in-memory responses for tests.
//!
//! ## Design
//!
//! * **Transport seam.** Adapters build an [`transport::HttpRequest`] and call
//!   a [`transport::Transport`]. [`transport::UreqTransport`] is the real
//!   implementation (`ureq` + `rustls` with the pure-Rust `ring` provider; no
//!   OpenSSL or native TLS). Tests substitute an in-memory transport and feed
//!   recorded SSE/NDJSON fixtures; no network is required.
//! * **Cooperative cancellation.** A short-lived worker thread performs the
//!   blocking transport call while the provider call waits on a channel and
//!   polls the [`realwor_agent_core::CancellationToken`]. Cancellation or a
//!   sink returning [`realwor_agent_core::StreamControl::Cancel`] makes
//!   `stream_chat` return [`realwor_agent_core::ProviderError::Cancelled`]
//!   promptly, even while the transport is still waiting for response headers.
//!   No `Finished` event is delivered after cancellation.
//! * **No automatic retries.** In particular, a tool call is never re-sent.
//!   Transport failures and rate limits are surfaced to the caller as
//!   [`realwor_agent_core::ProviderError`] values ([`realwor_agent_core::ProviderError::is_retryable`]
//!   tells the runtime which of those are worth retrying at a higher level).
//! * **Protocol errors.** Malformed JSON, invalid UTF-8, a stream ending
//!   before its terminal event, and invalid provider state are reported as
//!   [`realwor_agent_core::ProviderError::Protocol`]. Partial events delivered
//!   before the failure remain valid output.
//!
//! ## Example
//!
//! ```
//! use realwor_agent_core::{ChatRequest, Message, Provider};
//! use realwor_providers::{ProviderConfig, OpenAiProvider};
//!
//! # fn no_network_example() -> Result<(), realwor_agent_core::ProviderError> {
//! // An OpenAI-compatible config: base URL, model, optional API key.
//! let config = ProviderConfig::new("https://api.openai.com/v1", "gpt-4o-mini")
//!     .with_api_key("sk-...");
//! let provider = OpenAiProvider::new(config);
//! assert_eq!(provider.id(), "openai");
//! assert!(provider.models()[0].supports_tools);
//! # let _ = (provider, ChatRequest::new("gpt-4o-mini", vec![Message::user("s", "hi")]));
//! # Ok(())
//! # }
//! ```
//!
//! The request above is only constructed, never sent; this documentation test
//! performs no network I/O.

pub mod anthropic;
mod common;
mod config;
mod error;
mod mock;
mod ollama;
mod openai;
mod sse;
mod stream;
pub mod transport;

pub use anthropic::AnthropicProvider;
pub use config::ProviderConfig;
pub use mock::MockProvider;
pub use ollama::OllamaProvider;
pub use openai::OpenAiProvider;
pub use sse::{SseDecoder, SseEvent};
pub use transport::{HttpRequest, HttpResponse, Transport, UreqTransport};
