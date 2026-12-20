//! Shared foundation for the Personal Agent System.
//!
//! The crate deliberately has no third-party dependencies. It provides a small
//! JSON implementation, typed domain models, error handling and runtime
//! configuration so every other layer (database, tools, agent, API) can share
//! one vocabulary.

pub mod config;
pub mod error;
pub mod json;
pub mod model;
pub mod text;
pub mod time;

pub use config::AppConfig;
pub use error::{AppError, ErrorKind, Result};
pub use json::{Json, JsonError};
pub use model::{
    default_agents, AgentDefinition, Conversation, Event, Memory, MemoryKind, Message, Profile,
    Role, Task, TaskStatus, ToJson,
};
pub use text::{snippet, tokenize, truncate_chars};
pub use time::{new_id, now_date, now_rfc3339, now_unix_millis};
