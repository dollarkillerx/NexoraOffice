//! Asking again and token usage against a mock provider on 127.0.0.1.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aster_ai::{
    AgentEvent, AgentOptions, AiError, ContextBudget, Message, Preset, Provider, ProviderConfig,
    RetryPolicy, TurnContext, TurnEnd, connect, run, tool_defs, user_message,
};
use aster_tools::ToolResult;
use common::{Block, MockServer, Reply, anthropic, openai, pieces};
use serde_json::Value;

fn anthropic_provider(server: &MockServer) -> Box<dyn Provider> {
    let mut config = ProviderConfig::from_preset("anthropic", Preset::Anthropic);
    config.base_url = server.base.clone();
    config.context = ContextBudget::Tokens(131_072);
    connect(config, Some("test-key".into()))
}

fn openai_provider(server: &MockServer) -> Box<dyn Provider> {
    let mut config = ProviderConfig::from_preset("local", Preset::Custom);
    config.base_url = format!("{}/v1", server.base);
    config.model = "test-model".into();
    config.context = ContextBudget::Tokens(131_072);
    connect(config, None)
}

fn quick() -> AgentOptions {
    AgentOptions {
        retry: RetryPolicy {
            max_retries: 3,
            base: Duration::from_millis(5),
            max_wait: Duration::from_millis(300),
        },
        ..AgentOptions::default()
    }
}

fn nothing(_: &str, _: &Value) -> ToolResult {
    ToolResult {
        text: "[]".into(),
        is_error: false,
    }
}

fn hello() -> Vec<Message> {
    vec![user_message("hi", &TurnContext::default())]
}

struct Turn {
    result: Result<TurnEnd, AiError>,
    events: Vec<AgentEvent>,
}

impl Turn {
    fn text(&self) -> String {
        self.events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::TextDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn retries(&self) -> Vec<(u32, &'static str)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Retrying { attempt, kind, .. } => Some((*attempt, *kind)),
                _ => None,
            })
            .collect()
    }
}

fn turn(provider: &dyn Provider, options: &AgentOptions) -> Turn {
    let mut events = Vec::new();
    let mut conversation = hello();
    let result = run(
        provider,
        &mut conversation,
        &tool_defs(aster_tools::tools()),
        &nothing,
        options,
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    );
    Turn { result, events }
}

fn good() -> Reply {
    Reply::stream(anthropic(&[Block::Text("Fine.")], "end_turn"))
}

fn status(code: u16) -> Reply {
    Reply::Status {
        status: code,
        body: r#"{"type":"error","error":{"type":"api_error","message":"later"}}"#.into(),
    }
}

#[test]
fn busy_statuses_are_asked_again_and_shown_quietly() {
    for (code, kind) in [
        (429, "rate_limited"),
        (500, "server"),
        (502, "server"),
        (503, "server"),
        (529, "server"),
    ] {
        let server = MockServer::start(vec![status(code), good()]);
        let result = turn(&*anthropic_provider(&server), &quick());
        assert_eq!(result.result, Ok(TurnEnd::Finished), "{code}");
        assert_eq!(result.text(), "Fine.", "{code}");
        assert_eq!(result.retries(), vec![(1, kind)], "{code}");
        assert_eq!(server.requests().len(), 2, "{code}");
    }
}

#[test]
fn an_openai_compatible_server_is_asked_again_too() {
    let server = MockServer::start(vec![
        status(503),
        Reply::stream(openai(&[Block::Text("Fine.")], "stop")),
    ]);
    let result = turn(&*openai_provider(&server), &quick());
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.text(), "Fine.");
    assert_eq!(result.retries(), vec![(1, "server")]);
}

#[test]
fn it_gives_up_after_three_more_tries() {
    let server = MockServer::start(vec![
        status(529),
        status(529),
        status(529),
        status(529),
        good(),
    ]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert!(matches!(
        result.result,
        Err(AiError::Server { status: 529, .. })
    ));
    assert_eq!(server.requests().len(), 4, "one try and three more");
    assert_eq!(
        result.retries(),
        vec![(1, "server"), (2, "server"), (3, "server")]
    );
    assert!(matches!(
        result.events.last(),
        Some(AgentEvent::Error(AiError::Server { .. }))
    ));
}

#[test]
fn other_client_errors_are_not_asked_again() {
    for code in [400, 401, 403, 404, 413, 422] {
        let server = MockServer::start(vec![status(code), good()]);
        let result = turn(&*anthropic_provider(&server), &quick());
        assert!(result.result.is_err(), "{code}");
        assert!(result.retries().is_empty(), "{code}");
        assert_eq!(server.requests().len(), 1, "{code}");
    }
}

#[test]
fn a_policy_without_retries_asks_once() {
    let server = MockServer::start(vec![status(503), good()]);
    let options = AgentOptions {
        retry: RetryPolicy::none(),
        ..AgentOptions::default()
    };
    let result = turn(&*anthropic_provider(&server), &options);
    assert!(result.result.is_err());
    assert_eq!(server.requests().len(), 1);
}

/// `value` seconds from now as an HTTP date.
fn http_date_in(seconds: u64) -> String {
    let then = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + seconds;
    let days = (then / 86_400) as i64;
    let rest = then % 86_400;
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days.rem_euclid(7)) as usize];
    let name = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month - 1) as usize];
    format!(
        "{weekday}, {day:02} {name} {year} {:02}:{:02}:{:02} GMT",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[test]
fn the_servers_retry_after_is_followed_up_to_the_cap() {
    // The cap in this test is 300 ms: both forms ask for far more, and the
    // wait is the cap; the plain backoff (5 ms) would be much shorter.
    for header in [
        "retry-after: 30".to_string(),
        format!("Retry-After: {}", http_date_in(90)),
    ] {
        let server = MockServer::start(vec![Reply::busy(429, &header), good()]);
        let start = Instant::now();
        let result = turn(&*anthropic_provider(&server), &quick());
        assert_eq!(result.result, Ok(TurnEnd::Finished), "{header}");
        assert!(
            start.elapsed() >= Duration::from_millis(280),
            "{header}: {:?}",
            start.elapsed()
        );
        assert!(start.elapsed() < Duration::from_secs(5), "{header}");
        assert_eq!(result.retries(), vec![(1, "rate_limited")]);
    }
    // `retry-after: 0` and a date in the past: at once.
    for header in [
        "retry-after: 0",
        "retry-after: Sun, 06 Nov 1994 08:49:37 GMT",
    ] {
        let server = MockServer::start(vec![Reply::busy(503, header), good()]);
        let mut options = quick();
        options.retry.base = Duration::from_secs(20);
        let start = Instant::now();
        let result = turn(&*anthropic_provider(&server), &options);
        assert_eq!(result.result, Ok(TurnEnd::Finished), "{header}");
        assert!(start.elapsed() < Duration::from_secs(5), "{header}");
    }
}

#[test]
fn cancelling_during_the_wait_ends_the_turn_at_once() {
    let server = MockServer::start(vec![Reply::busy(529, "retry-after: 30"), good()]);
    let provider = anthropic_provider(&server);
    let mut options = quick();
    options.retry.max_wait = Duration::from_secs(60);
    let cancel = AtomicBool::new(false);
    let mut conversation = hello();
    let mut events = Vec::new();
    let start = Instant::now();
    let result = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(300));
            cancel.store(true, Ordering::SeqCst);
        });
        run(
            &*provider,
            &mut conversation,
            &tool_defs(aster_tools::tools()),
            &nothing,
            &options,
            &mut |event| events.push(event),
            &cancel,
        )
    });
    assert_eq!(result, Err(AiError::Cancelled));
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(server.requests().len(), 1, "no second request was sent");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::Retrying { wait_secs: 30, .. }))
    );
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Error(AiError::Cancelled))
    ));
}

#[test]
fn a_reply_that_was_shown_in_part_is_not_asked_again() {
    let all = anthropic(&[Block::Text("Half of an answer")], "end_turn");
    let cut = all[..all.len() - 2].to_vec();
    let server = MockServer::start(vec![
        Reply::Cut {
            pieces: pieces(&cut),
        },
        good(),
    ]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert_eq!(result.text(), "Half of an answer");
    assert!(
        matches!(result.result, Err(AiError::Network(_))),
        "{:?}",
        result.result
    );
    assert!(result.retries().is_empty());
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_busy_error_event_after_thinking_is_not_asked_again_either() {
    // Thinking was shown, then the stream failed.
    let events = vec![
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n".to_string(),
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hm\"}}\n\n".to_string(),
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n".to_string(),
    ];
    let server = MockServer::start(vec![Reply::stream(events), good()]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert!(matches!(
        result.result,
        Err(AiError::Server { status: 529, .. })
    ));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn an_error_event_before_anything_was_shown_is_asked_again() {
    let events = vec![
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n".to_string(),
    ];
    let server = MockServer::start(vec![Reply::stream(events), good()]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.retries(), vec![(1, "server")]);
}

#[test]
fn a_connection_reset_before_any_reply_is_asked_again() {
    let server = MockServer::start(vec![Reply::Reset, good()]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.retries(), vec![(1, "network")]);
    assert_eq!(server.requests().len(), 2);

    // For good: the last error is the connection's.
    let server = MockServer::start(vec![Reply::Reset, Reply::Reset, Reply::Reset, Reply::Reset]);
    let result = turn(&*anthropic_provider(&server), &quick());
    assert!(
        matches!(result.result, Err(AiError::Reset(_))),
        "{:?}",
        result.result
    );
    assert_eq!(result.retries().len(), 3);
}

#[test]
fn a_server_that_is_not_there_is_not_asked_again() {
    let mut config = ProviderConfig::from_preset("local", Preset::Custom);
    config.model = "m".into();
    config.context = ContextBudget::Tokens(131_072);
    // Nothing listens on this port: the connection is refused.
    config.base_url = "http://127.0.0.1:1/v1".into();
    let result = turn(&*connect(config, None), &quick());
    assert!(
        matches!(result.result, Err(AiError::Network(_))),
        "{:?}",
        result.result
    );
    assert!(result.retries().is_empty());
}

fn usage_events(turn: &Turn) -> Vec<(u64, u64, u64)> {
    turn.events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Usage {
                input,
                output,
                cached,
            } => Some((*input, *output, *cached)),
            _ => None,
        })
        .collect()
}

#[test]
fn anthropic_usage_is_added_up_from_the_start_and_the_end() {
    let mut events = anthropic(&[Block::Text("Fine.")], "end_turn");
    events[0] = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\",\"content\":[],\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":40,\"cache_creation_input_tokens\":10,\"output_tokens\":1}}}\n\n".to_string();
    let server = MockServer::start(vec![Reply::stream(events)]);
    let result = turn(&*anthropic_provider(&server), &quick());
    // The fixture's last delta says 5 output tokens; the input counts what
    // was read from and written to the cache as well.
    assert_eq!(usage_events(&result), vec![(150, 5, 40)]);
}

#[test]
fn openai_usage_in_the_last_chunk_is_read_and_unknown_usage_says_nothing() {
    let mut events = openai(&[Block::Text("Fine.")], "stop");
    let done = events.pop().unwrap();
    events.push(
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":321,\"completion_tokens\":45,\"prompt_tokens_details\":{\"cached_tokens\":300}}}\n\n".to_string(),
    );
    events.push(done);
    let server = MockServer::start(vec![
        Reply::stream(events),
        Reply::stream(openai(&[Block::Text("Fine.")], "stop")),
    ]);
    let provider = openai_provider(&server);
    let result = turn(&*provider, &quick());
    assert_eq!(usage_events(&result), vec![(321, 45, 300)]);
    // A local server that is not asked does not get the option.
    assert!(!server.requests()[0].body.contains("stream_options"));
    let result = turn(&*provider, &quick());
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert!(usage_events(&result).is_empty());
}
