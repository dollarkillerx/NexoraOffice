//! UI tests of copying and pasting text in a presentation, through the
//! window's Edit commands: the text goes on the system clipboard as plain
//! text and its formats and links stay in the window next to it, for a paste
//! while the clipboard still holds that text.

use super::*;
use aster_slides::{Link, LinkKind, Run};
use aster_surface::slide_view::{CaretMove, NewShape, TextFormat};

const RED: [u8; 4] = [0xc0, 0x10, 0x10, 0xff];

fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

/// A presentation tab with a text box on its first slide holding `text`,
/// all of it selected, made bold and red, and linked to `link`.
fn formatted_box(app: &App, text: &str, link: Option<LinkKind>) {
    with_slides(app, |tab| {
        tab.view.go_to(0);
        assert!(tab.view.insert_shape(NewShape::TextBox));
        assert!(tab.view.type_text(text));
        assert!(tab.view.select_all());
        assert!(tab.view.format(TextFormat::Bold));
        assert!(tab.view.format(TextFormat::Color(Some(RED))));
        if let Some(link) = link {
            assert!(tab.view.set_link(Some(link), None));
        }
        assert!(tab.view.select_all());
    });
    after_change_in(app);
}

/// A second slide in the front presentation.
fn second_slide(app: &App) {
    app.ui.invoke_slide_command(0);
    app.ui.invoke_menu_marks();
}

/// The runs of the text of the last shape of the current slide.
fn runs(app: &App) -> Vec<Run> {
    with_slides(app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        slide
            .shapes
            .last()
            .and_then(|shape| shape.text.as_ref())
            .map(|body| {
                body.paragraphs
                    .iter()
                    .flat_map(|p| p.runs.iter().cloned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn text_of(app: &App) -> String {
    runs(app).iter().map(|run| run.text.clone()).collect()
}

fn can_undo(app: &App) -> bool {
    app.ui.get_can_undo()
}

/// A new empty text box on the current slide with the caret in it.
fn empty_box(app: &App) {
    with_slides(app, |tab| {
        assert!(tab.view.insert_shape(NewShape::TextBox));
    });
    after_change_in(app);
}

fn address(run: &Run) -> Option<String> {
    match run.link.as_ref().map(|link: &Link| &link.kind) {
        Some(LinkKind::Address(url)) => Some(url.clone()),
        _ => None,
    }
}

#[test]
fn formatted_text_pastes_with_its_formats_and_link_inside_a_box() {
    let app = slides_app();
    let ui = &app.ui;
    formatted_box(
        &app,
        "word",
        Some(LinkKind::address("https://example.com/w").unwrap()),
    );
    ui.invoke_edit_copy();
    // The system clipboard has the plain text, as it always had.
    assert_eq!(ui.invoke_clipboard_text().as_str(), "word");
    assert!(matches!(
        app.shell.borrow().slide_clip,
        Some(slides_clip::SlideClipboard::Text { .. })
    ));
    // The caret goes to the end and the paste adds the word again.
    with_slides(&app, |tab| tab.view.move_caret(CaretMove::End, false));
    after_change_in(&app);
    let undoable = can_undo(&app);
    ui.invoke_edit_paste();
    assert_eq!(text_of(&app), "wordword");
    let all = runs(&app);
    assert!(all.iter().all(|run| run.bold && run.color.is_some()));
    assert!(
        all.iter()
            .all(|run| address(run).as_deref() == Some("https://example.com/w"))
    );
    // One undo takes the pasted text away and nothing more.
    ui.invoke_edit_undo();
    assert_eq!(text_of(&app), "word");
    assert!(runs(&app).iter().all(|run| run.bold));
    assert_eq!(can_undo(&app), undoable);
    ui.invoke_edit_redo();
    assert_eq!(text_of(&app), "wordword");
}

#[test]
fn text_pastes_with_its_formats_into_a_box_on_another_slide() {
    let app = slides_app();
    let ui = &app.ui;
    formatted_box(&app, "move me", None);
    ui.invoke_edit_copy();
    second_slide(&app);
    empty_box(&app);
    ui.invoke_edit_paste();
    assert_eq!(text_of(&app), "move me");
    assert!(runs(&app).iter().all(|run| run.bold && run.color.is_some()));
}

#[test]
fn text_pastes_into_another_presentation_with_an_address_but_not_a_slide_link() {
    let app = slides_app();
    let ui = &app.ui;
    second_slide(&app);
    with_slides(&app, |tab| tab.view.go_to(0));
    let target = with_slides(&app, |tab| tab.view.presentation().slides[1].id);
    formatted_box(&app, "to a slide", Some(LinkKind::Slide(target)));
    ui.invoke_edit_copy();
    let first = app.shell.borrow().tabs.active_id().expect("a tab");
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Slides);
        after_tab_change(&app.ui, &mut shell);
    }
    let last = app.shell.borrow().tabs.active_id().expect("a tab");
    empty_box(&app);
    ui.invoke_edit_paste();
    // The look comes along; a link to a slide of the other presentation
    // would mean nothing here and is dropped.
    assert_eq!(text_of(&app), "to a slide");
    let pasted = runs(&app);
    assert!(pasted.iter().all(|run| run.bold && run.color.is_some()));
    assert!(pasted.iter().all(|run| run.link.is_none()));

    // An address link is kept.
    {
        let mut shell = app.shell.borrow_mut();
        shell.tabs.activate(first);
        after_tab_change(&app.ui, &mut shell);
    }
    second_slide(&app);
    formatted_box(
        &app,
        "address",
        Some(LinkKind::address("https://example.com/a").unwrap()),
    );
    ui.invoke_edit_copy();
    {
        let mut shell = app.shell.borrow_mut();
        shell.tabs.activate(last);
        after_tab_change(&app.ui, &mut shell);
    }
    second_slide(&app);
    empty_box(&app);
    ui.invoke_edit_paste();
    assert_eq!(text_of(&app), "address");
    assert!(
        runs(&app)
            .iter()
            .all(|run| address(run).as_deref() == Some("https://example.com/a"))
    );
}

#[test]
fn cut_keeps_the_formats_for_the_paste() {
    let app = slides_app();
    let ui = &app.ui;
    formatted_box(&app, "cut me", None);
    ui.invoke_edit_cut();
    assert_eq!(ui.invoke_clipboard_text().as_str(), "cut me");
    assert_eq!(text_of(&app), "");
    ui.invoke_edit_paste();
    assert_eq!(text_of(&app), "cut me");
    assert!(runs(&app).iter().all(|run| run.bold && run.color.is_some()));
    // The cut and the paste are one step each.
    ui.invoke_edit_undo();
    assert_eq!(text_of(&app), "");
    ui.invoke_edit_undo();
    assert_eq!(text_of(&app), "cut me");
}

#[test]
fn a_changed_system_clipboard_pastes_plain() {
    let app = slides_app();
    let ui = &app.ui;
    formatted_box(&app, "mine", None);
    ui.invoke_edit_copy();
    // Another program copies other text.
    ui.invoke_copy_to_clipboard("theirs".into());
    with_slides(&app, |tab| tab.view.move_caret(CaretMove::End, false));
    after_change_in(&app);
    ui.invoke_edit_paste();
    assert_eq!(text_of(&app), "minetheirs");
    let all = runs(&app);
    // Plain text is typed into the text: it has no link of its own.
    assert!(all.iter().all(|run| run.link.is_none()));
    // The same text copied elsewhere that happens to equal the clip's text is
    // the clip: paste again after copying "mine" in another program.
    ui.invoke_copy_to_clipboard("mine".into());
    ui.invoke_edit_paste();
    assert!(text_of(&app).ends_with("mine"));
}

#[test]
fn text_in_a_table_cell_is_copied_and_pasted_with_its_formats() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.go_to(0);
        assert!(tab.view.insert_table(2, 2));
    });
    after_change_in(&app);
    with_slides(&app, |tab| {
        assert!(tab.view.type_text("cell"));
        assert!(tab.view.select_all());
        assert!(tab.view.format(TextFormat::Italic));
        assert!(tab.view.select_all());
    });
    after_change_in(&app);
    ui.invoke_edit_copy();
    assert_eq!(ui.invoke_clipboard_text().as_str(), "cell");
    assert!(matches!(
        app.shell.borrow().slide_clip,
        Some(slides_clip::SlideClipboard::Text { .. })
    ));
    with_slides(&app, |tab| tab.view.move_caret(CaretMove::End, false));
    after_change_in(&app);
    ui.invoke_edit_paste();
    let cell = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[0];
        slide
            .shapes
            .iter()
            .find_map(|shape| shape.table.as_ref())
            .map(|table| {
                table.rows[0].cells[0]
                    .text
                    .iter()
                    .flat_map(|body| body.paragraphs.iter())
                    .flat_map(|p| p.runs.iter().map(|r| (r.text.clone(), r.italic)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    let text: String = cell.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(text, "cellcell");
    assert!(cell.iter().all(|(_, italic)| *italic), "{cell:?}");
}

#[test]
fn nothing_is_copied_or_pasted_while_an_input_method_composes() {
    let app = slides_app();
    let ui = &app.ui;
    formatted_box(&app, "kept", None);
    ui.invoke_edit_copy();
    with_slides(&app, |tab| {
        tab.view.move_caret(CaretMove::End, false);
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    ui.invoke_edit_paste();
    ui.invoke_edit_cut();
    ui.invoke_edit_copy();
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
    assert_eq!(ui.invoke_clipboard_text().as_str(), "kept");
}
