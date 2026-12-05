//! AI at the caret in the window: the prompt that opens under the caret of
//! a Markdown tab, a Word tab and a sheet, what it sends (against the
//! scripted fake of `aster_ai::testing`, on 127.0.0.1 only), the preview, the
//! accepting as one undo step, and the right-click item. These tests have no
//! event loop, so what the streaming thread posts is taken by calling
//! `inline_ai_ui::drain` the way the loop would.

use super::*;
use crate::inline_ai_ui;
use aster_ai::testing::{ChatReply, FakeServer, Reply};
use aster_markdown::Selection;

fn form(app: &App) -> InlineAiForm<'_> {
    InlineAiForm(&app.ui)
}

/// The prompt's state, read from the window.
struct InlineAiForm<'a>(&'a AppWindow);

impl InlineAiForm<'_> {
    fn g(&self) -> InlineAi<'_> {
        self.0.global::<InlineAi>()
    }

    fn state(&self) -> i32 {
        self.g().get_state()
    }

    fn answer(&self) -> String {
        self.g().get_answer().to_string()
    }

    fn note(&self) -> String {
        self.g().get_note().to_string()
    }

    fn result(&self) -> String {
        self.g().get_result().to_string()
    }

    fn can_accept(&self) -> bool {
        self.g().get_can_accept()
    }
}

/// A provider on the fake server (an Ollama entry: no key), and the file of
/// first-use notices in a folder of this test's own.
fn setup(app: &App, server: &FakeServer) -> tempfile::TempDir {
    agent::isolate(&mut app.shell.borrow_mut());
    let ui = &app.ui;
    ui.invoke_ai_add_provider(0);
    ui.invoke_ai_set_base_url(server.base_url().into());
    ui.invoke_ai_set_model("local-model".into());
    let dir = tempfile::tempdir().unwrap();
    app.shell.borrow_mut().inline_ai.notices_file = Some(Some(dir.path().join("inline-ai.json")));
    dir
}

fn reply(text: &str) -> Reply {
    Reply::chat(ChatReply::new().text(text))
}

/// Open the prompt and get past the notice.
fn open_prompt(app: &App) {
    app.ui.global::<InlineAi>().invoke_ask();
    if form(app).state() == 1 {
        app.ui.global::<InlineAi>().invoke_notice_answer(0);
    }
    assert_eq!(form(app).state(), 3);
}

/// Type the words and press Return; wait for the answer.
fn ask(app: &App, wish: &str) {
    let g = app.ui.global::<InlineAi>();
    g.set_wish(wish.into());
    g.invoke_enter(wish.into());
    assert_eq!(form(app).state(), 4, "{}", form(app).note());
    settle(app);
}

/// What the thread posts is taken as the loop would take it.
fn settle(app: &App) {
    for _ in 0..1000 {
        {
            let mut shell = app.shell.borrow_mut();
            inline_ai_ui::drain(&app.ui, &mut shell);
        }
        if form(app).state() != 4 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the answer never came");
}

const TEXT: &str = "First paragraph.\n\nSecond paragraph here.\n\nThird paragraph.\n\nFourth, with the caret.\n\nFifth.\n\nSixth.\n";

fn markdown(app: &App, selection: (usize, usize)) {
    let mut shell = app.shell.borrow_mut();
    let editor = shell.active_markdown().expect("a Markdown tab");
    editor.paste(TEXT);
    editor.document.set_selection(Selection {
        anchor: selection.0,
        focus: selection.1,
    });
    let selection = editor.document.selection();
    editor
        .surface
        .set_selection(selection.anchor, selection.focus);
}

fn text(app: &App) -> String {
    let mut shell = app.shell.borrow_mut();
    shell.active_markdown().unwrap().document.text().to_string()
}

fn at(needle: &str) -> usize {
    TEXT.find(needle).unwrap()
}

fn user_message(server: &FakeServer, request: usize) -> String {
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

#[test]
fn a_selection_is_asked_about_with_no_tools_and_accepted_as_one_undo_step() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Second paragraph, made formal.")]);
    let _dir = setup(&app, &server);
    let start = at("Second paragraph here.");
    markdown(&app, (start, start + "Second paragraph here.".len()));
    open_prompt(&app);
    ask(&app, "make it formal");
    let f = form(&app);
    assert_eq!(f.state(), 3);
    assert_eq!(f.answer(), "Second paragraph, made formal.");
    assert!(f.can_accept());
    // Nothing is in the document yet.
    assert_eq!(text(&app), TEXT);

    // The request: no tools, the selection and its neighbours as data, the
    // words last.
    let requests = server.chat_requests();
    assert_eq!(requests.len(), 1);
    let body = requests[0].json();
    assert_eq!(body["model"], "local-model");
    assert!(
        body.get("tools")
            .is_none_or(|t| t.as_array().is_some_and(Vec::is_empty)),
        "{body}"
    );
    let user = user_message(&server, 0);
    assert!(
        user.contains("<selection>Second paragraph here.</selection>"),
        "{user}"
    );
    assert!(user.contains("First paragraph."), "{user}");
    assert!(user.contains("<after>"), "{user}");
    assert!(
        user.contains("Untitled") || user.contains("<document>"),
        "{user}"
    );
    assert!(user.contains("Markdown document"), "{user}");
    assert!(
        user.trim_end()
            .ends_with("<request>make it formal</request>"),
        "{user}"
    );

    // Return with the words unchanged accepts.
    app.ui
        .global::<InlineAi>()
        .invoke_enter("make it formal".into());
    assert_eq!(form(&app).state(), 0, "{}", form(&app).note());
    let expected = TEXT.replace("Second paragraph here.", "Second paragraph, made formal.");
    assert_eq!(text(&app), expected);
    // One undo step puts it all back.
    {
        let mut shell = app.shell.borrow_mut();
        assert!(shell.active_markdown().unwrap().undo());
    }
    assert_eq!(text(&app), TEXT);
    assert_eq!(server.chat_requests().len(), 1);
}

#[test]
fn a_caret_alone_sends_two_paragraphs_before_and_one_after_and_inserts() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("Inserted.")]);
    let _dir = setup(&app, &server);
    let caret = at("Fourth, with the caret.") + "Fourth".len();
    markdown(&app, (caret, caret));
    open_prompt(&app);
    ask(&app, "write one more");
    let user = user_message(&server, 0);
    assert!(user.contains("nothing is selected"), "{user}");
    assert!(
        user.contains("<before>Second paragraph here.\n\nThird paragraph.\n\nFourth</before>"),
        "{user}"
    );
    assert!(!user.contains("First paragraph."), "{user}");
    assert!(
        user.contains("<after>, with the caret.\n\nFifth.</after>"),
        "{user}"
    );
    assert!(!user.contains("Sixth."), "{user}");
    // Tab accepts.
    app.ui.global::<InlineAi>().invoke_accept();
    let expected = TEXT.replacen("Fourth", "FourthInserted.", 1);
    assert_eq!(text(&app), expected);
}

#[test]
fn escape_discards_and_asking_again_asks_again() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("one"), reply("two")]);
    let _dir = setup(&app, &server);
    let start = at("Fifth.");
    markdown(&app, (start, start + 6));
    open_prompt(&app);
    ask(&app, "first try");
    assert_eq!(form(&app).answer(), "one");
    // Other words ask again; the new answer replaces the preview.
    ask(&app, "second try");
    assert_eq!(form(&app).answer(), "two");
    assert_eq!(server.chat_requests().len(), 2);
    app.ui.global::<InlineAi>().invoke_escape();
    assert_eq!(form(&app).state(), 0);
    assert_eq!(text(&app), TEXT);
    // Nothing of it is left to accept.
    app.ui.global::<InlineAi>().invoke_accept();
    assert_eq!(text(&app), TEXT);
}

#[test]
fn escape_while_it_streams_only_stops_it() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("late")]);
    let _dir = setup(&app, &server);
    markdown(&app, (0, 5));
    open_prompt(&app);
    let g = app.ui.global::<InlineAi>();
    g.invoke_enter("go".into());
    assert_eq!(form(&app).state(), 4);
    g.invoke_escape();
    // Stopped, still open, the words kept, nothing to accept.
    assert_eq!(form(&app).state(), 3);
    assert!(!form(&app).can_accept());
    // What the thread says afterwards is ignored.
    std::thread::sleep(std::time::Duration::from_millis(300));
    {
        let mut shell = app.shell.borrow_mut();
        inline_ai_ui::drain(&app.ui, &mut shell);
    }
    assert_eq!(form(&app).answer(), "");
    assert_eq!(form(&app).state(), 3);
    g.invoke_escape();
    assert_eq!(form(&app).state(), 0);
    assert_eq!(text(&app), TEXT);
}

#[test]
fn an_answer_is_refused_while_an_input_method_composes() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("answer")]);
    let _dir = setup(&app, &server);
    // A caret: the input method does not take a selection's text away.
    let caret = at("Sixth.") + 6;
    markdown(&app, (caret, caret));
    open_prompt(&app);
    ask(&app, "x");
    // The input method starts in the document after the answer came.
    {
        let mut shell = app.shell.borrow_mut();
        let editor = shell.active_markdown().unwrap();
        editor.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: None,
        });
        assert!(editor.surface.is_composing());
    }
    app.ui.global::<InlineAi>().invoke_accept();
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    assert_eq!(form(&app).state(), 3);
    assert_eq!(form(&app).note(), strings.composing);
    // The composition ends; now it goes in.
    {
        let mut shell = app.shell.borrow_mut();
        shell.active_markdown().unwrap().ime(ImeEvent::Disabled);
    }
    app.ui.global::<InlineAi>().invoke_accept();
    assert_eq!(form(&app).state(), 0, "{}", form(&app).note());
    assert!(text(&app).contains("answer"));

    // And the prompt does not open over a composition.
    {
        let mut shell = app.shell.borrow_mut();
        let editor = shell.active_markdown().unwrap();
        editor.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: None,
        });
    }
    app.ui.global::<InlineAi>().invoke_ask();
    assert_eq!(form(&app).state(), 0);
}

#[test]
fn a_document_that_changed_meanwhile_is_not_written_into() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("answer")]);
    let _dir = setup(&app, &server);
    let start = at("Fifth.");
    markdown(&app, (start, start + 6));
    open_prompt(&app);
    ask(&app, "x");
    let before = text(&app);
    {
        let mut shell = app.shell.borrow_mut();
        let editor = shell.active_markdown().unwrap();
        editor
            .apply_external(0..0, "New ", Selection::caret(4))
            .unwrap();
    }
    app.ui.global::<InlineAi>().invoke_accept();
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    assert_eq!(form(&app).note(), strings.changed);
    assert_eq!(form(&app).state(), 3);
    assert_eq!(text(&app), format!("New {before}"));
}

#[test]
fn a_selection_over_the_limit_is_not_sent_and_secrets_are_masked() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![reply("ok")]);
    let _dir = setup(&app, &server);
    {
        let mut shell = app.shell.borrow_mut();
        let editor = shell.active_markdown().unwrap();
        let long = "字".repeat(aster_shell::inline_ai::MAX_SELECTION_CHARS + 10);
        editor.paste(&long);
        editor.select_all();
    }
    open_prompt(&app);
    let g = app.ui.global::<InlineAi>();
    g.invoke_enter("shorten".into());
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    assert_eq!(form(&app).state(), 3);
    assert_eq!(
        form(&app).note(),
        aster_shell::i18n::fill(strings.too_long, "limit", "4000")
    );
    assert!(server.chat_requests().is_empty());
    app.ui.global::<InlineAi>().invoke_escape();

    // A secret in the text goes out masked, and the person is told.
    {
        let mut shell = app.shell.borrow_mut();
        let editor = shell.active_markdown().unwrap();
        editor.select_all();
        editor.paste("my key is ghp_abcdefghijklmnopqrstuvwxyz0123456789 ok");
        editor.select_all();
    }
    open_prompt(&app);
    ask(&app, "explain");
    let user = user_message(&server, 0);
    assert!(!user.contains("ghp_abcdef"), "{user}");
    assert!(user.contains("[REDACTED]"), "{user}");
    assert!(form(&app).note().contains('1'), "{}", form(&app).note());
}

#[test]
fn a_word_selection_is_replaced_as_one_undo_step() {
    let app = app_opening(DocKind::Writer);
    let server = FakeServer::start(vec![reply("Dear sir")]);
    let _dir = setup(&app, &server);
    app.ui.invoke_focus_document();
    type_text(&app.ui, "Hey you");
    with_doc(&app, |tab| {
        let mut a = tab.view.document().start().unwrap();
        let mut b = a.clone();
        a.offset = 0;
        b.offset = 3;
        tab.view.set_selection(a, b);
    });
    open_prompt(&app);
    ask(&app, "more formal");
    let user = user_message(&server, 0);
    assert!(user.contains("<selection>Hey</selection>"), "{user}");
    assert!(user.contains("Word document"), "{user}");
    assert!(user.contains("<after> you</after>"), "{user}");
    assert_eq!(
        with_doc(&app, |tab| tab.view.document().plain_text()),
        "Hey you"
    );
    app.ui.global::<InlineAi>().invoke_accept();
    assert_eq!(form(&app).state(), 0, "{}", form(&app).note());
    assert_eq!(
        with_doc(&app, |tab| tab.view.document().plain_text()),
        "Dear sir you"
    );
    assert!(with_doc(&app, |tab| tab.view.undo()));
    assert_eq!(
        with_doc(&app, |tab| tab.view.document().plain_text()),
        "Hey you"
    );
}

fn put(app: &App, start: &str, rows: &[&[&str]]) {
    with_sheet(app, |tab| {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|c| c.to_string()).collect())
            .collect();
        let at = aster_sheets::CellRef::parse(start).unwrap();
        tab.type_cells(at, &rows, "en-US");
    });
}

#[test]
fn a_cell_gets_one_formula_with_its_result_shown() {
    let app = app();
    let server = FakeServer::start(vec![
        reply("```\n=SUM(B2:B3)\n```"),
        reply("The total is 30."),
    ]);
    let _dir = setup(&app, &server);
    put(
        &app,
        "A1",
        &[&["Item", "Price"], &["a", "10"], &["b", "20"]],
    );
    with_sheet(&app, |tab| {
        tab.view.select(aster_sheets::CellRef::parse("B4").unwrap());
    });
    open_prompt(&app);
    ask(&app, "total of the prices");
    let f = form(&app);
    assert_eq!(f.answer(), "=SUM(B2:B3)");
    assert!(f.can_accept());
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    assert_eq!(
        f.result(),
        aster_shell::i18n::fill(strings.formula_result, "value", "30")
    );
    let user = user_message(&server, 0);
    assert!(user.contains("cell=\"B4\""), "{user}");
    assert!(user.contains("B: Price"), "{user}");
    assert!(user.contains("B3: 20"), "{user}");
    // The system prompt asks for one formula and offers no tools.
    let body = server.chat_requests()[0].json();
    assert!(
        body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("one spreadsheet formula")
    );
    assert!(
        body.get("tools")
            .is_none_or(|t| t.as_array().is_some_and(Vec::is_empty))
    );
    app.ui.global::<InlineAi>().invoke_accept();
    assert_eq!(form(&app).state(), 0, "{}", form(&app).note());
    let formula = with_sheet(&app, |tab| {
        let at = aster_sheets::CellRef::parse("B4").unwrap();
        tab.view.workbook().sheets[0]
            .cell(at)
            .and_then(|cell| cell.formula.clone())
            .map(|f| f.to_string())
    });
    assert_eq!(formula.as_deref(), Some("SUM(B2:B3)"));

    // Text that is not a formula is shown and cannot be accepted.
    with_sheet(&app, |tab| {
        tab.view.select(aster_sheets::CellRef::parse("D1").unwrap());
    });
    open_prompt(&app);
    ask(&app, "what is it");
    assert_eq!(form(&app).answer(), "The total is 30.");
    assert!(!form(&app).can_accept());
    assert_eq!(form(&app).note(), strings.not_formula);
    app.ui.global::<InlineAi>().invoke_accept();
    assert_eq!(form(&app).state(), 3);
}

#[test]
fn without_a_provider_the_prompt_says_so_and_offers_the_settings() {
    let app = app_opening(DocKind::Markdown);
    agent::isolate(&mut app.shell.borrow_mut());
    markdown(&app, (0, 5));
    // The first provider is Claude, which needs a key that is not there.
    app.ui.global::<InlineAi>().invoke_ask();
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    assert_eq!(form(&app).state(), 2);
    assert_eq!(form(&app).note(), strings.no_provider);
    let before = app.ui.get_ai_settings_count();
    app.ui.global::<InlineAi>().invoke_open_settings();
    assert_eq!(form(&app).state(), 0);
    assert!(app.ui.get_assistant_open());
    assert_eq!(app.ui.get_ai_settings_count(), before + 1);
}

#[test]
fn the_first_use_notice_names_the_provider_and_is_remembered_per_provider() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    let dir = setup(&app, &server);
    let start = at("Fifth.");
    markdown(&app, (start, start + 6));
    app.ui.global::<InlineAi>().invoke_ask();
    assert_eq!(form(&app).state(), 1);
    let notice = app.ui.global::<InlineAi>().get_notice().to_string();
    assert!(notice.contains("Ollama"), "{notice}");
    // On this computer, said so like the panel does, with the address and
    // no space before the name.
    assert!(notice.contains("本机上的Ollama（127.0.0.1:"), "{notice}");
    // Cancel closes it; Continue goes on but asks again next time.
    app.ui.global::<InlineAi>().invoke_notice_answer(2);
    assert_eq!(form(&app).state(), 0);
    app.ui.global::<InlineAi>().invoke_ask();
    app.ui.global::<InlineAi>().invoke_notice_answer(0);
    assert_eq!(form(&app).state(), 3);
    app.ui.global::<InlineAi>().invoke_escape();
    app.ui.global::<InlineAi>().invoke_ask();
    assert_eq!(form(&app).state(), 1);
    // "Do not ask again" is kept for this provider only, in a file.
    app.ui.global::<InlineAi>().invoke_notice_answer(1);
    assert_eq!(form(&app).state(), 3);
    app.ui.global::<InlineAi>().invoke_escape();
    app.ui.global::<InlineAi>().invoke_ask();
    assert_eq!(form(&app).state(), 3);
    app.ui.global::<InlineAi>().invoke_escape();
    let saved = std::fs::read_to_string(dir.path().join("inline-ai.json")).unwrap();
    assert!(saved.contains("custom"), "{saved}");
    // Another provider still gets its notice.
    app.ui.invoke_ai_add_provider(1);
    app.ui.invoke_ai_set_base_url(server.base_url().into());
    app.ui.invoke_ai_set_model("m".into());
    app.ui.global::<InlineAi>().invoke_ask();
    assert_eq!(form(&app).state(), 1);
    assert!(
        app.ui
            .global::<InlineAi>()
            .get_notice()
            .contains("LM Studio")
    );
}

#[test]
fn switching_tabs_closes_the_prompt() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    let _dir = setup(&app, &server);
    markdown(&app, (0, 5));
    open_prompt(&app);
    app.ui.invoke_new_document(DocKind::Sheets.index() as i32);
    assert_eq!(form(&app).state(), 0);
}

#[test]
fn ask_ai_in_the_right_click_menu_opens_the_panel_with_the_selection_as_a_chip() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    let _dir = setup(&app, &server);
    let start = at("Second paragraph here.");
    markdown(&app, (start, start + "Second paragraph here.".len()));
    app.ui.invoke_context_requested(30.0, 30.0);
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    let rows = app.ui.global::<ContextForm>().get_entries();
    let labels: Vec<String> = rows.iter().map(|row| row.label.to_string()).collect();
    assert!(labels.contains(&strings.menu_ask.to_string()), "{labels:?}");
    // The two ways of asking have two names: the selection to the panel,
    // and the small prompt at the caret under it (also the Edit menu's).
    assert!(
        labels.contains(&strings.menu_ask_caret.to_string()),
        "{labels:?}"
    );
    assert_ne!(strings.menu_ask, strings.menu_ask_caret);
    assert_eq!(
        app.ui.global::<InlineAi>().get_menu_title(),
        strings.menu_ask_caret
    );
    let before = app.ui.get_ai_focus_count();
    assert!(!app.ui.get_assistant_open());
    app.ui.invoke_context_run(900);
    assert!(app.ui.get_assistant_open());
    assert_eq!(app.ui.get_ai_focus_count(), before + 1);
    // The input is not seeded; the selection is a chip above it.
    let chips: Vec<_> = app.ui.global::<PanelState>().get_chips().iter().collect();
    let selection = chips
        .iter()
        .find(|chip| chip.kind == 1)
        .expect("a selection chip");
    assert_eq!(selection.label, "选中的 22 个字");
}

#[test]
fn the_right_click_row_at_the_caret_opens_the_prompt() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    let _dir = setup(&app, &server);
    markdown(&app, (0, 5));
    app.ui.invoke_context_requested(30.0, 30.0);
    app.ui.invoke_context_run(901);
    assert_ne!(form(&app).state(), 0, "the prompt at the caret is open");
    assert!(!app.ui.get_assistant_open());
}

/// Click the button of the prompt's card that carries `label`, like a
/// pointer would, and let Slint run what waits for its loop.
fn click_card_button(app: &App, label: &str) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let labels: Vec<ElementHandle> =
        ElementHandle::find_by_element_id(&app.ui, "TextButton::label").collect();
    let button = labels
        .iter()
        .find(|element| {
            element.accessible_label().is_some_and(|text| text == label)
        })
        .unwrap_or_else(|| panic!("no button {label}"));
    let at = button.absolute_position();
    let size = button.size();
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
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
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
    slint::platform::update_timers_and_animations();
}

#[test]
fn the_prompt_takes_the_keyboard_after_its_notice_is_answered() {
    let app = app_opening(DocKind::Markdown);
    let server = FakeServer::start(vec![]);
    let _dir = setup(&app, &server);
    let strings = aster_shell::i18n_inline::text(app.shell.borrow().language);
    for button in [strings.notice_continue, strings.notice_never] {
        markdown(&app, (0, 5));
        app.ui.global::<InlineAi>().invoke_ask();
        assert_eq!(form(&app).state(), 1, "the notice is up");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
        click_card_button(&app, button);
        assert_eq!(form(&app).state(), 3, "{button}: the prompt follows");
        type_text(&app.ui, "xy");
        assert_eq!(
            app.ui.global::<InlineAi>().get_wish(),
            "xy",
            "{button}: the keys go to the prompt"
        );
        app.ui.global::<InlineAi>().invoke_escape();
        assert_eq!(form(&app).state(), 0);
    }
}
