//! The built-in assistant's engine: the conversation model, the model
//! providers (Anthropic and OpenAI-compatible), the agent loop over the
//! shared tools of `aster-tools`, the redactor, the settings and the API key
//! store. There is no interface here; the shell runs [`run`] on a worker
//! thread and shows the [`AgentEvent`]s it sends.
//!
//! Everything blocks on the caller's thread: providers stream over a
//! blocking HTTP client, and tool calls go through a caller-supplied
//! [`ToolExecutor`], which in the application calls
//! [`aster_tools::Invoker::call`] (and may wait minutes for an approval).
//! A turn is stopped with an [`AtomicBool`](std::sync::atomic::AtomicBool)
//! the caller sets.
//!
//! Servers people run at home (Ollama, LM Studio, llama.cpp, vLLM) are
//! first-class: [`provider::probe`] finds out whether one takes tools and
//! streams, a request it refuses for its tools is asked again without
//! them, history is fitted to a per-provider context budget ([`budget`]),
//! thinking is kept apart from the answer, a busy provider is asked again
//! after a wait ([`retry`]), and the tests use a scripted
//! fake server ([`testing`], cargo feature `testing`).
//!
//! What goes to a provider is kept byte for byte stable from one request to
//! the next where it can be: a fixed system prompt, the tool list sorted by
//! name, and per-turn context only inside the user's message. That is what
//! lets the providers' prompt caches work.

pub mod agent;
pub mod budget;
pub mod conversation;
pub mod error;
mod http;
pub mod limits;
pub mod offer;
pub mod prompt;
pub mod provider;
pub mod redact;
pub mod retry;
pub mod settings;
mod sse;
#[cfg(feature = "testing")]
pub mod testing;

pub use agent::{
    AgentEvent, AgentOptions, DEFAULT_MAX_STEPS, InvokerExecutor, ToolExecutor, TurnEnd, TurnStop,
    run, run_with_offer, run_with_tools,
};
pub use conversation::{
    ContentBlock, Message, Role, TurnContext, back_to_last_request, title, user_message,
};
pub use error::AiError;
pub use offer::{Scope, ToolOffer, offer};
pub use prompt::SYSTEM_PROMPT;
pub use provider::{
    Capabilities, ContextBudget, ExtraHeader, HeaderProblem, MAX_EXTRA_HEADERS, MAX_HEADER_NAME,
    MAX_HEADER_VALUE, ModelInfo, ModelResponse, Piece, Preset, ProbeResult, Provider,
    ProviderConfig, ProviderKind, StopReason, Thinking, ToolDef, Usage, check_header,
    check_header_name, check_headers, connect, is_loopback_url, probe, tool_defs, url_host,
    url_origin, with_scheme,
};
pub use redact::{Redacted, redact, redact_parts, redact_secrets, secret_ranges};
pub use retry::RetryPolicy;
pub use settings::{
    AiSettings, CachedKeyStore, KeyStore, KeyStoreError, MAX_STEPS_LIMIT, MemoryKeyStore,
    SystemKeyStore, forget_header_values, header_values_id, save_header_values, with_header_values,
};
