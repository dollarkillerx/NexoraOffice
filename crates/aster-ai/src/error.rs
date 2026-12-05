//! The errors a provider call can end with, in the few kinds the interface
//! needs to tell apart: the user can fix a key, wait out a rate limit, retry
//! a server error or check their connection. Messages carry the provider's
//! own words where there are some, never a key.

use std::fmt;

use serde_json::Value;

/// The longest provider message kept, in characters. Error bodies can be
/// whole HTML pages when a proxy answers instead of the API.
const MAX_MESSAGE_CHARS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    /// The key was refused (401, 403).
    Auth { status: u16, message: String },
    /// Too many requests (429). `retry_after` is in seconds, when the
    /// provider said.
    RateLimited {
        status: u16,
        message: String,
        retry_after: Option<u64>,
    },
    /// The provider failed or is overloaded (5xx, Anthropic's 529).
    /// `retry_after` is in seconds, when the provider said.
    Server {
        status: u16,
        message: String,
        retry_after: Option<u64>,
    },
    /// The provider refused the request itself (another 4xx): an unknown
    /// model, a request too large for the context window.
    InvalidRequest { status: u16, message: String },
    /// No connection, a TLS failure, a timeout or a connection that closed
    /// in the middle of a reply.
    Network(String),
    /// The connection was reset or closed before any of the reply arrived:
    /// nothing was received, so asking again is safe. The interface treats
    /// it as [`AiError::Network`] (same [`kind`](AiError::kind)).
    Reset(String),
    /// The caller set the cancel flag.
    Cancelled,
    /// The provider answered with something this crate cannot read.
    BadResponse(String),
    /// The provider is not set up well enough to be called: no model
    /// chosen, an address that is refused, a key saved for another address.
    NotConfigured(String),
    /// The address of the provider is not a web address the client can use
    /// (a typo such as `http://localhost:127.0.0.1:18434`). The text is the
    /// address or the parser's words, for the details only: the interface
    /// has its own sentence for it.
    InvalidAddress(String),
    /// The reply went past one of the [`limits`](crate::limits): a line, the
    /// text, a tool input or the number of tool calls.
    TooLarge(String),
    /// The server says the request does not fit its context window (the
    /// words differ from server to server, see [`says_context_exceeded`]).
    /// Raise the context budget of the provider, or send less.
    ContextExceeded { message: String },
    /// Not sent: even with the history shortened as far as it goes, the
    /// request is larger than the provider's context budget.
    ContextTooSmall {
        /// An estimate of what the smallest possible request needs.
        needed_tokens: u64,
        budget_tokens: u64,
    },
}

impl AiError {
    /// A stable key for the interface to pick its translated text by.
    pub fn kind(&self) -> &'static str {
        match self {
            AiError::Auth { .. } => "auth",
            AiError::RateLimited { .. } => "rate_limited",
            AiError::Server { .. } => "server",
            AiError::InvalidRequest { .. } => "invalid_request",
            AiError::Network(_) | AiError::Reset(_) => "network",
            AiError::Cancelled => "cancelled",
            AiError::BadResponse(_) => "bad_response",
            AiError::NotConfigured(_) => "not_configured",
            AiError::InvalidAddress(_) => "invalid_address",
            AiError::TooLarge(_) => "too_large",
            AiError::ContextExceeded { .. } => "context_exceeded",
            AiError::ContextTooSmall { .. } => "context_too_small",
        }
    }

    /// Whether this is a server refusing a request because it does not
    /// take tools: Ollama answers 400 "… does not support tools", vLLM 400
    /// when tool calling is not enabled, llama.cpp wants `--jinja`. The
    /// caller then asks again without the tools. The status must be 400,
    /// 404 or 422 (500 only for llama.cpp's `--jinja` message), and the
    /// message must name tools or functions and say they are not
    /// supported, required or enabled; any other 4xx stays an error.
    pub fn is_tools_unsupported(&self) -> bool {
        let AiError::InvalidRequest { status, message } = self else {
            return matches!(self, AiError::Server { status: 500, message, .. } if message.to_ascii_lowercase().contains("--jinja"));
        };
        if !matches!(status, 400 | 404 | 422) {
            return false;
        }
        let message = message.to_ascii_lowercase();
        let names_tools = ["tool", "function"].iter().any(|w| message.contains(w));
        let says_unsupported = [
            "support",
            "require",
            "enable",
            "jinja",
            "unrecognized",
            "unknown field",
            "not allowed",
            "not available",
        ]
        .iter()
        .any(|w| message.contains(w));
        names_tools && says_unsupported
    }

    /// Whether trying again later can help.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            AiError::RateLimited { .. }
                | AiError::Server { .. }
                | AiError::Network(_)
                | AiError::Reset(_)
        )
    }

    /// Whether the agent asks again by itself (see [`crate::retry`]): rate
    /// limits (429), server errors (5xx, 529) and a connection reset
    /// before any of the reply arrived. A server that refuses tools is not
    /// retried (it is asked again without them), and nothing else is: not
    /// a refused key, not another 4xx, not a connection that failed to
    /// open or broke in the middle of a reply.
    pub fn is_auto_retryable(&self) -> bool {
        matches!(
            self,
            AiError::RateLimited { .. } | AiError::Server { .. } | AiError::Reset(_)
        ) && !self.is_tools_unsupported()
    }

    /// The seconds the provider asked to wait, when it did.
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            AiError::RateLimited { retry_after, .. } | AiError::Server { retry_after, .. } => {
                *retry_after
            }
            _ => None,
        }
    }

    /// The error for an HTTP status the provider answered with, given the
    /// response body and its `retry-after` header.
    pub(crate) fn from_status(status: u16, body: &str, retry_after: Option<&str>) -> AiError {
        let message = error_message(body);
        let retry_after = retry_after.and_then(|value| parse_retry_after(value, unix_now()));
        match status {
            401 | 403 => AiError::Auth { status, message },
            429 => AiError::RateLimited {
                status,
                message,
                retry_after,
            },
            500..=599 => AiError::Server {
                status,
                message,
                retry_after,
            },
            _ if says_context_exceeded(&message) => AiError::ContextExceeded { message },
            _ => AiError::InvalidRequest { status, message },
        }
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let with = |f: &mut fmt::Formatter<'_>, what: &str, status: u16, message: &str| {
            if message.is_empty() {
                write!(f, "{what} (HTTP {status})")
            } else {
                write!(f, "{what} (HTTP {status}): {message}")
            }
        };
        match self {
            AiError::Auth { status, message } => {
                with(f, "The API key was not accepted", *status, message)
            }
            AiError::RateLimited {
                status, message, ..
            } => with(f, "Too many requests", *status, message),
            AiError::Server {
                status, message, ..
            } => with(f, "The provider had a problem", *status, message),
            AiError::InvalidRequest { status, message } => {
                with(f, "The provider refused the request", *status, message)
            }
            AiError::Network(message) | AiError::Reset(message) => {
                write!(f, "Network error: {message}")
            }
            AiError::Cancelled => write!(f, "Stopped"),
            AiError::BadResponse(message) => write!(f, "Unexpected reply: {message}"),
            AiError::NotConfigured(message) => write!(f, "Not set up: {message}"),
            AiError::InvalidAddress(address) => {
                write!(f, "The address is not valid: {address}")
            }
            AiError::TooLarge(message) => write!(f, "The reply is too large: {message}"),
            AiError::ContextExceeded { message } => {
                write!(f, "The request does not fit the model's context: {message}")
            }
            AiError::ContextTooSmall {
                needed_tokens,
                budget_tokens,
            } => write!(
                f,
                "The request needs about {needed_tokens} tokens but the context budget is {budget_tokens}"
            ),
        }
    }
}

impl std::error::Error for AiError {}

/// The message in an error body. Anthropic and OpenAI both put it at
/// `error.message`; some compatible servers use `message` or `error` as a
/// string. Anything else is shown as the start of the body.
pub(crate) fn error_message(body: &str) -> String {
    let text = match serde_json::from_str::<Value>(body) {
        Ok(value) => value
            .pointer("/error/message")
            .or_else(|| value.get("message"))
            .or_else(|| value.get("error").filter(|error| error.is_string()))
            .or_else(|| value.get("detail"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| body.to_string()),
        Err(_) => body.to_string(),
    };
    shorten(text.trim())
}

/// Whether an error message says the request was longer than the model's
/// context: OpenAI ("maximum context length", `context_length_exceeded`),
/// Ollama and llama.cpp ("exceeds the available context size", "prompt is
/// too long"), LM Studio ("context length"), vLLM ("maximum context
/// length", "too many tokens"), Anthropic ("prompt is too long").
pub(crate) fn says_context_exceeded(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "context length",
        "context_length",
        "context window",
        "maximum context",
        "context size",
        "too many tokens",
        "prompt is too long",
        "input is too long",
        "exceeds the available context",
        "exceed the context",
        "exceeds the context",
        "reduce the length of the messages",
        "n_ctx",
    ]
    .iter()
    .any(|pattern| message.contains(pattern))
}

/// The seconds since 1970 now.
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// A `retry-after` header as seconds to wait: a number of seconds, or an
/// HTTP date (`Sun, 06 Nov 1994 08:49:37 GMT`) counted from `now` (seconds
/// since 1970); a date in the past is 0. Anything else is `None`.
pub(crate) fn parse_retry_after(value: &str, now: u64) -> Option<u64> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        // A number too large for 64 bits is just very large.
        return Some(value.parse().unwrap_or(u64::MAX));
    }
    http_date(value).map(|then| then.saturating_sub(now))
}

/// An IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`) as seconds since 1970.
fn http_date(value: &str) -> Option<u64> {
    let mut words = value.split_ascii_whitespace();
    let weekday = words.next()?;
    if !weekday.ends_with(',') || weekday.len() != 4 {
        return None;
    }
    let day: i64 = words.next()?.parse().ok()?;
    let name = words.next()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|month| month.eq_ignore_ascii_case(name))? as i64
        + 1;
    let year: i64 = words.next()?.parse().ok()?;
    let mut clock = words.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    if clock.next().is_some()
        || !words.next()?.eq_ignore_ascii_case("GMT")
        || words.next().is_some()
        || !(1..=31).contains(&day)
        || !(1970..=9999).contains(&year)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

pub(crate) fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_MESSAGE_CHARS {
        return text.to_string();
    }
    let mut short: String = text.chars().take(MAX_MESSAGE_CHARS).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_map_to_kinds() {
        let body = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert_eq!(
            AiError::from_status(401, body, None),
            AiError::Auth {
                status: 401,
                message: "invalid x-api-key".into()
            }
        );
        assert_eq!(
            AiError::from_status(429, "{}", Some("12")),
            AiError::RateLimited {
                status: 429,
                message: "{}".into(),
                retry_after: Some(12)
            }
        );
        assert_eq!(AiError::from_status(529, "", None).kind(), "server");
        assert_eq!(
            AiError::from_status(503, "", Some("7")).retry_after(),
            Some(7)
        );
        assert_eq!(
            AiError::from_status(404, r#"{"error":"model not found"}"#, None),
            AiError::InvalidRequest {
                status: 404,
                message: "model not found".into()
            }
        );
    }

    #[test]
    fn tool_refusals_and_context_errors_are_told_apart() {
        let invalid = |status: u16, message: &str| AiError::InvalidRequest {
            status,
            message: message.into(),
        };
        for (status, message) in [
            (
                400,
                "registry.ollama.ai/library/gemma:2b does not support tools",
            ),
            (400, "auto tool choice requires --enable-auto-tool-choice"),
            (422, "Functions are not supported with this model"),
            (404, "tools not available"),
        ] {
            assert!(invalid(status, message).is_tools_unsupported(), "{message}");
        }
        for (status, message) in [
            (400, "model not found"),
            (400, "invalid tool schema: missing type"),
            (401, "tools are not supported"),
            (429, "tools are not supported"),
            (400, ""),
        ] {
            assert!(
                !invalid(status, message).is_tools_unsupported(),
                "{message}"
            );
        }
        let jinja = AiError::Server {
            status: 500,
            message: "tools param requires --jinja flag".into(),
            retry_after: None,
        };
        assert!(jinja.is_tools_unsupported());
        assert!(!AiError::Network("tools".into()).is_tools_unsupported());

        for body in [
            r#"{"error":{"message":"This model's maximum context length is 4096 tokens"}}"#,
            r#"{"error":"the request exceeds the available context size"}"#,
            r#"{"error":{"message":"Too many tokens"}}"#,
        ] {
            assert_eq!(
                AiError::from_status(400, body, None).kind(),
                "context_exceeded"
            );
        }
        assert_eq!(
            AiError::from_status(400, "{}", None).kind(),
            "invalid_request"
        );
    }

    #[test]
    fn retry_after_is_seconds_or_a_date() {
        assert_eq!(parse_retry_after(" 12 ", 0), Some(12));
        assert_eq!(parse_retry_after("0", 0), Some(0));
        // 1994-11-06 08:49:37 UTC is 784111777.
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_767),
            Some(10)
        );
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_800),
            Some(0)
        );
        for bad in [
            "",
            "soon",
            "-5",
            "1.5",
            "Sun, 32 Nov 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 08:49:37 PST",
        ] {
            assert_eq!(parse_retry_after(bad, 0), None, "{bad:?}");
        }
        assert_eq!(
            parse_retry_after("99999999999999999999999", 0),
            Some(u64::MAX)
        );
    }

    #[test]
    fn only_some_errors_are_retried_by_the_agent() {
        for status in [429, 500, 502, 503, 529] {
            assert!(AiError::from_status(status, "{}", None).is_auto_retryable());
        }
        for status in [400, 401, 403, 404, 413, 422] {
            assert!(!AiError::from_status(status, "{}", None).is_auto_retryable());
        }
        assert!(AiError::Reset("x".into()).is_auto_retryable());
        assert!(!AiError::Network("x".into()).is_auto_retryable());
        assert!(!AiError::Cancelled.is_auto_retryable());
        let jinja = AiError::from_status(500, "tools param requires --jinja flag", None);
        assert!(!jinja.is_auto_retryable());
    }

    #[test]
    fn long_bodies_are_cut() {
        let body = "x".repeat(2000);
        assert_eq!(error_message(&body).chars().count(), MAX_MESSAGE_CHARS + 1);
    }
}
