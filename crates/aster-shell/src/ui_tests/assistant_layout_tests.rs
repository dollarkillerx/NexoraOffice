//! The rows of the assistant's conversation obey the panel: whatever kind
//! of row, in whatever language, no element reaches past the panel's edges
//! and the conversation never scrolls sideways. The window runs on Slint's
//! headless backend with the panel at its width.

use super::*;
use aster_ai::testing::FakeServer;
use aster_ai::{AgentEvent, AiError, TurnEnd};
use aster_tools::ToolResult;
use i_slint_backend_testing::ElementHandle;

fn feed(app: &App, events: Vec<AgentEvent>) {
    agent::feed(&app.ui, &mut app.shell.borrow_mut(), events);
}

/// One of everything the conversation can show.
fn fill(app: &App) {
    let long_run = "x".repeat(300);
    let call = |id: &str, name: &str, input: serde_json::Value| AgentEvent::ToolCallStarted {
        id: id.into(),
        name: name.into(),
        input,
    };
    let done = |id: &str, name: &str, text: String, is_error: bool| AgentEvent::ToolCallFinished {
        id: id.into(),
        name: name.into(),
        result: ToolResult { text, is_error },
        redacted: 0,
    };
    send_off(
        app,
        "Summarise this, and keep a very long word in it: ".to_string() + &long_run,
    );
    feed(
        app,
        vec![
            AgentEvent::ThinkingDelta(format!(
                "Thinking about {long_run} for a while, then more words."
            )),
            AgentEvent::TextDelta(format!(
                "# A heading that is long enough to wrap around the panel\n\nSome **bold** and `code` words and a link [here](https://example.org/{long_run}).\n\n- one\n  - nested item with {long_run}\n\n> a quote\n\n| a | b | c |\n|---|---|---|\n| {long_run} | 2 | three words here |\n\n```rust\nlet x = \"{long_run}\";\n```\n\nEnd."
            )),
            call(
                "a",
                "replace_selection",
                serde_json::json!({"document": "1"}),
            ),
            done(
                "a",
                "replace_selection",
                format!("invalid arguments: argument `document` must be a string {long_run}"),
                true,
            ),
            call("b", "read_paragraphs", serde_json::json!({"document": "1"})),
            done("b", "read_paragraphs", "text".into(), false),
            call("c", "read_paragraphs", serde_json::json!({"document": "1"})),
            done("c", "read_paragraphs", "text".into(), false),
            call("d", "read_paragraphs", serde_json::json!({"document": "1"})),
            done("d", "read_paragraphs", "text".into(), false),
            AgentEvent::Redacted { count: 2 },
            AgentEvent::Error(AiError::InvalidRequest {
                status: 400,
                message: format!("bad {long_run}"),
            }),
            AgentEvent::Done {
                end: TurnEnd::StepLimit,
            },
        ],
    );
}

fn send_off(app: &App, text: String) {
    agent::send(&app.ui, &mut app.shell.borrow_mut(), &text);
}

fn click_at(app: &App, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    let window = app.ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

/// Open the disclosures: tool rows, folded reads, the thinking, details.
/// The head of each is at the top left of its row.
fn open_everything(app: &App) {
    for name in ["ChatRow", "ChatDetail"] {
        let handles: Vec<ElementHandle> =
            ElementHandle::find_by_element_type_name(&app.ui, name).collect();
        for handle in handles {
            let at = handle.absolute_position();
            click_at(app, at.x + 12.0, at.y + 6.0);
        }
    }
}

/// Let Slint run what is waiting for the next turn of its loop (the
/// `changed` handlers).
fn settle() {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
    slint::platform::update_timers_and_animations();
}

fn count(app: &App) -> usize {
    let panel = ElementHandle::find_by_element_type_name(&app.ui, "AssistantPanel")
        .next()
        .expect("the panel");
    panel
        .query_descendants()
        .match_descendants()
        .find_all()
        .len()
}

/// Every element's right edge, against the panel's.
fn overflows(app: &App) -> Vec<String> {
    let panel = ElementHandle::find_by_element_type_name(&app.ui, "AssistantPanel")
        .next()
        .expect("the panel");
    let left = panel.absolute_position().x;
    let right = left + panel.size().width;
    let mut bad = Vec::new();
    for element in panel.query_descendants().match_descendants().find_all() {
        let at = element.absolute_position();
        let size = element.size();
        if size.width <= 0.0 || size.height <= 0.0 {
            continue;
        }
        if at.x < left - 0.5 || at.x + size.width > right + 0.5 {
            let text = element.testable_property_value("text").unwrap_or_default();
            bad.push(format!(
                "{} {:?} {:?} {:?} y {:.0} h {:.0} {:?} x {:.0}..{:.0} (panel {:.0}..{:.0})",
                element.type_name().unwrap_or_default(),
                element.id().unwrap_or_default(),
                element.bases().map(|b| b.collect::<Vec<_>>()),
                text.chars().take(30).collect::<String>(),
                at.y,
                size.height,
                element.layout_kind(),
                at.x,
                at.x + size.width,
                left,
                right
            ));
        }
    }
    // The conversation itself is as wide as the panel: a row with fixed
    // widths in it (the access card's buttons) once capped it, and the
    // rows past that width were clipped away, so not listed above.
    let chat = ElementHandle::find_by_element_id(&app.ui, "AssistantPanel::chat")
        .next()
        .expect("the conversation");
    let chat_width = chat.size().width;
    if (chat_width - (right - left - 1.0)).abs() > 1.5 {
        bad.push(format!(
            "conversation width {chat_width:.0} (panel {:.0})",
            right - left
        ));
    }
    // So is everything the approval card sits in.
    for card in ElementHandle::find_by_element_type_name(&app.ui, "ApprovalCard") {
        let width = card.size().width;
        if (width - (right - left - 1.0 - 24.0)).abs() > 1.5 {
            bad.push(format!("approval card width {width:.0}"));
        }
    }
    // Every row is as wide as the conversation, no more and no less.
    let rows: Vec<ElementHandle> =
        ElementHandle::find_by_element_type_name(&app.ui, "ChatRow").collect();
    let kinds: Vec<i32> = slint::Model::iter(&app.ui.get_ai_items())
        .map(|row| row.kind)
        .collect();
    assert!(rows.len() >= 8, "{} rows, items {kinds:?}", rows.len());
    for row in rows {
        let at = row.absolute_position();
        let width = row.size().width;
        if (at.x - (left + 1.0 + 16.0)).abs() > 1.5
            || (width - (right - left - 1.0 - 32.0)).abs() > 1.5
        {
            bad.push(format!(
                "row x {:.0} width {:.0} (panel {:.0}..{:.0})",
                at.x, width, left, right
            ));
        }
    }
    bad
}

fn check(language: i18n::Language) {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    app.ui.invoke_set_language(language.index() as i32);
    agent::isolate(&mut app.shell.borrow_mut());
    app.ui.invoke_ai_add_provider(0);
    app.ui.invoke_ai_set_base_url(server.base_url().into());
    app.ui.invoke_ai_set_model("local-model".into());
    // So tall that every row is on screen: clipped rows are not listed.
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1200.0, 6000.0));
    app.ui.set_assistant_open(true);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    fill(&app);
    // The approval card and the first-use notice sit under the rows.
    let long_run = "y".repeat(200);
    app.ui
        .set_ai_approvals(slint::ModelRc::new(slint::VecModel::from(vec![
            ApprovalItem {
                id: 1,
                title: format!("The assistant wants to change “{long_run}.md”").into(),
                detail: format!("replace_selection · {long_run}").into(),
                facts: format!("Lines 1 to 3 {long_run}").into(),
                removed: format!("old {long_run}").into(),
                preview: format!("new {long_run}").into(),
            },
        ])));
    let panel = app.ui.global::<PanelState>();
    panel.set_first_use_open(true);
    panel.set_first_use_text(format!("This sends your question to {long_run}.").into());
    let closed = overflows(&app);
    let before = count(&app);
    open_everything(&app);
    // Opening did something: the results and details are on screen now.
    assert!(
        count(&app) > before + 10,
        "nothing opened: {} -> {}",
        before,
        count(&app)
    );
    let opened = overflows(&app);
    assert!(closed.is_empty(), "{language:?} closed: {closed:#?}");
    assert!(opened.is_empty(), "{language:?} open: {opened:#?}");
}

#[test]
fn every_row_stays_inside_the_panel_in_english() {
    check(i18n::Language::En);
}

#[test]
fn every_row_stays_inside_the_panel_in_german() {
    check(i18n::Language::De);
}

#[test]
fn every_row_stays_inside_the_panel_in_japanese() {
    check(i18n::Language::Ja);
}

#[test]
fn the_edit_menu_leaves_the_document_alone_while_a_panel_field_has_the_keyboard() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    agent::isolate(&mut app.shell.borrow_mut());
    app.ui.invoke_ai_add_provider(0);
    app.ui.invoke_ai_set_base_url(server.base_url().into());
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1200.0, 6000.0));
    app.ui.set_assistant_open(true);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    app.ui.invoke_focus_document();
    assert!(!app.ui.get_dialog_text(), "the document has the keyboard");
    // The input of the conversation.
    app.ui.set_ai_focus_count(app.ui.get_ai_focus_count() + 1);
    settle();
    assert!(app.ui.get_dialog_text(), "the input has the keyboard");
    app.ui.invoke_focus_document();
    settle();
    assert!(!app.ui.get_dialog_text());
    // Every field of the settings page, one after the other.
    app.ui
        .set_ai_settings_count(app.ui.get_ai_settings_count() + 1);
    settle();
    let fields: Vec<ElementHandle> =
        ElementHandle::find_by_element_id(&app.ui, "Field::input").collect();
    assert!(fields.len() >= 4, "{} fields", fields.len());
    for field in &fields {
        let at = field.absolute_position();
        click_at(&app, at.x + 6.0, at.y + 6.0);
        settle();
        assert!(
            app.ui.get_dialog_text(),
            "a settings field has the keyboard"
        );
        app.ui.invoke_focus_document();
        settle();
        assert!(!app.ui.get_dialog_text(), "the document has it again");
    }
    // Closing the panel with a field focused gives the menu back.
    let at = fields[0].absolute_position();
    click_at(&app, at.x + 6.0, at.y + 6.0);
    settle();
    assert!(app.ui.get_dialog_text());
    app.ui.set_assistant_open(false);
    assert!(!app.ui.get_dialog_text());
}

/// Press, drag and release the left button over a piece of text.
fn drag(app: &App, from: (f32, f32), to: (f32, f32)) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let window = app.ui.window();
    let at = |(x, y): (f32, f32)| slint::LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position: at(from) });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(from),
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at(to),
        button: PointerEventButton::Left,
    });
}

#[test]
fn selected_answer_text_takes_copy_from_the_document_until_the_document_has_the_keyboard_again() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    agent::isolate(&mut app.shell.borrow_mut());
    app.ui.invoke_ai_add_provider(0);
    app.ui.invoke_ai_set_base_url(server.base_url().into());
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1200.0, 3000.0));
    app.ui.set_assistant_open(true);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    send_off(&app, "A question with some words in it".to_owned());
    feed(
        &app,
        vec![
            AgentEvent::TextDelta("An **answer** with some words in it.".into()),
            AgentEvent::Done {
                end: TurnEnd::Finished,
            },
        ],
    );
    app.ui.invoke_focus_document();
    settle();
    assert!(!app.ui.get_reply_selected());
    assert!(!app.ui.get_dialog_text());
    // Select in the person's own message (a text input) and then in the
    // answer (styled text): each time the document gives up Copy, and Cut
    // and Paste stay off with the rest of the menu.
    for name in ["ReadText", "MdText"] {
        let found: Vec<ElementHandle> =
            ElementHandle::find_by_element_type_name(&app.ui, name).collect();
        let Some(text) = found.last() else {
            panic!("no {name} in the conversation");
        };
        let at = text.absolute_position();
        drag(&app, (at.x + 2.0, at.y + 6.0), (at.x + 60.0, at.y + 6.0));
        settle();
        assert!(
            app.ui.get_reply_selected(),
            "{name}: the selection has Copy"
        );
        assert!(app.ui.get_dialog_text(), "{name}: Cut and Paste are off");
        // The menu's Copy asks the selected text to copy itself.
        app.ui
            .global::<PanelState>()
            .set_copy_request(app.ui.global::<PanelState>().get_copy_request() + 1);
        settle();
        // The document has the keyboard again: its Copy is back.
        app.ui.invoke_focus_document();
        settle();
        assert!(!app.ui.get_reply_selected(), "{name}: back to the document");
        assert!(!app.ui.get_dialog_text());
    }
    // Closing the panel with a selection gives Copy back as well.
    let found: Vec<ElementHandle> =
        ElementHandle::find_by_element_type_name(&app.ui, "MdText").collect();
    let at = found.last().unwrap().absolute_position();
    drag(&app, (at.x + 2.0, at.y + 6.0), (at.x + 60.0, at.y + 6.0));
    settle();
    assert!(app.ui.get_reply_selected());
    app.ui.set_assistant_open(false);
    assert!(!app.ui.get_reply_selected());
}

/// The case the window showed: a message to a document whose access is
/// Off, so the conversation holds the bubble and the access card and
/// nothing else. The card's buttons have fixed widths; once they capped the
/// conversation at the widest button, the card was cut and the bubble (on
/// the right) was clipped away.
fn access_card_alone(language: i18n::Language) {
    {
        let app = app_opening(DocKind::Markdown);
        let server = FakeServer::start(vec![]);
        app.ui.invoke_set_language(language.index() as i32);
        agent::isolate(&mut app.shell.borrow_mut());
        app.ui.invoke_ai_add_provider(0);
        app.ui.invoke_ai_set_base_url(server.base_url().into());
        app.ui.invoke_ai_set_model("local-model".into());
        app.ui
            .window()
            .set_size(slint::LogicalSize::new(1200.0, 800.0));
        app.ui.set_assistant_open(true);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
        assert_eq!(app.ui.get_ai_access_level(), 0);
        send_off(&app, "READ THREE".into());
        settle();
        let kinds: Vec<i32> = slint::Model::iter(&app.ui.get_ai_items())
            .map(|row| row.kind)
            .collect();
        assert_eq!(kinds, vec![0, 7], "{language:?}");
        let panel = ElementHandle::find_by_element_type_name(&app.ui, "AssistantPanel")
            .next()
            .expect("the panel");
        let panel_width = panel.size().width;
        let chat = ElementHandle::find_by_element_id(&app.ui, "AssistantPanel::chat")
            .next()
            .expect("the conversation");
        assert!(
            (chat.size().width - (panel_width - 1.0)).abs() <= 1.5,
            "{language:?}: conversation {:.0} wide in a panel of {panel_width:.0}",
            chat.size().width
        );
        // Both rows are on screen at the conversation's width.
        let rows: Vec<ElementHandle> =
            ElementHandle::find_by_element_type_name(&app.ui, "ChatRow").collect();
        assert_eq!(rows.len(), 2, "{language:?}");
        for row in rows {
            assert!(
                (row.size().width - (panel_width - 1.0 - 32.0)).abs() <= 1.5,
                "{language:?}: row {:.0}",
                row.size().width
            );
        }
    }
}

#[test]
fn the_access_card_alone_leaves_the_conversation_as_wide_as_the_panel_in_chinese() {
    access_card_alone(i18n::Language::ZhHans);
}

#[test]
fn the_access_card_alone_leaves_the_conversation_as_wide_as_the_panel_in_english() {
    access_card_alone(i18n::Language::En);
}

#[test]
fn the_access_card_alone_leaves_the_conversation_as_wide_as_the_panel_in_german() {
    access_card_alone(i18n::Language::De);
}

#[test]
fn the_access_card_alone_leaves_the_conversation_as_wide_as_the_panel_in_japanese() {
    access_card_alone(i18n::Language::Ja);
}
