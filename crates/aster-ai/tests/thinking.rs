//! Claude's thinking over the wire: what is asked for, what is shown, and
//! what goes back inside the tool loop, against a mock provider.

mod common;

use std::sync::atomic::AtomicBool;

use aster_ai::{
    AgentEvent, AgentOptions, AiError, ContentBlock, ContextBudget, Preset, Provider,
    ProviderConfig, Thinking, TurnContext, TurnEnd, connect, run, tool_defs, user_message,
};
use aster_tools::ToolResult;
use common::{MockServer, Reply};
use serde_json::{Value, json};

fn provider(server: &MockServer, level: Thinking) -> Box<dyn Provider> {
    let mut config = ProviderConfig::from_preset("anthropic", Preset::Anthropic);
    config.base_url = server.base.clone();
    config.context = ContextBudget::Tokens(131_072);
    config.thinking = level;
    connect(config, Some("test-key".into()))
}

fn sse(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// A reply that thinks (two deltas and a signature), then asks for a tool
/// or answers.
fn thinking_reply(call: bool) -> Vec<String> {
    let mut events = vec![
        sse(
            "message_start",
            json!({"type":"message_start","message":{"id":"m","content":[]}}),
        ),
        sse(
            "content_block_start",
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
        ),
        sse(
            "content_block_delta",
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Which "}}),
        ),
        sse(
            "content_block_delta",
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"tool?"}}),
        ),
        sse(
            "content_block_delta",
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"SIG123"}}),
        ),
        sse(
            "content_block_stop",
            json!({"type":"content_block_stop","index":0}),
        ),
    ];
    if call {
        events.push(sse("content_block_start", json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"list_documents","input":{}}})));
        events.push(sse("content_block_delta", json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}})));
        events.push(sse(
            "content_block_stop",
            json!({"type":"content_block_stop","index":1}),
        ));
    } else {
        events.push(sse("content_block_start", json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}})));
        events.push(sse("content_block_delta", json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Two documents."}})));
        events.push(sse(
            "content_block_stop",
            json!({"type":"content_block_stop","index":1}),
        ));
    }
    events.push(sse("message_delta", json!({"type":"message_delta","delta":{"stop_reason": if call {"tool_use"} else {"end_turn"}},"usage":{"output_tokens":9}})));
    events.push(sse("message_stop", json!({"type":"message_stop"})));
    events
}

fn go(
    provider: &dyn Provider,
) -> (
    Result<TurnEnd, AiError>,
    Vec<AgentEvent>,
    Vec<aster_ai::Message>,
) {
    let mut conversation = vec![user_message("hi", &TurnContext::default())];
    let mut events = Vec::new();
    let executor = |_: &str, _: &Value| ToolResult {
        text: "[]".into(),
        is_error: false,
    };
    let result = run(
        provider,
        &mut conversation,
        &tool_defs(aster_tools::tools()),
        &executor,
        &AgentOptions::default(),
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    );
    (result, events, conversation)
}

#[test]
fn thinking_is_asked_for_shown_apart_and_sent_back_unchanged_in_the_tool_loop() {
    let server = MockServer::start(vec![
        Reply::stream(thinking_reply(true)),
        Reply::stream(thinking_reply(false)),
    ]);
    let (result, events, conversation) = go(&*provider(&server, Thinking::Medium));
    assert_eq!(result, Ok(TurnEnd::Finished));

    let requests = server.requests();
    let first = requests[0].json();
    assert_eq!(
        first["thinking"],
        json!({"type": "adaptive", "display": "summarized"})
    );
    assert_eq!(first["output_config"], json!({"effort": "medium"}));
    // The signed block goes back exactly as it came, before the tool call.
    let second = requests[1].json();
    let assistant = &second["messages"][1];
    assert_eq!(assistant["role"], "assistant");
    assert_eq!(
        assistant["content"][0],
        json!({"type": "thinking", "thinking": "Which tool?", "signature": "SIG123"})
    );
    assert_eq!(assistant["content"][1]["type"], "tool_use");

    // The thinking reached the interface as thinking, in order, and is no
    // part of the answer text.
    let thinking: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ThinkingDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(thinking, "Which tool?Which tool?");
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Two documents.");
    // The thinking is kept in the history only as an opaque block, never as
    // text a later request or a document could carry.
    for message in &conversation {
        for block in &message.content {
            if let ContentBlock::Text { text } = block {
                assert!(!text.contains("Which"), "{text}");
            }
        }
    }
}

#[test]
fn off_sends_no_thinking_field() {
    let server = MockServer::start(vec![Reply::stream(thinking_reply(false))]);
    let (result, _, _) = go(&*provider(&server, Thinking::Off));
    assert_eq!(result, Ok(TurnEnd::Finished));
    let body = server.requests()[0].json();
    assert!(body.get("thinking").is_none());
    assert!(body.get("output_config").is_none());
}

#[test]
fn a_model_that_refuses_the_field_shows_its_error_and_is_not_asked_again() {
    let refusal = Reply::Status {
        status: 400,
        body: json!({"type":"error","error":{"type":"invalid_request_error","message":"thinking.budget_tokens: not supported for this model"}}).to_string(),
    };
    let server = MockServer::start(vec![refusal, Reply::stream(thinking_reply(false))]);
    let (result, events, _) = go(&*provider(&server, Thinking::High));
    let error = result.unwrap_err();
    assert_eq!(error.kind(), "invalid_request");
    assert!(error.to_string().contains("not supported"), "{error}");
    assert_eq!(server.requests().len(), 1, "not retried without the field");
    assert!(matches!(events.last(), Some(AgentEvent::Error(_))));
}
