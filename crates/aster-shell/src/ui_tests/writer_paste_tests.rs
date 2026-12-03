//! UI tests of copy and paste between Word documents: what only exists as
//! bytes of a file (a chart, a group) cannot be pasted into another document
//! and the status bar says how many objects were left out.

use super::*;
use aster_writer::{DrawingContent, Graphic, Inline, OBJECT};
use std::sync::Arc;

/// A document with "ab" and a chart after it (a shape turned into one).
fn with_chart(app: &App) {
    new_writer(app);
    type_text(&app.ui, "ab");
    app.ui.invoke_format(145);
    let done = with_doc(app, |tab| {
        tab.view.edit_document(|doc, selection| {
            let (at, _) = selection.ordered();
            let p = doc.paragraph_mut(&at.path)?;
            for run in &mut p.runs {
                if let Inline::Drawing(d) = &mut run.kind {
                    let mut now = (**d).clone();
                    now.content = DrawingContent::Graphic(Graphic::Chart(Arc::new(
                        aster_sheets::chart::Chart::default(),
                    )));
                    *d = Arc::new(now);
                }
            }
            Some(selection.clone())
        })
    });
    assert!(done);
    writer_ui::after_edit(&app.ui, &mut app.shell.borrow_mut());
}

fn drawings(app: &App) -> usize {
    with_doc(app, |tab| {
        tab.view.document().plain_text().matches(OBJECT).count()
    })
}

fn select(app: &App, from: usize, to: usize) {
    with_doc(app, |tab| {
        let mut a = tab.view.document().start().unwrap();
        let mut b = a.clone();
        a.offset = from;
        b.offset = to;
        tab.view.set_selection(a, b);
    });
}

fn left_out(app: &App, count: &str) -> String {
    let strings = app.shell.borrow().language.strings();
    aster_shell::i18n::fill(strings.paste_left_out, "count", count)
}

#[test]
fn a_chart_is_pasted_in_its_own_document_but_not_in_another() {
    let app = app();
    let ui = &app.ui;
    with_chart(&app);
    assert_eq!(drawings(&app), 1);
    select(&app, 2, 2 + OBJECT.len());
    ui.invoke_edit_copy();
    // The same document: the chart is pasted and nothing is said.
    with_doc(&app, |tab| {
        tab.view
            .move_caret(aster_surface::doc_view::Move::DocEnd, false);
    });
    ui.invoke_edit_paste();
    assert_eq!(drawings(&app), 2);
    assert_eq!(ui.get_status_notice().as_str(), "");
    // Another document: nothing is pasted, nothing is changed, and the
    // status bar says one object was left out.
    new_writer(&app);
    type_text(ui, "xy");
    let before = with_doc(&app, |tab| tab.view.revision());
    ui.invoke_edit_paste();
    assert_eq!(with_doc(&app, |tab| tab.view.revision()), before);
    assert_eq!(drawings(&app), 0);
    assert_eq!(ui.get_status_notice().as_str(), left_out(&app, "1"));
    // The notice goes away at the next move.
    key(ui, Key::LeftArrow);
    assert_eq!(ui.get_status_notice().as_str(), "");
}

#[test]
fn text_and_a_chart_copied_together_paste_the_text_into_another_document() {
    let app = app();
    let ui = &app.ui;
    with_chart(&app);
    select(&app, 0, 2 + OBJECT.len());
    ui.invoke_edit_copy();
    new_writer(&app);
    ui.invoke_edit_paste();
    assert_eq!(drawings(&app), 0);
    assert_eq!(with_doc(&app, |tab| tab.view.document().plain_text()), "ab");
    assert_eq!(ui.get_status_notice().as_str(), left_out(&app, "1"));
}
