//! The assistant's settings page and panel for servers run at home: the
//! list of providers the user adds to, the context choice, "test
//! connection" (against the scripted fake of `aster_ai::testing`, on
//! 127.0.0.1 only), the notices for a model without tools and a history
//! that was cut, the thinking row, and the translated context errors. These
//! tests have no event loop, so events are shown through `agent::feed` the
//! way a turn's thread would deliver them.

use super::*;
use aster_ai::testing::{ChatReply, FakeServer, Reply};
use aster_ai::{AgentEvent, AiError};
use slint::Model;

fn isolated() -> App {
    let app = app();
    agent::isolate(&mut app.shell.borrow_mut());
    app
}

fn names(app: &App) -> Vec<String> {
    app.ui
        .get_ai_providers()
        .iter()
        .map(|n| n.to_string())
        .collect()
}

fn rows(app: &App) -> Vec<(i32, String)> {
    let shell = app.shell.borrow();
    let ai = shell.ai.as_ref().unwrap();
    let _ = ai;
    app.ui
        .get_ai_items()
        .iter()
        .map(|item| (item.kind, item.text.to_string()))
        .collect()
}

#[test]
fn providers_are_a_list_the_user_adds_to_and_removes_from() {
    let app = isolated();
    let ui = &app.ui;
    agent::refresh(ui, &mut app.shell.borrow_mut());
    let before = names(&app);
    assert!(before.contains(&"Claude".to_string()));
    assert!(!ui.get_ai_provider_custom());

    ui.invoke_ai_add_provider(0);
    ui.invoke_ai_add_provider(1);
    let after = names(&app);
    assert_eq!(after.len(), before.len() + 2);
    assert!(after.iter().any(|n| n == "Ollama"));
    assert!(after.iter().any(|n| n == "LM Studio"));
    // LM Studio is selected, a Custom entry on its own address, no key.
    assert!(ui.get_ai_provider_custom());
    assert_eq!(ui.get_ai_base_url(), "http://localhost:1234/v1");
    assert_eq!(ui.get_ai_protocol(), 1);
    assert_eq!(after[ui.get_ai_provider() as usize], "LM Studio");

    // Back to Ollama: its own address.
    let ollama = after.iter().position(|n| n == "Ollama").unwrap();
    ui.invoke_ai_set_provider(ollama as i32);
    assert_eq!(ui.get_ai_base_url(), "http://localhost:11434/v1");

    // A gateway that speaks Anthropic's format.
    ui.invoke_ai_add_provider(3);
    assert_eq!(ui.get_ai_protocol(), 0);
    ui.invoke_ai_set_protocol(1);
    assert_eq!(ui.get_ai_protocol(), 1);

    // The context choice is kept per entry.
    assert_eq!(ui.get_ai_context_choice(), 0);
    ui.invoke_ai_set_context(2);
    assert_eq!(ui.get_ai_context_choice(), 2);
    assert!(ui.get_ai_context_note().contains("8192"));
    ui.invoke_ai_set_provider(ollama as i32);
    assert_eq!(ui.get_ai_context_choice(), 0);
    assert!(
        ui.get_ai_context_note().contains("8192"),
        "automatic is 8k here"
    );

    // Removing: only Custom entries, and one is selected afterwards.
    let count = names(&app).len();
    ui.invoke_ai_remove_provider();
    assert_eq!(names(&app).len(), count - 1);
    assert!(!names(&app).iter().any(|n| n == "Ollama"));
    ui.invoke_ai_set_provider(0);
    ui.invoke_ai_remove_provider();
    assert_eq!(names(&app).len(), count - 1, "Claude cannot be removed");
}

#[test]
fn a_passed_test_is_kept_with_the_entry_and_says_what_works() {
    let app = isolated();
    let ui = &app.ui;
    let server = FakeServer::start(vec![
        Reply::error(400, "x does not support tools"),
        Reply::chat(ChatReply::new().text("OK")),
    ]);
    ui.invoke_ai_add_provider(2);
    ui.invoke_ai_set_base_url(server.base_url().into());
    ui.invoke_ai_set_model("local-model".into());
    let provider = {
        let shell = app.shell.borrow();
        shell
            .ai
            .as_ref()
            .unwrap()
            .settings
            .selected_provider()
            .cloned()
            .unwrap()
    };
    let found = aster_ai::probe(&provider, None, &std::sync::atomic::AtomicBool::new(false));
    {
        let mut shell = app.shell.borrow_mut();
        let ai = shell.ai.as_mut().unwrap();
        agent::finish_test(ai, &provider.id, found);
    }
    agent::refresh(ui, &mut app.shell.borrow_mut());
    let strings = app.shell.borrow().language.strings();
    let state = ui.get_ai_test_state().to_string();
    assert!(state.contains(strings.ai_cap_no), "{state}");
    assert!(state.contains(strings.ai_cap_yes), "{state}");
    assert!(names(&app)[ui.get_ai_provider() as usize].contains(strings.ai_verified_mark));
    {
        let shell = app.shell.borrow();
        let saved = shell
            .ai
            .as_ref()
            .unwrap()
            .settings
            .selected_provider()
            .unwrap();
        assert!(saved.verified && !saved.capabilities.tools && saved.capabilities.streaming);
    }
    // Changing the model forgets what was found.
    ui.invoke_ai_set_model("another".into());
    assert_eq!(ui.get_ai_test_state(), "");
    let shell = app.shell.borrow();
    assert!(
        shell
            .ai
            .as_ref()
            .unwrap()
            .settings
            .selected_provider()
            .unwrap()
            .capabilities
            .tools
    );
}

#[test]
fn a_failed_test_says_why_in_plain_words() {
    let app = isolated();
    let ui = &app.ui;
    // Nobody listens on this address.
    let closed = FakeServer::start(vec![]).base_url();
    ui.invoke_ai_add_provider(0);
    ui.invoke_ai_set_base_url(closed.clone().into());
    let provider = {
        let shell = app.shell.borrow();
        shell
            .ai
            .as_ref()
            .unwrap()
            .settings
            .selected_provider()
            .cloned()
            .unwrap()
    };
    let found = aster_ai::probe(&provider, None, &std::sync::atomic::AtomicBool::new(false));
    assert!(!found.ok);
    {
        let mut shell = app.shell.borrow_mut();
        agent::finish_test(shell.ai.as_mut().unwrap(), &provider.id, found);
    }
    agent::refresh(ui, &mut app.shell.borrow_mut());
    let state = ui.get_ai_test_state().to_string();
    // The server on this computer is not running: Ollama or LM Studio.
    assert!(
        state.contains("Ollama") && state.contains("LM Studio"),
        "{state}"
    );
    assert!(state.contains("127.0.0.1"), "{state}");
    assert!(!state.contains("connection"), "no raw error: {state}");
}

#[test]
fn thinking_is_its_own_row_and_the_notices_are_translated() {
    let app = isolated();
    let ui = &app.ui;
    let strings = app.shell.borrow().language.strings();
    agent::feed(
        ui,
        &mut app.shell.borrow_mut(),
        vec![
            AgentEvent::ThinkingDelta("let me ".into()),
            AgentEvent::ThinkingDelta("think".into()),
            AgentEvent::TextDelta("Answer".into()),
            AgentEvent::ToolsUnsupported,
            AgentEvent::HistoryTrimmed {
                dropped: 6,
                shortened: 2,
            },
            AgentEvent::Error(AiError::ContextExceeded {
                message: "x".into(),
            }),
            AgentEvent::Error(AiError::ContextTooSmall {
                needed_tokens: 12_000,
                budget_tokens: 8192,
            }),
        ],
    );
    let rows = rows(&app);
    assert_eq!(rows[0], (5, "let me think".to_string()));
    assert_eq!(rows[1], (1, "Answer".to_string()));
    assert_eq!(rows[2], (4, strings.ai_no_tools.to_string()));
    assert!(
        rows[3].1.contains('6') && rows[3].1.contains('2'),
        "{rows:?}"
    );
    assert_eq!(rows[4], (3, strings.ai_context_exceeded.to_string()));
    assert!(
        rows[5].1.contains("12000") && rows[5].1.contains("8192"),
        "{rows:?}"
    );
    // A second turn's thinking is a new row, not the old one grown.
    agent::feed(
        ui,
        &mut app.shell.borrow_mut(),
        vec![AgentEvent::ThinkingDelta("again".into())],
    );
    let rows = self::rows(&app);
    assert_eq!(rows.last().unwrap(), &(5, "again".to_string()));
    assert_eq!(rows[0].1, "let me think");
}
