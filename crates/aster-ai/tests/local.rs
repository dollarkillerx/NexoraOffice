//! The agent loop against the scripted fake of a server people run at
//! home (`aster_ai::testing`): the shapes of reply Ollama, LM Studio,
//! llama.cpp and vLLM send, which OpenAI itself does not.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use aster_ai::testing::{ChatReply, End, FakeServer, Recorded, Reply, Shape, ThinkField, ToolCall};
use aster_ai::{
    AgentEvent, AgentOptions, AiError, Capabilities, ContextBudget, Message, Preset, Provider,
    ProviderConfig, ToolDef, TurnContext, TurnEnd, connect, probe, run, tool_defs, user_message,
};
use aster_tools::ToolResult;
use serde_json::Value;

fn provider_for(server: &FakeServer) -> Box<dyn Provider> {
    let mut config = ProviderConfig::from_preset("local", Preset::Custom);
    config.base_url = server.base_url();
    config.model = "local-model".into();
    config.context = ContextBudget::Tokens(131_072);
    connect(config, None)
}

fn tools() -> Vec<ToolDef> {
    tool_defs(aster_tools::tools())
}

struct Turn {
    result: Result<TurnEnd, AiError>,
    events: Vec<AgentEvent>,
    conversation: Vec<Message>,
    ran: Vec<String>,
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

    fn thinking(&self) -> String {
        self.events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::ThinkingDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

fn turn(provider: &dyn Provider) -> Turn {
    turn_on(
        provider,
        vec![user_message("hello", &TurnContext::default())],
        tools(),
    )
}

fn turn_on(provider: &dyn Provider, mut conversation: Vec<Message>, tools: Vec<ToolDef>) -> Turn {
    let ran = Mutex::new(Vec::new());
    let executor = |name: &str, input: &Value| {
        ran.lock().unwrap().push(format!("{name} {input}"));
        ToolResult {
            text: format!("{name} done"),
            is_error: false,
        }
    };
    let mut events = Vec::new();
    let result = run(
        provider,
        &mut conversation,
        &tools,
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
        // The two calls run at the same time, so they are recorded in the
        // order they finish; the results go back in the order asked.
        let mut ran = result.ran.clone();
        ran.sort();
        assert_eq!(
            ran,
            [r#"get_outline {"document":"1"}"#, "list_documents {}"],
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

// --- a model that cannot use tools -------------------------------------------------

fn config_for(server: &FakeServer) -> ProviderConfig {
    let mut config = ProviderConfig::from_preset("local", Preset::Custom);
    config.base_url = server.base_url();
    config.model = "local-model".into();
    config.context = ContextBudget::Tokens(131_072);
    config
}

#[test]
fn a_refusal_of_tools_is_asked_again_without_them() {
    for message in [
        "registry.ollama.ai/library/gemma:2b does not support tools",
        "tools are not supported by this model",
        "\"auto\" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set",
    ] {
        let server = FakeServer::start(vec![
            Reply::error(400, message),
            Reply::chat(ChatReply::new().text("I can chat.")),
        ]);
        let result = turn(&*provider_for(&server));
        assert_eq!(result.result, Ok(TurnEnd::Finished), "{message}");
        assert_eq!(result.text(), "I can chat.");
        assert!(result.events.contains(&AgentEvent::ToolsUnsupported));
        let requests = server.chat_requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].json()["tools"].is_array());
        let second = requests[1].json();
        assert!(second.get("tools").is_none(), "{second}");
        let system = second["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("without tools"), "{system}");
        // What the user attached is still in the message.
        assert_eq!(second["messages"][1]["role"], "user");
    }
}

#[test]
fn other_refusals_are_not_taken_for_a_missing_tool_feature() {
    for (status, message) in [
        (400, "model 'x' not found"),
        (401, "tools are not supported"),
        (400, "invalid api key"),
    ] {
        let server = FakeServer::start(vec![Reply::error(status, message)]);
        let result = turn(&*provider_for(&server));
        assert!(result.result.is_err(), "{message}");
        assert!(!result.events.contains(&AgentEvent::ToolsUnsupported));
        assert_eq!(server.chat_requests().len(), 1);
    }
}

#[test]
fn a_provider_known_to_have_no_tools_is_asked_without_them_and_ignores_calls() {
    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new()
            .text("Sure.")
            .tool_call(ToolCall::new("list_documents", "{}")),
    )]);
    let mut config = config_for(&server);
    config.capabilities = Capabilities {
        tools: false,
        streaming: true,
    };
    let result = turn(&*connect(config, None));
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert!(result.ran.is_empty());
    assert!(server.chat_requests()[0].json().get("tools").is_none());
}

#[test]
fn the_test_finds_out_what_a_server_can_do() {
    // Takes tools and streams.
    let server = FakeServer::start(vec![Reply::chat(ChatReply::new().text("OK"))]);
    let found = probe(&config_for(&server), None, &AtomicBool::new(false));
    assert!(found.ok, "{:?}", found.error);
    assert_eq!(found.capabilities, Capabilities::default());
    assert_eq!(found.model, "local-model");
    assert_eq!(found.models.len(), 1);
    assert!(server.chat_requests()[0].json()["tools"][0]["function"]["name"] == "probe_noop");

    // Refuses tools.
    let server = FakeServer::start(vec![
        Reply::error(400, "x does not support tools"),
        Reply::chat(ChatReply::new().text("OK")),
    ]);
    let found = probe(&config_for(&server), None, &AtomicBool::new(false));
    assert!(found.ok);
    assert_eq!(
        found.capabilities,
        Capabilities {
            tools: false,
            streaming: true
        }
    );

    // Does not stream: answers a streaming request with plain JSON, which
    // is no stream, and takes the same request without streaming.
    let server = FakeServer::start(vec![
        Reply::completion(ChatReply::new().text("OK")),
        Reply::completion(ChatReply::new().text("OK")),
    ]);
    let found = probe(&config_for(&server), None, &AtomicBool::new(false));
    assert!(found.ok, "{:?}", found.error);
    assert_eq!(
        found.capabilities,
        Capabilities {
            tools: true,
            streaming: false
        }
    );
    assert_eq!(server.chat_requests()[1].json()["stream"], false);

    // Neither tools nor streaming.
    let server = FakeServer::start(vec![
        Reply::error(400, "x does not support tools"),
        Reply::completion(ChatReply::new().text("no stream")),
        Reply::completion(ChatReply::new().text("OK")),
    ]);
    let found = probe(&config_for(&server), None, &AtomicBool::new(false));
    assert!(found.ok, "{:?}", found.error);
    assert_eq!(
        found.capabilities,
        Capabilities {
            tools: false,
            streaming: false
        }
    );
}

#[test]
fn the_test_says_what_failed() {
    // A key that is refused ends it at once.
    let server = FakeServer::start(vec![Reply::status(
        401,
        r#"{"error":{"message":"bad key"}}"#,
    )]);
    server.push(vec![]);
    let found = probe(
        &config_for(&server),
        Some("k".into()),
        &AtomicBool::new(false),
    );
    assert!(!found.ok);
    assert_eq!(found.error.unwrap().kind(), "auth");
    assert_eq!(server.chat_requests().len(), 1);

    // Nobody listens: found out from the model list, before any request.
    let closed = {
        let server = FakeServer::start(vec![]);
        config_for(&server)
    };
    let found = probe(&closed, None, &AtomicBool::new(false));
    assert!(!found.ok);
    assert_eq!(found.error.unwrap().kind(), "network");

    // No model chosen and none listed.
    let server = FakeServer::start(vec![]);
    server.set_models(&[]);
    let mut config = config_for(&server);
    config.model.clear();
    let found = probe(&config, None, &AtomicBool::new(false));
    assert_eq!(found.error.unwrap().kind(), "not_configured");

    // No model chosen: the first listed is used.
    let server = FakeServer::start(vec![Reply::chat(ChatReply::new().text("OK"))]);
    server.set_models(&["a-model", "b-model"]);
    let mut config = config_for(&server);
    config.model.clear();
    let found = probe(&config, None, &AtomicBool::new(false));
    assert!(found.ok);
    assert_eq!(found.model, "a-model");
    assert_eq!(server.chat_requests()[0].json()["model"], "a-model");
}

#[test]
fn a_server_that_does_not_stream_is_asked_for_one_whole_reply() {
    let server = FakeServer::start(vec![
        Reply::completion(
            ChatReply::new()
                .thinking("plan")
                .text("Looking.")
                .tool_call(ToolCall::new("list_documents", "{}").id("c1"))
                .finish("stop"),
        ),
        Reply::completion(ChatReply::new().text("Done.")),
    ]);
    let mut config = config_for(&server);
    config.capabilities.streaming = false;
    let result = turn_on(
        &*connect(config, None),
        vec![user_message("hello", &TurnContext::default())],
        tools(),
    );
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.text(), "Looking.Done.");
    assert_eq!(result.thinking(), "plan");
    assert_eq!(result.ran, ["list_documents {}"]);
    assert_eq!(server.chat_requests()[0].json()["stream"], false);
}

// --- context ---------------------------------------------------------------------

#[test]
fn a_context_error_is_its_own_kind() {
    for (status, body) in [
        (
            400,
            r#"{"error":{"message":"This model's maximum context length is 8192 tokens.","code":"context_length_exceeded"}}"#,
        ),
        (
            400,
            r#"{"error":"the request exceeds the available context size, try increasing it"}"#,
        ),
        (
            400,
            r#"{"error":{"message":"Too many tokens: 9000 > 8192"}}"#,
        ),
        (413, r#"{"error":"prompt is too long"}"#),
    ] {
        let server = FakeServer::start(vec![Reply::status(status, body)]);
        let result = turn(&*provider_for(&server));
        assert_eq!(
            result.result.unwrap_err().kind(),
            "context_exceeded",
            "{body}"
        );
    }
}

#[test]
fn a_request_that_cannot_fit_is_not_sent() {
    let server = FakeServer::start(vec![]);
    let mut config = config_for(&server);
    config.context = ContextBudget::Tokens(4096);
    let huge = user_message(&"x".repeat(100_000), &TurnContext::default());
    let result = turn_on(&*connect(config, None), vec![huge], Vec::new());
    assert_eq!(result.result.unwrap_err().kind(), "context_too_small");
    assert!(server.requests().is_empty());
}

#[test]
fn old_results_are_shortened_and_old_turns_dropped_before_sending() {
    let server = FakeServer::start(vec![Reply::chat(ChatReply::new().text("ok"))]);
    let mut config = config_for(&server);
    config.context = ContextBudget::Tokens(4096);
    let provider = connect(config, None);
    let mut history = Vec::new();
    for turn in 0..30 {
        history.push(user_message(
            &format!("question {turn}"),
            &TurnContext::default(),
        ));
        history.push(Message::assistant(vec![aster_ai::ContentBlock::ToolUse {
            id: format!("c{turn}"),
            name: "read_document".into(),
            input: serde_json::json!({}),
            raw_input: None,
        }]));
        history.push(Message::user(vec![aster_ai::ContentBlock::ToolResult {
            tool_use_id: format!("c{turn}"),
            text: "r".repeat(6000),
            is_error: false,
        }]));
        history.push(Message::assistant(vec![aster_ai::ContentBlock::text(
            format!("answer {turn}"),
        )]));
    }
    history.push(user_message("the newest question", &TurnContext::default()));
    let before = history.len();
    let result = turn_on(&*provider, history, tools_few());
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert!(
        result
            .events
            .iter()
            .any(|e| matches!(e, AgentEvent::HistoryTrimmed { dropped, .. } if *dropped > 0))
    );
    // The stored conversation is whole, with the reply added.
    assert_eq!(result.conversation.len(), before + 1);
    let sent = server.chat_requests()[0].json();
    let messages = sent["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "system");
    assert!(messages.len() < before);
    assert!(
        messages.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("the newest question")
    );
    // Every tool message answers a call that is there.
    let calls: Vec<&str> = messages
        .iter()
        .flat_map(|m| m["tool_calls"].as_array().into_iter().flatten())
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for message in messages.iter().filter(|m| m["role"] == "tool") {
        assert!(calls.contains(&message["tool_call_id"].as_str().unwrap()));
    }
    // The reply is capped for a server on this computer.
    assert!(sent["max_tokens"].as_u64().unwrap() <= 1024);
}

fn tools_few() -> Vec<ToolDef> {
    tools()
        .into_iter()
        .filter(|t| t.name == "list_documents")
        .collect()
}

#[test]
fn the_reply_cap_and_the_budget_depend_on_the_address() {
    let mut local = ProviderConfig::from_preset("l", Preset::Custom);
    assert_eq!(local.context_tokens(), 8192);
    assert_eq!(local.output_cap(), Some(2048));
    local.context = ContextBudget::Tokens(131_072);
    assert_eq!(local.output_cap(), Some(8192));
    local.max_output_tokens = Some(700);
    assert_eq!(local.output_cap(), Some(700));
    let mut lan = ProviderConfig::custom(
        "l",
        aster_ai::ProviderKind::OpenAiCompatible,
        "http://192.168.1.5:8000/v1",
    );
    lan.allow_insecure = true;
    assert_eq!(lan.context_tokens(), 32_768);
    assert_eq!(lan.output_cap(), None);
    for preset in [Preset::OpenAi, Preset::DeepSeek, Preset::Anthropic] {
        let official = ProviderConfig::from_preset("o", preset);
        assert_eq!(official.context_tokens(), 131_072);
        assert_eq!(official.output_cap(), None, "{preset:?}");
    }
}

// --- thinking ------------------------------------------------------------------------

#[test]
fn thinking_in_either_field_is_shown_apart_and_is_no_part_of_the_answer() {
    for field in [ThinkField::ReasoningContent, ThinkField::Reasoning] {
        let server = FakeServer::start(vec![Reply::chat(
            ChatReply::new()
                .thinking_in(field, "I should call list_documents")
                .text("Hello."),
        )]);
        let result = turn(&*provider_for(&server));
        assert_eq!(result.result, Ok(TurnEnd::Finished));
        assert_eq!(result.text(), "Hello.");
        assert_eq!(result.thinking(), "I should call list_documents");
        assert!(result.ran.is_empty());
        let reply = result.conversation.last().unwrap();
        assert_eq!(reply.text(), "Hello.");
    }
}

#[test]
fn inline_think_blocks_are_thinking_even_when_the_tags_are_split() {
    let server = FakeServer::start(vec![Reply::chat(ChatReply::new().text_pieces(&[
        "<thi",
        "nk>I will ",
        "check</th",
        "ink>\n\nThe ",
        "answer.",
    ]))]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.text(), "The answer.");
    assert_eq!(result.thinking(), "I will check");
    // Not in the history either.
    assert_eq!(result.conversation.last().unwrap().text(), "The answer.");
    assert_eq!(result.conversation.last().unwrap().content.len(), 1);

    // A block that never closes is thinking, not reply.
    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new().text_pieces(&["<think>still ", "thinking</thi"]),
    )]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.text(), "");
    assert_eq!(result.thinking(), "still thinking</thi");

    // Something that only starts like the tag is the answer.
    let server = FakeServer::start(vec![Reply::chat(
        ChatReply::new().text_pieces(&["<thi", "s is html"]),
    )]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.text(), "<this is html");
    assert_eq!(result.thinking(), "");

    // Only a tag at the start counts.
    let server = FakeServer::start(vec![Reply::chat(ChatReply::new().text("Say <think> then"))]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.text(), "Say <think> then");
}

#[test]
fn thinking_goes_back_only_inside_the_tool_loop_and_never_to_openai() {
    let script = || {
        vec![
            Reply::chat(
                ChatReply::new()
                    .thinking("first thoughts")
                    .tool_call(ToolCall::new("list_documents", "{}").id("c1")),
            ),
            Reply::chat(ChatReply::new().thinking("second thoughts").text("Done.")),
            Reply::chat(ChatReply::new().text("Next.")),
        ]
    };
    let server = FakeServer::start(script());
    let provider = provider_for(&server);
    let first = turn(&*provider);
    assert_eq!(first.result, Ok(TurnEnd::Finished));
    let mut conversation = first.conversation;
    conversation.push(user_message("and then?", &TurnContext::default()));
    let second = turn_on(&*provider, conversation, tools());
    assert_eq!(second.result, Ok(TurnEnd::Finished));
    let requests = server.chat_requests();
    // Inside the loop: the assistant message carries its thinking.
    let loop_messages = requests[1].json()["messages"].clone();
    assert_eq!(loop_messages[2]["reasoning_content"], "first thoughts");
    // A later user turn: no thinking is sent back.
    let later = requests[2].json().to_string();
    assert!(!later.contains("thoughts"), "{later}");

    // Never to OpenAI itself, which does not know the field.
    let server = FakeServer::start(script());
    let mut config = config_for(&server);
    config.preset = Preset::OpenAi;
    let _ = turn(&*connect(config, Some("k".into())));
    let body = server.chat_requests()[1].json().to_string();
    assert!(!body.contains("reasoning_content"), "{body}");
    assert!(server.chat_requests()[0].json().get("max_tokens").is_none());
}

#[test]
fn a_busy_local_server_is_asked_again_and_usage_is_reported() {
    let server = FakeServer::start(vec![
        Reply::busy(503, "retry-after: 0"),
        Reply::busy(429, "Retry-After: Sun, 06 Nov 1994 08:49:37 GMT"),
        Reply::chat(ChatReply::new().text("Back again.").usage(120, 9, 100)),
    ]);
    let result = turn(&*provider_for(&server));
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert_eq!(result.text(), "Back again.");
    let retries: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Retrying { attempt, kind, .. } => Some((*attempt, *kind)),
            _ => None,
        })
        .collect();
    assert_eq!(retries, vec![(1, "server"), (2, "rate_limited")]);
    assert!(result.events.contains(&AgentEvent::Usage {
        input: 120,
        output: 9,
        cached: 100
    }));
    // The fake of a local server gets no `stream_options`.
    assert!(
        server
            .chat_requests()
            .iter()
            .all(|request| request.json().get("stream_options").is_none())
    );
}

#[test]
fn a_reset_local_server_is_asked_again_and_a_whole_reply_has_usage_too() {
    let server = FakeServer::start(vec![
        Reply::reset(),
        Reply::completion(ChatReply::new().text("Whole.").usage(5, 2, 0)),
    ]);
    let mut config = config_for(&server);
    config.capabilities.streaming = false;
    let result = turn(&*connect(config, None));
    assert_eq!(result.result, Ok(TurnEnd::Finished));
    assert!(result.events.contains(&AgentEvent::Usage {
        input: 5,
        output: 2,
        cached: 0
    }));
    assert_eq!(server.chat_requests().len(), 2);
}
