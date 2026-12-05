//! UI tests of the assistant panel with a presentation in front: the panel
//! names the presentation and its access level and the level can be set;
//! the context of a turn carries the presentation (its place and the
//! selection) when the level allows and nothing when it is Off; the quick
//! actions that cannot work on a presentation stay off; and a call from the
//! panel that edits the presentation shows what it will do on its card and
//! is one step of undo. There is no model in these tests: what a turn sends
//! is read from `agent::context`, and the call the model would make is made
//! through the function an approved call ends in (`run_on_document`).

use super::*;
use serde_json::json;

fn level(app: &App) -> i32 {
    agent::refresh(&app.ui, &mut app.shell.borrow_mut());
    app.ui.get_ai_access_level()
}

fn context(app: &App) -> aster_ai::TurnContext {
    agent::context(&mut app.shell.borrow_mut())
}

fn typed_title(app: &App, text: &str) {
    with_slides(app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text(text);
    });
}

#[test]
fn the_panel_names_the_presentation_and_the_level_can_be_set() {
    let app = slides_app();
    let ui = &app.ui;
    // A new presentation has not been given to the assistant.
    assert_eq!(level(&app), 0);
    let title = app.shell.borrow().tabs.active().unwrap().title.clone();
    assert!(ui.get_ai_access_label().contains(title.as_str()));
    // All five quick actions have a request written for a presentation.
    assert_eq!(ui.get_ai_quick_mask(), 31);
    // Setting the level sticks, also when another tab is in front meanwhile.
    ui.invoke_ai_set_access(2);
    assert_eq!(level(&app), 2);
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Markdown);
        after_tab_change(ui, &mut shell);
    }
    assert_eq!(ui.get_ai_quick_mask(), 31);
    {
        let mut shell = app.shell.borrow_mut();
        let slides = shell
            .tabs
            .tabs()
            .iter()
            .find(|tab| tab.kind == DocKind::Slides)
            .unwrap()
            .id;
        shell.tabs.activate(slides);
        after_tab_change(ui, &mut shell);
    }
    assert_eq!(level(&app), 2);
    assert_eq!(ui.get_ai_quick_mask(), 31);
    // With nothing open the picker is off.
    {
        let mut shell = app.shell.borrow_mut();
        let ids: Vec<_> = shell.tabs.tabs().iter().map(|tab| tab.id).collect();
        for id in ids {
            shell.tabs.close(id);
        }
        after_tab_change(ui, &mut shell);
    }
    assert_eq!(level(&app), -1);
}

#[test]
fn a_turn_carries_the_presentation_when_the_level_allows_and_not_when_it_is_off() {
    let app = slides_app();
    let ui = &app.ui;
    typed_title(&app, "Quarterly review");
    // Off: the assistant is told nothing.
    assert_eq!(level(&app), 0);
    let off = context(&app);
    assert!(off.document_id.is_none() && off.document_title.is_none() && off.selection.is_none());
    assert!(off.block().is_none());
    // Reading allowed: the presentation, the slide in front and the text
    // selected in it.
    ui.invoke_ai_set_access(1);
    with_slides(&app, |tab| {
        tab.view.select_all();
    });
    let read = context(&app);
    let id = app.shell.borrow().tabs.active_id().unwrap();
    assert_eq!(read.document_id, Some(id.0.to_string()));
    let title = read.document_title.clone().unwrap();
    assert!(title.contains("presentation, slide 1 of 1"), "{title}");
    assert_eq!(read.selection.as_deref(), Some("Quarterly review"));
    let block = read.block().unwrap();
    assert!(block.contains("Current document id"));
    assert!(block.contains("Quarterly review"));
    // A shape selected as a whole is named the way `get_selection` names it.
    with_slides(&app, |tab| tab.view.select_shape(0));
    let shape = context(&app);
    let title = shape.document_title.unwrap();
    assert!(title.contains("selected shapes "), "{title}");
    // Off again: nothing.
    ui.invoke_ai_set_access(0);
    assert!(context(&app).document_id.is_none());
}

#[test]
fn every_quick_action_is_usable_on_a_presentation() {
    let app = slides_app();
    let ui = &app.ui;
    ui.invoke_ai_set_access(2);
    agent::refresh(ui, &mut app.shell.borrow_mut());
    // What is checked is the mask the buttons are bound to.
    assert_eq!(ui.get_ai_quick_mask(), 31);
    assert!(ui.get_ai_access_level() > 0);
    // The label for "nothing open" no longer says Markdown, in any language.
    for language in aster_shell::i18n::Language::ALL {
        let none = language.strings().ai_access_none;
        assert!(!none.contains("Markdown"), "{none}");
    }
    assert_eq!(
        aster_shell::i18n::Language::En.strings().ai_access_none,
        "No document is open"
    );
}

#[test]
fn an_edit_from_the_panel_shows_its_card_and_is_one_step_of_undo() {
    let app = slides_app();
    let ui = &app.ui;
    ui.invoke_ai_set_access(2);
    let id = app.shell.borrow().tabs.active_id().unwrap();
    let args = json!({ "document": id.0.to_string(), "title": "Hello", "body": ["One"] });
    // The card says what the call would do, read from the deck as it is.
    let (facts, removed, new) = {
        let shell = app.shell.borrow_mut();
        let strings = shell.language.strings();
        let Some(Content::Slides(tab)) = shell.contents.get(&id) else {
            panic!("a presentation tab");
        };
        aster_shell::slide_tools::card(tab, "add_slide", &args, strings)
    };
    assert!(!facts.is_empty());
    assert!(removed.is_empty());
    assert!(new.contains("Hello"), "{new}");
    // The version the card showed is the one the call is checked against.
    let shown = agent::fingerprint_of(&mut app.shell.borrow_mut(), id, "add_slide", &args);
    let before = with_slides(&app, |tab| (tab.view.count(), tab.view.depth()));
    let done = agent::run_on_document(
        ui,
        &mut app.shell.borrow_mut(),
        id,
        "add_slide",
        &args,
        shown.as_deref(),
    );
    assert!(done.is_ok(), "{done:?}");
    let after = with_slides(&app, |tab| (tab.view.count(), tab.view.depth()));
    assert_eq!(after.0, before.0 + 1);
    assert_eq!(after.1, before.1 + 1);
    // The same card cannot be used twice: the deck is another now.
    let again = agent::run_on_document(
        ui,
        &mut app.shell.borrow_mut(),
        id,
        "add_slide",
        &args,
        shown.as_deref(),
    );
    assert_eq!(again, Err(aster_tools::CHANGED_WHILE_ASKING.to_owned()));
    // One undo takes the whole call back.
    ui.invoke_edit_undo();
    assert_eq!(with_slides(&app, |tab| tab.view.count()), before.0);
}

#[test]
fn the_quick_buttons_follow_the_kind_of_the_tab_in_front() {
    let app = slides_app();
    let ui = &app.ui;
    let open = |kind: DocKind| {
        let mut shell = app.shell.borrow_mut();
        let id = shell.open_untitled(kind);
        shell.tabs.activate(id);
        after_tab_change(ui, &mut shell);
    };
    for (kind, mask) in [
        (DocKind::Markdown, 0b11111),
        (DocKind::Writer, 0b11111),
        (DocKind::Slides, 0b11111),
        // A workbook has five requests of its own.
        (DocKind::Sheets, 0b11111),
    ] {
        open(kind);
        assert_eq!(ui.get_ai_quick_mask(), mask, "{kind:?}");
        // Only a workbook renames the buttons.
        let labels = ui.get_ai_quick_labels();
        let named = slint::Model::row_count(&labels);
        assert_eq!(
            named,
            if kind == DocKind::Sheets { 5 } else { 0 },
            "{kind:?}"
        );
        if kind == DocKind::Sheets {
            let third = slint::Model::row_data(&labels, 3).unwrap_or_default();
            assert_eq!(third.as_str(), "整理格式");
        }
        let notes = ui.get_ai_quick_notes();
        for index in 0..5 {
            let note = slint::Model::row_data(&notes, index).unwrap_or_default();
            assert_eq!(
                note.is_empty(),
                mask & (1 << index) != 0,
                "{kind:?} {index}"
            );
        }
    }
}
