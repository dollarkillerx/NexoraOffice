//! Model providers. Two wire formats cover them: Anthropic's Messages API
//! and the OpenAI-compatible Chat Completions API (OpenAI, DeepSeek, and
//! local or self-hosted servers such as Ollama). Each takes the
//! provider-neutral conversation, streams the reply over server-sent
//! events, sends its text to the caller as it arrives, and hands back the
//! finished message and why it stopped.
//!
//! Everything runs on the caller's thread and blocks; a cancel flag stops a
//! stream between chunks.

mod anthropic;
mod openai;

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::AtomicBool;

use aster_tools::ToolSpec;
use serde_json::Value;

use crate::conversation::{ContentBlock, Message};
use crate::error::AiError;
use crate::http::{self, Body};
use crate::limits::{
    MAX_RESPONSE_CHARS, MAX_TOOL_CALLS, MAX_TOOL_INPUT_BYTES, MAX_TOOL_NAME_BYTES,
};
use crate::sse;

/// Which wire format a provider speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Anthropic,
    OpenAiCompatible,
}

impl ProviderKind {
    pub fn key(self) -> &'static str {
        match self {
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::OpenAiCompatible => "openai_compatible",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "anthropic" => Some(ProviderKind::Anthropic),
            "openai_compatible" => Some(ProviderKind::OpenAiCompatible),
            _ => None,
        }
    }
}

/// The providers the settings offer ready-made, and `Custom` for any other
/// OpenAI-compatible server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Anthropic,
    OpenAi,
    DeepSeek,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Anthropic,
        Preset::OpenAi,
        Preset::DeepSeek,
        Preset::Custom,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Preset::Anthropic => "anthropic",
            Preset::OpenAi => "openai",
            Preset::DeepSeek => "deepseek",
            Preset::Custom => "custom",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Preset::ALL.into_iter().find(|preset| preset.key() == key)
    }

    pub fn kind(self) -> ProviderKind {
        match self {
            Preset::Anthropic => ProviderKind::Anthropic,
            _ => ProviderKind::OpenAiCompatible,
        }
    }

    /// The provider's name as the settings show it before the user renames
    /// it. These are product names, so they are not translated.
    pub fn display_name(self) -> &'static str {
        match self {
            Preset::Anthropic => "Anthropic",
            Preset::OpenAi => "OpenAI",
            Preset::DeepSeek => "DeepSeek",
            Preset::Custom => "Custom",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Preset::Anthropic => anthropic::DEFAULT_BASE_URL,
            Preset::OpenAi => "https://api.openai.com/v1",
            Preset::DeepSeek => "https://api.deepseek.com",
            // Ollama's OpenAI-compatible endpoint, the most common local
            // server.
            Preset::Custom => "http://localhost:11434/v1",
        }
    }

    /// The model to start with. Only Anthropic has one; for the others the
    /// user picks from [`Provider::list_models`], since their model lists
    /// change too often to hard-code.
    pub fn default_model(self) -> &'static str {
        match self {
            Preset::Anthropic => anthropic::DEFAULT_MODEL,
            _ => "",
        }
    }

    /// Whether the provider needs an API key. Local servers usually do not.
    pub fn needs_key(self) -> bool {
        !matches!(self, Preset::Custom)
    }
}

/// One configured provider, as the settings file keeps it. It never holds
/// the API key, which lives in the system key store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConfig {
    /// Stable and unique among the providers; names the key in the key
    /// store.
    pub id: String,
    pub kind: ProviderKind,
    pub preset: Preset,
    pub name: String,
    pub base_url: String,
    pub model: String,
    /// Let requests go over plain `http://` to an address that is not this
    /// computer. Off by default: on any other network, the API key and the
    /// whole conversation could be read on the way.
    pub allow_insecure: bool,
    /// Where the API key was saved for: the origin from [`url_origin`]
    /// (scheme, host and port), so a key typed for `http://localhost:11434`
    /// goes neither to another port nor, once the address turns to https or
    /// back, over another scheme. Settings written before origins were kept
    /// hold a bare host: on loading it becomes the origin of the address
    /// when that is still on the same host (see
    /// [`Self::upgrade_key_binding`]), and otherwise the key is not sent
    /// until it is saved again. `None` for keys saved before either was
    /// kept; those go to whatever the address is, as they always did.
    pub key_host: Option<String>,
    /// What the server was found to do; both on until a test (see
    /// [`probe`]) or a failed request says otherwise.
    pub capabilities: Capabilities,
    /// Set when "test connection" last succeeded for this address and model.
    pub verified: bool,
    /// The cap on a reply, in tokens, as the user set it; `None` lets
    /// [`Self::output_cap`] decide.
    pub max_output_tokens: Option<u32>,
    /// How much a request may hold, input and output.
    pub context: ContextBudget,
    /// How hard a Claude model thinks before it answers (Anthropic
    /// protocol only; the other servers think by their own rules).
    pub thinking: Thinking,
    /// Extra request headers for a gateway in front of the provider. The
    /// settings file keeps only their names; the values are secrets and
    /// live in the key store, filled in by the shell before a request (see
    /// [`ExtraHeader`]). They go to the provider's own address only.
    pub extra_headers: Vec<ExtraHeader>,
    /// OpenAI protocol only: the name of the header the API key is sent in
    /// as it is (`api-key`, `x-gateway-key`). `None`: `Authorization:
    /// Bearer <key>`, as OpenAI and most servers take it.
    pub key_header: Option<String>,
}

/// One extra request header. Its value is a secret like the API key, so
/// `Debug` does not show it.
#[derive(Clone, PartialEq, Eq)]
pub struct ExtraHeader {
    pub name: String,
    pub value: String,
}

impl ExtraHeader {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

impl std::fmt::Debug for ExtraHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtraHeader")
            .field("name", &self.name)
            .field("value", &"[hidden]")
            .finish()
    }
}

/// The most extra headers a provider may have.
pub const MAX_EXTRA_HEADERS: usize = 8;
/// The longest header name and value, in bytes.
pub const MAX_HEADER_NAME: usize = 64;
pub const MAX_HEADER_VALUE: usize = 2048;

/// Why a header is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderProblem {
    /// No name.
    EmptyName,
    /// The name has a character a header name cannot have (a space, a
    /// colon, a line break, anything but letters, digits and `-_.`), or is
    /// too long.
    BadName,
    /// The name is one the program sets itself or one that would change
    /// how the request is framed or where it goes (`Host`,
    /// `Content-Length`, `Transfer-Encoding`, `Connection`, ...).
    Reserved,
    /// The value is empty, has a line break or another control character,
    /// or is too long.
    BadValue,
    /// The name is there twice (names are compared without case).
    Duplicate,
    /// More than [`MAX_EXTRA_HEADERS`].
    TooMany,
}

/// Names that are never taken as extra headers: the ones this program sets
/// itself, and those that frame the request or name its destination.
fn reserved_name(lower: &str) -> bool {
    lower.starts_with("proxy-")
        || matches!(
            lower,
            "host"
                | "content-length"
                | "content-type"
                | "content-encoding"
                | "transfer-encoding"
                | "connection"
                | "keep-alive"
                | "upgrade"
                | "te"
                | "trailer"
                | "expect"
                | "accept"
                | "accept-encoding"
                | "user-agent"
                | "anthropic-version"
                | "authorization"
                | "x-api-key"
                | "forwarded"
                | "x-forwarded-for"
                | "x-forwarded-host"
                | "x-forwarded-proto"
        )
}

/// Whether `name` can be the name of an extra header: letters, digits and
/// `-_.`, 1 to 64 of them, not one of the reserved names.
pub fn check_header_name(name: &str) -> Result<(), HeaderProblem> {
    if name.is_empty() {
        return Err(HeaderProblem::EmptyName);
    }
    if name.len() > MAX_HEADER_NAME
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(HeaderProblem::BadName);
    }
    if reserved_name(&name.to_ascii_lowercase()) {
        return Err(HeaderProblem::Reserved);
    }
    Ok(())
}

/// Whether a header can be sent: a good name (see [`check_header_name`])
/// and a value of printable text (tab and space inside are fine, no line
/// break or other control character, none at the ends), not empty, at most
/// 2048 bytes.
pub fn check_header(name: &str, value: &str) -> Result<(), HeaderProblem> {
    check_header_name(name)?;
    if value.is_empty()
        || value.len() > MAX_HEADER_VALUE
        || value.chars().any(|c| c.is_control() && c != '\t')
        || value != value.trim()
    {
        return Err(HeaderProblem::BadValue);
    }
    Ok(())
}

/// Check a whole list: each header, no name twice, not too many. A custom
/// key header counts as one of the names.
pub fn check_headers(
    headers: &[ExtraHeader],
    key_header: Option<&str>,
) -> Result<(), HeaderProblem> {
    if headers.len() > MAX_EXTRA_HEADERS {
        return Err(HeaderProblem::TooMany);
    }
    let mut seen = std::collections::HashSet::new();
    if let Some(name) = key_header {
        check_header_name(name)?;
        seen.insert(name.to_ascii_lowercase());
    }
    for header in headers {
        check_header(&header.name, &header.value)?;
        if !seen.insert(header.name.to_ascii_lowercase()) {
            return Err(HeaderProblem::Duplicate);
        }
    }
    Ok(())
}

/// The setting "思考" of an Anthropic provider: whether the request asks
/// the model to think first, and how much. Off sends nothing, so a model
/// that thinks by itself still does, and one that cannot is not asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Thinking {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl Thinking {
    /// The choices the settings offer, in order.
    pub const ALL: [Thinking; 4] = [
        Thinking::Off,
        Thinking::Low,
        Thinking::Medium,
        Thinking::High,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Thinking::Off => "off",
            Thinking::Low => "low",
            Thinking::Medium => "medium",
            Thinking::High => "high",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Thinking::ALL.into_iter().find(|level| level.key() == key)
    }
}

/// What a server and model can do, as far as is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Takes the `tools` of a request and answers with tool calls. Off:
    /// plain question and answer.
    pub tools: bool,
    /// Streams its reply. Off: one whole reply per request.
    pub streaming: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            tools: true,
            streaming: true,
        }
    }
}

/// The context a model is given, for one request: the system prompt, the
/// tool list, the history and the reply together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextBudget {
    /// 128k tokens for the providers' own addresses, 8k for this computer,
    /// 32k for another address.
    Auto,
    Tokens(u32),
}

impl ContextBudget {
    /// The choices the settings offer, in tokens; `Auto` comes first.
    pub const CHOICES: [ContextBudget; 6] = [
        ContextBudget::Auto,
        ContextBudget::Tokens(4_096),
        ContextBudget::Tokens(8_192),
        ContextBudget::Tokens(16_384),
        ContextBudget::Tokens(32_768),
        ContextBudget::Tokens(131_072),
    ];

    /// The smallest and largest budget a settings file may hold.
    pub const MIN_TOKENS: u32 = 1_024;
    pub const MAX_TOKENS: u32 = 4_000_000;
}

impl ProviderConfig {
    pub fn from_preset(id: impl Into<String>, preset: Preset) -> Self {
        Self {
            id: id.into(),
            kind: preset.kind(),
            preset,
            name: preset.display_name().to_string(),
            base_url: preset.default_base_url().to_string(),
            model: preset.default_model().to_string(),
            allow_insecure: false,
            key_host: None,
            capabilities: Capabilities::default(),
            verified: false,
            max_output_tokens: None,
            context: ContextBudget::Auto,
            thinking: Thinking::Off,
            extra_headers: Vec::new(),
            key_header: None,
        }
    }

    /// A Custom entry that speaks `kind` (an Anthropic-compatible gateway
    /// works as well as an OpenAI-compatible server) at `base_url`.
    pub fn custom(id: impl Into<String>, kind: ProviderKind, base_url: &str) -> Self {
        let mut config = Self::from_preset(id, Preset::Custom);
        config.kind = kind;
        config.base_url = base_url.to_string();
        config
    }

    /// Whether the address is the preset's own: the provider's cloud, not
    /// a server somebody runs.
    pub fn is_official(&self) -> bool {
        self.preset != Preset::Custom
            && url_origin(&self.base_url) == url_origin(self.preset.default_base_url())
    }

    /// The context budget in tokens: what the user chose, or by the
    /// address.
    pub fn context_tokens(&self) -> u32 {
        match self.context {
            ContextBudget::Tokens(tokens) => {
                tokens.clamp(ContextBudget::MIN_TOKENS, ContextBudget::MAX_TOKENS)
            }
            ContextBudget::Auto if self.is_official() => 131_072,
            ContextBudget::Auto if is_loopback_url(&self.base_url) => 8_192,
            ContextBudget::Auto => 32_768,
        }
    }

    /// The reply cap to send: the user's, or for an OpenAI-compatible
    /// server on this computer a quarter of the context (512 to 8192
    /// tokens), so that a small model does not run on until the context is
    /// full. Otherwise none: the provider's own limit stands, as it always
    /// did for OpenAI and DeepSeek.
    pub fn output_cap(&self) -> Option<u32> {
        if let Some(tokens) = self.max_output_tokens {
            return Some(tokens.max(16));
        }
        (self.kind == ProviderKind::OpenAiCompatible
            && !self.is_official()
            && is_loopback_url(&self.base_url))
        .then(|| (self.context_tokens() / 4).clamp(512, 8192))
    }

    /// The room kept for the reply, in tokens: the cap, or an eighth of the
    /// context when none is sent.
    pub fn reply_reserve(&self) -> u64 {
        self.output_cap()
            .map_or(u64::from(self.context_tokens()) / 8, u64::from)
    }

    /// Settings from before origins were kept hold a bare host. Where the
    /// address is still on that host, the key was saved for that address's
    /// scheme and port as well, so they are filled in. Returns whether the
    /// binding changed. A bare host on another address stays as it is and
    /// matches nothing: the key has to be saved again.
    pub fn upgrade_key_binding(&mut self) -> bool {
        let Some(saved) = self.key_host.as_deref() else {
            return false;
        };
        if saved.contains("://") {
            return false;
        }
        let saved = saved.trim_start_matches('[').trim_end_matches(']');
        let same_host =
            url_host(&self.base_url).is_some_and(|host| host.eq_ignore_ascii_case(saved));
        match url_origin(&self.base_url).filter(|_| same_host) {
            Some(origin) => {
                self.key_host = Some(origin);
                true
            }
            None => false,
        }
    }

    /// Whether the saved key may go to the current address: there is no
    /// recorded host, or it is the address's host.
    pub fn key_matches_host(&self) -> bool {
        match parse_url(&self.base_url) {
            Some(uri) => key_matches(self.key_host.as_deref(), &uri),
            None => self.key_host.is_none(),
        }
    }

    /// Whether a request to `url` may go out, `with_key` saying whether it
    /// would carry the API key. Checked before every request, on the full
    /// URL, parsed the way the HTTP client parses it, so the host checked
    /// is the host connected to.
    pub(crate) fn check_request(&self, url: &str, with_key: bool) -> Result<(), AiError> {
        let Some(uri) = parse_url(url) else {
            return Err(AiError::InvalidAddress(crate::error::shorten(url)));
        };
        let scheme = uri.scheme_str().unwrap_or("").to_ascii_lowercase();
        match scheme.as_str() {
            "https" => {}
            "http" if self.allow_insecure || is_loopback_uri(&uri) => {}
            "http" => {
                return Err(AiError::NotConfigured(
                    "plain http:// is only used for this computer (localhost); use https:// or allow insecure connections for this provider".into(),
                ));
            }
            _ => {
                return Err(AiError::NotConfigured(
                    "the address must start with https:// (or http:// for this computer)".into(),
                ));
            }
        }
        if with_key && !key_matches(self.key_host.as_deref(), &uri) {
            return Err(AiError::NotConfigured(
                "the API key was saved for another address; save it again".into(),
            ));
        }
        Ok(())
    }

    /// Whether a request carries a secret besides the key: extra headers.
    /// Like the key, they go only to the address they were saved for.
    pub fn has_secret_headers(&self) -> bool {
        !self.extra_headers.is_empty()
    }

    /// The headers a request carries beyond the fixed ones, checked again
    /// here: a settings file written by hand cannot smuggle a line break
    /// or a `Host` in. Names are sent as written.
    pub(crate) fn extra_header_pairs(&self) -> Result<Vec<(String, String)>, AiError> {
        let key_header = self
            .key_header
            .as_deref()
            .filter(|_| self.kind == ProviderKind::OpenAiCompatible);
        check_headers(&self.extra_headers, key_header).map_err(|problem| {
            AiError::NotConfigured(format!(
                "an extra request header is not valid ({problem:?})"
            ))
        })?;
        Ok(self
            .extra_headers
            .iter()
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect())
    }

    /// The caller name for tool calls and the audit log:
    /// `ai:<provider>/<model>`.
    pub fn caller(&self) -> String {
        format!("ai:{}/{}", self.id, self.model)
    }

    /// The base URL without trailing slashes.
    pub(crate) fn base(&self) -> &str {
        self.base_url.trim().trim_end_matches('/')
    }
}

/// The host of `url`, lowercased, without the port, the user info or the
/// brackets of an IPv6 address: `https://user@API.example.com:8443/v1` is
/// `api.example.com`, `http://[::1]:11434` is `::1`. `None` when the URL
/// has no host or cannot be parsed. It reads the URL as the HTTP client
/// does, so for `http://127.0.0.1@evil.com` it is `evil.com`.
pub fn url_host(url: &str) -> Option<String> {
    uri_host(&parse_url(url)?)
}

/// `url` parsed as the HTTP client parses it, when it is a full URL with a
/// scheme. A bare `localhost:11434` parses too, as an authority alone, but
/// the client cannot send to it, so it names no host here.
fn parse_url(url: &str) -> Option<ureq::http::Uri> {
    url.trim()
        .parse::<ureq::http::Uri>()
        .ok()
        .filter(|uri| uri.scheme().is_some())
}

fn uri_host(uri: &ureq::http::Uri) -> Option<String> {
    // The same steps as the client's own `Authority::host`, done here so an
    // odd authority gives `None` rather than a panic: the part after the
    // last `@`, then up to the `]` of an IPv6 address or the `:` of a port.
    let authority = uri.authority()?.as_str();
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        &rest[..rest.find(']')?]
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Whether `url` names this computer: the host is `localhost`, an address in
/// 127.0.0.0/8 or `::1`. Names that merely start with one of those
/// (`localhost.example.com`) do not count. Only these may be reached over
/// plain `http://` unless the provider allows insecure connections.
pub fn is_loopback_url(url: &str) -> bool {
    parse_url(url).is_some_and(|uri| is_loopback_uri(&uri))
}

fn is_loopback_uri(uri: &ureq::http::Uri) -> bool {
    let Some(host) = uri_host(uri) else {
        return false;
    };
    host == "localhost"
        || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        || host
            .parse::<Ipv6Addr>()
            .is_ok_and(|ip| ip == Ipv6Addr::LOCALHOST)
}

/// The origin of `url`: lowercased scheme, host and port, the port written
/// out even where it is the scheme's default (`https://API.example.com/v1`
/// is `https://api.example.com:443`, `http://[::1]:11434` is
/// `http://[::1]:11434`). `None` when the URL has no scheme or host.
pub fn url_origin(url: &str) -> Option<String> {
    uri_origin(&parse_url(url)?)
}

fn uri_origin(uri: &ureq::http::Uri) -> Option<String> {
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    let host = uri_host(uri)?;
    let port = match uri.port_u16() {
        Some(port) => port,
        None => match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        },
    };
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Some(format!("{scheme}://{host}:{port}"))
}

/// Whether a key saved for `saved` may go to `uri`: the same origin. A bare
/// host left from older settings, which [`ProviderConfig::upgrade_key_binding`]
/// could not turn into an origin, says nothing about scheme and port and
/// matches nothing.
fn key_matches(saved: Option<&str>, uri: &ureq::http::Uri) -> bool {
    let Some(saved) = saved else {
        return true;
    };
    let saved = saved.trim();
    // Written by hand, the origin may lack its port or have capitals:
    // compare it as `url_origin` would give it.
    saved.contains("://") && url_origin(saved).is_some_and(|saved| uri_origin(uri) == Some(saved))
}

/// An address as typed, with `https://` put in front when it has no scheme
/// (`api.example.com/v1`). Anything else is left as it is.
pub fn with_scheme(url: &str) -> String {
    let url = url.trim();
    if url.is_empty() || url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    }
}

/// A tool as the model sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// The JSON Schema of the arguments.
    pub schema: Value,
}

/// The tool list for the model, sorted by name. Built once and reused, it is
/// byte for byte the same on every request, which keeps the providers'
/// prompt caches valid.
pub fn tool_defs<'a>(specs: impl IntoIterator<Item = &'a ToolSpec>) -> Vec<ToolDef> {
    let mut tools: Vec<ToolDef> = specs
        .into_iter()
        .map(|spec| ToolDef {
            name: spec.name.to_string(),
            description: spec.description.to_string(),
            schema: spec.schema(),
        })
        .collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    tools
}

/// Why the model stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// It finished its answer.
    EndTurn,
    /// It wants the tool calls in its message run.
    ToolUse,
    /// It ran into the output limit, mid-answer.
    MaxTokens,
    /// It, or the provider's safety filter, declined.
    Refusal,
    /// Anything else, by the provider's name for it.
    Other(String),
}

/// The tokens one request used, as the provider counted them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Everything that was sent, what the provider took from its cache
    /// included.
    pub input: u64,
    /// What the model wrote, thinking included.
    pub output: u64,
    /// The part of `input` the provider read from its cache.
    pub cached: u64,
}

/// One finished reply.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelResponse {
    pub content: Vec<ContentBlock>,
    pub stop: StopReason,
    /// What the request used, when the provider said. A server that does
    /// not report it leaves this `None`: unknown, not zero.
    pub usage: Option<Usage>,
}

/// A model a provider offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    /// A readable name, when the provider gives one.
    pub name: Option<String>,
}

/// What one request to a model carries.
pub struct Request<'a> {
    pub system: &'a str,
    pub tools: &'a [ToolDef],
    pub messages: &'a [Message],
    /// A cap on the reply, in tokens, where the caller wants one sent (see
    /// [`ProviderConfig::output_cap`]); `None` leaves the provider's own.
    pub max_output_tokens: Option<u32>,
}

/// A piece of a reply as it arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Text of the answer.
    Text(&'a str),
    /// The model's thinking. Shown, never part of the answer and never an
    /// instruction.
    Thinking(&'a str),
}

/// A model provider, ready to call.
pub trait Provider: Send + Sync {
    fn config(&self) -> &ProviderConfig;

    /// Send `request` and stream the reply: `on_piece` gets the text, and
    /// the thinking, as it arrives. Blocks until the reply is complete, fails, or `cancel` is
    /// set ([`AiError::Cancelled`]).
    fn stream(
        &self,
        request: &Request<'_>,
        on_piece: &mut dyn FnMut(Piece<'_>),
        cancel: &AtomicBool,
    ) -> Result<ModelResponse, AiError>;

    /// The models the provider offers, sorted by id.
    fn list_models(&self, cancel: &AtomicBool) -> Result<Vec<ModelInfo>, AiError>;
}

/// A provider for `config`, with its API key if it has one. The key is
/// kept in memory only and sent only to `config.base_url`: redirects are not
/// followed. Every request is checked first: plain `http://` goes only to
/// this computer unless [`ProviderConfig::allow_insecure`] is set, and the
/// key goes only to [`ProviderConfig::key_host`] when one is recorded; a
/// request that fails either check is not sent and ends with
/// [`AiError::NotConfigured`].
pub fn connect(config: ProviderConfig, api_key: Option<String>) -> Box<dyn Provider> {
    let api_key = api_key.filter(|key| !key.trim().is_empty());
    match config.kind {
        ProviderKind::Anthropic => Box::new(anthropic::Anthropic::new(config, api_key)),
        ProviderKind::OpenAiCompatible => Box::new(openai::OpenAi::new(config, api_key)),
    }
}

/// What "test connection" found out.
#[derive(Debug)]
pub struct ProbeResult {
    /// A tiny request was answered.
    pub ok: bool,
    /// The models the server lists (empty when it has no list).
    pub models: Vec<ModelInfo>,
    /// The model the test used: the provider's, or the first listed.
    pub model: String,
    /// What the server and model can do; the provider's own while the test
    /// did not get that far.
    pub capabilities: Capabilities,
    /// Why not, when it was not [`Self::ok`].
    pub error: Option<AiError>,
}

/// The tool the test offers; the model is told not to call it. A server
/// that takes tools takes this; one that does not refuses the request, and
/// the test goes on without it.
fn probe_tool() -> ToolDef {
    ToolDef {
        name: "probe_noop".into(),
        description: "Connection test tool. Do not call it.".into(),
        schema: serde_json::json!({"type": "object", "properties": {}}),
    }
}

/// Test a provider: list its models, then send one tiny request with a
/// probe tool. A server or model that refuses the tool is recorded as
/// without tools (it then runs as plain question and answer), one that does
/// not stream is asked once more without streaming. Nothing here uses the
/// user's documents. The answer says plainly which of these worked, or what
/// failed.
pub fn probe(config: &ProviderConfig, api_key: Option<String>, cancel: &AtomicBool) -> ProbeResult {
    let mut result = ProbeResult {
        ok: false,
        models: Vec::new(),
        model: config.model.trim().to_string(),
        capabilities: config.capabilities,
        error: None,
    };
    let key = api_key.filter(|key| !key.trim().is_empty());
    match connect(config.clone(), key.clone()).list_models(cancel) {
        Ok(models) => result.models = models,
        // The server is not there, or the key is refused: no use asking
        // for a reply. Anything else (many servers have no list) is left
        // to the request below.
        Err(
            error @ (AiError::Auth { .. }
            | AiError::Network(_)
            | AiError::Reset(_)
            | AiError::NotConfigured(_)
            | AiError::InvalidAddress(_)
            | AiError::Cancelled),
        ) => {
            result.error = Some(error);
            return result;
        }
        Err(_) => {}
    }
    if result.model.is_empty() {
        match result.models.first() {
            Some(first) => result.model = first.id.clone(),
            None => {
                result.error = Some(AiError::NotConfigured("no model is chosen".into()));
                return result;
            }
        }
    }
    let attempt = |tools: bool, streaming: bool| -> Result<(), AiError> {
        let mut config = config.clone();
        config.model = result.model.clone();
        config.capabilities = Capabilities { tools, streaming };
        let provider = connect(config, key.clone());
        let tool = [probe_tool()];
        let messages = [Message::user(vec![ContentBlock::text("ping")])];
        let request = Request {
            system: "This is a connection test. Reply with the single word OK.",
            tools: if tools { &tool } else { &[] },
            messages: &messages,
            max_output_tokens: Some(32),
        };
        provider.stream(&request, &mut |_| {}, cancel).map(drop)
    };
    // Errors another request would not mend.
    let final_error = |error: &AiError| {
        matches!(
            error,
            AiError::Auth { .. }
                | AiError::RateLimited { .. }
                | AiError::NotConfigured(_)
                | AiError::InvalidAddress(_)
                | AiError::Cancelled
        )
    };
    let (mut tools, mut streaming) = (true, true);
    let mut outcome = attempt(true, true);
    if outcome.as_ref().is_err_and(AiError::is_tools_unsupported) {
        tools = false;
        outcome = attempt(false, true);
    }
    if outcome.as_ref().is_err_and(|error| !final_error(error)) {
        let mut plain = attempt(tools, false);
        if tools && plain.as_ref().is_err_and(AiError::is_tools_unsupported) {
            plain = attempt(false, false);
            if plain.is_ok() {
                tools = false;
            }
        }
        if plain.is_ok() {
            streaming = false;
            outcome = plain;
        }
    }
    match outcome {
        Ok(()) => {
            result.ok = true;
            result.capabilities = Capabilities { tools, streaming };
        }
        Err(error) => result.error = Some(error),
    }
    result
}

/// Reads one provider's stream: each server-sent event goes to `event`,
/// then `finish` builds the reply.
pub(crate) trait Decoder {
    fn event(
        &mut self,
        event: &sse::Event,
        on_piece: &mut dyn FnMut(Piece<'_>),
    ) -> Result<(), AiError>;
    fn finish(self, on_piece: &mut dyn FnMut(Piece<'_>)) -> Result<ModelResponse, AiError>;
}

/// Read `body` as server-sent events through `decoder`.
pub(crate) fn decode<D: Decoder>(
    mut body: Body,
    mut decoder: D,
    on_piece: &mut dyn FnMut(Piece<'_>),
    cancel: &AtomicBool,
) -> Result<ModelResponse, AiError> {
    let mut parser = sse::Parser::default();
    while let Some(chunk) = body.next(cancel)? {
        for event in parser.feed(&chunk)? {
            decoder.event(&event, on_piece)?;
        }
    }
    if let Some(event) = parser.finish()? {
        decoder.event(&event, on_piece)?;
    }
    if !body.received_any() {
        // A clean end with nothing sent: the same as a reset.
        return Err(AiError::Reset(
            "the connection closed without a reply".into(),
        ));
    }
    decoder.finish(on_piece)
}

/// Count `more` into a reply's text, which may not go past
/// [`MAX_RESPONSE_CHARS`]. Checked before the text is kept or shown.
pub(crate) fn add_text(total: &mut usize, more: &str) -> Result<(), AiError> {
    *total += more.chars().count();
    if *total > MAX_RESPONSE_CHARS {
        return Err(AiError::TooLarge(format!(
            "the reply is longer than {MAX_RESPONSE_CHARS} characters"
        )));
    }
    Ok(())
}

/// A reply may ask for at most [`MAX_TOOL_CALLS`] calls; `count` is how
/// many it would have with the new one.
pub(crate) fn check_tool_count(count: usize) -> Result<(), AiError> {
    if count > MAX_TOOL_CALLS {
        return Err(AiError::TooLarge(format!(
            "the reply asks for more than {MAX_TOOL_CALLS} tool calls"
        )));
    }
    Ok(())
}

/// A tool name is 1 to [`MAX_TOOL_NAME_BYTES`] of `A-Z a-z 0-9 _ -`, as the
/// providers themselves require. Anything else would be shown in the
/// approval dialog and written to the audit log as the model chose it.
pub(crate) fn check_tool_name(name: &str) -> Result<(), AiError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_TOOL_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(AiError::BadResponse(format!(
            "the model asked for a tool with an invalid name ({} bytes); names are up to {MAX_TOOL_NAME_BYTES} letters, digits, _ or -",
            name.len()
        )))
    }
}

/// A tool input of `len` bytes of JSON text may be kept.
pub(crate) fn check_tool_input(len: usize) -> Result<(), AiError> {
    if len > MAX_TOOL_INPUT_BYTES {
        return Err(AiError::TooLarge(format!(
            "a tool input is larger than {} MiB",
            MAX_TOOL_INPUT_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

/// A tool call's input from the JSON text the model streamed: the object,
/// or an empty object and the text when it is not a JSON object.
pub(crate) fn parse_input(json: &str) -> (Value, Option<String>) {
    if json.trim().is_empty() || json.trim() == "null" {
        return (Value::Object(Default::default()), None);
    }
    match serde_json::from_str::<Value>(json) {
        Ok(value @ Value::Object(_)) => (value, None),
        _ => (Value::Object(Default::default()), Some(json.to_string())),
    }
}

pub(crate) fn parse_json(data: &str) -> Result<Value, AiError> {
    serde_json::from_str(data).map_err(|_| {
        AiError::BadResponse(format!(
            "an event is not JSON: {}",
            crate::error::shorten(data)
        ))
    })
}

/// The reply was cut before the provider said it was complete.
pub(crate) fn cut_off() -> AiError {
    AiError::Network("the connection closed before the reply was complete".into())
}

/// Fetch a model list as JSON.
pub(crate) fn fetch_json(
    agent: &ureq::Agent,
    request: http::HttpRequest,
    cancel: &AtomicBool,
) -> Result<Value, AiError> {
    let text = http::send(agent, request).text(cancel)?;
    serde_json::from_str(&text)
        .map_err(|_| AiError::BadResponse("the model list is not JSON".into()))
}

/// The `data` array of a model list (both formats use it).
pub(crate) fn models_from(
    list: &Value,
    name_field: Option<&str>,
) -> Result<Vec<ModelInfo>, AiError> {
    let data = list
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::BadResponse("the model list has no data".into()))?;
    let mut models: Vec<ModelInfo> = data
        .iter()
        .filter_map(|model| {
            let id = model.get("id")?.as_str()?.to_string();
            let name = name_field
                .and_then(|field| model.get(field))
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(ModelInfo { id, name })
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_list_is_sorted_and_stable() {
        let first = tool_defs(aster_tools::tools());
        let second = tool_defs(aster_tools::tools());
        assert_eq!(first, second);
        assert!(first.windows(2).all(|pair| pair[0].name < pair[1].name));
        let text = |tools: &[ToolDef]| {
            tools
                .iter()
                .map(|tool| tool.schema.to_string())
                .collect::<String>()
        };
        assert_eq!(text(&first), text(&second));
    }

    #[test]
    fn inputs_must_be_json_objects() {
        assert_eq!(parse_input(""), (serde_json::json!({}), None));
        assert_eq!(
            parse_input(r#"{"a":1}"#),
            (serde_json::json!({"a": 1}), None)
        );
        assert_eq!(
            parse_input(r#"{"a":"#),
            (serde_json::json!({}), Some(r#"{"a":"#.into()))
        );
        assert_eq!(
            parse_input("[1]"),
            (serde_json::json!({}), Some("[1]".into()))
        );
    }

    #[test]
    fn presets_fill_in_their_defaults() {
        let config = ProviderConfig::from_preset("main", Preset::Anthropic);
        assert_eq!(config.kind, ProviderKind::Anthropic);
        assert_eq!(config.base_url, "https://api.anthropic.com");
        assert_eq!(config.model, "claude-opus-5-5");
        assert_eq!(config.caller(), "ai:main/claude-opus-5-5");
        let deepseek = ProviderConfig::from_preset("ds", Preset::DeepSeek);
        assert_eq!(deepseek.kind, ProviderKind::OpenAiCompatible);
        assert_eq!(deepseek.model, "");
        for preset in Preset::ALL {
            assert_eq!(Preset::from_key(preset.key()), Some(preset));
        }
    }

    #[test]
    fn hosts_are_read_as_the_client_reads_them() {
        assert_eq!(
            url_host("https://user:pw@API.Example.com:8443/v1").as_deref(),
            Some("api.example.com")
        );
        assert_eq!(url_host(" http://[::1]:11434/v1 ").as_deref(), Some("::1"));
        assert_eq!(
            url_host("http://127.0.0.1@evil.com").as_deref(),
            Some("evil.com")
        );
        assert_eq!(
            url_host("https://api.anthropic.com").as_deref(),
            Some("api.anthropic.com")
        );
        assert_eq!(url_host("not a url"), None);
        assert_eq!(url_host("/v1/models"), None);
        assert_eq!(url_host("localhost:11434"), None);
        assert_eq!(url_host(""), None);
    }

    #[test]
    fn only_this_computer_is_loopback() {
        for url in [
            "http://localhost:11434/v1",
            "http://LOCALHOST",
            "http://127.0.0.1",
            "http://127.8.9.10:8080/v1",
            "http://[::1]",
            "http://[::1]:11434/v1",
            "http://[0:0:0:0:0:0:0:1]/",
        ] {
            assert!(is_loopback_url(url), "{url}");
        }
        for url in [
            "http://192.168.1.5",
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "http://127.0.0.1@evil.com",
            "http://localhost@evil.com/v1",
            "http://evil.com#@localhost",
            "http://[::2]",
            "http://128.0.0.1",
            "http://0.0.0.0",
            "localhost:11434",
            "",
        ] {
            assert!(!is_loopback_url(url), "{url}");
        }
    }

    fn custom(base_url: &str) -> ProviderConfig {
        let mut config = ProviderConfig::from_preset("c", Preset::Custom);
        config.base_url = base_url.into();
        config
    }

    #[test]
    fn plain_http_goes_only_to_this_computer_unless_allowed() {
        let allowed = |config: &ProviderConfig, url: &str| config.check_request(url, false);
        assert!(allowed(&custom(""), "http://127.0.0.1:8080/v1/models").is_ok());
        assert!(allowed(&custom(""), "http://[::1]/v1/models").is_ok());
        assert!(allowed(&custom(""), "https://192.168.1.5/v1/models").is_ok());
        for url in [
            "http://192.168.1.5/v1/models",
            "http://localhost.evil.com/v1/models",
            "http://127.0.0.1@evil.com/v1/models",
            "ftp://127.0.0.1/v1/models",
        ] {
            assert_eq!(
                allowed(&custom(""), url).unwrap_err().kind(),
                "not_configured",
                "{url}"
            );
        }
        // An address that is no address at all has a kind of its own, so
        // the interface can say so in the person's language.
        for url in [
            "127.0.0.1/v1/models",
            "http://localhost:127.0.0.1:18434/models",
        ] {
            let error = allowed(&custom(""), url).unwrap_err();
            assert_eq!(error.kind(), "invalid_address", "{url}");
            assert!(!error.is_retryable());
        }
        let mut insecure = custom("");
        insecure.allow_insecure = true;
        assert!(allowed(&insecure, "http://192.168.1.5/v1/models").is_ok());
        // Allowing insecure connections does not allow other schemes.
        assert!(allowed(&insecure, "ftp://192.168.1.5/v1/models").is_err());
    }

    #[test]
    fn origins_have_scheme_host_and_port() {
        assert_eq!(
            url_origin("https://API.Example.com/v1").as_deref(),
            Some("https://api.example.com:443")
        );
        assert_eq!(
            url_origin("http://localhost:11434/v1").as_deref(),
            Some("http://localhost:11434")
        );
        assert_eq!(
            url_origin("http://[::1]/v1").as_deref(),
            Some("http://[::1]:80")
        );
        assert_eq!(url_origin("localhost:11434"), None);
    }

    #[test]
    fn a_key_saved_for_an_origin_keeps_to_its_port_and_scheme() {
        let mut config = custom("http://localhost:11434/v1");
        config.key_host = url_origin(&config.base_url);
        assert!(
            config
                .check_request("http://localhost:11434/v1/models", true)
                .is_ok()
        );
        // Another port on the same computer: another service.
        assert!(
            config
                .check_request("http://localhost:8080/v1/models", true)
                .is_err()
        );
        // The same host over another scheme.
        let mut secure = custom("https://api.example.com/v1");
        secure.key_host = url_origin(&secure.base_url);
        secure.allow_insecure = true;
        assert!(
            secure
                .check_request("https://api.example.com:443/v1/x", true)
                .is_ok()
        );
        assert!(
            secure
                .check_request("http://api.example.com/v1/x", true)
                .is_err()
        );
        // Without the key the request may go.
        assert!(
            config
                .check_request("http://localhost:8080/v1/models", false)
                .is_ok()
        );
        // An origin written by hand without its port means the default one.
        secure.key_host = Some("HTTPS://api.example.com".into());
        assert!(
            secure
                .check_request("https://api.example.com/v1/x", true)
                .is_ok()
        );
        // A bare host left from older settings says nothing of scheme and
        // port: the key is not sent until it is saved again.
        secure.key_host = Some("api.example.com".into());
        assert!(
            secure
                .check_request("https://api.example.com/v1/x", true)
                .is_err()
        );
    }

    #[test]
    fn a_key_goes_only_to_the_host_it_was_saved_for() {
        let mut config = custom("https://api.example.com/v1");
        assert!(config.key_matches_host(), "no saved host: as before");
        assert!(
            config
                .check_request("https://api.example.com/v1/models", true)
                .is_ok()
        );

        config.key_host = Some("https://api.example.com".into());
        assert!(config.key_matches_host());
        assert!(
            config
                .check_request("https://api.example.com/v1/models", true)
                .is_ok()
        );

        config.base_url = "https://other.example.com/v1".into();
        assert!(!config.key_matches_host());
        let error = config
            .check_request("https://other.example.com/v1/models", true)
            .unwrap_err();
        assert_eq!(error.kind(), "not_configured");
        assert!(error.to_string().contains("save it again"), "{error}");
        // Without the key, nothing secret goes out, so the request may.
        assert!(
            config
                .check_request("https://other.example.com/v1/models", false)
                .is_ok()
        );

        // The saved origin is compared as `url_origin` gives it.
        config.base_url = "http://[::1]:11434/v1".into();
        config.key_host = Some("http://[::1]:11434".into());
        assert!(config.key_matches_host());
        config.base_url = "https://API.EXAMPLE.com".into();
        config.key_host = Some("HTTPS://Api.Example.Com".into());
        assert!(config.key_matches_host());
        // A base URL without a host never matches a saved host.
        config.base_url = "nowhere".into();
        assert!(!config.key_matches_host());
    }

    #[test]
    fn a_bare_host_from_older_settings_becomes_an_origin_or_matches_nothing() {
        // Still on the host it was saved for: scheme and port are the
        // address's.
        let mut config = custom("http://localhost:11434/v1");
        config.key_host = Some("localhost".into());
        assert!(config.upgrade_key_binding());
        assert_eq!(config.key_host.as_deref(), Some("http://localhost:11434"));
        assert!(config.key_matches_host());
        config.base_url = "http://localhost:8080/v1".into();
        assert!(!config.key_matches_host(), "another port");
        // Moved to another host before the upgrade: it cannot be told which
        // scheme and port the key was for, so it goes nowhere.
        let mut moved = custom("https://other.example.com/v1");
        moved.key_host = Some("api.example.com".into());
        assert!(!moved.upgrade_key_binding());
        assert!(!moved.key_matches_host());
        assert!(
            moved
                .check_request("https://api.example.com/v1", true)
                .is_err()
        );
        // An origin or no binding at all is left alone.
        let mut fine = custom("https://api.example.com/v1");
        assert!(!fine.upgrade_key_binding());
        fine.key_host = Some("https://api.example.com:443".into());
        assert!(!fine.upgrade_key_binding());
    }

    #[test]
    fn addresses_without_a_scheme_get_https() {
        assert_eq!(
            with_scheme(" api.example.com/v1 "),
            "https://api.example.com/v1"
        );
        assert_eq!(with_scheme("http://localhost:1"), "http://localhost:1");
        assert_eq!(with_scheme(""), "");
        assert_eq!(
            url_origin(&with_scheme("api.example.com")).as_deref(),
            Some("https://api.example.com:443")
        );
    }

    #[test]
    fn tool_names_are_checked() {
        assert!(check_tool_name("read_document").is_ok());
        assert!(check_tool_name("a-B_9").is_ok());
        assert!(check_tool_name(&"n".repeat(MAX_TOOL_NAME_BYTES)).is_ok());
        for bad in [
            String::new(),
            "n".repeat(MAX_TOOL_NAME_BYTES + 1),
            "read document".into(),
            "read\u{1b}[2Jdocument".into(),
            "名前".into(),
            "a.b".into(),
            "a/b".into(),
        ] {
            assert_eq!(
                check_tool_name(&bad).unwrap_err().kind(),
                "bad_response",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn counts_and_sizes_are_bounded() {
        let mut total = 0;
        add_text(&mut total, &"字".repeat(MAX_RESPONSE_CHARS)).unwrap();
        assert_eq!(add_text(&mut total, "x").unwrap_err().kind(), "too_large");
        assert!(check_tool_count(MAX_TOOL_CALLS).is_ok());
        assert!(check_tool_count(MAX_TOOL_CALLS + 1).is_err());
        assert!(check_tool_input(MAX_TOOL_INPUT_BYTES).is_ok());
        assert!(check_tool_input(MAX_TOOL_INPUT_BYTES + 1).is_err());
    }

    #[test]
    fn header_names_and_values_are_checked() {
        assert_eq!(check_header("X-Team", "blue"), Ok(()));
        assert_eq!(check_header("x-a.b_c", "a b\tc"), Ok(()));
        for reserved in [
            "Host",
            "content-length",
            "Content-Type",
            "TRANSFER-ENCODING",
            "Connection",
            "Upgrade",
            "Proxy-Authorization",
            "te",
            "expect",
            "x-api-key",
            "authorization",
        ] {
            assert_eq!(
                check_header(reserved, "x"),
                Err(HeaderProblem::Reserved),
                "{reserved}"
            );
        }
        assert_eq!(check_header("", "x"), Err(HeaderProblem::EmptyName));
        for name in ["a b", "a:b", "a\r\nb", "é", &"n".repeat(65)] {
            assert_eq!(
                check_header(name, "x"),
                Err(HeaderProblem::BadName),
                "{name}"
            );
        }
        for value in [
            "",
            "a\r\nb: c",
            "a\nb",
            "a\0b",
            " padded",
            &"v".repeat(2049),
        ] {
            assert_eq!(
                check_header("x-a", value),
                Err(HeaderProblem::BadValue),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_list_of_headers_has_no_repeats_and_a_limit() {
        let one = |name: &str| ExtraHeader::new(name, "v");
        assert_eq!(check_headers(&[one("x-a"), one("x-b")], None), Ok(()));
        assert_eq!(
            check_headers(&[one("x-a"), one("X-A")], None),
            Err(HeaderProblem::Duplicate)
        );
        // The key's own header counts as a name too.
        assert_eq!(
            check_headers(&[one("api-key")], Some("API-Key")),
            Err(HeaderProblem::Duplicate)
        );
        let many: Vec<ExtraHeader> = (0..9).map(|n| one(&format!("x-{n}"))).collect();
        assert_eq!(check_headers(&many, None), Err(HeaderProblem::TooMany));
    }
}
