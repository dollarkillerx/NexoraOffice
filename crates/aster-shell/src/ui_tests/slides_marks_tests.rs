//! UI tests of the check marks for a selection of several shapes (a mark
//! only when every shape agrees), the status bar's word for connectors, and
//! the link hint that goes when a slide changes.

use super::*;
use aster_shell::i18n_shapes::GALLERY;
use aster_surface::slide_view::{LinkHint, LinkTarget};

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn count(app: &App) -> usize {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .len()
    })
}

fn select(app: &App, indexes: &[usize]) {
    with_slides(app, |tab| tab.view.select_shapes(indexes));
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
    drop(shell);
    app.ui.invoke_menu_marks();
}

/// Two new rectangles; their indexes.
fn two_rectangles(app: &App) -> (usize, usize) {
    choose(&app.ui, 145);
    choose(&app.ui, 145);
    let n = count(app);
    (n - 2, n - 1)
}

#[test]
fn outline_and_transparency_marks_need_every_shape_to_agree() {
    let app = slides_app();
    let ui = &app.ui;
    let (a, b) = two_rectangles(&app);
    // One of them without an outline: the two differ, no mark at all.
    select(&app, &[a]);
    choose(ui, 169);
    select(&app, &[a, b]);
    assert_eq!(ui.get_doc_lcolor(), -1);
    assert_eq!(ui.get_doc_lwidth(), -1);
    assert_eq!(ui.get_doc_ldash(), -1);
    // Alone each shows its own.
    select(&app, &[a]);
    assert_eq!(ui.get_doc_lcolor(), 0);
    select(&app, &[b]);
    assert_ne!(ui.get_doc_lcolor(), 0);
    // Both without: they agree, "no outline" is marked.
    select(&app, &[b]);
    choose(ui, 169);
    select(&app, &[a, b]);
    assert_eq!(ui.get_doc_lcolor(), 0);

    // Fill transparency: 50 % on one only.
    select(&app, &[a]);
    assert!(with_slides(&app, |tab| tab.view.set_fill_alpha(50.0)));
    select(&app, &[a, b]);
    assert_eq!(ui.get_slide_falpha(), -1);
    assert!(!ui.get_mark_falpha_0() && !ui.get_mark_falpha_3());
    // Where they agree the mark is shown: both opaque is 0 %, both at 50 %
    // is the 50 % item.
    select(&app, &[b]);
    assert!(with_slides(&app, |tab| tab.view.set_fill_alpha(50.0)));
    select(&app, &[a, b]);
    assert!(ui.get_slide_falpha() > 0);
    // Outline transparency: both have none now, so the item is off; give
    // them outlines that differ.
    select(&app, &[a, b]);
    choose(ui, 170);
    select(&app, &[a]);
    assert!(with_slides(&app, |tab| tab.view.set_line_alpha(25.0)));
    select(&app, &[a, b]);
    assert_eq!(ui.get_slide_lalpha(), -1);
    assert!(!ui.get_mark_lalpha_0());
}

#[test]
fn arrowhead_marks_need_every_line_to_agree() {
    let app = slides_app();
    let ui = &app.ui;
    // A plain line and an arrow.
    choose(ui, 150);
    choose(ui, 151);
    let n = count(&app);
    select(&app, &[n - 2, n - 1]);
    // Neither has a head: agree. The arrow has a tail the line has not.
    assert_eq!((ui.get_slide_head(), ui.get_slide_tail()), (0, -1));
    assert!(ui.get_mark_head_0());
    assert!(!ui.get_mark_tail_0());
    select(&app, &[n - 2]);
    assert!(ui.get_mark_tail_0());
}

#[test]
fn an_elbow_or_curved_connector_is_called_a_connector_in_the_status_bar() {
    let app = slides_app();
    let ui = &app.ui;
    let words = app.shell.borrow().language.strings();
    // A plain line keeps its word.
    choose(ui, 150);
    // The connectors of the gallery: find the families by preset name.
    let mut found = 0;
    for (family, entries) in GALLERY.iter().enumerate() {
        for (index, entry) in entries.iter().enumerate() {
            let preset = *entry;
            if !(preset.starts_with("bentConnector") || preset.starts_with("curvedConnector")) {
                continue;
            }
            ui.invoke_slide_gallery(family as i32, index as i32);
            let shape = with_slides(&app, |tab| {
                let i = tab.view.selection().shapes()[0];
                tab.view.presentation().slides[tab.view.current()].shapes[i].clone()
            });
            assert_eq!(shape.geometry.preset_name(), Some(preset));
            let said = with_slides(&app, |tab| {
                slides_shapes::selection_name(words, &tab.view).unwrap()
            });
            assert_eq!(said, words.shape_connector, "{preset}");
            found += 1;
        }
    }
    assert!(found >= 4, "{found}");
    // The word is not "line" in any language.
    for language in aster_shell::i18n::Language::ALL {
        let strings = language.strings();
        assert_ne!(strings.shape_connector, strings.shape_line);
    }
}

#[test]
fn the_link_hint_goes_when_the_slide_changes() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.link_hover = Some(LinkHint {
            target: LinkTarget::Next,
            tooltip: None,
        });
    });
    // Adding a slide (any change) drops the hint of the old place.
    ui.invoke_slide_command(0);
    assert!(with_slides(&app, |tab| tab.link_hover.is_none()));
}
