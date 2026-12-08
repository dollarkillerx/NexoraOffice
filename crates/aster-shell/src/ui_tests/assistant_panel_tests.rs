//! The assistant panel of batch 2: what a message carries (chips), the card
//! that asks for access to a document, the notice before the first message
//! to a provider, tool rows, quiet notices, and the settings the panel
//! gained. Every request goes to a fake server on this computer; nothing
//! else is contacted.

use super::*;
use aster_ai::testing::{ChatReply, FakeServer, Reply};
use aster_ai::{AgentEvent, TurnEnd};
use aster_markdown::Selection;
use aster_shell::{chat_view, i18n_panel};
use aster_tools::ToolResult;
use slint::Model;

const TEXT: &str = "First paragraph here.\n\nSecond paragraph here.\n";

fn reply(text: &str) -> Reply {
    Reply::chat(ChatReply::new().text(text))
}

/// A provider on the fake server (an Ollama entry: no key), the first-use
/// notice off (it has its own test).
fn start(app: &App, server: &FakeServer) {
    agent::isolate(&mut app.shell.borrow_mut());
    app.ui.invoke_ai_add_provider(0);
    app.ui.invoke_ai_set_base_url(server.base_url().into());
    app.ui.invoke_ai_set_model("local-model".into());
}

/// The text typed into the Markdown tab, with `needle` selected.
fn select(app: &App, needle: &str) {
    let mut shell = app.shell.borrow_mut();
    let editor = shell.active_markdown().expect("a Markdown tab");
    editor.paste(TEXT);
    let from = TEXT.find(needle).unwrap();
    editor.document.set_selection(Selection {
        anchor: from,
        focus: from + needle.len(),
    });
    let selection = editor.document.selection();
    editor
        .surface
        .set_selection(selection.anchor, selection.focus);
}

fn allow_reading(app: &App) {
    agent::set_document_access(&app.ui, &mut app.shell.borrow_mut(), 1);
}

fn refresh(app: &App) {
    agent::refresh(&app.ui, &mut app.shell.borrow_mut());
}

fn send(app: &App, text: &str) {
    agent::send(&app.ui, &mut app.shell.borrow_mut(), text);
}

fn panel(app: &App) -> PanelState<'_> {
    app.ui.global::<PanelState>()
}

fn chips(app: &App) -> Vec<(i32, String, i32)> {
    panel(app)
        .get_chips()
        .iter()
        .map(|chip| (chip.kind, chip.label.to_string(), chip.level))
        .collect()
}

fn rows(app: &App) -> Vec<ChatItem> {
    app.ui.get_ai_items().iter().collect()
}

fn feed(app: &App, events: Vec<AgentEvent>) {
    agent::feed(&app.ui, &mut app.shell.borrow_mut(), events);
}

/// Wait for the server to have seen `count` chat requests.
fn wait_for(server: &FakeServer, count: usize) -> bool {
    for _ in 0..500 {
        if server.chat_requests().len() >= count {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

/// No request arrives for a while.
fn stays_quiet(server: &FakeServer) -> bool {
    std::thread::sleep(std::time::Duration::from_millis(150));
    server.chat_requests().is_empty()
}

/// What the model was sent as the person's words, all user messages.
fn user_text(server: &FakeServer, request: usize) -> String {
    let body = server.chat_requests()[request].json();
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| match &m["content"] {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn words(app: &App) -> &'static i18n_panel::PanelText {
    i18n_panel::text(app.shell.borrow().language)
}

#[test]
fn the_chips_show_the_document_and_the_selection_a_message_will_carry() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    select(&app, "Second paragraph here.");
    // The assistant may not read the document yet: no chip.
    refresh(&app);
    assert!(chips(&app).is_empty(), "{:?}", chips(&app));
    allow_reading(&app);
    let selection = i18n::fill(words(&app).chip_selection, "count", "22");
    let found = chips(&app);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, 0);
    assert_eq!(found[0].1, app.ui.get_active_title().to_string());
    // Read-only is one bar.
    assert_eq!(found[0].2, 1);
    assert_eq!(found[1], (1, selection, 0));
}

#[test]
fn a_removed_chip_stays_out_of_the_next_message_only_and_keeps_the_access_level() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Fine.")]);
    start(&app, &server);
    select(&app, "Second paragraph here.");
    allow_reading(&app);
    // The selection chip goes (it is the second one).
    panel(&app).invoke_remove_chip(1);
    let after = chips(&app);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].0, 0);
    send(&app, "What is this about?");
    assert!(wait_for(&server, 1));
    let sent = user_text(&server, 0);
    assert!(sent.contains("What is this about?"), "{sent}");
    assert!(sent.contains("Current document"), "{sent}");
    assert!(!sent.contains("Selected text"), "{sent}");
    assert!(!sent.contains("Second paragraph here."), "{sent}");
    // The access level is the person's setting, not a chip's.
    assert_eq!(app.ui.get_ai_access_level(), 1);
    // The next message carries it again.
    let again = chips(&app);
    assert_eq!(again.len(), 2, "{again:?}");
    // The bubble that was sent carries small labels for what went with it.
    let bubble = &rows(&app)[0];
    assert_eq!(bubble.kind, 0);
    assert_eq!(bubble.labels.row_count(), 1);
    assert_eq!(bubble.text, "What is this about?");
}

#[test]
fn taking_off_the_document_leaves_it_out_of_the_request() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Fine.")]);
    start(&app, &server);
    select(&app, "Second paragraph here.");
    allow_reading(&app);
    panel(&app).invoke_remove_chip(0);
    send(&app, "Hello");
    assert!(wait_for(&server, 1));
    let sent = user_text(&server, 0);
    assert!(!sent.contains("Current document"), "{sent}");
    // The selection chip was left on.
    assert!(sent.contains("Second paragraph here."), "{sent}");
}

#[test]
fn ask_ai_leaves_the_input_empty_and_the_selection_is_a_chip_that_can_go() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Fine.")]);
    start(&app, &server);
    select(&app, "Second paragraph here.");
    allow_reading(&app);
    agent::pin_selection(&app.ui, &mut app.shell.borrow_mut(), "pinned words");
    // The live selection wins while there is one.
    assert!(chips(&app).iter().any(|chip| chip.0 == 1));
    send(&app, "Question");
    assert!(wait_for(&server, 1));
    assert!(user_text(&server, 0).contains("Second paragraph here."));
}

#[test]
fn a_document_that_is_off_gets_a_card_whose_answer_sets_the_level_and_resends() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("It is about paragraphs.")]);
    start(&app, &server);
    select(&app, "Second paragraph here.");
    assert_eq!(app.ui.get_ai_access_level(), 0);
    send(&app, "Summarise this");
    // Nothing is sent: the question is on screen with a card under it.
    let shown = rows(&app);
    assert_eq!(
        shown.len(),
        2,
        "{:?}",
        shown.iter().map(|r| r.kind).collect::<Vec<_>>()
    );
    assert_eq!(
        (shown[0].kind, shown[0].text.as_str()),
        (0, "Summarise this")
    );
    assert_eq!(shown[1].kind, 7);
    assert!(stays_quiet(&server));
    assert_eq!(
        app.ui.get_ai_access_level(),
        0,
        "never raised without a click"
    );
    // One click: read-only for this document, and the message goes out.
    panel(&app).invoke_card_answer(1, 0);
    assert_eq!(app.ui.get_ai_access_level(), 1);
    assert!(wait_for(&server, 1));
    let sent = user_text(&server, 0);
    assert!(sent.contains("Summarise this"), "{sent}");
    assert!(sent.contains("Current document id"), "{sent}");
    assert!(!rows(&app).iter().any(|row| row.kind == 7));
    assert_eq!(rows(&app).iter().filter(|row| row.kind == 0).count(), 1);
    // The bubble that was on screen before the answer carries the labels of
    // what went with it, like every other sent bubble: the document with
    // its new level, and the selection.
    let labels: Vec<String> = rows(&app)[0].labels.iter().map(|l| l.to_string()).collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert!(labels[0].contains("只读"), "{labels:?}");
    assert!(labels[1].contains("22"), "{labels:?}");
}

#[test]
fn the_card_can_allow_changes_with_questions() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Ok.")]);
    start(&app, &server);
    send(&app, "Fix the typos");
    panel(&app).invoke_card_answer(1, 1);
    // "Allow, ask before changes" is the third level, index 2.
    assert_eq!(app.ui.get_ai_access_level(), 2);
    assert!(wait_for(&server, 1));
}

#[test]
fn the_card_can_be_declined_and_the_message_goes_without_the_document() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Ok.")]);
    start(&app, &server);
    send(&app, "Hello there");
    panel(&app).invoke_card_answer(1, 2);
    assert_eq!(app.ui.get_ai_access_level(), 0);
    assert!(wait_for(&server, 1));
    assert!(!user_text(&server, 0).contains("Current document"));
}

#[test]
fn the_first_message_to_a_provider_asks_where_the_words_go() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Hi.")]);
    start(&app, &server);
    agent::expect_first_use(&mut app.shell.borrow_mut());
    app.shell.borrow_mut().inline_ai.notices_file = Some(None);
    allow_reading(&app);
    send(&app, "Hello");
    assert!(panel(&app).get_first_use_open());
    // A server on this computer is said to be on this computer.
    let said = panel(&app).get_first_use_text().to_string();
    assert!(said.contains("本机上的"), "{said}");
    assert!(!said.contains("的 "), "{said}");
    assert!(stays_quiet(&server));
    // Cancel: nothing is sent and the words go back to the input.
    let count = panel(&app).get_restore_count();
    panel(&app).invoke_first_use_answer(2);
    assert!(!panel(&app).get_first_use_open());
    assert_eq!(panel(&app).get_restore_text(), "Hello");
    assert_eq!(panel(&app).get_restore_count(), count + 1);
    assert!(stays_quiet(&server));
    // Continue: it goes out, and the question is not asked again.
    send(&app, "Hello");
    panel(&app).invoke_first_use_answer(0);
    assert!(wait_for(&server, 1));
    assert!(!panel(&app).get_first_use_open());
}

#[test]
fn the_notices_are_quiet_rows_and_masked_keys_are_counted_in_one() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Weiter.")]);
    start(&app, &server);
    allow_reading(&app);
    feed(
        &app,
        vec![
            AgentEvent::Redacted { count: 2 },
            AgentEvent::Redacted { count: 3 },
            AgentEvent::Done {
                end: TurnEnd::StepLimit,
            },
        ],
    );
    let shown = rows(&app);
    assert_eq!(shown.len(), 2);
    let masked = i18n::fill(words(&app).notice_redacted, "count", "5");
    assert_eq!((shown[0].kind, shown[0].text.to_string()), (4, masked));
    assert_eq!(shown[1].kind, 4);
    assert_eq!(shown[1].action, 1);
    assert_eq!(shown[1].action_text, words(&app).notice_continue);
    // The button sends the word.
    panel(&app).invoke_notice_action(1);
    assert!(wait_for(&server, 1));
    assert!(user_text(&server, 0).contains(words(&app).continue_word));
    assert!(rows(&app).iter().all(|row| row.action == 0));
}

#[test]
fn keys_masked_in_a_tool_result_count_into_the_same_notice() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let finished = |id: &str, redacted: usize| AgentEvent::ToolCallFinished {
        id: id.into(),
        name: "read_paragraphs".into(),
        result: ToolResult {
            text: "API_KEY=[REDACTED]".into(),
            is_error: false,
        },
        redacted,
    };
    feed(
        &app,
        vec![
            AgentEvent::Redacted { count: 1 },
            AgentEvent::ToolCallStarted {
                id: "a".into(),
                name: "read_paragraphs".into(),
                input: serde_json::json!({}),
            },
            finished("a", 2),
            AgentEvent::ToolCallStarted {
                id: "b".into(),
                name: "read_paragraphs".into(),
                input: serde_json::json!({}),
            },
            finished("b", 0),
        ],
    );
    let notices: Vec<String> = rows(&app)
        .iter()
        .filter(|row| row.kind == 4)
        .map(|row| row.text.to_string())
        .collect();
    let masked = i18n::fill(words(&app).notice_redacted, "count", "3");
    assert_eq!(notices, vec![masked]);
}

#[test]
fn only_the_answer_of_a_turn_has_the_reply_actions() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let marks = |app: &App| -> Vec<(i32, bool)> {
        rows(app)
            .iter()
            .filter(|row| matches!(row.kind, 1 | 2))
            .map(|row| (row.kind, row.answer))
            .collect()
    };
    feed(
        &app,
        vec![
            AgentEvent::TextDelta("Let me look.".into()),
            AgentEvent::ToolCallStarted {
                id: "a".into(),
                name: "read_paragraphs".into(),
                input: serde_json::json!({}),
            },
        ],
    );
    // Said before a tool call: the first text is not the answer.
    assert_eq!(marks(&app), vec![(1, false), (2, false)]);
    feed(
        &app,
        vec![
            AgentEvent::ToolCallFinished {
                id: "a".into(),
                name: "read_paragraphs".into(),
                result: ToolResult {
                    text: "text".into(),
                    is_error: false,
                },
                redacted: 0,
            },
            AgentEvent::TextDelta("Now another look.".into()),
            AgentEvent::ToolCallStarted {
                id: "b".into(),
                name: "read_paragraphs".into(),
                input: serde_json::json!({}),
            },
            AgentEvent::ToolCallFinished {
                id: "b".into(),
                name: "read_paragraphs".into(),
                result: ToolResult {
                    text: "text".into(),
                    is_error: false,
                },
                redacted: 0,
            },
            AgentEvent::TextDelta("The answer.".into()),
            AgentEvent::Done {
                end: TurnEnd::Finished,
            },
        ],
    );
    let texts: Vec<(String, bool)> = rows(&app)
        .iter()
        .filter(|row| row.kind == 1)
        .map(|row| (row.text.to_string(), row.answer))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("Let me look.".to_owned(), false),
            ("Now another look.".to_owned(), false),
            ("The answer.".to_owned(), true),
        ]
    );
    // A refresh keeps the marks.
    refresh(&app);
    assert_eq!(
        rows(&app).iter().filter(|row| row.answer).count(),
        1,
        "one answer"
    );
}

#[test]
fn tool_calls_are_one_row_each_and_consecutive_reads_fold_into_one() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let call = |id: &str, name: &str, input: serde_json::Value| AgentEvent::ToolCallStarted {
        id: id.into(),
        name: name.into(),
        input,
    };
    let done = |id: &str, name: &str, text: &str, is_error: bool| AgentEvent::ToolCallFinished {
        id: id.into(),
        name: name.into(),
        result: ToolResult {
            text: text.into(),
            is_error,
        },
        redacted: 0,
    };
    feed(
        &app,
        vec![
            call("a", "read_document", serde_json::json!({"document": "1"})),
            done("a", "read_document", "text of the document", false),
        ],
    );
    let language = app.shell.borrow().language;
    let one = &rows(&app)[0];
    assert_eq!(one.kind, 2);
    assert_eq!(
        one.title,
        i18n_panel::tool_title(language, "read_document").unwrap()
    );
    assert_eq!(one.tag, words(&app).tag_done);
    assert_eq!(one.result, "text of the document");
    // A second read right after folds with the first.
    feed(
        &app,
        vec![
            call(
                "b",
                "search_document",
                serde_json::json!({"query": "needle"}),
            ),
            call("c", "get_outline", serde_json::json!({})),
            done("b", "search_document", "no match", false),
            done("c", "get_outline", "boom", true),
        ],
    );
    let all = rows(&app);
    assert_eq!(
        all.len(),
        1,
        "{:?}",
        all.iter().map(|r| r.kind).collect::<Vec<_>>()
    );
    assert_eq!(all[0].kind, 6);
    assert_eq!(
        all[0].title,
        i18n::fill(words(&app).reads_folded, "count", "3")
    );
    assert_eq!(all[0].lines.row_count(), 3);
    // One of them failed: the group says so.
    assert_eq!(all[0].state, 2);
    // A change is a row of its own and the next read starts a new run.
    feed(
        &app,
        vec![
            call("d", "replace_lines", serde_json::json!({"text": "x"})),
            done("d", "replace_lines", "done", false),
            call("e", "read_document", serde_json::json!({})),
            done("e", "read_document", "again", false),
        ],
    );
    let kinds: Vec<i32> = rows(&app).iter().map(|row| row.kind).collect();
    assert_eq!(kinds, vec![6, 2, 2]);
}

#[test]
fn a_refused_call_reads_as_declined_and_a_failed_one_as_failed() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let call = |id: &str, name: &str| AgentEvent::ToolCallStarted {
        id: id.into(),
        name: name.into(),
        input: serde_json::json!({"document": "1"}),
    };
    let done = |id: &str, name: &str, text: &str| AgentEvent::ToolCallFinished {
        id: id.into(),
        name: name.into(),
        result: ToolResult {
            text: text.into(),
            is_error: true,
        },
        redacted: 0,
    };
    feed(
        &app,
        vec![
            // The person said no at the card, the policy said no, and an
            // approved edit met a document that had changed.
            call("a", "replace_lines"),
            done("a", "replace_lines", aster_tools::DECLINED),
            call("b", "replace_lines"),
            done("b", "replace_lines", "not allowed: edit"),
            call("c", "replace_lines"),
            done("c", "replace_lines", aster_tools::CHANGED_WHILE_ASKING),
            // Reads fold; a refusal in the run reads as declined.
            call("d", "read_document"),
            done("d", "read_document", "not allowed: edit"),
            call("e", "get_outline"),
            done("e", "get_outline", "no match"),
        ],
    );
    let all = rows(&app);
    let w = words(&app);
    assert_eq!(all[0].state, 4);
    assert_eq!(all[0].tag, w.tag_denied);
    assert_eq!(all[1].state, 4);
    assert_eq!(all[2].state, 2);
    assert_eq!(all[2].tag, w.tag_failed);
    // The result text the model got is still shown as it is.
    assert_eq!(all[0].result, aster_tools::DECLINED);
    // A refusal and a failure in one group: the failure is what shows.
    assert_eq!(all[3].kind, 6);
    assert_eq!(all[3].state, 2);
    assert_eq!(all[3].lines.row_data(0).unwrap().state, 4);
}

#[test]
fn a_tool_result_is_clipped_and_masked_and_its_summary_stays_short() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let long = "line of text\n".repeat(200);
    feed(
        &app,
        vec![
            AgentEvent::ToolCallStarted {
                id: "a".into(),
                name: "find_and_replace".into(),
                input: serde_json::json!({"find": "word ".repeat(100), "document": "1"}),
            },
            AgentEvent::ToolCallFinished {
                id: "a".into(),
                name: "find_and_replace".into(),
                result: ToolResult {
                    text: format!("key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 {long}"),
                    is_error: false,
                },
                redacted: 0,
            },
        ],
    );
    let row = &rows(&app)[0];
    assert!(row.summary.chars().count() <= chat_view::MAX_SUMMARY_CHARS);
    assert!(row.result.chars().count() <= chat_view::MAX_RESULT_CHARS + 1);
    assert!(row.result.lines().count() <= chat_view::MAX_RESULT_LINES + 1);
    assert!(!row.result.contains("abcdefghijklmnopqrstuvwxyz0123456789"));
}

#[test]
fn a_reply_becomes_markdown_blocks_when_it_is_done_and_the_raw_text_stays() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    feed(
        &app,
        vec![
            AgentEvent::TextDelta("# Title\n\nSome **bold** words".into()),
            AgentEvent::TextDelta("\n\n```rust\nlet x = 1;".into()),
            AgentEvent::Done {
                end: TurnEnd::Finished,
            },
        ],
    );
    let reply = &rows(&app)[0];
    assert_eq!(reply.kind, 1);
    assert_eq!(
        reply.text,
        "# Title\n\nSome **bold** words\n\n```rust\nlet x = 1;"
    );
    let kinds: Vec<i32> = reply.blocks.iter().map(|block| block.kind).collect();
    assert_eq!(kinds, vec![1, 0, 2]);
    let code = reply.blocks.row_data(2).unwrap();
    assert_eq!(code.code, "let x = 1;");
    assert_eq!(code.language, "rust");
}

#[test]
fn every_block_of_a_busy_reply_parses_as_styled_text() {
    let nasty = [
        "plain words, 中文，日本語、ひらがな",
        "<u>x</u> <font color=\"red\">y</font> &amp; \\* _ [ ] # 1. a",
        "**bold *italic ~~strike~~*** `code` [link](https://example.com/a_(b)) <b>raw</b>",
        "- [ ] task\n  - nested **bold**\n    - deeper\n\n1. one\n2. two",
        "> quote\n> > deeper quote with `code`",
        "| a | b |\n|:-|-:|\n| `x` | **y** |\n| 1 | [m](mailto:a@b.c) |",
        "![alt](pic.png) text[^1]\n\n[^1]: note",
        "line one  \nline two\\\nline three\n\n---\n\n***",
        "```\nopen fence",
        "| half | table\n|--",
        "[bad](javascript:alert(1)) and [good](https://example.org)",
    ];
    for source in nasty {
        let rendered = chat_view::render_markdown(source);
        for block in &rendered.blocks {
            assert!(
                slint::StyledText::from_markdown(&block.markup).is_ok(),
                "{source:?} gave {:?}",
                block.markup
            );
            for (markup, _) in &block.cells {
                assert!(
                    slint::StyledText::from_markdown(markup).is_ok(),
                    "{markup:?}"
                );
            }
        }
    }
}

#[test]
fn the_step_limit_is_clamped_like_the_settings_do() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    panel(&app).invoke_set_max_steps(500);
    assert_eq!(panel(&app).get_max_steps(), 100);
    panel(&app).invoke_set_max_steps(0);
    assert_eq!(panel(&app).get_max_steps(), 1);
    panel(&app).invoke_set_max_steps(17);
    assert_eq!(panel(&app).get_max_steps(), 17);
}

#[test]
fn extra_headers_are_checked_kept_by_name_and_sent_only_to_the_providers_address() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Fine.")]);
    start(&app, &server);
    allow_reading(&app);
    // A reserved name, and a value with a line break, are refused.
    panel(&app).invoke_add_header("Host".into(), "evil.example".into());
    assert_eq!(
        panel(&app).get_header_error(),
        words(&app).header_err_reserved
    );
    panel(&app).invoke_add_header("x-team".into(), "a\r\nb: c".into());
    assert_eq!(panel(&app).get_header_error(), words(&app).header_err_value);
    assert_eq!(panel(&app).get_headers().row_count(), 0);
    // A good one is listed by its name only.
    panel(&app).invoke_add_header("x-team".into(), "alpha".into());
    assert_eq!(panel(&app).get_header_error(), "");
    let names: Vec<String> = panel(&app)
        .get_headers()
        .iter()
        .map(|n| n.to_string())
        .collect();
    assert_eq!(names, vec!["x-team".to_owned()]);
    send(&app, "Hello");
    let wait = wait_for(&server, 1);
    feed(&app, vec![]);
    assert!(
        wait,
        "{:?}",
        rows(&app)
            .iter()
            .map(|r| (r.kind, r.text.to_string(), r.detail.to_string()))
            .collect::<Vec<_>>()
    );
    assert_eq!(server.chat_requests()[0].header("x-team"), Some("alpha"));
    // Moving the provider to another address forgets the headers.
    app.ui
        .invoke_ai_set_base_url("http://127.0.0.1:9/v1".into());
    assert_eq!(panel(&app).get_headers().row_count(), 0);
}

#[test]
fn the_key_can_be_sent_in_a_header_of_its_own() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    assert!(panel(&app).get_key_send_shown());
    panel(&app).invoke_set_key_send(1, "authorization".into());
    assert_eq!(
        panel(&app).get_header_error(),
        words(&app).header_err_reserved
    );
    panel(&app).invoke_set_key_send(1, "api-key".into());
    assert_eq!(panel(&app).get_key_send(), 1);
    assert_eq!(panel(&app).get_key_header(), "api-key");
    panel(&app).invoke_set_key_send(0, "".into());
    assert_eq!(panel(&app).get_key_send(), 0);
}

#[test]
fn an_empty_panel_offers_three_requests_that_fit_the_document() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    refresh(&app);
    let suggestions: Vec<i32> = panel(&app).get_suggestions().iter().collect();
    assert_eq!(suggestions.len(), 3, "{suggestions:?}");
}

#[test]
fn the_empty_panels_suggestions_are_worded_for_the_kind_in_front_and_change_with_the_tab() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let names = |app: &App| -> Vec<String> {
        refresh(app);
        panel(app)
            .get_suggestion_names()
            .iter()
            .map(|name| name.to_string())
            .collect()
    };
    let strings = app.shell.borrow().language.strings();
    let generic = vec![
        strings.ai_quick_rewrite.to_owned(),
        strings.ai_quick_proofread.to_owned(),
        strings.ai_quick_summarize.to_owned(),
    ];
    assert_eq!(names(&app), generic);
    // A workbook: the first three of its own five.
    let workbook = app.shell.borrow_mut().open_untitled(DocKind::Sheets);
    {
        let mut shell = app.shell.borrow_mut();
        shell.tabs.activate(workbook);
    }
    let own: Vec<String> = aster_shell::quick_actions::labels(
        app.shell.borrow().language,
        aster_tools::Kind::Spreadsheet,
    )
    .unwrap()
    .iter()
    .take(3)
    .map(|label| (*label).to_owned())
    .collect();
    assert_eq!(names(&app), own);
    assert_ne!(own, generic);
    // Back to the Markdown tab: the generic words again.
    let markdown = app
        .shell
        .borrow()
        .tabs
        .tabs()
        .iter()
        .find(|tab| tab.kind == DocKind::Markdown)
        .unwrap()
        .id;
    app.shell.borrow_mut().tabs.activate(markdown);
    assert_eq!(names(&app), generic);
    // Slides and Word have the generic ones.
    let slides = app.shell.borrow_mut().open_untitled(DocKind::Slides);
    app.shell.borrow_mut().tabs.activate(slides);
    assert_eq!(names(&app), generic);
}

#[test]
fn a_call_that_waits_for_the_one_before_says_so_until_it_begins_and_then_asks() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    let started = |id: &str| AgentEvent::ToolCallStarted {
        id: id.into(),
        name: "replace_lines".into(),
        input: serde_json::json!({"document": "1", "start_line": 1, "end_line": 1, "text": "x"}),
    };
    let running = |id: &str| AgentEvent::ToolCallRunning { id: id.into() };
    let done = |id: &str| AgentEvent::ToolCallFinished {
        id: id.into(),
        name: "replace_lines".into(),
        result: ToolResult {
            text: "ok".into(),
            is_error: false,
        },
        redacted: 0,
    };
    let ask = |state: i32| {
        agent::mark_asked_for_test(&mut app.shell.borrow_mut(), "replace_lines", state);
    };
    let tags = |app: &App| -> Vec<String> { rows(app).iter().map(|r| r.tag.to_string()).collect() };
    for language in aster_shell::i18n::Language::ALL {
        assert!(!i18n_panel::text(language).tag_queued.is_empty());
    }
    feed(&app, vec![started("a"), started("b"), running("a")]);
    let t = words(&app);
    assert_eq!(tags(&app), [t.tag_running, t.tag_queued]);
    // The first card is open: the first waits for the answer, the second
    // still waits for the first.
    ask(3);
    assert_eq!(tags(&app), [t.tag_waiting, t.tag_queued]);
    // Answered: the first runs again; it ends and the second begins.
    ask(0);
    assert_eq!(tags(&app), [t.tag_running, t.tag_queued]);
    feed(&app, vec![done("a"), running("b")]);
    assert_eq!(tags(&app), [t.tag_done, t.tag_running]);
    ask(3);
    assert_eq!(tags(&app), [t.tag_done, t.tag_waiting]);
    // A card that comes before the event of its call beginning wins.
    feed(&app, vec![done("b"), started("c")]);
    ask(3);
    feed(&app, vec![running("c")]);
    assert_eq!(tags(&app)[2], t.tag_waiting);
}

#[test]
fn the_cells_given_to_the_model_and_shown_in_the_label_are_cut_to_the_used_range() {
    let app = app_opening(DocKind::Sheets);
    let server = FakeServer::start(vec![]);
    start(&app, &server);
    allow_reading(&app);
    let at = |text: &str| aster_sheets::CellRef::parse(text).unwrap();
    let range = |text: &str| aster_sheets::CellRange::parse(text).unwrap();
    {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_sheet().expect("a workbook");
        let rows: Vec<Vec<String>> = (0..20)
            .map(|row| (0..6).map(|col| format!("{}", row * 10 + col)).collect())
            .collect();
        tab.type_cells(at("A1"), &rows, "en-US");
    }
    let sheet = {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_sheet().unwrap();
        tab.view.sheet().unwrap().name.clone()
    };
    // What the model gets and what the label says, for each selection.
    let seen = |selection: &str| -> (String, String) {
        {
            let mut shell = app.shell.borrow_mut();
            let tab = shell.active_sheet().unwrap();
            tab.view.select_span(range(selection));
        }
        refresh(&app);
        let sent = agent::context(&mut app.shell.borrow_mut())
            .selected_cells
            .unwrap();
        let label = chips(&app).last().unwrap().1.clone();
        (sent, label)
    };
    let expect = |selection: &str, used: &str| {
        let wanted = format!("{sheet}!{used}");
        assert_eq!(seen(selection), (wanted.clone(), wanted), "{selection}");
    };
    // A whole row, a whole column, select all, a block that runs past the
    // data, and one inside it.
    expect("A14:XFD14", "A14:F14");
    expect("C1:C1048576", "C1:C20");
    expect("A1:XFD1048576", "A1:F20");
    expect("B5:K30", "B5:F20");
    expect("B2:C3", "B2:C3");
    // Entirely below the data: the top-left cell.
    expect("A100:XFD100", "A100");
    expect("H3:J9", "H3");
    // The sheet's own selection is still the whole row.
    {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_sheet().unwrap();
        tab.view.select_span(range("A14:XFD14"));
        assert_eq!(tab.view.selection().to_string(), "A14:XFD14");
    }
    let _ = agent::context(&mut app.shell.borrow_mut());
    assert_eq!(
        app.shell
            .borrow_mut()
            .active_sheet()
            .unwrap()
            .view
            .selection()
            .to_string(),
        "A14:XFD14"
    );
}
