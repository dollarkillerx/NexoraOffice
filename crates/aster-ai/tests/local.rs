//! The agent loop against the scripted fake of a server people run at
//! home (`aster_ai::testing`): the shapes of reply Ollama, LM Studio,
//! llama.cpp and vLLM send, which OpenAI itself does not.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use aster_ai::testing::{ChatReply, End, FakeServer, Recorded, Reply, Shape, ToolCall};
use aster_ai::{
    AgentEvent, AgentOptions, AiError, Message, Preset, Provider, ProviderConfig, ToolDef,
    TurnContext, TurnEnd, connect, run, tool_defs, user_message,
};
use aster_tools::ToolResult;
use serde_json::Value;

fn provider_for(server: &FakeServer) -> Box<dyn Provider> {
    let mut config = ProviderConfig::from_preset("local", Preset::Custom);
    config.base_url = server.base_url();
    config.model = "local-model".into();
    connect(config, None)
}

fn tools() -> Vec<ToolDef> {
    tool_defs(aster_tools::tools())
}

struct Turn {
    result: Result<TurnEnd, AiError>,
    #[allow(dead_code)]
    events: Vec<AgentEvent>,
    #[allow(dead_code)]
    conversation: Vec<Message>,
    ran: Vec<String>,
}

fn turn(provider: &dyn Provider) -> Turn {
    let ran = Mutex::new(Vec::new());
    let executor = |name: &str, input: &Value| {
        ran.lock().unwrap().push(format!("{name} {input}"));
        ToolResult {
            text: format!("{name} done"),
            is_error: false,
        }
    };
    let mut conversation = vec![user_message("hello", &TurnContext::default())];
    let mut events = Vec::new();
    let result = run(
        provider,
        &mut conversation,
        &tools(),
        &executor,
        &AgentOptions::default(),
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    );
    Turn {
        result,
        events,
        conversation,
        ran: ran.into_inner().unwrap(),
    }
}

/// The `tool` messages of a request, as `(tool_call_id, content)`.
fn tool_messages(request: &Recorded) -> Vec<(String, String)> {
    request.json()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| {
            (
                m["tool_call_id"].as_str().unwrap().to_string(),
                m["content"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn a_tool_turn_that_ends_in_stop_is_run_in_every_shape() {
    for shape in [Shape::Streamed, Shape::Whole, Shape::WholeNoIndex] {
        let server = FakeServer::start(vec![
            Reply::chat(
                ChatReply::new()
                    .text("Looking.")
                    .tool_call(ToolCall::new("list_documents", "{}").id("c1").shape(shape))
                    .tool_call(
                        ToolCall::new("get_outline", r#"{"document":"1"}"#)
                            .id("c2")
                            .shape(shape),
                    )
                    .finish("stop"),
            ),
            Reply::chat(ChatReply::new().text("Done.")),
        ]);
        let result = turn(&*provider_for(&server));
        assert_eq!(result.result, Ok(TurnEnd::Finished), "{shape:?}");
        assert_eq!(
            result.ran,
            ["list_documents {}", r#"get_outline {"document":"1"}"#],
            "{shape:?}"
        );
        let second = &server.chat_requests()[1];
        assert_eq!(
            tool_messages(second),
            [
                ("c1".to_string(), "list_documents done".to_string()),
                ("c2".to_string(), "get_outline done".to_string())
            ]
        );
    }
}

#[test]
fn a_reply_with_no_finish_reason_before_done_runs_its_calls() {
    let server = FakeServer::start(vec![
        Reply::chat(
            ChatReply::new()
                .tool_call(ToolCall::new("list_documents", "").shape(Shape::Whole))
                .no_finish_reason(),
        ),
        Reply::chat(ChatReply::new().text("ok")),
    ]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.ran, ["list_documents {}"]);
}

#[test]
fn calls_without_ids_or_with_one_repeated_id_get_unique_ids_that_come_back() {
    let server = FakeServer::start(vec![
        Reply::chat(
            ChatReply::new()
                .tool_call(ToolCall::new("list_documents", "{}").id("dup"))
                .tool_call(ToolCall::new("list_documents", "{}").id("dup"))
                .tool_call(ToolCall::new("list_documents", "{}")),
        ),
        Reply::chat(ChatReply::new().text("ok")),
    ]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.ran.len(), 3);
    let ids: Vec<String> = tool_messages(&server.chat_requests()[1])
        .into_iter()
        .map(|m| m.0)
        .collect();
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(unique.len(), 3, "{ids:?}");
    // The assistant message sent back uses the same ids.
    let sent = server.chat_requests()[1].json();
    let calls: Vec<String> = sent["messages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["tool_calls"].as_array().cloned().unwrap_or_default())
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(calls, ids);
}

#[test]
fn arguments_that_do_not_parse_are_answered_as_an_error_for_that_call() {
    let server = FakeServer::start(vec![
        Reply::chat(
            ChatReply::new()
                .tool_call(ToolCall::new("insert_text", r#"{"text": "#).id("bad"))
                .tool_call(ToolCall::new("list_documents", "{}").id("good"))
                .finish("stop"),
        ),
        Reply::chat(ChatReply::new().text("retrying")),
    ]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.ran, ["list_documents {}"]);
    let answers = tool_messages(&server.chat_requests()[1]);
    assert_eq!(answers[0].0, "bad");
    assert!(answers[0].1.contains("INVALID_JSON"), "{}", answers[0].1);
    assert_eq!(answers[1], ("good".into(), "list_documents done".into()));
}

#[test]
fn length_and_a_dropped_connection_run_nothing() {
    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new()
            .tool_call(ToolCall::new("list_documents", "{}").id("a"))
            .finish("length"),
    )]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.result, Ok(TurnEnd::MaxTokens));
    assert!(result.ran.is_empty());

    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new()
            .tool_call(
                ToolCall::new("list_documents", "{}")
                    .id("a")
                    .shape(Shape::Whole),
            )
            .end(End::Cut),
    )]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.result.unwrap_err().kind(), "network");
    assert!(result.ran.is_empty());

    // A clean close with neither a finish reason nor [DONE] is cut off.
    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new()
            .tool_call(ToolCall::new("list_documents", "{}").shape(Shape::Whole))
            .no_finish_reason()
            .end(End::Close),
    )]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.result.unwrap_err().kind(), "network");
    assert!(result.ran.is_empty());
}
